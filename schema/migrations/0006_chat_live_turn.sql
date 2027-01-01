ALTER TABLE "chats" ADD COLUMN "liveTurn" jsonb;--> statement-breakpoint
ALTER TABLE "chats" ADD COLUMN "stopRequestedAt" timestamp with time zone;