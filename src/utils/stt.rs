//! Speech-to-text for chat voice input, through OpenRouter
//! (`POST /api/v1/audio/transcriptions`).
//!
//! The browser's base64 voice note is forwarded as-is in OpenRouter's JSON
//! `input_audio` shape (no decode/re-encode). Language is auto-detected
//! unless the caller passes one.
//!
//! Default model `elevenlabs/scribe-v2`: in a bake-off of 14 OpenRouter STT
//! models on Hindi, English and Hinglish clips (clean, noisy, 40s with pauses)
//! it kept every word, wrote Hindi in Devanagari while leaving English words
//! in Latin script ("invoice वाली PDF", so they still match documents), and
//! answered in ~2s. `gpt-transcribe` was as accurate but slower and
//! transliterated English words ("इनवॉइस"); Parakeet has no Hindi.

use serde::Deserialize;
use std::sync::OnceLock;
use std::time::Duration;

const ENDPOINT: &str = "https://openrouter.ai/api/v1/audio/transcriptions";
/// A voice note is seconds long and transcribes in ~2s; this only guards
/// against a stuck upstream.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_ATTEMPTS: u32 = 2;

/// Containers browsers record and the transcription endpoint accepts.
pub const AUDIO_FORMATS: &[&str] = &["webm", "ogg", "mp4", "m4a", "mp3", "wav", "flac"];

#[derive(Clone, Debug)]
pub struct SttSettings {
  pub api_key: String,
  pub model: String,
}

fn http() -> &'static reqwest::Client {
  static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
  CLIENT.get_or_init(|| {
    reqwest::Client::builder()
      .timeout(REQUEST_TIMEOUT)
      .build()
      .expect("reqwest client")
  })
}

#[derive(Debug, Deserialize)]
struct SttResponse {
  #[serde(default)]
  text: String,
}

#[derive(Debug, Deserialize)]
struct SttErrorBody {
  error: SttErrorData,
}

#[derive(Debug, Deserialize)]
struct SttErrorData {
  message: String,
}

/// Transcribe base64 audio. `format` is a member of [`AUDIO_FORMATS`];
/// `language` is ISO-639-1 or `None` to auto-detect.
pub async fn transcribe(
  settings: &SttSettings,
  audio_b64: &str,
  format: &str,
  language: Option<&str>,
) -> Result<String, String> {
  let mut body = serde_json::json!({
    "model": settings.model,
    "input_audio": { "data": audio_b64, "format": format },
  });
  if let Some(lang) = language {
    body["language"] = lang.into();
  }

  let mut attempt = 0;
  loop {
    attempt += 1;
    let res = http()
      .post(ENDPOINT)
      .bearer_auth(&settings.api_key)
      .json(&body)
      .send()
      .await;
    let err = match res {
      Ok(res) if res.status().is_success() => {
        let parsed: SttResponse = res
          .json()
          .await
          .map_err(|e| format!("transcription response: {e}"))?;
        return Ok(clean_transcript(&parsed.text));
      }
      Ok(res) => {
        let status = res.status();
        let detail = res
          .json::<SttErrorBody>()
          .await
          .map(|b| b.error.message)
          .unwrap_or_default();
        let err = format!("transcription failed (HTTP {}): {detail}", status.as_u16());
        if !(status.as_u16() == 429 || status.is_server_error()) {
          return Err(err);
        }
        err
      }
      Err(e) => format!("transcription request: {e}"),
    };
    if attempt >= MAX_ATTEMPTS {
      return Err(err);
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
  }
}

/// Trim and collapse whitespace.
fn clean_transcript(text: &str) -> String {
  text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
  use super::*;
  use base64::Engine as _;

  #[test]
  fn cleans_whitespace() {
    assert_eq!(clean_transcript("  hello   world \n"), "hello world");
    assert_eq!(clean_transcript(""), "");
  }

  /// Live check against OpenRouter. Needs `OPENROUTER_API_KEY` and an audio
  /// file at `STT_FIXTURE` (any format in [`AUDIO_FORMATS`]):
  /// `STT_FIXTURE=/tmp/hi.webm cargo test live_transcribe -- --ignored --nocapture`
  #[tokio::test]
  #[ignore]
  async fn live_transcribe() {
    let _ = dotenvy::from_filename(".env.local");
    let path = std::env::var("STT_FIXTURE").expect("STT_FIXTURE");
    let format = path.rsplit('.').next().unwrap().to_string();
    let audio = base64::engine::general_purpose::STANDARD.encode(std::fs::read(&path).unwrap());
    let settings = SttSettings {
      api_key: std::env::var("OPENROUTER_API_KEY").expect("OPENROUTER_API_KEY"),
      model: std::env::var("STT_MODEL")
        .unwrap_or_else(|_| crate::utils::config::DEFAULT_STT_MODEL.to_string()),
    };
    let started = std::time::Instant::now();
    let text = transcribe(&settings, &audio, &format, None).await.unwrap();
    println!("{:?} → {text}", started.elapsed());
    assert!(!text.is_empty());
  }
}
