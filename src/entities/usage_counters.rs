//! SeaORM entity for `usage_counters` (PostgreSQL).
//!
//! One row per user, metric and UTC period. Written through
//! [`crate::utils::usage`], which keeps increments atomic.

use sea_orm::entity::prelude::*;

#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(
  table_name = "usage_counters",
  model_attrs(derive(serde::Serialize, serde::Deserialize))
)]
pub struct Model {
  /// External user id (Clerk `sub`), or `*` for the server-wide total.
  #[sea_orm(
    primary_key,
    auto_increment = false,
    column_name = "userId",
    column_type = "Text"
  )]
  pub user_id: String,
  #[sea_orm(primary_key, auto_increment = false, column_type = "Text")]
  pub metric: String,
  /// `YYYY-MM-DD` (daily) or `YYYY-MM` (monthly), UTC.
  #[sea_orm(primary_key, auto_increment = false, column_type = "Text")]
  pub period: String,
  pub used: i64,
  #[sea_orm(column_name = "updatedAt")]
  pub updated_at: DateTimeWithTimeZone,
}

impl ActiveModelBehavior for ActiveModel {}
