//! SeaORM entity for `files` (PostgreSQL).
//!
//! Mirrors `schema/schema.ts`: column names keep the drizzle camelCase
//! spelling (`s3Key`, `mimeType`, `createdAt`, …).
//!
//! IDs are **nanoid** strings (`text` in Postgres) — generate with [`crate::utils::id::new_id`].
//!
//! Serde is applied only to plain `Model` (columns) via `model_attrs`, not
//! `ModelEx` (relations), so dump/restore JSON stays flat row data.

use sea_orm::entity::prelude::*;

#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(
  table_name = "files",
  model_attrs(derive(serde::Serialize, serde::Deserialize))
)]
pub struct Model {
  /// nanoid — set in app code via `crate::utils::id::new_id()` (no DB default).
  #[sea_orm(primary_key, auto_increment = false, column_type = "Text")]
  pub id: String,
  pub name: String,
  #[sea_orm(column_name = "s3Key", unique)]
  pub s3_key: String,
  #[sea_orm(column_name = "mimeType")]
  pub mime_type: String,
  pub size: i64,
  #[sea_orm(column_name = "createdAt")]
  pub created_at: DateTimeWithTimeZone,
  #[sea_orm(column_name = "updatedAt")]
  pub updated_at: DateTimeWithTimeZone,
  #[sea_orm(column_name = "userId", column_type = "Text")]
  pub user_id: String,
  /// Background ingest state: `uploading` → `pending` → `indexing` → `ready` | `failed`.
  #[sea_orm(column_name = "indexingStatus", column_type = "Text")]
  pub indexing_status: String,
  /// Last ingest failure message; set only when `indexing_status` is `failed`.
  #[sea_orm(column_name = "indexingError", column_type = "Text", nullable)]
  pub indexing_error: Option<String>,
  /// Opaque per-run debug JSON (`jsonb`, default `'{}'`): stage timings
  /// (`time_taken`), attempt counter, `failed_stage`, and RFC 3339
  /// `queued_at` / `started_at` / `finished_at` wall-clock boundaries.
  /// Loose shape — old rows may lack newer keys.
  #[sea_orm(column_name = "debugInfo", column_type = "JsonBinary")]
  pub debug_info: serde_json::Value,
  /// nanoid of containing folder, if any.
  #[sea_orm(column_name = "folderId", column_type = "Text", nullable)]
  pub folder_id: Option<String>,
  /// Optional containing folder (`files.folderId` → `folders.id`).
  #[sea_orm(
    belongs_to,
    from = "folder_id",
    to = "id",
    on_update = "NoAction",
    on_delete = "Cascade"
  )]
  pub folder: BelongsTo<Option<super::folders::Entity>>,
  /// Searchable text chunks for this file (`file_chunks.fileId` → `files.id`).
  #[sea_orm(has_many)]
  pub chunks: HasMany<super::file_chunks::Entity>,
}

impl ActiveModelBehavior for ActiveModel {}
