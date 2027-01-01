//! `file_chunks` search table, mirroring `schema/schema.ts` via drizzle SQL.
//!
//! - One-to-many chunks under `files` (cascade delete).
//! - `fileId` is a **nanoid** text FK to `files.id`.
//! - `embedding vector(1536)`; OpenAI `text-embedding-3-large` is requested at
//!   1536 dims from its native 3072 (HNSW max dims = 2000).
//! - Generated `tsv tsvector` from `content` (Postgres built-in FTS).
//! - GIN on `tsv`, HNSW cosine on `embedding`.
//!
//! Column names keep the drizzle camelCase spelling (`fileId`, `chunkIndex`, …).

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum FileChunks {
  Table,
  #[sea_orm(iden = "fileId")]
  FileId,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
  async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    // pgvector: required for `vector(1536)` and HNSW (max 2000 dims).
    // `tsvector` is built into PostgreSQL — no extension needed.
    manager
      .get_connection()
      .execute_unprepared(r#"CREATE EXTENSION IF NOT EXISTS vector"#)
      .await?;

    // Generated `tsv` + HNSW need raw SQL (matches drizzle 0001 migration).
    manager
      .get_connection()
      .execute_unprepared(
        r#"
CREATE TABLE IF NOT EXISTS "file_chunks" (
  "id" serial PRIMARY KEY NOT NULL,
  "fileId" text NOT NULL,
  "chunkIndex" integer NOT NULL,
  "content" text NOT NULL,
  "charCount" integer NOT NULL,
  "pageStart" integer,
  "pageEnd" integer,
  "embedding" vector(1536),
  "embeddingModel" text,
  "tsv" tsvector GENERATED ALWAYS AS (to_tsvector('english', "content")) STORED NOT NULL,
  "createdAt" timestamp with time zone DEFAULT now() NOT NULL,
  "updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
  CONSTRAINT "file_chunks_fileId_chunkIndex_unique" UNIQUE ("fileId", "chunkIndex")
)
"#,
      )
      .await?;

    manager
      .get_connection()
      .execute_unprepared(
        r#"
DO $$ BEGIN
  ALTER TABLE "file_chunks"
    ADD CONSTRAINT "file_chunks_fileId_files_id_fk"
    FOREIGN KEY ("fileId") REFERENCES "public"."files"("id")
    ON DELETE cascade ON UPDATE no action;
EXCEPTION
  WHEN duplicate_object THEN NULL;
END $$;
"#,
      )
      .await?;

    manager
      .create_index(
        Index::create()
          .if_not_exists()
          .name("file_chunks_fileId_idx")
          .table(FileChunks::Table)
          .col(FileChunks::FileId)
          .to_owned(),
      )
      .await?;

    manager
      .get_connection()
      .execute_unprepared(
        r#"
CREATE INDEX IF NOT EXISTS "file_chunks_tsv_gin_idx"
  ON "file_chunks" USING gin ("tsv")
"#,
      )
      .await?;

    manager
      .get_connection()
      .execute_unprepared(
        r#"
CREATE INDEX IF NOT EXISTS "file_chunks_embedding_hnsw_idx"
  ON "file_chunks" USING hnsw ("embedding" vector_cosine_ops)
"#,
      )
      .await?;

    Ok(())
  }

  async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    manager
      .get_connection()
      .execute_unprepared(r#"DROP INDEX IF EXISTS "file_chunks_embedding_hnsw_idx""#)
      .await?;
    manager
      .get_connection()
      .execute_unprepared(r#"DROP INDEX IF EXISTS "file_chunks_tsv_gin_idx""#)
      .await?;
    manager
      .drop_index(
        Index::drop()
          .name("file_chunks_fileId_idx")
          .table(FileChunks::Table)
          .to_owned(),
      )
      .await?;
    manager
      .drop_table(Table::drop().table(FileChunks::Table).to_owned())
      .await?;
    // Leave the `vector` extension installed (safe if other objects use it).
    Ok(())
  }
}
