//! Restore database from JSON produced by [`db_export`].
//!
//! ```bash
//! cargo run --example db_import
//! cargo run --example db_import -- --prod
//! ```
//!
//! `folders` are inserted parents-first so the self-referencing `parentId`
//! FK holds; `files` go last since they reference `folders`.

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
use sea_orm::{ActiveModelTrait, EntityTrait, IntoActiveModel, TransactionTrait};
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Debug, Deserialize)]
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

/// Order folders so parents are inserted before their children.
fn order_folders_parents_first(mut rows: Vec<folders::Model>) -> Vec<folders::Model> {
  let mut ordered = Vec::with_capacity(rows.len());
  let mut inserted: HashSet<String> = HashSet::new();
  // Rows whose parent is absent from the dump are treated as roots.
  let ids: HashSet<String> = rows.iter().map(|r| r.id.clone()).collect();
  while !rows.is_empty() {
    let mut progressed = false;
    let mut rest = Vec::with_capacity(rows.len());
    for row in rows {
      let parent_ready = match row.parent_id.as_ref() {
        None => true,
        Some(pid) => inserted.contains(pid) || !ids.contains(pid),
      };
      if parent_ready {
        inserted.insert(row.id.clone());
        ordered.push(row);
        progressed = true;
      } else {
        rest.push(row);
      }
    }
    rows = rest;
    if !progressed {
      // Cycle (should not happen): insert the remainder as-is and let
      // the database report the violation.
      ordered.extend(rows);
      break;
    }
  }
  ordered
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
  dotenv_hints();

  let mode = DumpMode::parse_from_args()?;

  prompt::interactive_yes(
    &format!(
      "Are you sure INSERT? {} ",
      cli_log::mode_badge(mode.label())
    ),
    "Aborted import (answered other than yes/y)",
  )?;

  cli_log::step(&format!(
    "Restoring database … {} file={}",
    cli_log::mode_badge(mode.label()),
    mode.json_filename()
  ));

  let export_dir = manifest_dir().join("export_out");
  std::fs::create_dir_all(&export_dir)?;

  let path = export_dir.join(mode.json_filename());
  if !path.is_file() {
    cli_log::err_line(&format!("Missing backup JSON ({})", path.display()));
    let hint = match mode {
      DumpMode::Dev => "Run `cargo run --example db_export` first.",
      DumpMode::Prod => "Run `cargo run --example db_export -- --prod` first.",
    };
    let msg = format!(
      "missing backup JSON at {}\n{hint}\n\
             (dev needs `PG_DATABASE_URL`; prod needs `PG_DATABASE_URL1`)",
      path.display(),
    );
    return Err(msg.into());
  }

  let bytes = std::fs::read(&path)?;
  let dump: DbDump = serde_json::from_slice(&bytes)?;
  let n_folders = dump.folders.len();
  let n_files = dump.files.len();

  let db = connect(&mode.database_url()?).await?;

  let txn = db.begin().await?;

  // Children first on clear (`files` → `folders`).
  files::Entity::delete_many().exec(&txn).await?;
  folders::Entity::delete_many().exec(&txn).await?;
  cli_log::warn(&format!(
    "Cleared tables `files`, `folders` {}",
    cli_log::mode_badge(mode.label())
  ));

  for row in order_folders_parents_first(dump.folders) {
    row.into_active_model().insert(&txn).await?;
  }
  cli_log::step(&format!("Inserted {n_folders} folder row(s)"));

  for row in dump.files {
    row.into_active_model().insert(&txn).await?;
  }
  cli_log::step(&format!("Inserted {n_files} file row(s)"));

  txn.commit().await?;

  cli_log::ok(&format!(
    "Import committed successfully {}",
    cli_log::mode_badge(mode.label())
  ));
  Ok(())
}
