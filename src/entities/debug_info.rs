//! Typed view over the `files.debugInfo` jsonb column.
//!
//! Drizzle-side equivalent is `DebugInfoSchemaZod` (`schema/schema_zod.ts`):
//! a loose object where every key is optional. Parsing here follows the same
//! philosophy — `#[serde(default)]` everywhere plus
//! `from_value(...).unwrap_or_default()` — so old or oddly-shaped rows never
//! fail a request, they just read as empty.
//!
//! Usage: build a [`DebugInfo`], call [`DebugInfo::into_patch`], and merge
//! the resulting map into the stored object (see `save_debug_patch` in
//! `crate::utils::ingest`). Merging (never replacing) preserves unknown
//! keys the same way zod `.loose()` preserves them.

use serde::{Deserialize, Serialize};

/// Per-stage ingest timings in seconds (mirrors `time_taken` in zod).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DebugTimeTaken {
  pub total: f64,
  pub download: f64,
  pub extract: f64,
  /// OCR of images / scanned PDF pages (0 when nothing needed OCR).
  pub ocr: f64,
  pub insert: f64,
  pub embed: f64,
  pub write: f64,
}

impl DebugTimeTaken {
  /// Millisecond-rounded seconds keep the stored JSON readable.
  fn secs(d: std::time::Duration) -> f64 {
    (d.as_secs_f64() * 1000.0).round() / 1000.0
  }

  pub fn from_durations(
    total: std::time::Duration,
    download: std::time::Duration,
    extract: std::time::Duration,
    ocr: std::time::Duration,
    insert: std::time::Duration,
    embed: std::time::Duration,
    write: std::time::Duration,
  ) -> Self {
    Self {
      total: Self::secs(total),
      download: Self::secs(download),
      extract: Self::secs(extract),
      ocr: Self::secs(ocr),
      insert: Self::secs(insert),
      embed: Self::secs(embed),
      write: Self::secs(write),
    }
  }
}

/// How the source bytes were fetched (mirrors `download_info` in zod).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DebugDownloadInfo {
  pub bytes: u64,
  /// Byte-range parts the object was split into.
  pub parts: u64,
  /// Parallel range streams used.
  pub concurrency: u64,
  /// Part attempts that failed and resumed (incl. stalls).
  pub retries: u64,
  /// Of `retries`, attempts aborted for receiving no bytes.
  pub stalls: u64,
}

/// What text extraction produced (mirrors `extract_info` in zod).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DebugExtractInfo {
  /// `pdf_oxide`, `pdf_extract`, `pdf_oxide+pdf_extract`, `docx`, `text`.
  pub extractor: String,
  pub pages: u64,
  /// Pages with (almost) no text.
  pub empty_pages: u64,
  /// 1-based pages no extractor could read (skipped).
  pub failed_pages: Vec<u32>,
  /// Pages read by the `pdf-extract` fallback.
  pub fallback_pages: u64,
  /// PDFs only: `none` (scanned, needs OCR) | `partial` | `full`.
  pub text_layer: Option<String>,
  pub chunks: u64,
}

/// Per-run OCR details (mirrors `ocr_info` in zod).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DebugOcrInfo {
  pub model: String,
  /// 1-based pages that needed OCR this run (images: `[1]`).
  pub pages: Vec<u32>,
  /// Pages whose OCR failed; a retry re-OCRs only these.
  pub failed_pages: Vec<u32>,
  /// Pages whose text was reused from the previous partial run.
  pub reused_pages: Vec<u32>,
  /// Extra HTTP attempts across all pages.
  pub retries: u64,
  /// Per-page latency in seconds (incl. retries).
  pub latency_p50: f64,
  pub latency_max: f64,
  pub input_tokens: u64,
  pub output_tokens: u64,
  /// Chunks from this run were stored, so its successful pages can be
  /// reused by a retry.
  pub saved: bool,
}

/// Typed `files.debugInfo`. Every field is optional so partial rows
/// (failures, panics, old runs) are representable.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DebugInfo {
  pub time_taken: Option<DebugTimeTaken>,
  pub attempt: Option<u64>,
  /// Pages (or images) sent to OCR in the last run.
  pub ocr_pages: Option<u64>,
  pub failed_stage: Option<String>,
  pub queued_at: Option<String>,
  pub started_at: Option<String>,
  pub finished_at: Option<String>,
  pub download_info: Option<DebugDownloadInfo>,
  pub extract_info: Option<DebugExtractInfo>,
  pub ocr_info: Option<DebugOcrInfo>,
}

impl DebugInfo {
  /// Parse a stored column value; any shape mismatch reads as empty.
  pub fn from_value(v: &serde_json::Value) -> Self {
    serde_json::from_value(v.clone()).unwrap_or_default()
  }

  /// Previous run counter (0 when absent).
  pub fn stored_attempt(&self) -> u64 {
    self.attempt.unwrap_or(0)
  }

  /// Serialize to a JSON object for merging into the stored column.
  /// `None` fields become `null`, which clears stale values (e.g. a prior
  /// `failed_stage` on a now-successful run).
  pub fn into_patch(self) -> serde_json::Map<String, serde_json::Value> {
    serde_json::to_value(&self)
      .ok()
      .and_then(|v| v.as_object().cloned())
      .unwrap_or_default()
  }
}
