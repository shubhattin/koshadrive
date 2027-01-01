//! Background ingest state on `files`, mirroring
//! `schema/migrations/0001_nasty_ultragirl.sql` (drizzle).
//!
//! - `indexingStatus text NOT NULL DEFAULT 'uploading'`:
//!   `uploading` (presigned URL issued) → `pending` (upload confirmed) →
//!   `indexing` (worker running) → `ready` | `failed`.
//! - `indexingError text NULL`: last ingest failure; set only when failed.
//! - Pre-existing rows predate ingest: backfilled to `failed` so
//!   `POST /api/files/:id/retry` can index them on demand.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
  async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(
        r#"ALTER TABLE "files" ADD COLUMN IF NOT EXISTS "indexingStatus" text DEFAULT 'uploading' NOT NULL"#,
      )
      .await?;
    manager
      .get_connection()
      .execute_unprepared(r#"ALTER TABLE "files" ADD COLUMN IF NOT EXISTS "indexingError" text"#)
      .await?;
    manager
      .get_connection()
      .execute_unprepared(
        r#"UPDATE "files" SET "indexingStatus" = 'failed', "indexingError" = 'created before ingest existed — retry to index' WHERE "indexingStatus" = 'uploading'"#,
      )
      .await?;
    manager
      .get_connection()
      .execute_unprepared(
        r#"CREATE INDEX IF NOT EXISTS "files_indexingStatus_idx" ON "files" USING btree ("indexingStatus")"#,
      )
      .await?;
    Ok(())
  }

  async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(r#"DROP INDEX IF EXISTS "files_indexingStatus_idx""#)
      .await?;
    manager
      .get_connection()
      .execute_unprepared(r#"ALTER TABLE "files" DROP COLUMN IF EXISTS "indexingError""#)
      .await?;
    manager
      .get_connection()
      .execute_unprepared(r#"ALTER TABLE "files" DROP COLUMN IF EXISTS "indexingStatus""#)
      .await?;
    Ok(())
  }
}
