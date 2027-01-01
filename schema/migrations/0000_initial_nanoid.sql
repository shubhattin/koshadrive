-- Primary keys for folders/files are application-generated **nanoid** strings (`text`).
-- There is no `gen_random_uuid()` default — the Rust app calls `drive::id::new_id()`.
--
-- Extensions:
-- - pgvector (`vector`): required for `embedding vector(1536)` and HNSW.
-- - `tsvector` / full-text search: built into PostgreSQL — no extension to enable.
-- Embedding model: text-embedding-3-large requested at 1536 dims from its native 3072 (HNSW max dims = 2000).
CREATE EXTENSION IF NOT EXISTS vector;
--> statement-breakpoint
CREATE TABLE "file_chunks" (
	"id" serial PRIMARY KEY NOT NULL,
	"fileId" text NOT NULL,
	"chunkIndex" integer NOT NULL,
	"content" text NOT NULL,
	"charCount" integer NOT NULL,
	"pageStart" integer,
	"pageEnd" integer,
	"embedding" vector(1536),
	"embeddingModel" text,
	"tsv" "tsvector" GENERATED ALWAYS AS (to_tsvector('english', "file_chunks"."content")) STORED NOT NULL,
	"createdAt" timestamp with time zone DEFAULT now() NOT NULL,
	"updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "file_chunks_fileId_chunkIndex_unique" UNIQUE("fileId","chunkIndex")
);
--> statement-breakpoint
CREATE TABLE "files" (
	"id" text PRIMARY KEY NOT NULL,
	"name" varchar(255) NOT NULL,
	"s3Key" varchar(1024) NOT NULL,
	"mimeType" varchar(100) NOT NULL,
	"size" bigint NOT NULL,
	"createdAt" timestamp with time zone DEFAULT now() NOT NULL,
	"updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
	"userId" text NOT NULL,
	"folderId" text,
	CONSTRAINT "files_s3Key_unique" UNIQUE("s3Key")
);
--> statement-breakpoint
CREATE TABLE "folders" (
	"id" text PRIMARY KEY NOT NULL,
	"name" varchar(255) NOT NULL,
	"createdAt" timestamp with time zone DEFAULT now() NOT NULL,
	"updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
	"userId" text,
	"parentId" text
);
--> statement-breakpoint
ALTER TABLE "file_chunks" ADD CONSTRAINT "file_chunks_fileId_files_id_fk" FOREIGN KEY ("fileId") REFERENCES "public"."files"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "files" ADD CONSTRAINT "files_folderId_folders_id_fk" FOREIGN KEY ("folderId") REFERENCES "public"."folders"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "folders" ADD CONSTRAINT "folders_parentId_folders_id_fk" FOREIGN KEY ("parentId") REFERENCES "public"."folders"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "file_chunks_fileId_idx" ON "file_chunks" USING btree ("fileId");--> statement-breakpoint
CREATE INDEX "file_chunks_tsv_gin_idx" ON "file_chunks" USING gin ("tsv");--> statement-breakpoint
CREATE INDEX "file_chunks_embedding_hnsw_idx" ON "file_chunks" USING hnsw ("embedding" vector_cosine_ops);