import { z } from "zod";
import {
  files,
  folders,
  fileChunks,
  EMBEDDING_DIMENSIONS,
  EMBEDDING_MODEL,
} from "./schema";
import { createSelectSchema } from "drizzle-zod";

export { EMBEDDING_DIMENSIONS, EMBEDDING_MODEL };

/** Change this schema carefully - use loose objects when you cange so it does not break existing data */
export const DebugInfoSchemaZod = z
  .object({
    time_taken: z
      .object({
        total: z.number(),
        download: z.number(),
        extract: z.number(),
        /** OCR of images / scanned PDF pages (absent on older rows) */
        ocr: z.number().optional(),
        embed: z.number(),
        insert: z.number(),
        /** Legacy separate embedding UPDATE stage; 0 since vectors are inserted with rows */
        write: z.number(),
      })
      .optional()
      .nullable(),
    /** 1-based run counter (complete/retry/panic each bump it) */
    attempt: z.number().int().optional().nullable(),
    /** Pages (or images) sent to OCR in the last run */
    ocr_pages: z.number().int().optional().nullable(),
    /** Stage reached when a run failed (e.g. "download", "embed", "panic") */
    failed_stage: z.string().optional().nullable(),
    /** RFC 3339 wall-clock boundaries of the last run */
    queued_at: z.string().optional().nullable(),
    started_at: z.string().optional().nullable(),
    finished_at: z.string().optional().nullable(),
    /** How the source bytes were fetched (parallel ranged GETs) */
    download_info: z
      .object({
        bytes: z.number(),
        parts: z.number().int(),
        concurrency: z.number().int(),
        /** Part attempts that failed and resumed (incl. stalls) */
        retries: z.number().int(),
        /** Of `retries`, attempts aborted for receiving no bytes */
        stalls: z.number().int(),
      })
      .loose()
      .optional()
      .nullable(),
    /** Per-run OCR details (pages, failures, latency, tokens) */
    ocr_info: z
      .object({
        model: z.string(),
        /** 1-based pages that needed OCR this run (images: [1]) */
        pages: z.array(z.number().int()),
        /** Pages whose OCR failed; a retry re-OCRs only these */
        failed_pages: z.array(z.number().int()),
        /** Pages whose text was reused from the previous partial run */
        reused_pages: z.array(z.number().int()),
        /** Extra HTTP attempts across all pages */
        retries: z.number().int(),
        /** Per-page latency in seconds (incl. retries) */
        latency_p50: z.number(),
        latency_max: z.number(),
        input_tokens: z.number().int(),
        output_tokens: z.number().int(),
        /** Chunks from this run were stored (makes reuse on retry safe) */
        saved: z.boolean(),
      })
      .loose()
      .optional()
      .nullable(),
    /** What text extraction produced */
    extract_info: z
      .object({
        /** `pdf_oxide` | `pdf_extract` | `pdf_oxide+pdf_extract` | `docx` | `text` */
        extractor: z.string(),
        pages: z.number().int(),
        /** Pages with (almost) no text */
        empty_pages: z.number().int(),
        /** 1-based pages no extractor could read (skipped) */
        failed_pages: z.array(z.number().int()),
        /** Pages read by the pdf-extract fallback */
        fallback_pages: z.number().int(),
        /** PDFs only: `none` = scanned / image-only (needs OCR) */
        text_layer: z.enum(["none", "partial", "full"]).optional().nullable(),
        chunks: z.number().int(),
      })
      .loose()
      .optional()
      .nullable(),
  })
  .loose();
export type DebugInfo = z.infer<typeof DebugInfoSchemaZod>;

export const FilesSchemaZod = createSelectSchema(files, {
  /** nanoid string */
  id: z.string(),
  createdAt: z.coerce.date(),
  updatedAt: z.coerce.date(),
  folderId: z.string().nullable(),
  debugInfo: DebugInfoSchemaZod.optional().nullable(),
});
export const FoldersSchemaZod = createSelectSchema(folders, {
  /** nanoid string */
  id: z.string(),
  createdAt: z.coerce.date(),
  updatedAt: z.coerce.date(),
  parentId: z.string().nullable(),
});

/** Select schema for file_chunks; embeddings are text-embedding-3-large @ 1536 dims. */
export const FileChunksSchemaZod = createSelectSchema(fileChunks, {
  createdAt: z.coerce.date(),
  updatedAt: z.coerce.date(),
  /** nanoid of parent file */
  fileId: z.string(),
  embedding: z.array(z.number()).length(EMBEDDING_DIMENSIONS).nullable(),
  embeddingModel: z.string().nullable(),
  pageStart: z.number().int().nullable(),
  pageEnd: z.number().int().nullable(),
  /** Generated column — present on select, not written by the app */
  tsv: z.string(),
});
