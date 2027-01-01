//! Run the real ingest pipeline inline on files in the **local** database
//! (`PG_DATABASE_URL`, settled `ready`/`failed` rows only): R2 download → extract → embed → insert, exactly what
//! `POST /api/files/:id/reindex` triggers. Prints the stored debug info.
//!
//! ```bash
//! cargo run --release --example ingest_e2e -- mml-book
//! cargo run --release --example ingest_e2e -- ""        # every indexable file
//! ```

use koshadrive::entities::files;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
  let _ = dotenvy::dotenv();
  let _ = dotenvy::from_filename(".env.local");
  let needle = std::env::args().nth(1).unwrap_or_default();
  let url = std::env::var("PG_DATABASE_URL")?;
  let db = koshadrive::utils::db::connect(&url).await?;
  let state = koshadrive::app::build_state(db.clone()).await?;
  let targets = files::Entity::find()
    .filter(files::Column::Name.contains(&needle))
    .all(&db)
    .await?;
  for file in targets {
    if koshadrive::utils::ingest::classify(&file.mime_type, &file.name)
      == koshadrive::utils::ingest::IndexKind::Skip
    {
      continue;
    }
    // Only settled rows: `uploading` rows have no bytes in storage yet and
    // `pending`/`indexing` ones belong to a running job.
    if file.indexing_status != "ready" && file.indexing_status != "failed" {
      println!("-- skip {} (status {})", file.name, file.indexing_status);
      continue;
    }
    println!("== {} ({} bytes)", file.name, file.size);
    let res =
      koshadrive::utils::ingest::run_indexing_job(&state, &file.id, chrono::Utc::now()).await;
    let row = files::Entity::find_by_id(&file.id).one(&db).await?.unwrap();
    println!("   result: {:?} status={}", res, row.indexing_status);
    println!(
      "   debug: {}",
      serde_json::to_string_pretty(&row.debug_info)?
    );
  }
  Ok(())
}
