//! OCR for scanned PDF pages and image uploads via OpenRouter's Responses API.
//!
//! Why a hosted model instead of a local Rust OCR crate: the API runs as a
//! Vercel function — no system libs (Tesseract/Leptonica), limited CPU, and
//! cold starts that would pay for loading ONNX models. A small vision model
//! (`gpt-6-luna` by default) is cheaper in wall-clock *and* handles skewed /
//! noisy scans far better.
//!
//! Pipeline shape (tuned for latency):
//! - **Only pages that need it.** Text extraction runs first
//!   ([`crate::utils::pdf`]); only pages with (almost) no text layer are
//!   OCR'd. Born-digital PDFs never hit the API.
//! - **One page per request.** Scanned pages are cut into standalone
//!   single-page PDFs ([`split_pdf_pages`]) by copying just the objects each
//!   page references. Each request is small, nothing is re-sent, citations
//!   can't drift, and pages fan out concurrently ([`ocr_pdf_pages`]).
//! - **Inline bytes.** Images and page PDFs are sent as base64 data — no
//!   provider file storage, no public/presigned links to user files.
//! - **Fast mode.** `reasoning.effort = "none"`, no tools, `store = false`:
//!   the model only transcribes.
//! - **Per-page results.** [`ocr_pdf_pages_stream`] yields each page as it
//!   finishes (with latency, attempts and token usage), so the caller can
//!   embed it right away and keep the pages that worked when another fails.
//!   Only errors that would hit every page (bad key, no quota, unknown
//!   model) stop the run early.
//!
//! PDFs go to the model itself (`native` engine), not OpenRouter's separate
//! paid OCR.

use std::sync::OnceLock;
use std::time::Duration;

use base64::Engine as _;
use futures::{StreamExt, TryStreamExt};
use serde_json::{Value, json};

const RESPONSES_URL: &str = "https://openrouter.ai/api/v1/responses";

/// Upper bound on transcribed tokens for one page / image.
const OCR_MAX_OUTPUT_TOKENS: u32 = 16_000;

/// Per-request timeout (one page/image).
const OCR_REQUEST_TIMEOUT: Duration = Duration::from_secs(150);

/// Attempts per page on 429 / 5xx / network errors (1 initial + retries).
const OCR_MAX_ATTEMPTS: u32 = 3;

/// The model's per-image input limit.
pub const OCR_MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;

/// The model's per-file input limit (applies to each single-page PDF).
const OCR_MAX_FILE_BYTES: usize = 50 * 1024 * 1024;

/// A page with fewer alphanumeric chars than this in its text layer is
/// treated as scanned (page numbers / stray headers alone don't count).
pub const OCR_MIN_TEXT_CHARS: usize = 16;

const INSTRUCTIONS: &str = "You are an OCR engine. Transcribe ALL text visible in the provided \
page or image exactly as written, in natural reading order (top to bottom, columns left to \
right). Preserve line and paragraph breaks. Render tables as rows with cells separated by \
' | '. Do not translate, summarize, correct, explain, or describe images. Do not wrap the \
output in code fences or add any commentary. Never output the parser annotations that may \
accompany a PDF (lines like 'PAGE 1 PDF PARSED TEXT:' or '<PARSED TEXT FOR PAGE: 1 / 1>'); \
read the page itself. If there is no readable text, output nothing.";

/// Settings for one OCR run (copied out of `EnvConfig`).
#[derive(Clone, Debug)]
pub struct OcrSettings {
  pub api_key: String,
  pub model: String,
  /// Max concurrent page requests per file.
  pub concurrency: usize,
}

/// One successful transcription plus what it cost.
#[derive(Clone, Debug, Default)]
pub struct OcrOutput {
  pub text: String,
  /// HTTP attempts used (1 = no retry).
  pub attempts: u32,
  pub input_tokens: u64,
  pub output_tokens: u64,
}

/// A failed transcription. `systemic` errors (auth, quota, unknown model)
/// would fail every other page too, so callers stop instead of continuing.
#[derive(Clone, Debug)]
pub struct OcrError {
  pub msg: String,
  pub attempts: u32,
  pub systemic: bool,
}

impl std::fmt::Display for OcrError {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str(&self.msg)
  }
}

/// One page's outcome from [`ocr_pdf_pages_stream`].
#[derive(Debug)]
pub struct PageOcr {
  pub page_no: u32,
  pub result: Result<OcrOutput, OcrError>,
  /// Wall time for this page, including retries.
  pub elapsed: Duration,
}

/// Shared HTTP client: one connection pool across pages/files.
fn http() -> &'static reqwest::Client {
  static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
  CLIENT.get_or_init(|| {
    reqwest::Client::builder()
      .timeout(OCR_REQUEST_TIMEOUT)
      .build()
      .expect("reqwest client")
  })
}

/// Image MIME types the vision input accepts. `None` → not OCR-able.
pub fn image_mime(mime_type: &str, file_name: &str) -> Option<&'static str> {
  let mime = mime_type
    .split(';')
    .next()
    .unwrap_or("")
    .trim()
    .to_lowercase();
  match mime.as_str() {
    "image/png" => return Some("image/png"),
    "image/jpeg" | "image/jpg" | "image/pjpeg" => return Some("image/jpeg"),
    "image/webp" => return Some("image/webp"),
    "image/gif" => return Some("image/gif"),
    _ => {}
  }
  let lower = file_name.to_lowercase();
  let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
  match ext {
    "png" => Some("image/png"),
    "jpg" | "jpeg" | "jfif" => Some("image/jpeg"),
    "webp" => Some("image/webp"),
    "gif" => Some("image/gif"),
    _ => None,
  }
}

/// Does this extracted page text look like a scan without a text layer?
pub fn needs_ocr(text: &str) -> bool {
  text.chars().filter(|c| c.is_alphanumeric()).count() < OCR_MIN_TEXT_CHARS
}

/// Number of pages in a PDF (used when `pdf-extract` fails outright).
pub fn pdf_page_count(bytes: &[u8]) -> Result<usize, String> {
  let doc = lopdf::Document::load_mem(bytes).map_err(|e| format!("failed to parse PDF: {e}"))?;
  Ok(doc.get_pages().len())
}

/// Cut 1-based `pages` out of `bytes` as standalone single-page PDFs.
///
/// Builds each page's document from scratch: copies only the objects
/// reachable from that page (skipping `/Parent` back-links and `/Annots`,
/// which would drag the rest of the document along), materializes
/// inherited attributes (`Resources`, `MediaBox`, `CropBox`, `Rotate`), and
/// writes a minimal catalog + page tree. O(page size) per page — unlike
/// `Document::delete_pages`, which re-traverses the whole file per deleted
/// page. Encrypted inputs are decrypted on load, so outputs are plain.
///
/// CPU-bound: call from `spawn_blocking`.
pub fn split_pdf_pages(bytes: &[u8], pages: &[u32]) -> Result<Vec<(u32, Vec<u8>)>, String> {
  use lopdf::{Dictionary, Document, Object, ObjectId};
  use std::collections::{BTreeMap, HashSet};

  let src = Document::load_mem(bytes).map_err(|e| format!("failed to parse PDF: {e}"))?;
  let page_ids = src.get_pages();

  /// Collect every object id reachable from `obj` (DFS, iterative).
  fn reach(src: &Document, root: &Object, seen: &mut HashSet<ObjectId>) {
    let mut stack: Vec<&Object> = vec![root];
    while let Some(obj) = stack.pop() {
      match obj {
        Object::Reference(id) => {
          if seen.insert(*id)
            && let Ok(target) = src.get_object(*id)
          {
            stack.push(target);
          }
        }
        Object::Array(items) => stack.extend(items.iter()),
        Object::Dictionary(dict) => {
          for (k, v) in dict.iter() {
            if k.as_slice() != b"Parent" {
              stack.push(v);
            }
          }
        }
        Object::Stream(stream) => {
          for (k, v) in stream.dict.iter() {
            if k.as_slice() != b"Parent" {
              stack.push(v);
            }
          }
        }
        _ => {}
      }
    }
  }

  let mut out = Vec::with_capacity(pages.len());
  for &page_no in pages {
    let Some(&page_id) = page_ids.get(&page_no) else {
      return Err(format!("PDF page {page_no} not found"));
    };
    let mut page_dict: Dictionary = src
      .get_dictionary(page_id)
      .map_err(|e| format!("PDF page {page_no} is malformed: {e}"))?
      .clone();

    // Materialize inheritable attributes from ancestor page-tree nodes.
    let mut parent = page_dict.get(b"Parent").and_then(Object::as_reference).ok();
    let mut hops = 0;
    while let Some(pid) = parent {
      hops += 1;
      if hops > 64 {
        break; // cyclic/abusive tree
      }
      let Ok(node) = src.get_dictionary(pid) else {
        break;
      };
      for key in [&b"Resources"[..], b"MediaBox", b"CropBox", b"Rotate"] {
        if !page_dict.has(key)
          && let Ok(v) = node.get(key)
        {
          page_dict.set(key.to_vec(), v.clone());
        }
      }
      parent = node.get(b"Parent").and_then(Object::as_reference).ok();
    }
    page_dict.remove(b"Annots");
    page_dict.remove(b"StructParents");
    page_dict.remove(b"B"); // article beads point at other pages

    let mut seen: HashSet<ObjectId> = HashSet::new();
    reach(&src, &Object::Dictionary(page_dict.clone()), &mut seen);
    seen.remove(&page_id);

    let mut doc = Document::with_version(src.version.clone());
    let mut objects: BTreeMap<ObjectId, Object> = BTreeMap::new();
    for id in &seen {
      if let Ok(obj) = src.get_object(*id) {
        objects.insert(*id, obj.clone());
      }
    }
    doc.objects = objects;
    doc.max_id = src.max_id;
    let pages_id = doc.new_object_id();
    let catalog_id = doc.new_object_id();
    page_dict.set("Parent", Object::Reference(pages_id));
    doc.objects.insert(page_id, Object::Dictionary(page_dict));
    doc.objects.insert(
      pages_id,
      Object::Dictionary(Dictionary::from_iter(vec![
        ("Type", Object::Name(b"Pages".to_vec())),
        ("Kids", Object::Array(vec![Object::Reference(page_id)])),
        ("Count", Object::Integer(1)),
      ])),
    );
    doc.objects.insert(
      catalog_id,
      Object::Dictionary(Dictionary::from_iter(vec![
        ("Type", Object::Name(b"Catalog".to_vec())),
        ("Pages", Object::Reference(pages_id)),
      ])),
    );
    doc.trailer.set("Root", Object::Reference(catalog_id));
    doc.renumber_objects();

    let mut buf = Vec::new();
    doc
      .save_to(&mut buf)
      .map_err(|e| format!("failed to write PDF page {page_no}: {e}"))?;
    out.push((page_no, buf));
  }
  Ok(out)
}

/// OCR one image (PNG/JPEG/WebP/GIF).
pub async fn ocr_image(
  settings: &OcrSettings,
  bytes: &[u8],
  mime: &str,
) -> Result<OcrOutput, OcrError> {
  if bytes.len() > OCR_MAX_IMAGE_BYTES {
    return Err(OcrError {
      msg: format!(
        "image is too large for OCR ({} MB, max {} MB)",
        bytes.len() / (1024 * 1024),
        OCR_MAX_IMAGE_BYTES / (1024 * 1024)
      ),
      attempts: 0,
      systemic: false,
    });
  }
  let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
  let part = json!({
    "type": "input_image",
    "image_url": format!("data:{mime};base64,{b64}"),
    "detail": "high",
  });
  transcribe(settings, part).await
}

/// OCR single-page PDFs concurrently (at most `settings.concurrency` in
/// flight), yielding each page as soon as it finishes (completion order,
/// not page order). Every page is attempted; a failed page doesn't cancel
/// the others. Callers stop polling on a `systemic` error, which drops
/// (cancels) the requests still in flight.
pub fn ocr_pdf_pages_stream(
  settings: &OcrSettings,
  pages: Vec<(u32, Vec<u8>)>,
) -> impl futures::Stream<Item = PageOcr> + '_ {
  futures::stream::iter(pages)
    .map(move |(page_no, pdf)| async move {
      let t = std::time::Instant::now();
      let result = ocr_pdf_page(settings, page_no, &pdf).await;
      PageOcr {
        page_no,
        result,
        elapsed: t.elapsed(),
      }
    })
    .buffer_unordered(settings.concurrency.max(1))
}

/// All-or-nothing convenience over [`ocr_pdf_pages_stream`]: page-ordered
/// texts, or the first error (which cancels the in-flight rest).
pub async fn ocr_pdf_pages(
  settings: &OcrSettings,
  pages: Vec<(u32, Vec<u8>)>,
) -> Result<Vec<(u32, String)>, String> {
  let mut out: Vec<(u32, String)> = ocr_pdf_pages_stream(settings, pages)
    .map(|p| {
      p.result
        .map(|o| (p.page_no, o.text))
        .map_err(|e| format!("OCR failed on page {}: {e}", p.page_no))
    })
    .try_collect()
    .await?;
  out.sort_by_key(|(p, _)| *p);
  Ok(out)
}

async fn ocr_pdf_page(
  settings: &OcrSettings,
  page_no: u32,
  pdf: &[u8],
) -> Result<OcrOutput, OcrError> {
  if pdf.len() > OCR_MAX_FILE_BYTES {
    return Err(OcrError {
      msg: format!(
        "page {page_no} is too large for OCR ({} MB)",
        pdf.len() / (1024 * 1024)
      ),
      attempts: 0,
      systemic: false,
    });
  }
  // Dev-only fault injection for exercising partial-OCR handling:
  // `OCR_DEBUG_FAIL_PAGES=3,7`. Compiled out of release builds.
  #[cfg(debug_assertions)]
  if std::env::var("OCR_DEBUG_FAIL_PAGES")
    .unwrap_or_default()
    .split(',')
    .any(|p| p.trim() == page_no.to_string())
  {
    return Err(OcrError {
      msg: "injected failure (OCR_DEBUG_FAIL_PAGES)".to_string(),
      attempts: 1,
      systemic: false,
    });
  }
  let b64 = base64::engine::general_purpose::STANDARD.encode(pdf);
  let part = json!({
    "type": "input_file",
    "filename": "page.pdf",
    "file_data": format!("data:application/pdf;base64,{b64}"),
    "detail": "high",
  });
  transcribe(settings, part).await
}

/// One Responses API call: instructions + a single image/file part → text.
/// Retries 429 / 5xx / transport errors with short backoff.
async fn transcribe(settings: &OcrSettings, part: Value) -> Result<OcrOutput, OcrError> {
  let body = json!({
    "model": settings.model,
    "instructions": INSTRUCTIONS,
    "input": [{
      "role": "user",
      "content": [
        { "type": "input_text", "text": "Transcribe this." },
        part,
      ],
    }],
    "reasoning": { "effort": "none" },
    "plugins": [{ "id": "file-parser", "pdf": { "engine": "native" } }],
    "store": false,
    "max_output_tokens": OCR_MAX_OUTPUT_TOKENS,
  });

  let fail = |msg: String, attempts: u32, systemic: bool| OcrError {
    msg,
    attempts,
    systemic,
  };
  let mut attempt = 0;
  loop {
    attempt += 1;
    let res = http()
      .post(RESPONSES_URL)
      .bearer_auth(&settings.api_key)
      .json(&body)
      .send()
      .await;
    let retryable_err = match res {
      Ok(resp) => {
        let status = resp.status();
        if status.is_success() {
          let v: Value = match resp.json().await {
            Ok(v) => v,
            Err(e) => return Err(fail(format!("invalid OCR response: {e}"), attempt, false)),
          };
          let text = parse_output_text(&v).map_err(|m| fail(m, attempt, false))?;
          let usage = |k: &str| v["usage"][k].as_u64().unwrap_or(0);
          return Ok(OcrOutput {
            text,
            attempts: attempt,
            input_tokens: usage("input_tokens"),
            output_tokens: usage("output_tokens"),
          });
        }
        let text = resp.text().await.unwrap_or_default();
        let msg = short(&format!("OCR request failed ({status}): {text}"));
        let code = status.as_u16();
        // Would fail identically for every page: stop the whole run.
        let systemic = matches!(code, 401 | 403 | 404) || text.contains("insufficient_quota");
        if systemic || !(code == 429 || status.is_server_error()) {
          return Err(fail(msg, attempt, systemic));
        }
        msg
      }
      Err(e) => short(&format!("OCR request failed: {e}")),
    };
    if attempt >= OCR_MAX_ATTEMPTS {
      return Err(fail(retryable_err, attempt, false));
    }
    tokio::time::sleep(Duration::from_millis(800 * 3u64.pow(attempt - 1))).await;
  }
}

/// Concatenate every `output_text` part of every `message` output item.
fn parse_output_text(v: &Value) -> Result<String, String> {
  if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
    return Err(short(&format!("OCR error: {err}")));
  }
  let mut text = String::new();
  for item in v
    .get("output")
    .and_then(Value::as_array)
    .into_iter()
    .flatten()
  {
    if item.get("type").and_then(Value::as_str) != Some("message") {
      continue;
    }
    for c in item
      .get("content")
      .and_then(Value::as_array)
      .into_iter()
      .flatten()
    {
      match c.get("type").and_then(Value::as_str) {
        Some("output_text") => {
          if let Some(t) = c.get("text").and_then(Value::as_str) {
            text.push_str(t);
          }
        }
        Some("refusal") => {
          let r = c.get("refusal").and_then(Value::as_str).unwrap_or("");
          return Err(short(&format!("OCR refused: {r}")));
        }
        _ => {}
      }
    }
  }
  if v.get("status").and_then(Value::as_str) == Some("incomplete") {
    // Truncated (max_output_tokens) — keep what we got, it's still searchable.
    eprintln!(
      "OCR output truncated: {}",
      v.get("incomplete_details").unwrap_or(&Value::Null)
    );
  }
  Ok(strip_parser_markers(&text))
}

/// Drop PDF text-layer annotations if the model echoes them, and
/// collapse runs of blank lines.
fn strip_parser_markers(text: &str) -> String {
  let mut out = String::with_capacity(text.len());
  let mut blank_run = 0;
  for line in text.lines() {
    let t = line.trim();
    let is_marker = (t.starts_with("PAGE ") && t.ends_with("PDF PARSED TEXT:"))
      || (t.starts_with("<PARSED TEXT FOR PAGE") && t.ends_with('>'));
    if is_marker {
      continue;
    }
    if t.is_empty() {
      blank_run += 1;
      if blank_run > 1 {
        continue;
      }
    } else {
      blank_run = 0;
    }
    out.push_str(line.trim_end());
    out.push('\n');
  }
  out.trim().to_string()
}

/// Provider errors can dump whole HTML pages; keep logs readable.
fn short(msg: &str) -> String {
  let flat = msg.replace(|c: char| c.is_whitespace(), " ");
  flat.chars().take(300).collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn needs_ocr_ignores_page_numbers() {
    assert!(needs_ocr(""));
    assert!(needs_ocr("  12  \n\x0c"));
    assert!(needs_ocr("- 3 -"));
    assert!(!needs_ocr("The quick brown fox jumps over the lazy dog."));
  }

  #[test]
  fn image_mime_by_type_then_extension() {
    assert_eq!(image_mime("image/png", "x"), Some("image/png"));
    assert_eq!(image_mime("IMAGE/JPEG; q=1", "x"), Some("image/jpeg"));
    assert_eq!(
      image_mime("application/octet-stream", "scan.JPG"),
      Some("image/jpeg")
    );
    assert_eq!(
      image_mime("application/octet-stream", "a.webp"),
      Some("image/webp")
    );
    assert_eq!(image_mime("image/heic", "a.heic"), None);
    assert_eq!(image_mime("image/svg+xml", "a.svg"), None);
  }

  #[test]
  fn parses_output_text_and_skips_reasoning() {
    let v = json!({
      "status": "completed",
      "output": [
        { "type": "reasoning", "summary": [] },
        { "type": "message", "content": [
          { "type": "output_text", "text": "Hello\n" },
          { "type": "output_text", "text": "World " }
        ]}
      ]
    });
    assert_eq!(parse_output_text(&v).unwrap(), "Hello\nWorld");
  }

  #[test]
  fn strips_pdf_parser_markers() {
    let raw = "PAGE 1 PDF PARSED TEXT:\n<PARSED TEXT FOR PAGE: 1 / 1>\n\n\n\nHello\n\n\nWorld  ";
    assert_eq!(strip_parser_markers(raw), "Hello\n\nWorld");
  }

  #[test]
  fn refusal_is_an_error() {
    let v = json!({ "output": [{ "type": "message", "content": [
      { "type": "refusal", "refusal": "no" }
    ]}]});
    assert!(parse_output_text(&v).is_err());
  }

  /// Minimal 3-page PDF where every page carries one text line.
  fn three_page_pdf() -> Vec<u8> {
    use lopdf::{Document, Object, Stream, dictionary};
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
      "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
      "Font" => dictionary! { "F1" => font_id },
    });
    let mut kids = vec![];
    for i in 1..=3 {
      let content =
        format!("BT /F1 24 Tf 72 700 Td (Rainfall in district {i} was {i}17 millimetres.) Tj ET");
      let content_id = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
      let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
      });
      kids.push(Object::Reference(page_id));
    }
    // Resources + MediaBox inherited from the page-tree root on purpose.
    doc.objects.insert(
      pages_id,
      Object::Dictionary(dictionary! {
        "Type" => "Pages",
        "Kids" => kids,
        "Count" => 3,
        "Resources" => resources_id,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
      }),
    );
    let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog_id);
    let mut buf = Vec::new();
    doc.save_to(&mut buf).unwrap();
    buf
  }

  #[test]
  fn split_pdf_pages_yields_standalone_single_pages() {
    let pdf = three_page_pdf();
    assert_eq!(pdf_page_count(&pdf).unwrap(), 3);
    let parts = split_pdf_pages(&pdf, &[2, 3]).unwrap();
    assert_eq!(parts.iter().map(|p| p.0).collect::<Vec<_>>(), vec![2, 3]);
    for (page_no, bytes) in parts {
      assert_eq!(pdf_page_count(&bytes).unwrap(), 1);
      let pages = pdf_extract::extract_text_from_mem_by_pages(&bytes).unwrap();
      assert_eq!(pages.len(), 1);
      assert!(
        pages[0].contains(&format!("district {page_no} was {page_no}17")),
        "page {page_no}: {:?}",
        pages[0]
      );
    }
    assert!(split_pdf_pages(&pdf, &[9]).is_err());
  }

  /// Live round trip (needs `OPENROUTER_API_KEY`):
  /// `cargo test --lib ocr::tests::live -- --ignored --nocapture`
  #[tokio::test]
  #[ignore]
  async fn live_pdf_page_ocr() {
    let _ = dotenvy::from_filename(".env.local");
    let Ok(api_key) = std::env::var("OPENROUTER_API_KEY") else {
      return;
    };
    let settings = OcrSettings {
      api_key,
      model: std::env::var("OCR_MODEL").unwrap_or_else(|_| "gpt-6-luna".into()),
      concurrency: 4,
    };
    let pdf = three_page_pdf();
    let parts = split_pdf_pages(&pdf, &[1, 2, 3]).unwrap();
    let t = std::time::Instant::now();
    let out = ocr_pdf_pages(&settings, parts).await.unwrap();
    eprintln!("3 pages in {:.2}s: {out:?}", t.elapsed().as_secs_f64());
    assert_eq!(out.len(), 3);
    for (p, text) in out {
      assert!(
        text.contains(&format!("district {p} was {p}17")),
        "page {p}: {text:?}"
      );
    }
  }

  /// Live run over real fixtures, mirroring the ingest path
  /// (extract → detect scanned pages → split → OCR):
  /// `OCR_FIXTURE_PDF=scan.pdf OCR_FIXTURE_IMAGE=scan.png \
  ///  cargo test --lib ocr::tests::live_fixtures -- --ignored --nocapture`
  #[tokio::test]
  #[ignore]
  async fn live_fixtures() {
    let _ = dotenvy::from_filename(".env.local");
    let Ok(api_key) = std::env::var("OPENROUTER_API_KEY") else {
      return;
    };
    let settings = OcrSettings {
      api_key,
      model: std::env::var("OCR_MODEL").unwrap_or_else(|_| "gpt-6-luna".into()),
      concurrency: 12,
    };
    if let Ok(path) = std::env::var("OCR_FIXTURE_IMAGE") {
      let bytes = std::fs::read(&path).unwrap();
      let mime = image_mime("", &path).unwrap();
      let t = std::time::Instant::now();
      let text = ocr_image(&settings, &bytes, mime).await.unwrap().text;
      eprintln!(
        "image {path} in {:.2}s:\n{text}\n",
        t.elapsed().as_secs_f64()
      );
      assert!(!text.is_empty());
    }
    if let Ok(path) = std::env::var("OCR_FIXTURE_PDF") {
      let bytes = std::fs::read(&path).unwrap();
      let pages = pdf_extract::extract_text_from_mem_by_pages(&bytes).unwrap_or_default();
      let targets: Vec<u32> = if pages.is_empty() {
        (1..=pdf_page_count(&bytes).unwrap() as u32).collect()
      } else {
        pages
          .iter()
          .enumerate()
          .filter(|(_, t)| needs_ocr(t))
          .map(|(i, _)| i as u32 + 1)
          .collect()
      };
      eprintln!("pdf {path}: {} pages, OCR targets {targets:?}", pages.len());
      let t = std::time::Instant::now();
      let parts = split_pdf_pages(&bytes, &targets).unwrap();
      let split = t.elapsed();
      let out = ocr_pdf_pages(&settings, parts).await.unwrap();
      eprintln!(
        "split {:.3}s, total {:.2}s",
        split.as_secs_f64(),
        t.elapsed().as_secs_f64()
      );
      for (p, text) in &out {
        eprintln!("--- page {p}\n{text}");
      }
      assert_eq!(out.len(), targets.len());
    }
  }
}
