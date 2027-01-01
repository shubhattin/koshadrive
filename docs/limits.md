# Limits

Every account gets the same limits, and one budget caps AI use across all accounts. Signed-in users
see theirs under **Usage and limits** in the account menu (`GET /api/usage`).

## Per user

| What | Default | Setting |
| --- | --- | --- |
| Storage | 1 GB | `LIMIT_STORAGE_BYTES` |
| One file | 50 MB | `MAX_UPLOAD_BYTES` |
| Chat messages | 20 a day | `LIMIT_CHAT_MESSAGES_PER_DAY` |
| Chat tokens | 500,000 a day | `LIMIT_CHAT_TOKENS_PER_DAY` |
| Replies that search the web | 5 a day | `LIMIT_WEB_SEARCHES_PER_DAY` |
| Replies that run Python | 5 a day | `LIMIT_PYTHON_RUNS_PER_DAY` |
| Pages indexed, OCR included | 300 a month | `LIMIT_INDEX_PAGES_PER_MONTH` |
| AI searches | 200 a day | `LIMIT_SEARCHES_PER_DAY` |
| Voice clips | 20 a day | `LIMIT_VOICE_CLIPS_PER_DAY` |
| Changes (`POST`, `PATCH`, `DELETE`) | 120 a minute | `LIMIT_WRITES_PER_MINUTE` |
| Reads (`GET`) | 300 a minute | `LIMIT_READS_PER_MINUTE` |

Each setting takes a whole number, `unlimited`, or `0` to switch the feature off. Days and months
are UTC. `UNLIMITED_USER_IDS` lists Better Auth user ids that skip the per-user limits.

The landing page shows these numbers from `frontend/src/lib/site.ts`. Change them there too.

How things count:

- **A failed action is given back.** If the model or the transcriber fails before producing
  anything, the use is refunded.
- **Tokens** cover everything a chat uses, including web searches and Python. They are only known
  afterwards, so the reply that crosses the limit still finishes.
- **Web search and Python** count once per reply, however many times that reply uses them. A reply
  can search the web at most 6 times.
- **Pages** are real pages in PDF and Word files, 1 per image, and 3,000 characters in plain text.
  Reindexing counts again. A retry only pays for the pages that failed.
- **Over the page limit**, a file is stored but not searchable, and it says so. Retry it next month.
- **Out of AI searches**, normal search falls back to keywords, which have no daily limit.
- **Unfinished uploads** count toward storage. They are deleted 2 hours after they were started.

## Everyone together

`LIMIT_GLOBAL_AI_TOKENS_PER_DAY` (default 20 million) caps the AI bill. When it is spent, chat,
indexing, voice and AI search pause until midnight UTC; files and keyword search keep working.

It counts tokens from chat and OCR. Things billed another way count as a rough equivalent: 50,000
per web search, 150,000 per Python session, 20,000 per voice clip. Embeddings and related-search
suggestions are not counted, as they cost far less. What 20 million tokens cost depends on your
models, so check their current prices and set this to an amount you are willing to pay every day.
Set a spending limit with your AI provider as well.

## Before you open a server to the public

- Run `cargo run --example presign_size_check`. If it prints `OK`, set `SIGN_UPLOAD_SIZE=true`.
  Without it, storage accepts a file of any size on an upload link; the server deletes it afterwards
  but cannot refuse it up front.
- The per-minute limits are kept in memory, so each server process counts on its own. All other
  limits are in Postgres and hold across processes.
- On Vercel there is no hourly cleanup of unfinished uploads. They are removed when that user next
  uploads something.
- Limits are per account, and signing up is free. Sign-in through Google and GitHub makes throwaway
  accounts harder to get, not impossible. Ban abusers on the auth server; they lose access here within
  30 seconds.
