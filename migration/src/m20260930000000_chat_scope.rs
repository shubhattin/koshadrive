//! Chat document scope, mirroring `schema/migrations/0004_chat_scope.sql`.
//!
//! `scope` is jsonb: `{"kind":"all"}`, `{"kind":"folder","folder_id":…}`,
//! or `{"kind":"files","file_ids":[…]}`. Existing rows become whole-library.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
  async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(
        r#"ALTER TABLE "chats" ADD COLUMN IF NOT EXISTS "scope" jsonb DEFAULT '{"kind":"all"}'::jsonb NOT NULL"#,
      )
      .await?;
    Ok(())
  }

  async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(r#"ALTER TABLE "chats" DROP COLUMN IF EXISTS "scope""#)
      .await?;
    Ok(())
  }
}
