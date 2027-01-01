//! SeaORM entity for `folders` (PostgreSQL).
//!
//! Mirrors `schema/schema.ts`: column names keep the drizzle camelCase
//! spelling (`createdAt`, `userId`, `parentId`).
//!
//! IDs are **nanoid** strings (`text` in Postgres) — generate with [`crate::utils::id::new_id`].
//!
//! Serde is applied only to plain `Model` (columns) via `model_attrs`, not
//! `ModelEx` (relations), so dump/restore JSON stays flat row data.

use sea_orm::entity::prelude::*;

#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(
  table_name = "folders",
  model_attrs(derive(serde::Serialize, serde::Deserialize))
)]
pub struct Model {
  /// nanoid — set in app code via `crate::utils::id::new_id()` (no DB default).
  #[sea_orm(primary_key, auto_increment = false, column_type = "Text")]
  pub id: String,
  pub name: String,
  #[sea_orm(column_name = "createdAt")]
  pub created_at: DateTimeWithTimeZone,
  #[sea_orm(column_name = "updatedAt")]
  pub updated_at: DateTimeWithTimeZone,
  #[sea_orm(column_name = "userId", column_type = "Text", nullable)]
  pub user_id: Option<String>,
  /// nanoid of parent folder, if any.
  #[sea_orm(column_name = "parentId", column_type = "Text", nullable)]
  pub parent_id: Option<String>,
  /// Many files in this folder (`files.folderId` → `folders.id`).
  #[sea_orm(has_many)]
  pub files: HasMany<super::files::Entity>,
  /// Optional parent folder (`folders.parentId` → `folders.id`).
  #[sea_orm(
    self_ref,
    relation_enum = "Parent",
    relation_reverse = "Children",
    from = "parent_id",
    to = "id",
    on_update = "NoAction",
    on_delete = "Cascade"
  )]
  pub parent: BelongsTo<Option<Entity>>,
  /// Child folders that point at this row via `parentId`.
  #[sea_orm(self_ref, relation_enum = "Children", relation_reverse = "Parent")]
  pub children: HasMany<Entity>,
}

impl ActiveModelBehavior for ActiveModel {}
