//! Background document ingest: download → extract → chunk → embed.
//!
//! - Download: parallel, resumable, stall-detecting ranged GETs
//!   ([`crate::utils::download`]).
//! - PDF: page-by-page via `pdf_oxide`, with per-page `pdf-extract`
//!   fallback and scanned-document detection ([`crate::utils::pdf`]).
//!   Pages with (almost) no text layer (scans) are cut out as single-page
//!   PDFs and OCR'd concurrently via [`crate::utils::ocr`] once extraction
//!   finishes; born-digital pages never hit the OCR model.
//! - Images (PNG/JPEG/WebP/GIF): OCR'd as one text page (no page citation).
//! - DOCX: unzip `word/document.xml`, collect `w:t` runs; explicit page
//!   breaks (`w:br w:type="page"`, `w:lastRenderedPageBreak`) start a new
//!   page. DOCX has no **rendered** pagination, so without explicit breaks the
//!   whole document is page 1 — long pages are still split into
//!   ~500-char chunks that all cite the same page number.
//! - TXT/Markdown: the same line-aware ~500-char chunks, without page numbers.
//!
//! Chunking ([`split_chunks`]): whole lines are packed into chunks of at most
//! [`TEXT_CHUNK_CHARS`], and a short last line is repeated at the start of the
//! next chunk as overlap. Small chunks keep one passing mention (a city in a
//! reference list, a single term) from being averaged away by a page of
//! unrelated text: measured on a 45-page syllabus, 2000-char chunks found 4 of
//! 6 probe queries above the 0.30 floor, line-aware 500-char chunks 5 of 6,
//! and "japan" ranked the "McGraw Hill, Tokyo" chunk #1 instead of #42.
//! - Anything else: stored as-is, zero chunks, status `ready`. Images do the
//!   same when OCR is off (`OCR_ENABLED=false`) or `OPENROUTER_API_KEY` is unset.
//!
//! Pipeline overlap: extraction streams chunks to the async side, which
//! fires embedding requests as batches fill, so most embeddings are done by
//! the time extraction ends. OCR'd pages join the same embedding stream
//! afterwards, and chunks are put back in page order before the insert. Chunks are then swapped in **with** their
//! vectors in one transaction. Writing each row once is cheaper than
//! inserting `embedding = NULL` and updating it later (measured ~25–35%
//! less on local Postgres and Neon), because changing an HNSW-indexed
//! column forces a non-HOT update that rewrites every index entry. If
//! embedding fails, the chunks still land FTS-only (`embedding = NULL`).
//! Failures land on `files.indexingStatus = 'failed'` with `indexingError`,
//! retryable via `POST /api/files/:id/retry`.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use futures::StreamExt;
use sea_orm::entity::prelude::PgVector;
use sea_orm::{
  ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::entities::{
  debug_info::{DebugDownloadInfo, DebugExtractInfo, DebugInfo, DebugOcrInfo, DebugTimeTaken},
  file_chunks, files,
};
use crate::state::AppState;
use crate::utils::db::DbPool;
use crate::utils::download::DownloadStats;
use crate::utils::embeddings::{
  EMBED_BATCH_SIZE, EMBED_BATCH_TOKEN_BUDGET, EMBED_CONCURRENCY, embed_batch, estimate_tokens,
};
use crate::utils::limits::Metric;
use crate::utils::pdf::{MIN_PAGE_CHARS, TextLayer};
use crate::utils::usage;

/// Max chars per chunk (see [`split_chunks`]).
pub const TEXT_CHUNK_CHARS: usize = 500;

/// A chunk's last line is repeated at the start of the next chunk (overlap)
/// only when it is at most this long, so overlap stays a line, not a page.
pub const OVERLAP_LINE_CHARS: usize = 150;

/// How a file's bytes turn into chunks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IndexKind {
  Pdf,
  Docx,
  Text,
  /// OCR-only: no text layer to extract.
  Image,
  Skip,
}

/// Classify by MIME (params stripped, lowercased), falling back to extension.
pub fn classify(mime_type: &str, file_name: &str) -> IndexKind {
  let mime = mime_type
    .split(';')
    .next()
    .unwrap_or("")
    .trim()
    .to_lowercase();
  match mime.as_str() {
    "application/pdf" => IndexKind::Pdf,
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => IndexKind::Docx,
    "text/plain" | "text/markdown" => IndexKind::Text,
    _ => {
      let lower = file_name.to_lowercase();
      if lower.ends_with(".pdf") {
        IndexKind::Pdf
      } else if lower.ends_with(".docx") {
        IndexKind::Docx
      } else if lower.ends_with(".txt") || lower.ends_with(".md") {
        IndexKind::Text
      } else if crate::utils::ocr::image_mime(&mime, file_name).is_some() {
        IndexKind::Image
      } else {
        IndexKind::Skip
      }
    }
  }
}

/// One extracted page of text (1-based page number added during chunking).
pub struct PageChunk {
  pub content: String,
  /// Inclusive 1-based page range for PDF/DOCX; `None` for TXT windows.
  pub page_start: Option<i32>,
  pub page_end: Option<i32>,
}

/// Extract ordered page texts for paged formats.
pub fn extract_pages(kind: IndexKind, bytes: &[u8]) -> Result<Vec<String>, String> {
  match kind {
    IndexKind::Pdf => {
      let mut pages: Vec<String> = Vec::new();
      crate::utils::pdf::extract_pdf(bytes, &mut |i, text| {
        if pages.len() <= i {
          pages.resize(i + 1, String::new());
        }
        // A fallback pass may re-emit a page that was empty the first time.
        pages[i] = text;
        true
      })?;
      Ok(pages)
    }
    IndexKind::Docx => extract_docx_pages(bytes),
    IndexKind::Text => {
      let text =
        std::str::from_utf8(bytes).map_err(|e| format!("file is not valid UTF-8 text: {e}"))?;
      Ok(vec![text.to_string()])
    }
    IndexKind::Image | IndexKind::Skip => Ok(Vec::new()),
  }
}

/// DOCX paragraphs + explicit page breaks from `word/document.xml`.
fn extract_docx_pages(bytes: &[u8]) -> Result<Vec<String>, String> {
  use quick_xml::Reader;
  use quick_xml::events::Event;
  use std::io::Cursor;

  let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
    .map_err(|e| format!("file is not a valid DOCX (zip) archive: {e}"))?;
  let mut xml = String::new();
  {
    let mut entry = zip
      .by_name("word/document.xml")
      .map_err(|_| "DOCX is missing word/document.xml".to_string())?;
    use std::io::Read as _;
    entry
      .read_to_string(&mut xml)
      .map_err(|e| format!("failed to read DOCX document.xml: {e}"))?;
  }

  let mut reader = Reader::from_str(&xml);
  reader.config_mut().trim_text(true);
  let mut pages: Vec<String> = vec![String::new()];
  let mut current = String::new();

  let push_page = |pages: &mut Vec<String>, current: &mut String| {
    let text = std::mem::take(current).trim().to_string();
    if let Some(last) = pages.last_mut() {
      *last = text;
    }
    pages.push(String::new());
  };

  loop {
    match reader.read_event() {
      Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
        let name = e.name();
        let local = name.local_name().as_ref().to_owned();
        if local == "br" {
          // `<w:br w:type="page"/>` — explicit page break.
          let mut is_page = false;
          for attr in e.attributes().flatten() {
            let key_name = attr.key;
            let key = key_name.local_name().as_ref().to_owned();
            if key == "type" && attr.value.as_ref() == "page" {
              is_page = true;
            }
          }
          if is_page {
            push_page(&mut pages, &mut current);
          }
        } else if local == "lastRenderedPageBreak" {
          push_page(&mut pages, &mut current);
        }
      }
      Ok(Event::Text(ref e)) => {
        let text = e.xml10_content();
        let text = text.trim();
        if !text.is_empty() {
          if !current.is_empty() {
            current.push(' ');
          }
          current.push_str(text);
        }
      }
      Ok(Event::End(ref e)) => {
        let name = e.name();
        let local = name.local_name().as_ref().to_owned();
        if local == "p" {
          // Paragraph boundary: keep text flowing; page breaks handled above.
          current.push('\n');
        }
      }
      Ok(Event::Eof) => break,
      Err(e) => return Err(format!("failed to parse DOCX document.xml: {e}")),
      _ => {}
    }
  }
  if let Some(last) = pages.last_mut() {
    *last = current.trim().to_string();
  }
  // Drop empties but keep at least one page slot when the doc has any text.
  let pages: Vec<String> = pages.into_iter().filter(|p| !p.trim().is_empty()).collect();
  Ok(pages)
}

/// Split text into ≤`TEXT_CHUNK_CHARS` windows at word boundaries.
pub fn split_word_windows(text: &str) -> Vec<String> {
  let text = text.trim();
  if text.is_empty() {
    return Vec::new();
  }
  if text.chars().count() <= TEXT_CHUNK_CHARS {
    return vec![text.to_string()];
  }
  let chars: Vec<char> = text.chars().collect();
  let mut out = Vec::new();
  let mut start = 0;
  while start < chars.len() {
    let mut end = (start + TEXT_CHUNK_CHARS).min(chars.len());
    if end < chars.len() {
      // Walk back to the last whitespace (word boundary).
      let mut cut = None;
      let mut i = end;
      while i > start && end - i < TEXT_CHUNK_CHARS {
        if chars[i].is_whitespace() {
          cut = Some(i);
          break;
        }
        i -= 1;
      }
      // No whitespace in a huge token: hard cut at the limit.
      end = cut.unwrap_or(end);
    }
    let piece: String = chars[start..end].iter().collect();
    let piece = piece.trim().to_string();
    if !piece.is_empty() {
      out.push(piece);
    }
    // Advance past the cut + any whitespace run.
    let mut next = end;
    while next < chars.len() && chars[next].is_whitespace() {
      next += 1;
    }
    if next <= start {
      break; // Defensive: never stall.
    }
    start = next;
  }
  out
}

/// Split a page (or a whole TXT file) into chunks of at most
/// [`TEXT_CHUNK_CHARS`] chars, keeping whole lines together.
///
/// Whitespace inside each line is collapsed and blank lines dropped. Lines
/// are packed in order until the next one would overflow the limit; a line
/// longer than the limit on its own is cut with [`split_word_windows`]. When
/// a chunk closes, its last line carries over to start the next chunk if it
/// is short ([`OVERLAP_LINE_CHARS`]) and still fits, so a sentence that sits
/// on a boundary is searchable with context on both sides.
pub fn split_chunks(text: &str) -> Vec<String> {
  let mut lines: Vec<String> = Vec::new();
  for raw in text.lines() {
    let line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
      continue;
    }
    if line.chars().count() > TEXT_CHUNK_CHARS {
      lines.extend(split_word_windows(&line));
    } else {
      lines.push(line);
    }
  }

  let mut out = Vec::new();
  let mut cur: Vec<&str> = Vec::new();
  let mut cur_len = 0usize;
  for line in &lines {
    let len = line.chars().count();
    if !cur.is_empty() && cur_len + 1 + len > TEXT_CHUNK_CHARS {
      out.push(cur.join("\n"));
      let last = cur[cur.len() - 1];
      let last_len = last.chars().count();
      cur.clear();
      cur_len = 0;
      if last_len <= OVERLAP_LINE_CHARS && last_len + 1 + len <= TEXT_CHUNK_CHARS {
        cur.push(last);
        cur_len = last_len;
      }
    }
    if !cur.is_empty() {
      cur_len += 1;
    }
    cur.push(line);
    cur_len += len;
  }
  if !cur.is_empty() {
    out.push(cur.join("\n"));
  }
  out
}

/// Turn extracted pages into [`PageChunk`]s.
/// Paged formats (PDF/DOCX) cite 1-based page numbers; over-long pages split
/// into windows sharing the page number. TXT pages become bare windows.
pub fn chunk_pages(kind: IndexKind, pages: Vec<String>) -> Vec<PageChunk> {
  let paged = matches!(kind, IndexKind::Pdf | IndexKind::Docx);
  let mut out = Vec::new();
  for (i, page) in pages.into_iter().enumerate() {
    for window in split_chunks(&page) {
      let (page_start, page_end) = if paged {
        let n = (i + 1) as i32;
        (Some(n), Some(n))
      } else {
        (None, None)
      };
      out.push(PageChunk {
        content: window,
        page_start,
        page_end,
      });
    }
  }
  out
}

/// What extraction produced (persisted to `debugInfo.extract_info`).
#[derive(Clone, Debug, Default)]
pub struct ExtractInfo {
  /// `pdf_oxide`, `pdf_extract`, `pdf_oxide+pdf_extract`, `docx`, `text`.
  pub extractor: &'static str,
  pub pages: usize,
  pub empty_pages: usize,
  pub failed_pages: Vec<u32>,
  pub fallback_pages: usize,
  /// PDFs only: native text layer (`none` = scanned / image-only).
  pub text_layer: Option<TextLayer>,
  /// PDFs with OCR on: 0-based pages held back for OCR (too little text),
  /// with whatever text the extractor did find (used if OCR finds none).
  pub ocr_pending: std::collections::BTreeMap<usize, String>,
}

/// Page `i` (0-based) of a paged document as citeable chunks.
fn page_chunks(i: usize, text: &str) -> Vec<PageChunk> {
  let n = (i + 1) as i32;
  split_chunks(text)
    .into_iter()
    .map(|content| PageChunk {
      content,
      page_start: Some(n),
      page_end: Some(n),
    })
    .collect()
}

/// Extract + chunk, handing each chunk to `emit` as soon as it exists.
/// PDFs stream page by page; DOCX/TXT are fast and emit after parsing.
/// With `hold_for_ocr`, PDF pages that [`crate::utils::ocr::needs_ocr`] are
/// not emitted but returned in [`ExtractInfo::ocr_pending`].
/// `emit` returns `false` when the consumer is gone (job aborted).
pub fn extract_streaming(
  kind: IndexKind,
  bytes: &[u8],
  hold_for_ocr: bool,
  emit: &mut dyn FnMut(PageChunk) -> bool,
) -> Result<ExtractInfo, String> {
  match kind {
    IndexKind::Pdf => {
      let mut pending = std::collections::BTreeMap::new();
      let report = crate::utils::pdf::extract_pdf(bytes, &mut |i, text| {
        if hold_for_ocr && crate::utils::ocr::needs_ocr(&text) {
          pending.insert(i, text);
          return true;
        }
        // A fallback pass can re-emit a page that was held as empty.
        pending.remove(&i);
        page_chunks(i, &text).into_iter().all(&mut *emit)
      })?;
      Ok(ExtractInfo {
        extractor: report.extractor,
        pages: report.pages,
        empty_pages: report.empty_pages,
        failed_pages: report.failed_pages,
        fallback_pages: report.fallback_pages,
        text_layer: Some(report.text_layer),
        ocr_pending: pending,
      })
    }
    IndexKind::Docx | IndexKind::Text => {
      let pages = extract_pages(kind, bytes)?;
      let page_count = pages.len();
      let empty_pages = pages
        .iter()
        .filter(|p| p.chars().filter(|c| !c.is_whitespace()).count() < MIN_PAGE_CHARS)
        .count();
      for chunk in chunk_pages(kind, pages) {
        if !emit(chunk) {
          return Err("extraction cancelled".to_string());
        }
      }
      Ok(ExtractInfo {
        extractor: if kind == IndexKind::Docx {
          "docx"
        } else {
          "text"
        },
        pages: page_count,
        empty_pages,
        ..Default::default()
      })
    }
    IndexKind::Image | IndexKind::Skip => Ok(ExtractInfo::default()),
  }
}

/// Process-wide cap on concurrent CPU-bound extractions, sized from the
/// CPUs this process may actually use (`available_parallelism` honours
/// cgroup quotas, so it reads 2 on a 2-vCPU Vercel function and the real
/// core count locally). Extra jobs wait here instead of thrashing the
/// cores (and memory) all at once.
fn cpu_slots() -> Arc<Semaphore> {
  static SLOTS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| {
    let n = std::thread::available_parallelism()
      .map(|n| n.get())
      .unwrap_or(2)
      .max(1);
    Arc::new(Semaphore::new(n))
  });
  SLOTS.clone()
}

/// Max rows per `INSERT` (8 bound params per row → 8k params, well under
/// Postgres' 65,535-parameter limit even for 100 MiB text files).
pub const INSERT_ROWS_PER_STATEMENT: usize = 1000;

/// Max rows per bulk embedding `UPDATE` (256 × 1536 × 4 B ≈ 1.5 MiB of
/// binary vector payload per statement).
pub const EMBED_WRITE_ROWS_PER_STATEMENT: usize = 256;

const DB_MAX_ATTEMPTS: u32 = 3;

/// Retry an **idempotent** DB operation on connection-level failures.
async fn retry_db<T, F, Fut>(what: &str, mut op: F) -> Result<T, String>
where
  F: FnMut() -> Fut,
  Fut: std::future::Future<Output = Result<T, sea_orm::DbErr>>,
{
  let mut attempt = 0u32;
  loop {
    match op().await {
      Ok(v) => return Ok(v),
      Err(e) => {
        attempt += 1;
        if attempt >= DB_MAX_ATTEMPTS || !crate::utils::db::is_transient_db_err(&e) {
          return Err(format!("database error ({what}): {e}"));
        }
        let delay = crate::utils::embeddings::backoff_delay(
          attempt - 1,
          Duration::from_millis(300),
          Duration::from_secs(3),
        );
        eprintln!("{what} failed ({e}); retrying in {}ms", delay.as_millis());
        tokio::time::sleep(delay).await;
      }
    }
  }
}

/// Atomically replace a file's chunks: delete old + insert new in one
/// transaction, in [`INSERT_ROWS_PER_STATEMENT`] slices.
///
/// With `embeddings = Some((vectors, model))` (aligned with `chunks`) each
/// row is inserted complete. That is the cheap path: the row and all its
/// index entries (HNSW, GIN `tsv`, btrees) are written once. Filling vectors
/// in later with `UPDATE` rewrites the row and, because the HNSW-indexed
/// column changes, every index entry too.
/// Returns nothing in that case.
///
/// With `None`, rows land with `embedding = NULL` (FTS-only) and the
/// `(row id, chunkIndex)` pairs are returned for [`write_embeddings`].
pub async fn replace_chunks(
  db: &DbPool,
  file_id: &str,
  chunks: &[PageChunk],
  embeddings: Option<(&[Vec<f32>], &str)>,
) -> Result<Vec<(i32, i32)>, sea_orm::DbErr> {
  if let Some((vectors, _)) = embeddings
    && vectors.len() != chunks.len()
  {
    return Err(sea_orm::DbErr::Custom(format!(
      "embedding count mismatch: {} chunks, {} vectors",
      chunks.len(),
      vectors.len()
    )));
  }
  let txn = db.begin().await?;
  file_chunks::Entity::delete_many()
    .filter(file_chunks::Column::FileId.eq(file_id.to_string()))
    .exec(&txn)
    .await?;
  let mut ids = Vec::new();
  for (slice_no, slice) in chunks.chunks(INSERT_ROWS_PER_STATEMENT).enumerate() {
    let base = slice_no * INSERT_ROWS_PER_STATEMENT;
    let models: Vec<file_chunks::ActiveModel> = slice
      .iter()
      .enumerate()
      .map(|(i, chunk)| {
        let (embedding, model) = match embeddings {
          Some((vectors, model)) => (
            Some(PgVector::from(vectors[base + i].clone())),
            Some(model.to_string()),
          ),
          None => (None, None),
        };
        file_chunks::ActiveModel {
          file_id: Set(file_id.to_string()),
          chunk_index: Set((base + i) as i32),
          content: Set(chunk.content.clone()),
          char_count: Set(chunk.content.chars().count() as i32),
          page_start: Set(chunk.page_start),
          page_end: Set(chunk.page_end),
          embedding: Set(embedding),
          embedding_model: Set(model),
          ..Default::default()
        }
      })
      .collect();
    if embeddings.is_some() {
      // No RETURNING: it would echo every vector back over the wire.
      file_chunks::Entity::insert_many(models).exec(&txn).await?;
    } else {
      let rows = file_chunks::Entity::insert_many(models)
        .exec_with_returning(&txn)
        .await?;
      ids.extend(rows.into_iter().map(|m| (m.id, m.chunk_index)));
    }
  }
  txn.commit().await?;
  Ok(ids)
}

/// Fill embeddings into existing rows with one `UPDATE … FROM unnest(ids, vectors)` per
/// [`EMBED_WRITE_ROWS_PER_STATEMENT`] rows (vectors bound as a binary
/// `vector[]`), instead of a `SELECT` + `UPDATE` round trip per row.
/// Idempotent, so transient connection failures are retried.
///
/// The main pipeline inserts rows with vectors instead (cheaper); this is
/// for back-filling `NULL` embeddings on rows that already exist (verified
/// on local Postgres + Neon by `examples/ingest_db_check.rs`).
pub async fn write_embeddings(
  db: &DbPool,
  rows: &[(i32, Vec<f32>)],
  model: &str,
) -> Result<(), String> {
  let pool = db.get_postgres_connection_pool();
  for slice in rows.chunks(EMBED_WRITE_ROWS_PER_STATEMENT) {
    let ids: Vec<i32> = slice.iter().map(|(id, _)| *id).collect();
    let vectors: Vec<PgVector> = slice
      .iter()
      .map(|(_, v)| PgVector::from(v.clone()))
      .collect();
    let mut attempt = 0u32;
    loop {
      let res = sea_orm::sqlx::query(
        r#"UPDATE "file_chunks" AS c
           SET "embedding" = v.e, "embeddingModel" = $3, "updatedAt" = now()
           FROM unnest($1::int4[], $2::vector[]) AS v(id, e)
           WHERE c."id" = v.id"#,
      )
      .bind(&ids)
      .bind(&vectors)
      .bind(model)
      .execute(pool)
      .await;
      match res {
        Ok(_) => break,
        Err(e) => {
          attempt += 1;
          if attempt >= DB_MAX_ATTEMPTS || !crate::utils::db::is_transient_sqlx_err(&e) {
            return Err(format!("database error (embedding write): {e}"));
          }
          tokio::time::sleep(crate::utils::embeddings::backoff_delay(
            attempt - 1,
            Duration::from_millis(300),
            Duration::from_secs(3),
          ))
          .await;
        }
      }
    }
  }
  Ok(())
}

/// `(first chunk index, vectors)` for one embedding request.
type BatchResult = (usize, Result<Vec<Vec<f32>>, String>);

/// Embedding batches dispatched while extraction is still running.
///
/// Batches close at [`EMBED_BATCH_SIZE`] texts or
/// [`EMBED_BATCH_TOKEN_BUDGET`] estimated tokens; at most
/// [`EMBED_CONCURRENCY`] requests are in flight (the semaphore is taken
/// inside each task so dispatching never blocks the extraction consumer).
struct Embedder {
  api_key: String,
  model: String,
  sem: Arc<Semaphore>,
  set: JoinSet<BatchResult>,
  started: Option<std::time::Instant>,
  /// Open batch: `[batch_start, next index)` + its token estimate.
  batch_start: usize,
  batch_tokens: usize,
}

impl Embedder {
  fn new(api_key: String, model: String) -> Self {
    Self {
      api_key,
      model,
      sem: Arc::new(Semaphore::new(EMBED_CONCURRENCY)),
      set: JoinSet::new(),
      started: None,
      batch_start: 0,
      batch_tokens: 0,
    }
  }

  /// Account for `chunks[chunks.len()-1]` (just pushed); dispatch the open
  /// batch first if adding it would overflow the batch limits.
  fn on_chunk(&mut self, chunks: &[PageChunk]) {
    let idx = chunks.len() - 1;
    let tokens = estimate_tokens(&chunks[idx].content);
    let open = idx - self.batch_start;
    if open > 0
      && (open >= EMBED_BATCH_SIZE || self.batch_tokens + tokens > EMBED_BATCH_TOKEN_BUDGET)
    {
      self.dispatch(chunks, idx);
    }
    self.batch_tokens += tokens;
  }

  /// Send whatever is in the open batch now (used per OCR'd page so it is
  /// embedded as soon as it arrives instead of waiting for a full batch).
  fn flush(&mut self, chunks: &[PageChunk]) {
    self.dispatch(chunks, chunks.len());
  }

  /// Send `chunks[batch_start..end]` as one request.
  fn dispatch(&mut self, chunks: &[PageChunk], end: usize) {
    if end <= self.batch_start {
      return;
    }
    let start = self.batch_start;
    let texts: Vec<String> = chunks[start..end]
      .iter()
      .map(|c| c.content.clone())
      .collect();
    self.batch_start = end;
    self.batch_tokens = 0;
    self.started.get_or_insert_with(std::time::Instant::now);
    let (api_key, model, sem) = (self.api_key.clone(), self.model.clone(), self.sem.clone());
    self.set.spawn(async move {
      let _permit = sem.acquire_owned().await;
      (start, embed_batch(&api_key, &model, texts).await)
    });
  }

  /// Flush the open batch and wait for every vector (ordered by chunk).
  /// The first failure (after per-request retries) aborts the rest.
  /// Also returns the wall time from the first request to the last vector.
  async fn finish(mut self, chunks: &[PageChunk]) -> Result<(Vec<Vec<f32>>, Duration), String> {
    self.dispatch(chunks, chunks.len());
    let mut ordered: Vec<Option<Vec<f32>>> = vec![None; chunks.len()];
    while let Some(joined) = self.set.join_next().await {
      match joined {
        Ok((start, Ok(vectors))) => {
          for (offset, v) in vectors.into_iter().enumerate() {
            if let Some(slot) = ordered.get_mut(start + offset) {
              *slot = Some(v);
            }
          }
        }
        Ok((_, Err(e))) => {
          self.set.abort_all();
          return Err(e);
        }
        Err(e) => {
          self.set.abort_all();
          return Err(format!("embedding task panicked/cancelled: {e}"));
        }
      }
    }
    let elapsed = self.started.map(|t| t.elapsed()).unwrap_or_default();
    let vectors = ordered
      .into_iter()
      .collect::<Option<Vec<_>>>()
      .ok_or_else(|| "embedding results incomplete".to_string())?;
    Ok((vectors, elapsed))
  }
}

/// Builds [`DebugOcrInfo`] while OCR results come in.
struct OcrRun {
  info: DebugOcrInfo,
  latencies: Vec<f64>,
  succeeded: std::collections::BTreeSet<u32>,
  first_error: Option<String>,
}

impl OcrRun {
  fn new(model: &str, pages: Vec<u32>) -> Self {
    Self {
      info: DebugOcrInfo {
        model: model.to_string(),
        pages,
        ..Default::default()
      },
      latencies: Vec::new(),
      succeeded: Default::default(),
      first_error: None,
    }
  }

  fn ok(&mut self, page: u32, elapsed: Duration, out: &crate::utils::ocr::OcrOutput) {
    self.succeeded.insert(page);
    self.latencies.push(elapsed.as_secs_f64());
    self.info.retries += out.attempts.saturating_sub(1) as u64;
    self.info.input_tokens += out.input_tokens;
    self.info.output_tokens += out.output_tokens;
  }

  fn err(&mut self, page: u32, elapsed: Duration, e: &crate::utils::ocr::OcrError) {
    self.latencies.push(elapsed.as_secs_f64());
    self.info.retries += e.attempts.saturating_sub(1) as u64;
    self
      .first_error
      .get_or_insert_with(|| format!("page {page}: {}", e.msg));
  }

  /// Every page sent to OCR that didn't succeed (incl. ones cancelled by a
  /// systemic error) counts as failed.
  fn finish(mut self, sent: &[u32]) -> (DebugOcrInfo, Option<String>) {
    self.info.failed_pages = sent
      .iter()
      .copied()
      .filter(|p| !self.succeeded.contains(p))
      .collect();
    self.latencies.sort_by(|a, b| a.total_cmp(b));
    let round = |v: f64| (v * 1000.0).round() / 1000.0;
    if let Some(max) = self.latencies.last() {
      self.info.latency_max = round(*max);
      self.info.latency_p50 = round(self.latencies[self.latencies.len() / 2]);
    }
    let error = (!self.info.failed_pages.is_empty()).then(|| {
      format!(
        "OCR failed on {} of {} pages ({}); first error: {}. Retry re-OCRs only those pages.",
        self.info.failed_pages.len(),
        self.info.pages.len(),
        self
          .info
          .failed_pages
          .iter()
          .map(|p| p.to_string())
          .collect::<Vec<_>>()
          .join(", "),
        self.first_error.as_deref().unwrap_or("cancelled")
      )
    });
    (self.info, error)
  }
}

/// Pages a previous run OCR'd successfully, with their stored chunk texts,
/// when that run only partly failed (`ocr_info.failed_pages` non-empty and
/// its chunks were saved). A retry reuses these and re-OCRs the rest.
/// `POST /reindex` clears `debugInfo`, so it always starts from scratch.
pub async fn load_ocr_reuse(db: &DbPool, file_id: &str, previous: &DebugInfo) -> OcrReuse {
  let mut reuse = OcrReuse::new();
  let Some(prev) = previous.ocr_info.clone() else {
    return reuse;
  };
  if !prev.saved || prev.failed_pages.is_empty() {
    return reuse;
  }
  let ok_pages: Vec<i32> = prev
    .pages
    .iter()
    .filter(|p| !prev.failed_pages.contains(p))
    .map(|p| *p as i32)
    .collect();
  if ok_pages.is_empty() {
    return reuse;
  }
  let rows = file_chunks::Entity::find()
    .filter(file_chunks::Column::FileId.eq(file_id.to_string()))
    .filter(file_chunks::Column::PageStart.is_in(ok_pages.clone()))
    .order_by_asc(file_chunks::Column::ChunkIndex)
    .all(db)
    .await;
  let Ok(rows) = rows else {
    return reuse; // best-effort: just OCR everything again
  };
  for page in ok_pages {
    reuse.insert(page as u32, Vec::new()); // OCR'd but blank is still done
  }
  for row in rows {
    if let Some(page) = row.page_start {
      reuse.entry(page as u32).or_default().push(row.content);
    }
  }
  reuse
}

/// Page (1-based) → stored chunk texts reused instead of re-running OCR.
pub type OcrReuse = std::collections::BTreeMap<u32, Vec<String>>;

/// OCR inputs for [`index_bytes`]: settings (`None` = OCR off) plus pages
/// reusable from a previous partial run.
pub struct OcrPlan<'a> {
  pub settings: Option<crate::utils::ocr::OcrSettings>,
  pub reuse: &'a OcrReuse,
}

/// Indices of `chunks` sorted by page (stable; page-less chunks keep order).
fn page_order(chunks: &[PageChunk]) -> Vec<usize> {
  let mut order: Vec<usize> = (0..chunks.len()).collect();
  order.sort_by_key(|&i| chunks[i].page_start.unwrap_or(i32::MAX));
  order
}

/// Reorder `items` so position `k` holds `items[order[k]]`.
fn permute<T>(items: Vec<T>, order: &[usize]) -> Vec<T> {
  let mut slots: Vec<Option<T>> = items.into_iter().map(Some).collect();
  order.iter().filter_map(|&i| slots[i].take()).collect()
}

/// Fire-and-forget indexing: never fails the caller; errors land on the row.
///
/// Uses [`crate::utils::background::spawn_after_response`] so the job
/// survives the response on Vercel (`waitUntil`) instead of dying with a
/// bare `tokio::spawn` when the invocation ends.
///
/// Panic guard: a panic anywhere in the job (pdf parsing, zip, pgvector, …)
/// previously left the row stuck in `indexing` forever because the `Err`
/// path never ran. Now panics are caught and persisted as `failed` so the
/// UI can retry and Vercel logs stay debuggable via the DB row.
pub fn spawn_indexing_job(
  state: AppState,
  file_id: String,
  queued_at: chrono::DateTime<chrono::Utc>,
) {
  crate::utils::background::spawn_after_response(async move {
    // JoinHandle captures panics that would otherwise leave the row stuck
    // in `indexing` forever.
    let db = state.db.clone();
    let fid = file_id.clone();
    let handle = tokio::spawn(async move { run_indexing_job(&state, &file_id, queued_at).await });
    match handle.await {
      Ok(Ok(())) => {}
      Ok(Err(e)) => {
        eprintln!("indexing failed for file {fid}: {e}");
      }
      Err(join_err) => {
        let msg = if join_err.is_cancelled() {
          "cancelled".to_string()
        } else {
          panic_message(join_err.into_panic())
        };
        let short: String = msg.chars().take(500).collect();
        eprintln!("indexing panicked for file {fid}: {short}");
        let finished_at = chrono::Utc::now().to_rfc3339();
        let attempt = read_attempt(&db, &fid).await + 1;
        save_debug_patch(
          &db,
          &fid,
          serde_json::json!({
            "attempt": attempt,
            "failed_stage": "panic",
            "finished_at": finished_at,
          }),
        )
        .await;
        let _ = set_status(
          &db,
          &fid,
          "failed",
          Some(format!("indexing panicked: {short}")),
        )
        .await;
      }
    }
  });
}

/// Best-effort stringify of a panic payload (`String` / `&str` / unknown).
fn panic_message(panic: Box<dyn std::any::Any + Send + 'static>) -> String {
  if let Some(s) = panic.downcast_ref::<String>() {
    s.clone()
  } else if let Some(s) = panic.downcast_ref::<&str>() {
    s.to_string()
  } else {
    "unknown panic".to_string()
  }
}

async fn set_status(
  db: &DbPool,
  file_id: &str,
  status: &str,
  error: Option<String>,
) -> Result<(), sea_orm::DbErr> {
  let file = files::Entity::find_by_id(file_id).one(db).await?;
  let Some(file) = file else { return Ok(()) };
  let mut active: files::ActiveModel = file.into();
  active.indexing_status = Set(status.to_string());
  active.indexing_error = Set(error);
  active.update(db).await?;
  Ok(())
}

/// Live progress of [`index_file`]: current stage, timings of stages that
/// already finished, and what download/extraction reported. On `Err` the
/// caller persists these as partial debug info + `failed_stage` instead of
/// losing everything.
///
/// Stages overlap: embedding requests start while extraction runs, so
/// `embed` is the wall time from the first request to the last vector and
/// the stage times can sum to more than `total`. `write` stays 0 now that
/// vectors are inserted with the rows (kept for older stored runs).
pub struct IndexProgress {
  user_id: Option<String>,
  stage: &'static str,
  download: Duration,
  extract: Duration,
  ocr: Duration,
  /// Pages (or images) sent to OCR.
  ocr_pages: usize,
  insert: Duration,
  embed: Duration,
  write: Duration,
  chunks: usize,
  download_stats: Option<DownloadStats>,
  extract_info: Option<ExtractInfo>,
  ocr_info: Option<DebugOcrInfo>,
}

impl Default for IndexProgress {
  fn default() -> Self {
    Self::new()
  }
}

impl IndexProgress {
  pub fn new() -> Self {
    Self {
      user_id: None,
      stage: "init",
      download: Duration::ZERO,
      extract: Duration::ZERO,
      ocr: Duration::ZERO,
      ocr_pages: 0,
      insert: Duration::ZERO,
      embed: Duration::ZERO,
      write: Duration::ZERO,
      chunks: 0,
      download_stats: None,
      extract_info: None,
      ocr_info: None,
    }
  }

  pub fn debug_info(
    &self,
    total: Duration,
    attempt: u64,
    failed_stage: Option<String>,
    queued_at: String,
    started_at: String,
    finished_at: String,
  ) -> DebugInfo {
    DebugInfo {
      time_taken: Some(DebugTimeTaken::from_durations(
        total,
        self.download,
        self.extract,
        self.ocr,
        self.insert,
        self.embed,
        self.write,
      )),
      attempt: Some(attempt),
      ocr_pages: Some(self.ocr_pages as u64),
      failed_stage,
      queued_at: Some(queued_at),
      started_at: Some(started_at),
      finished_at: Some(finished_at),
      download_info: self.download_stats.as_ref().map(|s| DebugDownloadInfo {
        bytes: s.bytes,
        parts: s.parts as u64,
        concurrency: s.concurrency as u64,
        retries: s.retries as u64,
        stalls: s.stalls as u64,
      }),
      extract_info: self.extract_info.as_ref().map(|e| DebugExtractInfo {
        extractor: e.extractor.to_string(),
        pages: e.pages as u64,
        empty_pages: e.empty_pages as u64,
        failed_pages: e.failed_pages.clone(),
        fallback_pages: e.fallback_pages as u64,
        text_layer: e.text_layer.map(|t| t.as_str().to_string()),
        chunks: self.chunks as u64,
      }),
      ocr_info: self.ocr_info.clone(),
    }
  }
}

/// Previous `attempt` counter stored in the row's `debugInfo` (0 when absent).
async fn read_attempt(db: &DbPool, file_id: &str) -> u64 {
  files::Entity::find_by_id(file_id)
    .one(db)
    .await
    .ok()
    .flatten()
    .map(|f| DebugInfo::from_value(&f.debug_info).stored_attempt())
    .unwrap_or(0)
}

/// Merge `patch` into the row's existing `debugInfo` object (never replaces
/// unknown keys) and persist it. Best-effort: failures are only logged.
async fn save_debug_patch(db: &DbPool, file_id: &str, patch: serde_json::Value) {
  let Ok(Some(file)) = files::Entity::find_by_id(file_id).one(db).await else {
    return;
  };
  let mut base = file.debug_info.as_object().cloned().unwrap_or_default();
  if let Some(obj) = patch.as_object() {
    base.extend(obj.clone());
  }
  let mut active: files::ActiveModel = file.into();
  active.debug_info = Set(serde_json::Value::Object(base));
  if let Err(e) = active.update(db).await {
    eprintln!("failed to save debug info for file {file_id}: {e}");
  }
}

fn set_stage(state: &AppState, file_id: &str, progress: &mut IndexProgress, stage: &'static str) {
  progress.stage = stage;
  if let Some(ref uid) = progress.user_id {
    state.emit_file_event(uid.clone(), file_id, "indexing", Some(stage), None);
  }
}

/// Run one indexing job inline (status, timings, debug info, errors).
/// Production goes through [`spawn_indexing_job`]; public for examples.
pub async fn run_indexing_job(
  state: &AppState,
  file_id: &str,
  queued_at: chrono::DateTime<chrono::Utc>,
) -> Result<(), String> {
  let db = &state.db;
  let file = files::Entity::find_by_id(file_id)
    .one(db)
    .await
    .map_err(|e| format!("database error: {e}"))?
    .ok_or_else(|| "file not found".to_string())?;
  let attempt = DebugInfo::from_value(&file.debug_info).stored_attempt() + 1;

  set_status(db, file_id, "indexing", None)
    .await
    .map_err(|e| format!("database error: {e}"))?;
  state.emit_file_event(&file.user_id, file_id, "indexing", Some("download"), None);

  let started_at = chrono::Utc::now().to_rfc3339();
  let mut progress = IndexProgress::new();
  progress.user_id = Some(file.user_id.clone());
  let job_start = std::time::Instant::now();
  let result = index_file(state, &file, &mut progress).await;
  let total = job_start.elapsed();
  let finished_at = chrono::Utc::now().to_rfc3339();
  let queued_at = queued_at.to_rfc3339();
  if let Some(o) = progress.ocr_info.as_ref() {
    eprintln!(
      "ocr file {file_id}: model {} | {} pages ({} reused, {} failed) | p50 {:.1}s max {:.1}s | {} retries | tokens in {} out {}",
      o.model,
      o.pages.len(),
      o.reused_pages.len(),
      o.failed_pages.len(),
      o.latency_p50,
      o.latency_max,
      o.retries,
      o.input_tokens,
      o.output_tokens,
    );
  }
  match result {
    Ok(()) => {
      let p = &progress;
      let layer = p
        .extract_info
        .as_ref()
        .and_then(|e| e.text_layer)
        .map(|t| t.as_str())
        .unwrap_or("-");
      let dl = p.download_stats.clone().unwrap_or_default();
      eprintln!(
        "indexed file {file_id}: {} chunks in {:.1}s (download {:.1}s [{} parts, {} retries] | extract {:.1}s | ocr {:.1}s/{} pages | insert {:.1}s | embed {:.1}s | write {:.1}s) text_layer={layer}",
        p.chunks,
        total.as_secs_f64(),
        p.download.as_secs_f64(),
        dl.parts,
        dl.retries,
        p.extract.as_secs_f64(),
        p.ocr.as_secs_f64(),
        p.ocr_pages,
        p.insert.as_secs_f64(),
        p.embed.as_secs_f64(),
        p.write.as_secs_f64(),
      );
      let info = progress.debug_info(total, attempt, None, queued_at, started_at, finished_at);
      save_debug_patch(db, file_id, serde_json::Value::Object(info.into_patch())).await;
      set_status(db, file_id, "ready", None)
        .await
        .map_err(|e| format!("database error: {e}"))?;
      state.emit_file_event(&file.user_id, file_id, "ready", None, None);
      Ok(())
    }
    Err(e) => {
      let info = progress.debug_info(
        total,
        attempt,
        Some(progress.stage.to_string()),
        queued_at,
        started_at,
        finished_at,
      );
      save_debug_patch(db, file_id, serde_json::Value::Object(info.into_patch())).await;
      let short: String = e.chars().take(500).collect();
      let _ = set_status(db, file_id, "failed", Some(short.clone())).await;
      state.emit_file_event(
        &file.user_id,
        file_id,
        "failed",
        Some(progress.stage),
        Some(short),
      );
      Err(e)
    }
  }
}

/// download → (extract ∥ embed) → insert rows with vectors.
async fn index_file(
  state: &AppState,
  file: &files::Model,
  progress: &mut IndexProgress,
) -> Result<(), String> {
  let db = &state.db;
  let kind = classify(&file.mime_type, &file.name);
  let ocr = state.config.ocr_settings();
  if kind == IndexKind::Skip || (kind == IndexKind::Image && ocr.is_none()) {
    // Plain storage types (and images with OCR off): just clear stale
    // chunks, no download/extract.
    retry_db("clear chunks", || {
      file_chunks::Entity::delete_many()
        .filter(file_chunks::Column::FileId.eq(file.id.clone()))
        .exec(db)
    })
    .await?;
    return Ok(());
  }

  // Chunks are downloaded + extracted first and only then swapped in, so a
  // failed download or a parse error leaves the previously indexed chunks
  // intact. The swap (delete old → insert new) is one transaction: either
  // both land or neither does.
  set_stage(state, &file.id, progress, "download");
  let t_download = std::time::Instant::now();
  let (bytes, dl_stats) =
    crate::utils::download::download_object(&state.s3, &state.config.s3_bucket, &file.s3_key)
      .await?;
  progress.download = t_download.elapsed();
  progress.download_stats = Some(dl_stats);
  let reuse = if ocr.is_some() {
    load_ocr_reuse(
      &state.db,
      &file.id,
      &DebugInfo::from_value(&file.debug_info),
    )
    .await
  } else {
    OcrReuse::new()
  };

  // Charge the pages before any paid work. Pages a retry can reuse were paid
  // for last time.
  let bytes = Arc::new(bytes);
  let charge = if state.config.openrouter_api_key.is_some() {
    let pages = billable_pages(kind, bytes.clone()).await?;
    let pages = pages.saturating_sub(reuse.len()) as i64;
    usage::require_ai_budget(state)
      .await
      .map_err(|e| e.to_string())?;
    Some(
      usage::try_consume(
        db,
        &state.config.limits,
        &file.user_id,
        Metric::IndexPages,
        pages,
      )
      .await
      .map_err(|e| page_limit_message(e, pages))?,
    )
  } else {
    None
  };
  let result = index_bytes(
    state,
    &file.id,
    (&file.mime_type, &file.name),
    kind,
    OcrPlan {
      settings: ocr,
      reuse: &reuse,
    },
    bytes,
    progress,
  )
  .await;

  if let Some(o) = progress.ocr_info.as_ref() {
    usage::add_global_tokens(db, (o.input_tokens + o.output_tokens) as i64).await;
  }
  // A failed run only costs the pages a retry won't have to redo.
  if let (Err(_), Some(charge)) = (&result, &charge) {
    let kept = progress
      .ocr_info
      .as_ref()
      .filter(|o| o.saved)
      .map_or(0, |o| {
        o.pages
          .len()
          .saturating_sub(o.failed_pages.len() + o.reused_pages.len())
      });
    usage::refund(db, charge, charge.amount() - kept as i64).await;
  }
  result
}

/// Characters that count as one page in formats without real pages.
const CHARS_PER_PAGE: usize = 3000;
/// Chunks one PDF page may produce. Far above any real page; stops a file
/// that hides a book on one page from being indexed for the price of one.
const MAX_CHUNKS_PER_PDF_PAGE: usize = 100;

/// Pages a file counts as against the monthly indexing limit.
async fn billable_pages(kind: IndexKind, bytes: Arc<Vec<u8>>) -> Result<usize, String> {
  let cpu = cpu_slots()
    .acquire_owned()
    .await
    .map_err(|_| "extraction scheduler closed".to_string())?;
  tokio::task::spawn_blocking(move || {
    let _cpu = cpu;
    let by_length = |chars: usize| chars.div_ceil(CHARS_PER_PAGE);
    match kind {
      IndexKind::Skip => 0,
      IndexKind::Image => 1,
      // Unreadable PDFs fail in extraction, which refunds the charge.
      IndexKind::Pdf => crate::utils::pdf::page_count(&bytes).unwrap_or(1),
      IndexKind::Text => by_length(String::from_utf8_lossy(&bytes).chars().count()),
      IndexKind::Docx => extract_pages(kind, &bytes).map_or(1, |pages| {
        let chars = pages.iter().map(|p| p.chars().count()).sum();
        pages.len().max(by_length(chars))
      }),
    }
    .max(usize::from(kind != IndexKind::Skip))
  })
  .await
  .map_err(|e| format!("page-count task crashed: {e}"))
}

/// Why a file wasn't indexed, shown on the file itself. It stays stored.
fn page_limit_message(err: usage::UsageError, pages: i64) -> String {
  match err {
    usage::UsageError::Exceeded { limit, .. } if limit > 0 => {
      format!(
        "This file needs {pages} indexing pages, more than you have left this month (limit {limit}). It is stored, just not searchable; try again next month."
      )
    }
    other => other.to_string(),
  }
}

/// Everything after the download: (extract ∥ embed) → OCR → insert.
/// Public so examples can run the real pipeline on local files.
pub async fn index_bytes(
  state: &AppState,
  file_id: &str,
  // `(mime type, file name)`: picks the image MIME for OCR.
  mime_and_name: (&str, &str),
  kind: IndexKind,
  ocr_plan: OcrPlan<'_>,
  bytes: Arc<Vec<u8>>,
  progress: &mut IndexProgress,
) -> Result<(), String> {
  let OcrPlan {
    settings: ocr,
    reuse,
  } = ocr_plan;
  let db = &state.db;

  // CPU-heavy extraction runs on the blocking pool (gated by `cpu_slots`)
  // and streams chunks back over a channel; the async side collects them
  // and dispatches embedding requests as batches fill, so the network
  // round trips overlap the remaining extraction. With OCR on, PDF pages
  // without a usable text layer are held back for the OCR stage instead.
  set_stage(state, file_id, progress, "extract");
  let t_extract = std::time::Instant::now();
  let hold_for_ocr = ocr.is_some() && kind == IndexKind::Pdf;
  let cpu = cpu_slots()
    .acquire_owned()
    .await
    .map_err(|_| "extraction scheduler closed".to_string())?;
  let (tx, mut rx) = tokio::sync::mpsc::channel::<PageChunk>(1024);
  let extract_task = {
    let bytes = bytes.clone();
    tokio::task::spawn_blocking(move || {
      let _cpu = cpu;
      extract_streaming(kind, &bytes, hold_for_ocr, &mut |chunk| {
        tx.blocking_send(chunk).is_ok()
      })
    })
  };
  let new_embedder = || {
    state
      .config
      .openrouter_api_key
      .clone()
      .map(|key| Embedder::new(key, state.config.embedding_model.clone()))
  };
  let mut embedder = new_embedder();
  let mut chunks: Vec<PageChunk> = Vec::new();
  // `(page, chunks so far)` of the PDF page being read.
  let mut dense = (None, 0usize);
  while let Some(chunk) = rx.recv().await {
    if kind == IndexKind::Pdf {
      if dense.0 != chunk.page_start {
        dense = (chunk.page_start, 0);
      }
      dense.1 += 1;
      if dense.1 > MAX_CHUNKS_PER_PDF_PAGE {
        return Err(format!(
          "page {} holds far more text than a page can; this file can't be indexed",
          chunk.page_start.unwrap_or(1)
        ));
      }
    }
    chunks.push(chunk);
    if let Some(embedder) = embedder.as_mut() {
      embedder.on_chunk(&chunks);
    }
  }
  // Channel closed: the extractor finished (or failed). Dropping
  // `embedder` on the error path aborts in-flight requests.
  let extracted = extract_task
    .await
    .map_err(|e| format!("extraction task crashed: {e}"))?;
  progress.extract = t_extract.elapsed();
  let mut info = match extracted {
    Ok(info) => info,
    // No readable text layer at all: OCR every page if we can count them.
    Err(extract_err) if hold_for_ocr => {
      let count = {
        let bytes = bytes.clone();
        tokio::task::spawn_blocking(move || crate::utils::ocr::pdf_page_count(&bytes))
          .await
          .map_err(|e| format!("PDF page-count task crashed: {e}"))?
          .map_err(|e| format!("{extract_err}; OCR fallback also failed: {e}"))?
      };
      chunks.clear();
      embedder = new_embedder();
      ExtractInfo {
        extractor: "ocr",
        pages: count,
        empty_pages: count,
        text_layer: Some(TextLayer::None),
        ocr_pending: (0..count).map(|i| (i, String::new())).collect(),
        ..Default::default()
      }
    }
    Err(e) => return Err(e),
  };

  // OCR: one image, or the held-back PDF pages (one request per page,
  // concurrent). Each page joins the embedding stream as soon as it is
  // transcribed. A failed page doesn't sink the rest: everything that
  // worked is stored, the file is marked failed, and a retry re-OCRs only
  // the failed pages (see `load_ocr_reuse`).
  let mut ocr_failure: Option<String> = None;
  if let Some(settings) = ocr.as_ref() {
    let mut push = |new: Vec<PageChunk>, chunks: &mut Vec<PageChunk>, flush: bool| {
      for chunk in new {
        chunks.push(chunk);
        if let Some(embedder) = embedder.as_mut() {
          embedder.on_chunk(chunks);
        }
      }
      if flush && let Some(embedder) = embedder.as_mut() {
        embedder.flush(chunks);
      }
    };
    if kind == IndexKind::Image {
      set_stage(state, file_id, progress, "ocr");
      progress.ocr_pages = 1;
      info.extractor = "ocr";
      let mut run = OcrRun::new(&settings.model, vec![1]);
      let t_ocr = std::time::Instant::now();
      let mime =
        crate::utils::ocr::image_mime(mime_and_name.0, mime_and_name.1).unwrap_or("image/png");
      let res = crate::utils::ocr::ocr_image(settings, &bytes, mime).await;
      progress.ocr = t_ocr.elapsed();
      match &res {
        Ok(out) => run.ok(1, progress.ocr, out),
        Err(e) => run.err(1, progress.ocr, e),
      }
      let (ocr_info, _) = run.finish(&[1]);
      progress.ocr_info = Some(ocr_info);
      let out = res.map_err(|e| format!("OCR failed: {e}"))?;
      push(
        chunk_pages(IndexKind::Image, vec![out.text]),
        &mut chunks,
        true,
      );
    } else if !info.ocr_pending.is_empty() {
      set_stage(state, file_id, progress, "ocr");
      let pending = std::mem::take(&mut info.ocr_pending);
      let targets: Vec<u32> = pending.keys().map(|i| *i as u32 + 1).collect();
      let mut run = OcrRun::new(&settings.model, targets.clone());
      // Reuse pages a previous partial run already transcribed.
      let mut to_ocr: Vec<u32> = Vec::new();
      for &page in &targets {
        match reuse.get(&page) {
          Some(texts) => {
            run.info.reused_pages.push(page);
            let reused = texts
              .iter()
              .map(|content| PageChunk {
                content: content.clone(),
                page_start: Some(page as i32),
                page_end: Some(page as i32),
              })
              .collect();
            push(reused, &mut chunks, false);
          }
          None => to_ocr.push(page),
        }
      }
      push(Vec::new(), &mut chunks, true); // embed reused pages now
      progress.ocr_pages = to_ocr.len();
      let t_ocr = std::time::Instant::now();
      if !to_ocr.is_empty() {
        let split = {
          let bytes = bytes.clone();
          let pages = to_ocr.clone();
          let cpu = cpu_slots()
            .acquire_owned()
            .await
            .map_err(|_| "extraction scheduler closed".to_string())?;
          tokio::task::spawn_blocking(move || {
            let _cpu = cpu;
            crate::utils::ocr::split_pdf_pages(&bytes, &pages)
          })
          .await
          .map_err(|e| format!("PDF split task crashed: {e}"))?
        };
        match split {
          Err(e) => {
            run.first_error = Some(format!("could not cut pages for OCR: {e}"));
          }
          Ok(split) => {
            let stream = crate::utils::ocr::ocr_pdf_pages_stream(settings, split);
            futures::pin_mut!(stream);
            while let Some(page) = stream.next().await {
              let idx = page.page_no as usize - 1;
              match page.result {
                Ok(out) => {
                  run.ok(page.page_no, page.elapsed, &out);
                  // OCR text wins; keep the few extracted chars if OCR found nothing.
                  let text = if out.text.trim().is_empty() {
                    pending.get(&idx).cloned().unwrap_or_default()
                  } else {
                    out.text
                  };
                  push(page_chunks(idx, &text), &mut chunks, true);
                }
                Err(e) => {
                  eprintln!("OCR failed for file {file_id} page {}: {e}", page.page_no);
                  run.err(page.page_no, page.elapsed, &e);
                  if e.systemic {
                    break; // drops the stream: cancels pages still in flight
                  }
                }
              }
            }
          }
        }
      }
      progress.ocr = t_ocr.elapsed();
      let (ocr_info, failure) = run.finish(&to_ocr);
      // Failed pages keep whatever native text they had (usually none).
      for &page in &ocr_info.failed_pages {
        let idx = page as usize - 1;
        if let Some(original) = pending.get(&idx) {
          push(page_chunks(idx, original), &mut chunks, false);
        }
      }
      progress.ocr_info = Some(ocr_info);
      ocr_failure = failure;
    }
  }
  progress.chunks = chunks.len();
  progress.extract_info = Some(info);

  if chunks.is_empty() {
    // No text even after OCR (blank pages, or OCR off): clear stale chunks.
    progress.stage = "insert";
    retry_db("clear chunks", || replace_chunks(db, file_id, &[], None)).await?;
    if let Some(ocr_info) = progress.ocr_info.as_mut() {
      ocr_info.saved = true;
    }
    if let Some(failure) = ocr_failure {
      progress.stage = "ocr";
      return Err(failure);
    }
    return Ok(());
  }

  // Most batches finished during extraction; wait for the stragglers, then
  // insert every row complete with its vector (one write per row and per
  // index entry). If embedding fails, the chunks still go in FTS-only so
  // keyword search works while the file waits for a retry.
  set_stage(state, file_id, progress, "embed");
  let model = state.config.embedding_model.clone();
  let embedded = match embedder {
    None => Err("OPENROUTER_API_KEY must be set: embeddings unavailable".to_string()),
    Some(embedder) => embedder.finish(&chunks).await.map(|(vectors, elapsed)| {
      progress.embed = elapsed;
      vectors
    }),
  };
  // OCR'd pages arrived after the streamed ones: restore page order (stable,
  // so windows within a page keep their order) before chunk indexes are set.
  let order = page_order(&chunks);
  let chunks = permute(chunks, &order);
  let embedded = embedded.map(|vectors| permute(vectors, &order));
  match embedded {
    Ok(vectors) => {
      set_stage(state, file_id, progress, "insert");
      let t_insert = std::time::Instant::now();
      retry_db("insert chunks", || {
        replace_chunks(db, file_id, &chunks, Some((&vectors, &model)))
      })
      .await?;
      progress.insert = t_insert.elapsed();
      if let Some(ocr_info) = progress.ocr_info.as_mut() {
        ocr_info.saved = true;
      }
    }
    Err(e) => {
      let t_insert = std::time::Instant::now();
      let saved = retry_db("insert chunks", || {
        replace_chunks(db, file_id, &chunks, None)
      })
      .await;
      if saved.is_ok()
        && let Some(ocr_info) = progress.ocr_info.as_mut()
      {
        ocr_info.saved = true;
      }
      if let Err(insert_err) = saved {
        eprintln!(
          "FTS-only fallback insert failed for file {}: {insert_err}",
          file_id
        );
      }
      progress.insert = t_insert.elapsed();
      return Err(e);
    }
  }
  if let Some(failure) = ocr_failure {
    progress.stage = "ocr";
    return Err(failure);
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn short_text_is_one_chunk() {
    assert_eq!(split_word_windows("hello world"), vec!["hello world"]);
    assert!(split_word_windows("   ").is_empty());
  }

  #[test]
  fn long_text_splits_at_word_boundaries() {
    // ~100 words of 9 chars each ≈ 1000 chars; repeat to exceed the limit.
    let word = "abcdefgh ";
    let text: String = word.repeat(300); // 2700 chars
    let chunks = split_word_windows(&text);
    assert!(chunks.len() >= 2);
    for chunk in &chunks {
      assert!(chunk.chars().count() <= TEXT_CHUNK_CHARS);
      // No chunk starts/ends mid-word (whitespace-trimmed pieces).
      assert!(!chunk.starts_with(' ') && !chunk.ends_with(' '));
    }
    // No text lost: joined chunks equal the trimmed original modulo whitespace runs.
    let joined: String = chunks.join(" ");
    assert_eq!(
      joined.split_whitespace().collect::<Vec<_>>().len(),
      text.split_whitespace().count()
    );
  }

  #[test]
  fn long_token_without_whitespace_hard_cuts() {
    let text = "x".repeat(TEXT_CHUNK_CHARS + 100);
    let chunks = split_word_windows(&text);
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].chars().count(), TEXT_CHUNK_CHARS);
  }

  #[test]
  fn split_chunks_packs_whole_lines_under_the_limit() {
    let line = "word ".repeat(19).trim().to_string(); // 94 chars
    let text = vec![line.clone(); 20].join("\n");
    let chunks = split_chunks(&text);
    assert!(chunks.len() >= 4);
    for chunk in &chunks {
      assert!(chunk.chars().count() <= TEXT_CHUNK_CHARS);
      // Lines are never cut: every line of a chunk is a whole source line.
      assert!(chunk.lines().all(|l| l == line));
    }
  }

  #[test]
  fn split_chunks_carries_a_short_last_line_as_overlap() {
    let a = "a".repeat(300);
    let b = "short reference line";
    let c = "c".repeat(300);
    let chunks = split_chunks(&format!("{a}\n{b}\n{c}"));
    assert_eq!(chunks, vec![format!("{a}\n{b}"), format!("{b}\n{c}")]);
  }

  #[test]
  fn split_chunks_collapses_whitespace_and_cuts_long_lines() {
    assert!(split_chunks(" \n \n\t\n").is_empty());
    assert_eq!(
      split_chunks("  McGraw   Hill,\tTokyo  \n\n 17 "),
      vec!["McGraw Hill, Tokyo\n17"]
    );
    let long = "abcdefgh ".repeat(150); // 1350 chars on one line
    let chunks = split_chunks(&long);
    assert!(chunks.len() >= 3);
    assert!(chunks.iter().all(|c| c.chars().count() <= TEXT_CHUNK_CHARS));
  }

  #[test]
  fn classify_prefers_mime_then_extension() {
    assert_eq!(classify("application/pdf", "a.bin"), IndexKind::Pdf);
    assert_eq!(
      classify(
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "a.bin"
      ),
      IndexKind::Docx
    );
    assert_eq!(
      classify("text/plain; charset=utf-8", "a.bin"),
      IndexKind::Text
    );
    assert_eq!(
      classify("application/octet-stream", "a.PDF"),
      IndexKind::Pdf
    );
    assert_eq!(
      classify("application/octet-stream", "a.Docx"),
      IndexKind::Docx
    );
    assert_eq!(
      classify("application/octet-stream", "notes.MD"),
      IndexKind::Text
    );
    assert_eq!(classify("image/png", "a.png"), IndexKind::Image);
    assert_eq!(
      classify("application/octet-stream", "scan.jpeg"),
      IndexKind::Image
    );
    assert_eq!(classify("application/zip", "a.zip"), IndexKind::Skip);
  }

  #[test]
  fn ocr_run_reports_failed_and_cancelled_pages() {
    use crate::utils::ocr::{OcrError, OcrOutput};
    let ok = |attempts| OcrOutput {
      text: "x".into(),
      attempts,
      input_tokens: 100,
      output_tokens: 10,
    };
    let mut run = OcrRun::new("m", vec![1, 2, 3, 4, 5]);
    run.info.reused_pages.push(1);
    run.ok(2, Duration::from_secs(4), &ok(1));
    run.ok(5, Duration::from_secs(9), &ok(2));
    run.err(
      3,
      Duration::from_secs(2),
      &OcrError {
        msg: "boom".into(),
        attempts: 3,
        systemic: false,
      },
    );
    // Page 4 never finished (e.g. cancelled by a systemic error).
    let (info, err) = run.finish(&[2, 3, 4, 5]);
    assert_eq!(info.failed_pages, [3, 4]);
    assert_eq!(info.retries, 1 + 2);
    assert_eq!((info.input_tokens, info.output_tokens), (200, 20));
    assert_eq!((info.latency_p50, info.latency_max), (4.0, 9.0));
    let err = err.unwrap();
    assert!(
      err.contains("2 of 5 pages (3, 4)") && err.contains("page 3: boom"),
      "{err}"
    );

    let mut clean = OcrRun::new("m", vec![1]);
    clean.ok(1, Duration::from_secs(1), &ok(1));
    let (info, err) = clean.finish(&[1]);
    assert!(info.failed_pages.is_empty() && err.is_none());
  }

  #[test]
  fn ocr_pages_are_restored_to_page_order() {
    let c = |p: Option<i32>, s: &str| PageChunk {
      content: s.to_string(),
      page_start: p,
      page_end: p,
    };
    // Streamed pages 1 and 3 (two windows), then OCR'd page 2 last.
    let chunks = vec![
      c(Some(1), "a"),
      c(Some(3), "c1"),
      c(Some(3), "c2"),
      c(Some(2), "b"),
    ];
    let order = page_order(&chunks);
    let vectors = permute(vec![10, 30, 31, 20], &order);
    let chunks = permute(chunks, &order);
    let text: Vec<&str> = chunks.iter().map(|c| c.content.as_str()).collect();
    assert_eq!(text, ["a", "b", "c1", "c2"]);
    assert_eq!(vectors, [10, 20, 30, 31]);
    // Page-less (TXT / image) chunks keep their order.
    let txt = vec![c(None, "x"), c(None, "y")];
    assert_eq!(page_order(&txt), [0, 1]);
  }

  #[test]
  fn chunk_pages_cites_docx_page_breaks() {
    let chunks = chunk_pages(
      IndexKind::Docx,
      vec!["first page".to_string(), "second page".to_string()],
    );
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].page_start, Some(1));
    assert_eq!(chunks[1].page_start, Some(2));
    let txt = chunk_pages(IndexKind::Text, vec!["hello".to_string()]);
    assert_eq!(txt.len(), 1);
    assert_eq!(txt[0].page_start, None);
  }
}
