//! Usage counters for per-user limits, mirroring
//! `schema/migrations/0007_usage_counters.sql`, plus the `files.userId` index
//! the storage quota sums over.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
  async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(
        r#"CREATE TABLE IF NOT EXISTS "usage_counters" (
  "userId" text NOT NULL,
  "metric" text NOT NULL,
  "period" text NOT NULL,
  "used" bigint DEFAULT 0 NOT NULL,
  "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
  CONSTRAINT "usage_counters_userId_metric_period_pk" PRIMARY KEY ("userId", "metric", "period")
);
CREATE INDEX IF NOT EXISTS "files_userId_idx" ON "files" USING btree ("userId");"#,
      )
      .await?;
    Ok(())
  }

  async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(
        r#"DROP INDEX IF EXISTS "files_userId_idx";
DROP TABLE IF EXISTS "usage_counters";"#,
      )
      .await?;
    Ok(())
  }
}
