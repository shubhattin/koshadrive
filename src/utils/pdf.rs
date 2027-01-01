//! PDF text extraction: `pdf_oxide` first, `pdf-extract` as fallback.
//!
//! Benchmarked on a 417-page, 17.5 MB textbook: `pdf_oxide` 2.1s vs
//! `pdf-extract` 6.4–6.9s for the same text volume. `pdf-extract` was also
//! fragile here: its `extract_text_from_mem_by_pages` stops at the **first**
//! page that errors (`while let Ok(..)`), silently indexing a truncated
//! document, and some malformed pages panic (`MediaBox` `expect`, unwraps).
//!
//! Strategy (all inside the caller's blocking task):
//! 1. Open with `pdf_oxide`. If that fails or panics, use `pdf-extract`
//!    for the whole document.
//! 2. Extract page by page, each under `catch_unwind`. A page that errors
//!    or panics is retried with `pdf-extract` (its `lopdf` document loaded
//!    lazily, only when first needed). A page both fail on is recorded in
//!    `failed_pages` and skipped. The rest of the document still indexes.
//! 3. If the whole document produced no text, ask `pdf-extract` too (cheap
//!    when the PDF really has no text layer) before calling it scanned.
//!
//! Pages are streamed to `emit` as they finish so embedding can start
//! while later pages are still extracting.
//!
//! [`TextLayer`] classifies the result: `none` (scanned / image-only, needs
//! OCR), `partial` (some pages lack text), or `full`.

use std::panic::{AssertUnwindSafe, catch_unwind};

/// A page with fewer non-whitespace chars than this counts as "empty"
/// (page numbers, running headers on a scanned page, …).
pub const MIN_PAGE_CHARS: usize = 40;

/// How much of the document has an extractable text layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextLayer {
  /// No page has meaningful text: image-only / scanned. Needs OCR.
  None,
  /// Fewer than half the pages have text.
  Partial,
  Full,
}

impl TextLayer {
  pub fn as_str(self) -> &'static str {
    match self {
      TextLayer::None => "none",
      TextLayer::Partial => "partial",
      TextLayer::Full => "full",
    }
  }

  pub fn classify(pages: usize, pages_with_text: usize) -> Self {
    if pages == 0 || pages_with_text == 0 {
      TextLayer::None
    } else if pages_with_text * 2 < pages {
      TextLayer::Partial
    } else {
      TextLayer::Full
    }
  }
}

/// Summary of one extraction run (persisted to `debugInfo.extract_info`).
#[derive(Clone, Debug)]
pub struct PdfReport {
  /// `pdf_oxide`, `pdf_extract`, or `pdf_oxide+pdf_extract` (mixed).
  pub extractor: &'static str,
  pub pages: usize,
  /// Pages under [`MIN_PAGE_CHARS`] non-whitespace chars.
  pub empty_pages: usize,
  /// 1-based pages no extractor could read.
  pub failed_pages: Vec<u32>,
  /// Pages rescued by the `pdf-extract` fallback.
  pub fallback_pages: usize,
  pub text_layer: TextLayer,
}

fn non_ws_chars(s: &str) -> usize {
  s.chars().filter(|c| !c.is_whitespace()).count()
}

/// Lazily-loaded `pdf-extract` / `lopdf` document for fallback pages.
struct Fallback<'a> {
  bytes: &'a [u8],
  doc: Option<Option<pdf_extract::Document>>,
}

impl<'a> Fallback<'a> {
  fn new(bytes: &'a [u8]) -> Self {
    Self { bytes, doc: None }
  }

  fn doc(&mut self) -> Option<&pdf_extract::Document> {
    if self.doc.is_none() {
      let bytes = self.bytes;
      let loaded = catch_unwind(AssertUnwindSafe(|| {
        let mut doc = pdf_extract::Document::load_mem(bytes).ok()?;
        if doc.is_encrypted() {
          // Most "encrypted" PDFs only restrict printing/copying and open
          // with the empty user password.
          doc.decrypt("").ok()?;
        }
        Some(doc)
      }))
      .ok()
      .flatten();
      self.doc = Some(loaded);
    }
    self.doc.as_ref().and_then(|d| d.as_ref())
  }

  fn page_count(&mut self) -> usize {
    self.doc().map(|d| d.get_pages().len()).unwrap_or(0)
  }

  /// Text of 1-based `page`, or `None` if it errors / panics.
  fn page_text(&mut self, page: u32) -> Option<String> {
    let doc = self.doc()?;
    catch_unwind(AssertUnwindSafe(|| {
      let mut s = String::new();
      {
        let mut out = pdf_extract::PlainTextOutput::new(&mut s);
        pdf_extract::output_doc_page(doc, &mut out, page).ok()?;
      }
      Some(s)
    }))
    .ok()
    .flatten()
  }
}

/// Number of pages, without extracting any text. `None` if unreadable.
pub fn page_count(bytes: &[u8]) -> Option<usize> {
  let oxide = catch_unwind(AssertUnwindSafe(|| {
    pdf_oxide::PdfDocument::from_bytes(bytes.to_vec())
      .ok()
      .and_then(|doc| doc.page_count().ok())
  }))
  .ok()
  .flatten();
  oxide
    .filter(|n| *n > 0)
    .or_else(|| Some(Fallback::new(bytes).page_count()).filter(|n| *n > 0))
}

/// Extract every page, calling `emit(page_index_0_based, text)` in page
/// order. `emit` returns `false` to cancel (the receiver went away).
pub fn extract_pdf(
  bytes: &[u8],
  emit: &mut dyn FnMut(usize, String) -> bool,
) -> Result<PdfReport, String> {
  let mut fallback = Fallback::new(bytes);
  let oxide = catch_unwind(AssertUnwindSafe(|| {
    pdf_oxide::PdfDocument::from_bytes(bytes.to_vec())
      .ok()
      .and_then(|doc| doc.page_count().ok().map(|n| (doc, n)))
  }))
  .ok()
  .flatten();

  let mut pages_with_text = 0usize;
  let mut failed_pages = Vec::new();
  let mut fallback_pages = 0usize;
  let mut total_chars = 0usize;

  let (extractor, page_count) = match oxide {
    Some((doc, n)) => {
      for i in 0..n {
        let primary = catch_unwind(AssertUnwindSafe(|| doc.extract_text(i)))
          .ok()
          .and_then(|r| r.ok());
        let text = match primary {
          Some(t) => t,
          None => match fallback.page_text(i as u32 + 1) {
            Some(t) => {
              fallback_pages += 1;
              t
            }
            None => {
              failed_pages.push(i as u32 + 1);
              String::new()
            }
          },
        };
        let chars = non_ws_chars(&text);
        total_chars += chars;
        if chars >= MIN_PAGE_CHARS {
          pages_with_text += 1;
        }
        if !emit(i, text) {
          return Err("extraction cancelled".to_string());
        }
      }
      let extractor = if fallback_pages > 0 {
        "pdf_oxide+pdf_extract"
      } else {
        "pdf_oxide"
      };
      (extractor, n)
    }
    None => {
      // pdf_oxide couldn't open it: whole document via pdf-extract.
      let n = fallback.page_count();
      if fallback.doc().is_none() {
        return Err("failed to open PDF: the file is damaged or not a PDF".to_string());
      }
      for i in 0..n {
        let text = fallback.page_text(i as u32 + 1).unwrap_or_else(|| {
          failed_pages.push(i as u32 + 1);
          String::new()
        });
        let chars = non_ws_chars(&text);
        total_chars += chars;
        if chars >= MIN_PAGE_CHARS {
          pages_with_text += 1;
        }
        if !emit(i, text) {
          return Err("extraction cancelled".to_string());
        }
      }
      fallback_pages = n - failed_pages.len();
      ("pdf_extract", n)
    }
  };

  // Nothing at all from pdf_oxide: second opinion before calling it scanned.
  // Only pages that come back with text are emitted (empty ones already
  // produced no chunks), so chunk order stays page order.
  if extractor == "pdf_oxide" && total_chars == 0 && page_count > 0 {
    let mut rescued = 0usize;
    for i in 0..page_count.min(fallback.page_count()) {
      if let Some(text) = fallback.page_text(i as u32 + 1) {
        let chars = non_ws_chars(&text);
        if chars > 0 {
          rescued += 1;
          if chars >= MIN_PAGE_CHARS {
            pages_with_text += 1;
          }
          if !emit(i, text) {
            return Err("extraction cancelled".to_string());
          }
        }
      }
    }
    if rescued > 0 {
      return Ok(PdfReport {
        extractor: "pdf_extract",
        pages: page_count,
        empty_pages: page_count - pages_with_text,
        failed_pages,
        fallback_pages: rescued,
        text_layer: TextLayer::classify(page_count, pages_with_text),
      });
    }
  }

  if page_count > 0 && failed_pages.len() == page_count {
    return Err(format!(
      "failed to extract PDF text: none of the {page_count} pages could be read"
    ));
  }

  Ok(PdfReport {
    extractor,
    pages: page_count,
    empty_pages: page_count - pages_with_text,
    failed_pages,
    fallback_pages,
    text_layer: TextLayer::classify(page_count, pages_with_text),
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn classifies_text_layer() {
    assert_eq!(TextLayer::classify(0, 0), TextLayer::None);
    assert_eq!(TextLayer::classify(32, 0), TextLayer::None);
    assert_eq!(TextLayer::classify(10, 4), TextLayer::Partial);
    assert_eq!(TextLayer::classify(10, 5), TextLayer::Full);
    assert_eq!(TextLayer::classify(1, 1), TextLayer::Full);
  }

  #[test]
  fn rejects_non_pdf_bytes() {
    let mut pages = 0;
    let res = extract_pdf(b"definitely not a pdf", &mut |_, _| {
      pages += 1;
      true
    });
    assert!(res.is_err());
    assert_eq!(pages, 0);
  }
}
