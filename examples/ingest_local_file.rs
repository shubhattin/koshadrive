//! Run the real ingest pipeline (extract ∥ embed → OCR → insert) on a file
//! from disk, writing into a session-only TEMP copy of `file_chunks` on the
//! **local** database (`PG_DATABASE_URL`). Nothing is uploaded to R2 and no
//! real rows are touched. Uses OpenRouter for embeddings (and OCR when needed).
//!
//! ```bash
//! cargo run --release --example ingest_local_file -- ./scan.pdf
//! cargo run --release --example ingest_local_file -- ./photo.png image/png
//! ```

use koshadrive::utils::ingest::{
  IndexProgress, OcrPlan, OcrReuse, classify, index_bytes, load_ocr_reuse,
};
use sea_orm::sqlx;
use sea_orm::{ConnectOptions, ConnectionTrait, Database};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
  let _ = dotenvy::dotenv();
  let _ = dotenvy::from_filename(".env.local");
  let path = std::env::args()
    .nth(1)
    .ok_or("usage: ingest_local_file <path> [mime]")?;
  let name = std::path::Path::new(&path)
    .file_name()
    .and_then(|n| n.to_str())
    .unwrap_or("file")
    .to_string();
  let mime = std::env::args().nth(2).unwrap_or_else(|| {
    if name.to_lowercase().ends_with(".pdf") {
      "application/pdf".into()
    } else {
      "application/octet-stream".into()
    }
  });
  let bytes = std::fs::read(&path)?;

  // One connection = one session, so the TEMP table shadows the real one.
  let mut opts = ConnectOptions::new(std::env::var("PG_DATABASE_URL")?);
  opts
    .max_connections(1)
    .min_connections(1)
    .sqlx_logging(false);
  let db = Database::connect(opts).await?;
  for sql in [
    "CREATE TEMP TABLE file_chunks (LIKE public.file_chunks INCLUDING ALL)",
    "CREATE TEMP SEQUENCE file_chunks_check_seq",
    "ALTER TABLE pg_temp.file_chunks ALTER COLUMN id SET DEFAULT nextval('pg_temp.file_chunks_check_seq')",
  ] {
    db.execute_unprepared(sql).await?;
  }
  let pool = db.get_postgres_connection_pool();
  let schema: String = sqlx::query_scalar(
    "SELECT n.nspname::text FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
     WHERE c.oid = 'file_chunks'::regclass",
  )
  .fetch_one(pool)
  .await?;
  if !schema.starts_with("pg_temp") {
    return Err(format!("file_chunks resolved to {schema}, aborting").into());
  }

  let state = koshadrive::app::build_state(db.clone()).await?;
  let kind = classify(&mime, &name);
  let ocr = state.config.ocr_settings();
  println!(
    "{name}: {} bytes, kind {kind:?}, OCR {}",
    bytes.len(),
    if ocr.is_some() { "on" } else { "off" }
  );
  // `RETRY=1`: run twice and feed run 1's debug info into run 2, the way
  // `POST /retry` does (pair with `OCR_DEBUG_FAIL_PAGES` on run 1 only).
  let runs = if std::env::var("RETRY").is_ok() { 2 } else { 1 };
  let fail_pages = std::env::var("OCR_DEBUG_FAIL_PAGES").ok();
  let mut reuse = OcrReuse::new();
  for run in 1..=runs {
    if run == 2 {
      // SAFETY: single-threaded at this point (no OCR requests in flight).
      unsafe { std::env::remove_var("OCR_DEBUG_FAIL_PAGES") };
    }
    let mut progress = IndexProgress::new();
    let started = std::time::Instant::now();
    let res = index_bytes(
      &state,
      "local-file-check",
      (&mime, &name),
      kind,
      OcrPlan {
        settings: ocr.clone(),
        reuse: &reuse,
      },
      std::sync::Arc::new(bytes.clone()),
      &mut progress,
    )
    .await;
    let info = progress.debug_info(
      started.elapsed(),
      run,
      res.as_ref().err().map(|_| "ocr".to_string()),
      String::new(),
      String::new(),
      String::new(),
    );
    println!(
      "== run {run}{}: result {res:?}",
      if run == 1 {
        format!(" (OCR_DEBUG_FAIL_PAGES={fail_pages:?})")
      } else {
        String::new()
      }
    );
    println!("{}", serde_json::to_string_pretty(&info.ocr_info)?);
    println!("time_taken: {}", serde_json::to_string(&info.time_taken)?);
    reuse = load_ocr_reuse(&db, "local-file-check", &info).await;
    println!(
      "reusable on retry: pages {:?}",
      reuse.keys().collect::<Vec<_>>()
    );
  }

  let rows: Vec<(i32, Option<i32>, bool, String)> = sqlx::query_as(
    r#"SELECT "chunkIndex", "pageStart", embedding IS NOT NULL, left(content, 70)
       FROM file_chunks ORDER BY "chunkIndex""#,
  )
  .fetch_all(pool)
  .await?;
  let pages: Vec<Option<i32>> = rows.iter().map(|r| r.1).collect();
  let mut sorted = pages.clone();
  sorted.sort();
  println!(
    "{} chunks, all embedded: {}, page order ok: {}",
    rows.len(),
    rows.iter().all(|r| r.2),
    pages == sorted
  );
  for (idx, page, _, text) in rows.iter().take(4) {
    println!("  #{idx} p{page:?}: {}", text.replace('\n', " "));
  }
  Ok(())
}
