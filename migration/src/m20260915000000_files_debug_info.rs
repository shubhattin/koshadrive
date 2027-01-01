//! Opaque per-run ingest debug JSON on `files`, mirroring
//! `schema/migrations/0002_omniscient_slapstick.sql` (drizzle).
//!
//! - `debugInfo jsonb NOT NULL DEFAULT '{}'`: stage timings (`time_taken`),
//!   attempt counter, `failed_stage`, and RFC 3339 `queued_at` /
//!   `started_at` / `finished_at` wall-clock boundaries. Loose shape —
//!   readers must tolerate missing keys on old rows.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
  async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(
        r#"ALTER TABLE "files" ADD COLUMN IF NOT EXISTS "debugInfo" jsonb DEFAULT '{}'::jsonb NOT NULL"#,
      )
      .await?;
    Ok(())
  }

  async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(r#"ALTER TABLE "files" DROP COLUMN IF EXISTS "debugInfo""#)
      .await?;
    Ok(())
  }
}
