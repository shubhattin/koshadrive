//! Verify the ingest DB write path against a real Postgres (local or Neon)
//! **without touching any real rows**.
//!
//! ```bash
//! cargo run --release --example ingest_db_check -- local   # PG_DATABASE_URL
//! cargo run --release --example ingest_db_check -- neon    # PG_DATABASE_URL1
//! cargo run --release --example ingest_db_check -- local 2500
//! ```
//!
//! How it stays harmless: one pooled connection (= one session) creates a
//! session-local `TEMP TABLE file_chunks (LIKE public.file_chunks INCLUDING
//! ALL)` — same columns, generated `tsv`, unique/GIN/HNSW indexes, no FK —
//! with its own temp sequence for `id`. Postgres resolves the unqualified
//! `file_chunks` used by the app to `pg_temp` first, so the real code
//! paths ([`replace_chunks`], [`write_embeddings`]) run against the temp
//! copy, which disappears when the session ends.
//!
//! Checks: chunked multi-statement insert inside one transaction, binary
//! `vector[]` bulk update round-trips bit-exact, no `NULL` embeddings left,
//! HNSW nearest-neighbour finds the written vector, and old per-row writes
//! vs the bulk statement timing.

use std::time::Instant;

use koshadrive::utils::ingest::{PageChunk, replace_chunks, write_embeddings};
use sea_orm::entity::prelude::PgVector;
use sea_orm::sqlx::{self, Row};
use sea_orm::{ConnectOptions, ConnectionTrait, Database};

type Err = Box<dyn std::error::Error + Send + Sync>;

fn pseudo_vector(seed: u32) -> Vec<f32> {
  // Deterministic, non-trivial floats (incl. negatives / small exponents).
  let mut x = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
  (0..1536)
    .map(|_| {
      x ^= x << 13;
      x ^= x >> 17;
      x ^= x << 5;
      (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    })
    .collect()
}

#[tokio::main]
async fn main() -> Result<(), Err> {
  let _ = dotenvy::dotenv();
  let _ = dotenvy::from_filename(".env.local");
  let target = std::env::args().nth(1).unwrap_or_else(|| "local".into());
  let n: usize = std::env::args()
    .nth(2)
    .and_then(|s| s.parse().ok())
    .unwrap_or(1200);
  let var = match target.as_str() {
    "local" => "PG_DATABASE_URL",
    "neon" => "PG_DATABASE_URL1",
    other => return Err(format!("unknown target {other} (use local|neon)").into()),
  };
  let url = std::env::var(var).map_err(|_| format!("{var} must be set"))?;

  // Exactly one connection: temp tables are per-session.
  let mut opts = ConnectOptions::new(url);
  opts
    .max_connections(1)
    .min_connections(1)
    .sqlx_logging(false);
  let db = Database::connect(opts).await?;
  let pool = db.get_postgres_connection_pool();

  for sql in [
    "CREATE TEMP TABLE file_chunks (LIKE public.file_chunks INCLUDING ALL)",
    "CREATE TEMP SEQUENCE file_chunks_check_seq",
    "ALTER TABLE pg_temp.file_chunks ALTER COLUMN id SET DEFAULT nextval('pg_temp.file_chunks_check_seq')",
  ] {
    db.execute_unprepared(sql).await?;
  }
  let schema: String = sqlx::query_scalar(
    "SELECT n.nspname::text FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
     WHERE c.oid = 'file_chunks'::regclass",
  )
  .fetch_one(pool)
  .await?;
  if !schema.starts_with("pg_temp") {
    return Err(format!("unqualified file_chunks resolved to {schema}, aborting").into());
  }
  println!("[{target}] file_chunks -> {schema} (temp copy; real table untouched)");

  // 1) Chunked insert in one transaction (+ replace semantics on re-run).
  let file_id = "ingest-db-check";
  let chunks: Vec<PageChunk> = (0..n)
    .map(|i| PageChunk {
      content: format!(
        "chunk {i} lorem ipsum dolor sit amet {}",
        "x".repeat(i % 50)
      ),
      page_start: Some((i / 2 + 1) as i32),
      page_end: Some((i / 2 + 1) as i32),
    })
    .collect();
  let t = Instant::now();
  let _ = replace_chunks(&db, file_id, &chunks[..n / 3], None).await?; // old version
  let ids = replace_chunks(&db, file_id, &chunks, None).await?; // swap in new
  let insert = t.elapsed();
  let count: i64 = sqlx::query_scalar("SELECT count(*) FROM file_chunks WHERE \"fileId\" = $1")
    .bind(file_id)
    .fetch_one(pool)
    .await?;
  assert_eq!(
    count as usize, n,
    "replace must leave exactly the new chunks"
  );
  assert_eq!(ids.len(), n);
  println!(
    "[{target}] insert {n} rows ({} statements, incl. replace of {}): {:.2}s",
    n.div_ceil(koshadrive::utils::ingest::INSERT_ROWS_PER_STATEMENT),
    n / 3,
    insert.as_secs_f64()
  );

  // 2) Bulk embedding write (binary vector[] via unnest).
  let rows: Vec<(i32, Vec<f32>)> = ids
    .iter()
    .map(|(id, idx)| (*id, pseudo_vector(*idx as u32)))
    .collect();
  let t = Instant::now();
  write_embeddings(&db, &rows, "check-model").await?;
  let bulk = t.elapsed();
  println!(
    "[{target}] bulk write {n} embeddings ({} statements): {:.2}s",
    n.div_ceil(koshadrive::utils::ingest::EMBED_WRITE_ROWS_PER_STATEMENT),
    bulk.as_secs_f64()
  );

  let nulls: i64 = sqlx::query_scalar(
    "SELECT count(*) FROM file_chunks WHERE \"fileId\" = $1 AND (embedding IS NULL OR \"embeddingModel\" IS DISTINCT FROM 'check-model')",
  )
  .bind(file_id)
  .fetch_one(pool)
  .await?;
  assert_eq!(nulls, 0, "every row must have its embedding + model");

  // Bit-exact round trip on a spread of rows.
  for (id, expect) in rows.iter().step_by((n / 7).max(1)) {
    let got: PgVector = sqlx::query("SELECT embedding FROM file_chunks WHERE id = $1")
      .bind(id)
      .fetch_one(pool)
      .await?
      .try_get("embedding")?;
    assert_eq!(&got.to_vec(), expect, "vector mismatch for row {id}");
  }
  // Each id got *its own* vector (no shuffling across the unnest).
  let (probe_id, probe_vec) = &rows[n / 2];
  let nearest: i32 =
    sqlx::query_scalar("SELECT id FROM file_chunks ORDER BY embedding <=> $1 LIMIT 1")
      .bind(PgVector::from(probe_vec.clone()))
      .fetch_one(pool)
      .await?;
  assert_eq!(
    nearest, *probe_id,
    "nearest neighbour must be the row itself"
  );
  println!("[{target}] verified: no NULLs, bit-exact vectors, HNSW nearest-neighbour ok");

  // 3) Old approach for comparison: SELECT + UPDATE per row (first 62 rows,
  //    serial on the one connection; production fanned these out over the
  //    pool, which also had to open new TLS connections).
  let sample = &rows[..rows.len().min(62)];
  let t = Instant::now();
  for (id, v) in sample {
    sqlx::query("SELECT id FROM file_chunks WHERE id = $1")
      .bind(id)
      .fetch_one(pool)
      .await?;
    sqlx::query("UPDATE file_chunks SET embedding = $2, \"embeddingModel\" = 'old' WHERE id = $1")
      .bind(id)
      .bind(PgVector::from(v.clone()))
      .execute(pool)
      .await?;
  }
  let old = t.elapsed();
  let t = Instant::now();
  write_embeddings(&db, sample, "check-model").await?;
  let new = t.elapsed();
  println!(
    "[{target}] {} rows: per-row {:.2}s vs bulk {:.3}s",
    sample.len(),
    old.as_secs_f64(),
    new.as_secs_f64()
  );

  // 4) Single-pass alternative: insert rows *with* their vectors.
  let vectors: Vec<Vec<f32>> = (0..n).map(|i| pseudo_vector(i as u32)).collect();
  let t = Instant::now();
  replace_chunks(&db, file_id, &chunks, Some((&vectors, "check-model"))).await?;
  let one_pass = t.elapsed();
  let complete: i64 = sqlx::query_scalar(
    "SELECT count(*) FROM file_chunks WHERE \"fileId\" = $1 AND embedding IS NOT NULL",
  )
  .bind(file_id)
  .fetch_one(pool)
  .await?;
  assert_eq!(complete as usize, n);
  let probe = sqlx::query(
    "SELECT id, embedding FROM file_chunks WHERE \"fileId\" = $1 AND \"chunkIndex\" = $2",
  )
  .bind(file_id)
  .bind((n / 3) as i32)
  .fetch_one(pool)
  .await?;
  let got: PgVector = probe.try_get("embedding")?;
  assert_eq!(got.to_vec(), vectors[n / 3]);
  println!(
    "[{target}] two-pass (insert NULL + bulk UPDATE): {:.2}s | one-pass insert with vectors: {:.2}s",
    (insert + bulk).as_secs_f64(),
    one_pass.as_secs_f64()
  );

  db.execute_unprepared("DROP TABLE pg_temp.file_chunks")
    .await?;
  println!("[{target}] OK");
  Ok(())
}
