//! Dump database to JSON for offline backup / restores.
//!
//! ```bash
//! cargo run --example db_export
//! cargo run --example db_export -- --prod
//! ```
//!

#[path = "inc/cli_log.rs"]
mod cli_log;
#[path = "inc/db_dump_mode.rs"]
mod db_dump_mode;
#[path = "inc/prompt.rs"]
mod prompt;

use db_dump_mode::DumpMode;
use koshadrive::{
  entities::{files, folders},
  utils::db::connect,
};
use sea_orm::EntityTrait;
use serde::Serialize;
use std::io::Write;

#[derive(Serialize)]
struct DbDump {
  folders: Vec<folders::Model>,
  files: Vec<files::Model>,
}

fn manifest_dir() -> std::path::PathBuf {
  std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn dotenv_hints() {
  let _ = dotenvy::dotenv();
  let root = manifest_dir();
  let _ = dotenvy::from_filename(root.join(".env.local"));
  if let Some(parent) = root.parent() {
    let _ = dotenvy::from_filename(parent.join(".env.local"));
  }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
  dotenv_hints();

  let mode = DumpMode::parse_from_args()?;

  prompt::interactive_yes(
    &format!(
      "Are you sure SELECT? {} ",
      cli_log::mode_badge(mode.label())
    ),
    "Aborted export (answered other than yes/y)",
  )?;

  cli_log::step(&format!(
    "Fetching data from database … {} file={}",
    cli_log::mode_badge(mode.label()),
    mode.json_filename()
  ));
  let db = connect(&mode.database_url()?).await?;

  let folders_all = folders::Entity::find().all(&db).await?;
  let files_all = files::Entity::find().all(&db).await?;

  let out_dir = manifest_dir().join("export_out");
  std::fs::create_dir_all(&out_dir)?;

  let path = out_dir.join(mode.json_filename());
  let tmp_path = out_dir.join(format!("{}.tmp", mode.json_filename()));

  let write_result = (|| -> std::io::Result<()> {
    let mut f = std::fs::File::create(&tmp_path)?;
    serde_json::to_writer_pretty(
      &mut f,
      &DbDump {
        folders: folders_all,
        files: files_all,
      },
    )
    .map_err(|e| std::io::Error::other(e.to_string()))?;
    f.flush()?;
    f.sync_all()?;
    std::fs::rename(&tmp_path, &path)?;
    Ok(())
  })();

  if write_result.is_err() {
    let _ = std::fs::remove_file(&tmp_path);
  }

  write_result?;

  cli_log::ok(&format!(
    "Wrote {:?} {}",
    path,
    cli_log::mode_badge(mode.label())
  ));
  Ok(())
}
