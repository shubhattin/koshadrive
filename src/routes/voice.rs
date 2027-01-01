//! Voice input for chat: `POST /api/voice/transcribe` turns a recorded voice
//! note into text (OpenRouter speech-to-text, see [`crate::utils::stt`]).
//! The text goes back into the message box; nothing is stored.

use axum::Json;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::auth::{AuthUser, ErrorBody, error_response};
use crate::state::AppState;
use crate::utils::limits::Metric;
use crate::utils::stt::{self, AUDIO_FORMATS};
use crate::utils::usage;

/// Max base64 audio length (~3 MB of audio, minutes of Opus speech). Keeps the
/// whole JSON body under Vercel's 4.5 MB request limit.
pub const MAX_AUDIO_B64_LEN: usize = 4_000_000;

/// `POST /api/voice/transcribe` body.
#[derive(Debug, Deserialize, ToSchema)]
pub struct TranscribeBody {
  /// Base64-encoded audio bytes (no `data:` prefix).
  pub audio: String,
  /// Container format: `webm`, `ogg`, `mp4`, `m4a`, `mp3`, `wav`, `flac`.
  pub format: String,
  /// ISO-639-1 code (`en`, `hi`, ...). Omitted → auto-detect.
  pub language: Option<String>,
}

/// `POST /api/voice/transcribe` response.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct TranscribeResponse {
  /// Transcript; empty when no speech was heard.
  pub text: String,
}

pub fn openapi_router() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(transcribe))
    .layer(DefaultBodyLimit::max(MAX_AUDIO_B64_LEN + 4096))
}

/// Transcribe a short voice note for the chat message box.
#[utoipa::path(
    post,
    path = "/api/voice/transcribe",
    operation_id = "voice.transcribe",
    tag = "voice",
    security(("session" = [])),
    request_body = TranscribeBody,
    responses(
        (status = 200, description = "Transcript", body = TranscribeResponse),
        (status = 400, description = "Invalid audio or language", body = ErrorBody),
        (status = 401, description = "Not authenticated", body = ErrorBody),
        (status = 413, description = "Recording too long", body = ErrorBody),
        (status = 502, description = "Speech-to-text provider failed", body = ErrorBody),
        (status = 429, description = "Daily voice limit reached", body = ErrorBody),
        (status = 503, description = "Voice input not configured, or AI paused for today", body = ErrorBody),
    )
)]
pub async fn transcribe(
  State(state): State<AppState>,
  auth: AuthUser,
  Json(body): Json<TranscribeBody>,
) -> Response {
  let Some(settings) = state.config.stt_settings() else {
    return error_response(
      StatusCode::SERVICE_UNAVAILABLE,
      "voice input is not configured (OPENROUTER_API_KEY missing)",
    );
  };
  if body.audio.is_empty() {
    return error_response(StatusCode::BAD_REQUEST, "audio is empty");
  }
  if body.audio.len() > MAX_AUDIO_B64_LEN {
    return error_response(StatusCode::PAYLOAD_TOO_LARGE, "recording is too long");
  }
  let format = body.format.trim().to_ascii_lowercase();
  if !AUDIO_FORMATS.contains(&format.as_str()) {
    return error_response(StatusCode::BAD_REQUEST, "unsupported audio format");
  }
  let language = body
    .language
    .as_deref()
    .map(str::trim)
    .filter(|l| !l.is_empty());
  if let Some(lang) = language
    && !(lang.len() == 2 && lang.bytes().all(|b| b.is_ascii_lowercase()))
  {
    return error_response(
      StatusCode::BAD_REQUEST,
      "language must be an ISO-639-1 code",
    );
  }

  // Forwarded as-is; a quick charset check rejects garbage before upstream.
  if !body
    .audio
    .bytes()
    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
  {
    return error_response(StatusCode::BAD_REQUEST, "audio is not valid base64");
  }

  if let Err(e) = usage::require_ai_budget(&state).await {
    return e.into_response();
  }
  let limits = &state.config.limits;
  let charge =
    match usage::try_consume(&state.db, limits, auth.user_id(), Metric::VoiceClips, 1).await {
      Ok(charge) => charge,
      Err(e) => return e.into_response(),
    };

  match stt::transcribe(&settings, &body.audio, &format, language).await {
    Ok(text) => {
      usage::add_global_tokens(&state.db, usage::VOICE_CLIP_TOKENS).await;
      Json(TranscribeResponse { text }).into_response()
    }
    Err(e) => {
      usage::refund(&state.db, &charge, charge.amount()).await;
      eprintln!("voice transcription failed: {e}");
      error_response(
        StatusCode::BAD_GATEWAY,
        "could not transcribe the recording",
      )
    }
  }
}
