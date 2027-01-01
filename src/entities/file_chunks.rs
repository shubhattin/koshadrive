//! SeaORM entity for `file_chunks` (PostgreSQL).
//!
//! Mirrors `schema/schema.ts` / `schema/migrations/*_file_chunks_search.sql`.
//! Column names keep the drizzle camelCase spelling (`fileId`, `chunkIndex`, …).
//!
//! - `fileId`: **nanoid** string referencing `files.id`.
//! - `embedding`: `vector(1536)` for OpenAI `text-embedding-3-large`
//!   (3072 native, requested at 1536 dims; HNSW allows at most 2000).
//! - `tsv`: generated `tsvector` — **not mapped**; Postgres fills it from
//!   `content`. Query FTS with raw SQL on `tsv`.
//!
//! Serde applies only to plain `Model` (columns) via `model_attrs`, not
//! `ModelEx` (relations), so dump/restore JSON stays flat row data.

use sea_orm::entity::prelude::*;

/// OpenAI / expected embedding model for `embedding`.
pub const EMBEDDING_MODEL: &str = "text-embedding-3-large";
/// Stored embedding size for [`EMBEDDING_MODEL`] (`vector(1536)`, requested
/// from a 3072-dim model via OpenAI's `dimensions` parameter; pgvector HNSW
/// indexes allow at most 2000 dimensions).
pub const EMBEDDING_DIMENSIONS: u32 = 1536;

#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(
  table_name = "file_chunks",
  model_attrs(derive(serde::Serialize, serde::Deserialize))
)]
pub struct Model {
  #[sea_orm(primary_key)]
  pub id: i32,
  /// nanoid of the parent file (`files.id`).
  #[sea_orm(column_name = "fileId", column_type = "Text")]
  pub file_id: String,
  #[sea_orm(column_name = "chunkIndex")]
  pub chunk_index: i32,
  #[sea_orm(column_type = "Text")]
  pub content: String,
  /// UTF-8 character length of `content` (not byte length).
  #[sea_orm(column_name = "charCount")]
  pub char_count: i32,
  /// Inclusive page range for PDF/DOCX; null for char-window TXT chunks.
  #[sea_orm(column_name = "pageStart", nullable)]
  pub page_start: Option<i32>,
  #[sea_orm(column_name = "pageEnd", nullable)]
  pub page_end: Option<i32>,
  /// Dense embedding (`pgvector`); null until an embed job runs.
  /// Size: [`EMBEDDING_DIMENSIONS`] for [`EMBEDDING_MODEL`].
  #[sea_orm(column_type = "Vector(Some(1536))", nullable)]
  pub embedding: Option<PgVector>,
  /// Model id used to produce `embedding` (expected: [`EMBEDDING_MODEL`]).
  #[sea_orm(column_name = "embeddingModel", column_type = "Text", nullable)]
  pub embedding_model: Option<String>,
  #[sea_orm(column_name = "createdAt")]
  pub created_at: DateTimeWithTimeZone,
  #[sea_orm(column_name = "updatedAt")]
  pub updated_at: DateTimeWithTimeZone,
  /// Parent file (`file_chunks.fileId` → `files.id`).
  #[sea_orm(
    belongs_to,
    from = "file_id",
    to = "id",
    on_update = "NoAction",
    on_delete = "Cascade"
  )]
  pub file: BelongsTo<super::files::Entity>,
}

impl ActiveModelBehavior for ActiveModel {}
