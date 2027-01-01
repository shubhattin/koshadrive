ALTER TABLE "files" ADD COLUMN "indexingStatus" text DEFAULT 'uploading' NOT NULL;--> statement-breakpoint
ALTER TABLE "files" ADD COLUMN "indexingError" text;--> statement-breakpoint
UPDATE "files" SET "indexingStatus" = 'failed', "indexingError" = 'created before ingest existed — retry to index' WHERE "indexingStatus" = 'uploading';--> statement-breakpoint
CREATE INDEX "files_indexingStatus_idx" ON "files" USING btree ("indexingStatus");
