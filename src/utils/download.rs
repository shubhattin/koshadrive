//! Resilient, parallel object download from R2 (S3 API) for the ingest job.
//!
//! A single `GetObject` stream is bounded by round-trip time: one TCP stream
//! between the function region and the bucket region carries only so much,
//! and when the network hiccups it can stall with no error at all. So
//! instead:
//!
//! 1. `HeadObject` once to get the exact size and `ETag`.
//! 2. Split the object into byte-range parts sized from the object
//!    ([`plan`]: ~`size / 8`, clamped to 2–16 MiB; ≤ 8 MiB = one part).
//! 3. A small worker pool pulls parts from a shared queue (work stealing),
//!    so a slow connection just takes fewer parts while fast ones take more.
//! 4. Each part is streamed with a **stall timeout**: if no bytes arrive for
//!    [`STALL_TIMEOUT`], the attempt is dropped and the part **resumes from
//!    the last received byte** (not from zero) after a jittered backoff.
//! 5. Every ranged request carries `If-Match: <etag>`, so an object replaced
//!    mid-download fails loudly (`412`) instead of stitching two versions.
//!    That restarts the whole download once against the new version.
//! 6. Lengths are verified per part and for the assembled body.
//!
//! Errors are classified: 400/401/403/404/416 (and SDK construction errors)
//! are permanent; network errors, timeouts, stalls, 429 and 5xx are retried
//! up to [`PART_MAX_ATTEMPTS`] per part.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_sdk_s3::config::http::HttpResponse;
use aws_sdk_s3::error::SdkError;

use crate::utils::s3::S3Client;

/// Objects up to this size are fetched as a single ranged stream.
pub const SINGLE_PART_MAX: u64 = 8 * 1024 * 1024;
const MIN_PART: u64 = 2 * 1024 * 1024;
const MAX_PART: u64 = 16 * 1024 * 1024;
/// Upper bound on parallel range streams per file.
pub const MAX_CONCURRENCY: usize = 8;
/// Abort an attempt that has received no bytes for this long.
pub const STALL_TIMEOUT: Duration = Duration::from_secs(12);
/// Attempts per part (first try + retries), each resuming where the last stopped.
pub const PART_MAX_ATTEMPTS: u32 = 6;
const BACKOFF_BASE: Duration = Duration::from_millis(250);
const BACKOFF_CAP: Duration = Duration::from_secs(8);

/// What happened during a download (persisted to `debugInfo.download_info`).
#[derive(Clone, Debug, Default)]
pub struct DownloadStats {
  pub bytes: u64,
  pub parts: usize,
  pub concurrency: usize,
  /// Part attempts that failed and were retried (incl. stalls).
  pub retries: u32,
  /// Of `retries`, how many were stall timeouts.
  pub stalls: u32,
}

/// Inclusive byte range `[start, end]` of one part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartRange {
  pub start: u64,
  pub end: u64,
}

impl PartRange {
  fn len(&self) -> u64 {
    self.end - self.start + 1
  }
}

/// Split `size` bytes into parts and pick a worker count.
pub fn plan(size: u64) -> (Vec<PartRange>, usize) {
  if size == 0 {
    return (Vec::new(), 0);
  }
  let part = if size <= SINGLE_PART_MAX {
    size
  } else {
    size
      .div_ceil(MAX_CONCURRENCY as u64)
      .clamp(MIN_PART, MAX_PART)
  };
  let mut parts = Vec::new();
  let mut start = 0;
  while start < size {
    let end = (start + part).min(size) - 1;
    parts.push(PartRange { start, end });
    start = end + 1;
  }
  let workers = parts.len().min(MAX_CONCURRENCY);
  (parts, workers)
}

/// `(part index, bytes)` as returned by a worker.
type FetchedPart = (usize, Vec<u8>);

enum PartError {
  /// Retry this part (resuming from the received offset).
  Transient { msg: String, stalled: bool },
  /// The object changed under us (`412`): restart the whole download.
  Changed,
  /// Give up.
  Fatal(String),
}

fn classify_sdk_error<E: std::fmt::Display>(err: &SdkError<E, HttpResponse>) -> PartError {
  let msg = match err {
    SdkError::ServiceError(e) => format!("{}", e.err()),
    other => format!("{other}"),
  };
  let msg: String = msg.chars().take(300).collect();
  if let Some(resp) = err.raw_response() {
    return match resp.status().as_u16() {
      412 => PartError::Changed,
      400 | 401 | 403 | 404 | 416 => PartError::Fatal(format!(
        "storage returned HTTP {}: {msg}",
        resp.status().as_u16()
      )),
      _ => PartError::Transient {
        msg: format!("storage returned HTTP {}: {msg}", resp.status().as_u16()),
        stalled: false,
      },
    };
  }
  match err {
    SdkError::ConstructionFailure(_) => PartError::Fatal(format!("bad storage request: {msg}")),
    _ => PartError::Transient {
      msg: format!("storage request failed: {msg}"),
      stalled: false,
    },
  }
}

/// Fetch `[range.start + buf.len(), range.end]` and append it to `buf`.
/// On error `buf` keeps whatever arrived, so the next attempt resumes.
async fn fetch_into(
  s3: &S3Client,
  bucket: &str,
  key: &str,
  etag: Option<&str>,
  range: PartRange,
  buf: &mut Vec<u8>,
) -> Result<(), PartError> {
  let from = range.start + buf.len() as u64;
  let mut req = s3
    .get_object()
    .bucket(bucket)
    .key(key)
    .range(format!("bytes={from}-{}", range.end));
  if let Some(etag) = etag {
    req = req.if_match(etag);
  }
  let resp = match tokio::time::timeout(STALL_TIMEOUT, req.send()).await {
    Err(_) => {
      return Err(PartError::Transient {
        msg: "no response from storage".to_string(),
        stalled: true,
      });
    }
    Ok(Err(e)) => return Err(classify_sdk_error(&e)),
    Ok(Ok(r)) => r,
  };
  let mut body = resp.body;
  loop {
    match tokio::time::timeout(STALL_TIMEOUT, body.next()).await {
      Err(_) => {
        return Err(PartError::Transient {
          msg: format!(
            "download stalled at byte {} for {}s",
            range.start + buf.len() as u64,
            STALL_TIMEOUT.as_secs()
          ),
          stalled: true,
        });
      }
      Ok(None) => break,
      Ok(Some(Err(e))) => {
        return Err(PartError::Transient {
          msg: format!("download stream broke: {e}"),
          stalled: false,
        });
      }
      Ok(Some(Ok(chunk))) => {
        if buf.len() as u64 + chunk.len() as u64 > range.len() {
          return Err(PartError::Fatal(
            "storage sent more bytes than requested".to_string(),
          ));
        }
        buf.extend_from_slice(&chunk);
      }
    }
  }
  if (buf.len() as u64) < range.len() {
    // Clean EOF before the range was filled: resume the remainder.
    return Err(PartError::Transient {
      msg: format!(
        "stream ended early ({} of {} bytes)",
        buf.len(),
        range.len()
      ),
      stalled: false,
    });
  }
  Ok(())
}

/// Download one part with resume-on-retry.
async fn fetch_part(
  s3: &S3Client,
  bucket: &str,
  key: &str,
  etag: Option<&str>,
  range: PartRange,
  stats: &Mutex<DownloadStats>,
) -> Result<Vec<u8>, PartError> {
  let mut buf: Vec<u8> = Vec::with_capacity(range.len() as usize);
  let mut attempt = 0u32;
  loop {
    match fetch_into(s3, bucket, key, etag, range, &mut buf).await {
      Ok(()) => return Ok(buf),
      Err(PartError::Transient { msg, stalled }) => {
        attempt += 1;
        if let Ok(mut s) = stats.lock() {
          s.retries += 1;
          if stalled {
            s.stalls += 1;
          }
        }
        if attempt >= PART_MAX_ATTEMPTS {
          return Err(PartError::Fatal(format!(
            "bytes {}-{} failed after {attempt} attempts: {msg}",
            range.start, range.end
          )));
        }
        let delay = crate::utils::embeddings::backoff_delay(attempt - 1, BACKOFF_BASE, BACKOFF_CAP);
        eprintln!(
          "download {key} bytes {}-{} attempt {attempt}/{PART_MAX_ATTEMPTS} failed ({msg}); resuming at +{} in {}ms",
          range.start,
          range.end,
          buf.len(),
          delay.as_millis()
        );
        tokio::time::sleep(delay).await;
      }
      Err(other) => return Err(other),
    }
  }
}

async fn head(s3: &S3Client, bucket: &str, key: &str) -> Result<(u64, Option<String>), PartError> {
  let mut attempt = 0u32;
  loop {
    let res = tokio::time::timeout(
      STALL_TIMEOUT,
      s3.head_object().bucket(bucket).key(key).send(),
    )
    .await;
    let err = match res {
      Ok(Ok(out)) => {
        let size = out.content_length().unwrap_or(0).max(0) as u64;
        return Ok((size, out.e_tag().map(|s| s.to_string())));
      }
      Ok(Err(e)) => classify_sdk_error(&e),
      Err(_) => PartError::Transient {
        msg: "no response from storage".to_string(),
        stalled: true,
      },
    };
    match err {
      PartError::Transient { msg, .. } => {
        attempt += 1;
        if attempt >= PART_MAX_ATTEMPTS {
          return Err(PartError::Fatal(format!(
            "could not read object metadata after {attempt} attempts: {msg}"
          )));
        }
        tokio::time::sleep(crate::utils::embeddings::backoff_delay(
          attempt - 1,
          BACKOFF_BASE,
          BACKOFF_CAP,
        ))
        .await;
      }
      PartError::Changed => {
        return Err(PartError::Fatal("unexpected 412 on HEAD".to_string()));
      }
      fatal @ PartError::Fatal(_) => return Err(fatal),
    }
  }
}

async fn download_once(
  s3: &S3Client,
  bucket: &str,
  key: &str,
) -> Result<(Vec<u8>, DownloadStats), PartError> {
  let (size, etag) = head(s3, bucket, key).await?;
  let (parts, workers) = plan(size);
  let stats = Arc::new(Mutex::new(DownloadStats {
    bytes: size,
    parts: parts.len(),
    concurrency: workers,
    ..Default::default()
  }));
  if parts.is_empty() {
    let s = stats.lock().map(|s| s.clone()).unwrap_or_default();
    return Ok((Vec::new(), s));
  }

  let queue: Arc<Mutex<VecDeque<(usize, PartRange)>>> =
    Arc::new(Mutex::new(parts.iter().copied().enumerate().collect()));
  let mut set: tokio::task::JoinSet<Result<Vec<FetchedPart>, PartError>> =
    tokio::task::JoinSet::new();
  for _ in 0..workers {
    let (s3, bucket, key, etag) = (
      s3.clone(),
      bucket.to_string(),
      key.to_string(),
      etag.clone(),
    );
    let (queue, stats) = (queue.clone(), stats.clone());
    set.spawn(async move {
      let mut done = Vec::new();
      loop {
        let next = queue.lock().ok().and_then(|mut q| q.pop_front());
        let Some((idx, range)) = next else { break };
        let bytes = fetch_part(&s3, &bucket, &key, etag.as_deref(), range, &stats).await?;
        done.push((idx, bytes));
      }
      Ok(done)
    });
  }

  let mut slots: Vec<Option<Vec<u8>>> = vec![None; parts.len()];
  while let Some(joined) = set.join_next().await {
    match joined {
      Ok(Ok(done)) => {
        for (idx, bytes) in done {
          slots[idx] = Some(bytes);
        }
      }
      Ok(Err(e)) => {
        // Dropping the set aborts the remaining workers.
        return Err(e);
      }
      Err(e) => return Err(PartError::Fatal(format!("download worker crashed: {e}"))),
    }
  }

  let mut out = Vec::with_capacity(size as usize);
  for (i, slot) in slots.into_iter().enumerate() {
    let bytes = slot.ok_or_else(|| PartError::Fatal(format!("part {i} missing")))?;
    out.extend_from_slice(&bytes);
  }
  if out.len() as u64 != size {
    return Err(PartError::Fatal(format!(
      "size mismatch: expected {size} bytes, assembled {}",
      out.len()
    )));
  }
  let s = stats.lock().map(|s| s.clone()).unwrap_or_default();
  Ok((out, s))
}

/// Download an object fully into memory (parallel, resumable, verified).
pub async fn download_object(
  s3: &S3Client,
  bucket: &str,
  key: &str,
) -> Result<(Vec<u8>, DownloadStats), String> {
  match download_once(s3, bucket, key).await {
    Ok(v) => Ok(v),
    // Replaced mid-download: one fresh run against the new version.
    Err(PartError::Changed) => match download_once(s3, bucket, key).await {
      Ok(v) => Ok(v),
      Err(PartError::Changed) => Err("file kept changing during download".to_string()),
      Err(PartError::Fatal(m)) | Err(PartError::Transient { msg: m, .. }) => {
        Err(format!("failed to download file from storage: {m}"))
      }
    },
    Err(PartError::Fatal(m)) | Err(PartError::Transient { msg: m, .. }) => {
      Err(format!("failed to download file from storage: {m}"))
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn covers(parts: &[PartRange], size: u64) -> bool {
    let mut next = 0;
    for p in parts {
      if p.start != next || p.end < p.start {
        return false;
      }
      next = p.end + 1;
    }
    next == size
  }

  #[test]
  fn small_objects_are_one_part() {
    let (parts, workers) = plan(1234);
    assert_eq!(
      parts,
      vec![PartRange {
        start: 0,
        end: 1233
      }]
    );
    assert_eq!(workers, 1);
    assert_eq!(plan(0), (vec![], 0));
    assert_eq!(plan(SINGLE_PART_MAX).0.len(), 1);
  }

  #[test]
  fn large_objects_split_evenly_and_cover_every_byte() {
    for size in [
      SINGLE_PART_MAX + 1,
      17_565_898,
      100 * 1024 * 1024,
      512 * 1024 * 1024 + 7,
    ] {
      let (parts, workers) = plan(size);
      assert!(covers(&parts, size), "gap/overlap for {size}");
      assert!(parts.len() > 1);
      assert!((1..=MAX_CONCURRENCY).contains(&workers));
      for p in &parts[..parts.len() - 1] {
        assert!(p.len() >= MIN_PART && p.len() <= MAX_PART);
      }
    }
    // The 17.5 MB book: 8 parallel ~2.2 MB parts.
    let (parts, workers) = plan(17_565_898);
    assert_eq!((parts.len(), workers), (8, 8));
  }
}
