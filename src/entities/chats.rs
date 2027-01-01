//! SeaORM entity for `chats` (PostgreSQL).
//!
//! Mirrors `schema/schema.ts`: `messages` is a JSONB transcript array
//! (`[{role, content, sources?, parts?, created_at}]`, see `ChatMessageDto`).
//! IDs are **nanoid** strings. Indexed on `userId` and `(userId, updatedAt DESC)`.

use sea_orm::entity::prelude::*;

#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(
  table_name = "chats",
  model_attrs(derive(serde::Serialize, serde::Deserialize))
)]
pub struct Model {
  /// nanoid — set in app code via `crate::utils::id::new_id()` (no DB default).
  #[sea_orm(primary_key, auto_increment = false, column_type = "Text")]
  pub id: String,
  /// External user id (Clerk `sub`).
  #[sea_orm(column_name = "userId", column_type = "Text")]
  pub user_id: String,
  #[sea_orm(column_name = "title")]
  pub title: String,
  /// Full transcript; appended server-side after each streamed turn.
  #[sea_orm(column_name = "messages", column_type = "JsonBinary")]
  pub messages: serde_json::Value,
  /// `{kind: all|folder|files, …}`. Default whole library.
  #[sea_orm(column_name = "scope", column_type = "JsonBinary")]
  pub scope: serde_json::Value,
  /// Reply in progress `{message, updated_at}`; NULL when idle.
  #[sea_orm(column_name = "liveTurn", column_type = "JsonBinary", nullable)]
  pub live_turn: Option<serde_json::Value>,
  /// Set by Stop; the running reply ends early when it sees it.
  #[sea_orm(column_name = "stopRequestedAt", nullable)]
  pub stop_requested_at: Option<DateTimeWithTimeZone>,
  #[sea_orm(column_name = "createdAt")]
  pub created_at: DateTimeWithTimeZone,
  #[sea_orm(column_name = "updatedAt")]
  pub updated_at: DateTimeWithTimeZone,
}

impl ActiveModelBehavior for ActiveModel {}
