CREATE TABLE "usage_counters" (
	"userId" text NOT NULL,
	"metric" text NOT NULL,
	"period" text NOT NULL,
	"used" bigint DEFAULT 0 NOT NULL,
	"updatedAt" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "usage_counters_userId_metric_period_pk" PRIMARY KEY("userId","metric","period")
);
--> statement-breakpoint
CREATE INDEX "files_userId_idx" ON "files" USING btree ("userId");