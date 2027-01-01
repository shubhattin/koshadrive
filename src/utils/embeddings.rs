//! Document + query embeddings via OpenRouter's embeddings endpoint.
//!
//! Called directly with one process-wide [`reqwest::Client`] (instead of
//! building a provider per batch) so batches reuse pooled keep-alive TLS
//! connections. Each request:
//!
//! - asks for `dimensions = 1536`, which keeps a 3072-dim model inside the
//!   `vector(1536)` column, so the schema stays put whichever model is set;
//! - asks for `encoding_format = "base64"` (little-endian `f32`s), ~4× less
//!   JSON to download and parse than float arrays;
//! - has connect + total timeouts, so a hung socket can't pin an ingest job
//!   until the function's `maxDuration`;
//! - retries transient failures (network errors, timeouts, 408/409/429/5xx)
//!   with capped exponential backoff + full jitter, honouring `Retry-After`
//!   / `retry-after-ms`. A 429 also sets a process-wide cooldown so the
//!   other in-flight batches back off together instead of hammering the
//!   rate limiter in lockstep. `insufficient_quota` fails fast (billing,
//!   not throttling).
//!
//! Vectors written by a different model are in a different space even at
//! the same width. `POST /api/files/:id/reindex` rebuilds a file's chunks and
//! embeddings; `file_chunks.embeddingModel` records which model produced each
//! vector.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde::Deserialize;

use crate::entities::file_chunks::EMBEDDING_DIMENSIONS;

/// Max texts per embedding request (keeps payloads small + failures contained).
pub const EMBED_BATCH_SIZE: usize = 32;

/// Rough per-request token budget for a batch. The provider caps a request at
/// 300k tokens; estimating `utf8 bytes / 2` per text over-counts English
/// (~4 bytes/token) and stays safe for byte-heavy scripts, so a batch closes
/// at whichever of [`EMBED_BATCH_SIZE`] or this budget is hit first.
pub const EMBED_BATCH_TOKEN_BUDGET: usize = 120_000;

/// Max concurrent embedding requests per file.
///
/// I/O-bound work: tasks wait on HTTP, so vCPU count doesn't set this —
/// upstream throttling does. Most files yield fewer batches than this; on
/// huge docs the cap (plus the shared 429 cooldown) prevents throttle bursts.
pub const EMBED_CONCURRENCY: usize = 16;

/// Attempts per document batch (first try + retries).
const DOC_MAX_ATTEMPTS: u32 = 6;
/// Attempts for an interactive query embedding (search / chat): fail fast.
const QUERY_MAX_ATTEMPTS: u32 = 3;
const BACKOFF_BASE: Duration = Duration::from_millis(500);
const BACKOFF_CAP: Duration = Duration::from_secs(20);
/// Upper bound on a server-requested wait (`Retry-After`).
const RETRY_AFTER_CAP: Duration = Duration::from_secs(60);

const EMBEDDINGS_URL: &str = "https://openrouter.ai/api/v1/embeddings";

/// Shared client: pooled keep-alive connections across all batches/files.
static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
  reqwest::Client::builder()
    .connect_timeout(Duration::from_secs(10))
    .timeout(Duration::from_secs(90))
    .pool_idle_timeout(Duration::from_secs(90))
    .tcp_keepalive(Duration::from_secs(30))
    .build()
    .unwrap_or_else(|_| reqwest::Client::new())
});

/// Unix-millis until which new requests should wait (set by 429s).
static COOLDOWN_UNTIL_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map(|d| d.as_millis() as u64)
    .unwrap_or(0)
}

/// Uniform random `u64` without pulling in `rand` (`RandomState` is seeded
/// randomly per instance).
fn random_u64() -> u64 {
  use std::hash::{BuildHasher, Hasher};
  let mut h = std::collections::hash_map::RandomState::new().build_hasher();
  h.write_u64(now_ms());
  h.finish()
}

/// Capped exponential backoff with full jitter: `rand(0, min(cap, base·2^n))`.
pub(crate) fn backoff_delay(attempt: u32, base: Duration, cap: Duration) -> Duration {
  let exp = base.saturating_mul(1u32 << attempt.min(16));
  let ceiling = exp.min(cap).as_millis().max(1) as u64;
  Duration::from_millis(random_u64() % ceiling + 1)
}

/// Rough token estimate used for batch sizing (see [`EMBED_BATCH_TOKEN_BUDGET`]).
pub fn estimate_tokens(text: &str) -> usize {
  text.len() / 2 + 1
}

#[derive(Deserialize)]
struct EmbeddingResponse {
  data: Vec<EmbeddingItem>,
}

#[derive(Deserialize)]
struct EmbeddingItem {
  index: usize,
  embedding: String,
}

/// Outcome of one HTTP attempt.
enum Attempt {
  Done(Vec<Vec<f32>>),
  /// Transient: retry after the hinted wait (or computed backoff).
  Retry {
    msg: String,
    wait: Option<Duration>,
    throttled: bool,
  },
  /// Permanent: don't retry (bad request, auth, quota, malformed reply).
  Fatal(String),
}

fn header_wait(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
  if let Some(ms) = headers
    .get("retry-after-ms")
    .and_then(|v| v.to_str().ok())
    .and_then(|s| s.trim().parse::<f64>().ok())
  {
    return Some(Duration::from_millis(ms.max(0.0) as u64).min(RETRY_AFTER_CAP));
  }
  headers
    .get(reqwest::header::RETRY_AFTER)
    .and_then(|v| v.to_str().ok())
    .and_then(|s| s.trim().parse::<f64>().ok())
    .map(|secs| Duration::from_millis((secs.max(0.0) * 1000.0) as u64).min(RETRY_AFTER_CAP))
}

/// Provider errors can dump whole HTML pages; keep messages readable.
fn short(msg: &str) -> String {
  let flat = msg.replace(|c: char| c.is_whitespace(), " ");
  flat.chars().take(300).collect()
}

fn decode_vector(b64: &str) -> Result<Vec<f32>, String> {
  let bytes = base64::engine::general_purpose::STANDARD
    .decode(b64)
    .map_err(|e| format!("embedding response was not valid base64: {e}"))?;
  if bytes.len() % 4 != 0 {
    return Err("embedding response had a truncated float vector".to_string());
  }
  Ok(
    bytes
      .chunks_exact(4)
      .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
      .collect(),
  )
}

async fn attempt_once(api_key: &str, model: &str, batch: &[String]) -> Attempt {
  let body = serde_json::json!({
    "model": model,
    "input": batch,
    "dimensions": EMBEDDING_DIMENSIONS,
    "encoding_format": "base64",
  });
  let resp = match HTTP
    .post(EMBEDDINGS_URL)
    .bearer_auth(api_key)
    .json(&body)
    .send()
    .await
  {
    Ok(r) => r,
    Err(e) => {
      return Attempt::Retry {
        msg: format!("network error: {}", short(&e.to_string())),
        wait: None,
        throttled: false,
      };
    }
  };
  let status = resp.status();
  let wait = header_wait(resp.headers());
  if !status.is_success() {
    let text = resp.text().await.unwrap_or_default();
    let msg = format!("HTTP {}: {}", status.as_u16(), short(&text));
    let code = status.as_u16();
    if code == 429 && text.contains("insufficient_quota") {
      return Attempt::Fatal(msg);
    }
    return if code == 408 || code == 409 || code == 429 || status.is_server_error() {
      Attempt::Retry {
        msg,
        wait,
        throttled: code == 429,
      }
    } else {
      Attempt::Fatal(msg)
    };
  }
  // A body cut off mid-read is a transport problem: retry.
  let bytes = match resp.bytes().await {
    Ok(b) => b,
    Err(e) => {
      return Attempt::Retry {
        msg: format!("failed reading response: {}", short(&e.to_string())),
        wait: None,
        throttled: false,
      };
    }
  };
  let parsed: EmbeddingResponse = match serde_json::from_slice(&bytes) {
    Ok(p) => p,
    Err(e) => return Attempt::Fatal(format!("unexpected embedding response: {e}")),
  };
  if parsed.data.len() != batch.len() {
    return Attempt::Fatal(format!(
      "embedding count mismatch: sent {} texts, got {} vectors",
      batch.len(),
      parsed.data.len()
    ));
  }
  let mut out: Vec<Option<Vec<f32>>> = vec![None; batch.len()];
  for item in parsed.data {
    let vec = match decode_vector(&item.embedding) {
      Ok(v) => v,
      Err(e) => return Attempt::Fatal(e),
    };
    // Guard against wrong-size vectors (schema is `vector(1536)`).
    if vec.len() != EMBEDDING_DIMENSIONS as usize {
      return Attempt::Fatal(format!(
        "embedding size mismatch: expected {} dims, got {}",
        EMBEDDING_DIMENSIONS,
        vec.len()
      ));
    }
    match out.get_mut(item.index) {
      Some(slot) => *slot = Some(vec),
      None => return Attempt::Fatal(format!("embedding index {} out of range", item.index)),
    }
  }
  match out.into_iter().collect::<Option<Vec<_>>>() {
    Some(v) => Attempt::Done(v),
    None => Attempt::Fatal("embedding response skipped an input index".to_string()),
  }
}

async fn embed_with_retry(
  api_key: &str,
  model: &str,
  batch: &[String],
  max_attempts: u32,
) -> Result<Vec<Vec<f32>>, String> {
  let mut attempt = 0u32;
  loop {
    // Respect a cooldown another batch hit (shared rate limit).
    let until = COOLDOWN_UNTIL_MS.load(Ordering::Relaxed);
    let now = now_ms();
    if until > now {
      tokio::time::sleep(Duration::from_millis(until - now)).await;
    }
    match attempt_once(api_key, model, batch).await {
      Attempt::Done(v) => return Ok(v),
      Attempt::Fatal(msg) => return Err(format!("embedding request failed: {msg}")),
      Attempt::Retry {
        msg,
        wait,
        throttled,
      } => {
        attempt += 1;
        if attempt >= max_attempts {
          return Err(format!(
            "embedding request failed after {attempt} attempts: {msg}"
          ));
        }
        let delay = wait.unwrap_or_else(|| backoff_delay(attempt - 1, BACKOFF_BASE, BACKOFF_CAP));
        if throttled {
          COOLDOWN_UNTIL_MS.fetch_max(now_ms() + delay.as_millis() as u64, Ordering::Relaxed);
        }
        eprintln!(
          "embedding attempt {attempt}/{max_attempts} failed ({msg}); retrying in {}ms",
          delay.as_millis()
        );
        tokio::time::sleep(delay).await;
      }
    }
  }
}

/// Embed one batch of document texts (with retries); output order matches
/// input order.
pub async fn embed_batch(
  api_key: &str,
  model: &str,
  batch: Vec<String>,
) -> Result<Vec<Vec<f32>>, String> {
  if batch.is_empty() {
    return Ok(Vec::new());
  }
  embed_with_retry(api_key, model, &batch, DOC_MAX_ATTEMPTS).await
}

/// Embed texts in sequential [`EMBED_BATCH_SIZE`] batches; output order
/// matches input order.
pub async fn embed_texts(
  api_key: &str,
  model: &str,
  texts: Vec<String>,
) -> Result<Vec<Vec<f32>>, String> {
  let mut out: Vec<Vec<f32>> = Vec::with_capacity(texts.len());
  for batch in texts.chunks(EMBED_BATCH_SIZE) {
    out.extend(embed_batch(api_key, model, batch.to_vec()).await?);
  }
  Ok(out)
}

/// Embed a single search query (fewer retries: a user is waiting).
pub async fn embed_query(api_key: &str, model: &str, query: &str) -> Result<Vec<f32>, String> {
  let mut res = embed_with_retry(api_key, model, &[query.to_string()], QUERY_MAX_ATTEMPTS).await?;
  res
    .pop()
    .ok_or_else(|| "embedding request failed: empty response".to_string())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn decodes_little_endian_base64_floats() {
    let floats = [1.0f32, -2.5, 0.125];
    let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    assert_eq!(decode_vector(&b64).unwrap(), floats);
    assert!(decode_vector("AAA=").is_err()); // 2 bytes: not a whole f32
  }

  #[test]
  fn backoff_stays_within_cap() {
    for attempt in 0..20 {
      let d = backoff_delay(attempt, BACKOFF_BASE, BACKOFF_CAP);
      assert!(d >= Duration::from_millis(1) && d <= BACKOFF_CAP + Duration::from_millis(1));
    }
  }

  #[test]
  fn parses_retry_after_headers() {
    let mut h = reqwest::header::HeaderMap::new();
    h.insert("retry-after", "2".parse().unwrap());
    assert_eq!(header_wait(&h), Some(Duration::from_secs(2)));
    h.insert("retry-after-ms", "150".parse().unwrap());
    assert_eq!(header_wait(&h), Some(Duration::from_millis(150)));
    h.insert("retry-after-ms", "999999".parse().unwrap());
    assert_eq!(header_wait(&h), Some(RETRY_AFTER_CAP));
  }
}
