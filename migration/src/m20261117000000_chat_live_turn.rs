//! Live reply columns on `chats`, mirroring `schema/migrations/0006_chat_live_turn.sql`.
//!
//! `liveTurn` holds the assistant reply while it is generated (so a reloaded
//! page can follow it); `stopRequestedAt` lets Stop end a reply that keeps
//! running on the server.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
  async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(
        r#"ALTER TABLE "chats" ADD COLUMN IF NOT EXISTS "liveTurn" jsonb;
ALTER TABLE "chats" ADD COLUMN IF NOT EXISTS "stopRequestedAt" timestamp with time zone;"#,
      )
      .await?;
    Ok(())
  }

  async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(
        r#"ALTER TABLE "chats" DROP COLUMN IF EXISTS "liveTurn";
ALTER TABLE "chats" DROP COLUMN IF EXISTS "stopRequestedAt";"#,
      )
      .await?;
    Ok(())
  }
}
