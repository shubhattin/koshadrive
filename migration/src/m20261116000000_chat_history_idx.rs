//! Chat history paging index, mirroring `schema/migrations/0005_chat_history_idx.sql`.
//!
//! `GET /api/chats` pages a user's chats by latest activity.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
  async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(
        r#"CREATE INDEX IF NOT EXISTS "chats_userId_updatedAt_idx" ON "chats" USING btree ("userId","updatedAt" DESC NULLS LAST)"#,
      )
      .await?;
    Ok(())
  }

  async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(r#"DROP INDEX IF EXISTS "chats_userId_updatedAt_idx""#)
      .await?;
    Ok(())
  }
}
