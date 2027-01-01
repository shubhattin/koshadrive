import { relations, sql, type SQL } from 'drizzle-orm';
import {
  bigint,
  customType,
  index,
  integer,
  pgTable,
  primaryKey,
  serial,
  text,
  timestamp,
  unique,
  varchar,
  vector,
  jsonb,
} from 'drizzle-orm/pg-core';
import { type DebugInfo } from './schema_zod';

/** Postgres `tsvector` — built-in FTS type (no extension required). */
const tsvector = customType<{ data: string }>({
  dataType() {
    return 'tsvector';
  },
});

/**
 * Canonical embedding model (OpenAI): `text-embedding-3-large`.
 * Native size is 3072; we request **1536** via OpenAI's `dimensions`
 * parameter (Matryoshka truncation) because pgvector HNSW indexes allow at
 * most 2000 dimensions.
 */
export const EMBEDDING_MODEL = 'text-embedding-3-large' as const;
export const EMBEDDING_DIMENSIONS = 1536 as const;

/**
 * Primary / foreign keys are plain `text` IDs.
 * App generates them with **nanoid** (no DB default) — see Rust `koshadrive::utils::id`.
 */
export const folders = pgTable('folders', {
  /** nanoid — generated in application code */
  id: text().primaryKey(),
  name: varchar({ length: 255 }).notNull(),
  createdAt: timestamp({ withTimezone: true }).defaultNow().notNull(),
  updatedAt: timestamp({ withTimezone: true }).defaultNow().notNull(),
  /** External User ID */
  userId: text(),
  /** nanoid of parent folder, if any */
  parentId: text().references((): any => folders.id, {
    onDelete: 'cascade', // Or "set null" depending on desired behavior
  }),
});

export const files = pgTable('files', {
  /** nanoid — generated in application code */
  id: text().primaryKey(),
  name: varchar({ length: 255 }).notNull(),
  s3Key: varchar({ length: 1024 }).notNull().unique(),
  mimeType: varchar({ length: 100 }).notNull(),
  size: bigint({ mode: 'number' }).notNull(), // Size in bytes
  createdAt: timestamp({ withTimezone: true }).defaultNow().notNull(),
  updatedAt: timestamp({ withTimezone: true }).defaultNow().notNull(),
  userId: text().notNull(),
  /** nanoid of containing folder, if any */
  folderId: text().references(() => folders.id, {
    onDelete: 'cascade',
  }),
  /**
   * Background ingest state for document indexing.
   * `uploading` (presigned URL issued, upload not confirmed) → `pending`
   * (upload confirmed, ingest queued) → `indexing` (worker running) →
   * `ready` (ingest finished; zero chunks when the type is not indexable) or
   * `failed` (see `indexingError`; retry via `POST /api/files/:id/retry`).
   * `stored`: plain storage types (images, …) that are never indexed —
   * settled synchronously, with no pipeline run and no search badges.
   */
  indexingStatus: text().default('uploading').notNull(),
  /** Last ingest failure message; null unless `indexingStatus` is `failed`. */
  indexingError: text(),
  debugInfo: jsonb()
    .default({} as DebugInfo)
    .$type<DebugInfo>()
    .notNull(),
}, (table) => [
  /** Storage quota: sums one user's file sizes on every upload. */
  index('files_userId_idx').on(table.userId),
]);

/**
 * One-to-many searchable chunks for a file.
 * Chunking policy (application-level): PDF/DOCX ≈ one chunk per page;
 * plain text ≈ character-limit windows. `pageStart`/`pageEnd` are set for
 * paged formats; left null for char-based TXT chunks.
 */
export const fileChunks = pgTable(
  'file_chunks',
  {
    /** Local serial PK — chunks are internal rows; nanoid not needed. */
    id: serial().primaryKey(),
    /** nanoid of the parent file (`files.id`) */
    fileId: text()
      .notNull()
      .references(() => files.id, { onDelete: 'cascade' }),
    /** 0-based order within the file */
    chunkIndex: integer().notNull(),
    content: text().notNull(),
    /** UTF-8 character length of `content` (not byte length) */
    charCount: integer().notNull(),
    /** Inclusive page range for PDF/DOCX page chunks; null for TXT */
    pageStart: integer(),
    pageEnd: integer(),
    /**
     * Dense embedding for semantic search (`pgvector`).
     * `text-embedding-3-large` requested at 1536 dims from a 3072-dim model.
     * Null until an embedding job has run for this chunk.
     */
    embedding: vector({ dimensions: EMBEDDING_DIMENSIONS }),
    /**
     * Model id used to generate `embedding`.
     * Default / expected: `text-embedding-3-large` (see `EMBEDDING_MODEL`).
     */
    embeddingModel: text(),
    /**
     * Full-text search vector (Postgres built-in `tsvector`).
     * Generated from `content`; do not write this column from the app.
     */
    tsv: tsvector('tsv')
      .notNull()
      .generatedAlwaysAs((): SQL => sql`to_tsvector('english', ${fileChunks.content})`),
    createdAt: timestamp({ withTimezone: true }).defaultNow().notNull(),
    updatedAt: timestamp({ withTimezone: true }).defaultNow().notNull(),
  },
  (table) => [
    unique('file_chunks_fileId_chunkIndex_unique').on(table.fileId, table.chunkIndex),
    index('file_chunks_fileId_idx').on(table.fileId),
    index('file_chunks_tsv_gin_idx').using('gin', table.tsv),
    index('file_chunks_embedding_hnsw_idx').using('hnsw', table.embedding.op('vector_cosine_ops')),
  ],
);

export const foldersRelations = relations(folders, ({ one, many }) => ({
  // Each folder belongs to one user
  // Each folder can contain many files
  files: many(files),
  // Each folder can have one parent folder
  parent: one(folders, {
    fields: [folders.parentId],
    references: [folders.id],
    relationName: 'parent_folder',
  }),
  // Each folder can have many child folders
  children: many(folders, {
    relationName: 'parent_folder',
  }),
}));

export const filesRelations = relations(files, ({ one, many }) => ({
  // Each file belongs to one user
  // Each file can belong to one folder
  folder: one(folders, {
    fields: [files.folderId],
    references: [folders.id],
  }),
  chunks: many(fileChunks),
}));

export const fileChunksRelations = relations(fileChunks, ({ one }) => ({
  file: one(files, {
    fields: [fileChunks.fileId],
    references: [files.id],
  }),
}));

/**
 * A stored chat message inside `chats.messages` (JSONB array). Wire format
 * is snake_case and mirrors `ChatMessageDto` in `src/routes/chat.rs`.
 * `sources` are citations collected from tool results (doc chunks + web
 * hits) so the UI can render them even after the stream is gone.
 */
export type ChatSource = {
  kind: 'doc' | 'web';
  /** File name (doc) or page title (web). */
  title: string;
  /** File id (doc) or URL (web). */
  reference: string;
  /** Quoted page range for paged documents. */
  pages?: string | null;
  /** Short excerpt shown under the citation. */
  excerpt?: string | null;
};

export type ChatMessage = {
  role: 'user' | 'assistant';
  /** Full answer text (all text parts joined). Sent back as model history. */
  content: string;
  sources?: ChatSource[];
  /**
   * The assistant turn in stream order (reasoning, tool calls, and text
   * interleaved). Empty for user messages and for turns saved before parts
   * existed — those fall back to `reasoning` + `tool_calls`.
   */
  parts?: ChatPart[];
  /** Legacy: model reasoning for turns without `parts`. */
  reasoning?: string;
  /** Legacy: tool calls for turns without `parts`, in execution order. */
  tool_calls?: ChatToolCall[];
  created_at: string;
};

export type ChatPart =
  | { kind: 'text'; text: string }
  | { kind: 'reasoning'; text: string }
  | { kind: 'tool'; tool: ChatToolCall };

export type ChatToolCall = {
  name: string;
  /** One-line hint for the collapsed row. */
  input: string;
  /** Full tool arguments. */
  arguments?: Record<string, unknown>;
  /** `done` or `error` once saved. */
  status: string;
  output?: string | null;
  /** Provider call id (matches the streamed `toolCallId`). */
  call_id?: string;
  /** Wall-clock run time. */
  duration_ms?: number | null;
};

/** Limits a chat's document tools. `all` is the whole library. Wire format is snake_case. */
export type ChatScope = {
  kind: 'all' | 'folder' | 'files';
  folder_id?: string | null;
  folder_name?: string | null;
  file_ids?: string[];
  files?: { id: string; name: string }[];
};

/**
 * AI chat sessions. The full transcript lives in `messages` (JSONB) so a
 * conversation survives client disconnects — the server appends the final
 * assistant message after the stream completes.
 */
/** A reply in progress (`chats.liveTurn`). */
export type LiveTurn = {
  /** The partial assistant message so far. */
  message: ChatMessage;
  /** Last save; a reply silent for too long is treated as dead. */
  updated_at: string;
};

export const chats = pgTable(
  'chats',
  {
    /** nanoid — generated in application code */
    id: text().primaryKey(),
    /** External User ID (Clerk sub) */
    userId: text().notNull(),
    /** Auto-generated after the first exchange; editable via PATCH. */
    title: varchar({ length: 255 }).notNull().default('New chat'),
    messages: jsonb().default([]).$type<ChatMessage[]>().notNull(),
    /**
     * What this chat may read.
     * `{ kind: "all" }`, `{ kind: "folder", folder_id }`, or
     * `{ kind: "files", file_ids }`. Tools and search stay inside it.
     */
    scope: jsonb()
      .$type<ChatScope>()
      .notNull()
      .default(sql`'{"kind":"all"}'::jsonb`),
    /**
     * The assistant reply still being generated, saved every ~1.5s so a
     * reloaded page can follow it. NULL when no reply is running.
     */
    liveTurn: jsonb().$type<LiveTurn>(),
    /** Set by Stop; the running reply sees it and ends early. */
    stopRequestedAt: timestamp({ withTimezone: true }),
    createdAt: timestamp({ withTimezone: true }).defaultNow().notNull(),
    updatedAt: timestamp({ withTimezone: true }).defaultNow().notNull(),
  },
  (table) => [
    index('chats_userId_idx').on(table.userId),
    /** History paging: a user's chats by latest activity. */
    index('chats_userId_updatedAt_idx').on(table.userId, table.updatedAt.desc()),
  ],
);

/**
 * How much of each metered feature a user has used in one period. One row per
 * user, metric and period, so a new day (or month) starts at zero by itself.
 * Limits live in server config (`src/utils/limits.rs`), not here.
 */
export const usageCounters = pgTable(
  'usage_counters',
  {
    /** External User ID (Clerk sub). `*` holds the server-wide total. */
    userId: text().notNull(),
    /** e.g. `chat_messages`; see `Metric` in `src/utils/limits.rs`. */
    metric: text().notNull(),
    /** UTC period: `2027-01-31` (daily) or `2027-01` (monthly). */
    period: text().notNull(),
    used: bigint({ mode: 'number' }).notNull().default(0),
    updatedAt: timestamp({ withTimezone: true }).defaultNow().notNull(),
  },
  (table) => [primaryKey({ columns: [table.userId, table.metric, table.period] })],
);
