//! AI chat sessions, mirroring `schema/migrations/0003_chubby_mercury.sql`
//! (drizzle).
//!
//! - `id`: nanoid text PK (app-generated, no DB default).
//! - `userId`: Better Auth user id — every query is owner-scoped.
//! - `title`: auto-generated after the first exchange, editable via PATCH.
//! - `messages`: JSONB transcript (`[{role, content, sources?, createdAt}]`).
//!   The server appends the final assistant message after the stream
//!   completes, so closing the client never loses the response.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
  async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(
        r#"CREATE TABLE IF NOT EXISTS "chats" (
  "id" text PRIMARY KEY NOT NULL,
  "userId" text NOT NULL,
  "title" varchar(255) DEFAULT 'New chat' NOT NULL,
  "messages" jsonb DEFAULT '[]'::jsonb NOT NULL,
  "createdAt" timestamptz DEFAULT now() NOT NULL,
  "updatedAt" timestamptz DEFAULT now() NOT NULL
)"#,
      )
      .await?;
    manager
      .get_connection()
      .execute_unprepared(
        r#"CREATE INDEX IF NOT EXISTS "chats_userId_idx" ON "chats" USING btree ("userId")"#,
      )
      .await?;
    Ok(())
  }

  async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(r#"DROP TABLE IF EXISTS "chats""#)
      .await?;
    Ok(())
  }
}
