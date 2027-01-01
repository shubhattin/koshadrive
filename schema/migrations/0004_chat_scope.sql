ALTER TABLE "chats" ADD COLUMN "scope" jsonb DEFAULT '{"kind":"all"}'::jsonb NOT NULL;
