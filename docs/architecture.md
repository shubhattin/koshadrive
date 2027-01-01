# Architecture

One Rust server (axum) and one SvelteKit app. In Docker the server also serves the built frontend;
on Vercel the two are deployed side by side.

| Path | What |
| --- | --- |
| `src/routes/` | HTTP handlers: files, folders, search, chat, voice, usage |
| `src/auth.rs` | Who is calling: session check against the Better Auth server |
| `src/utils/ingest.rs` | Turns an upload into searchable chunks |
| `src/utils/limits.rs`, `usage.rs`, `rate_limit.rs` | Limits, counters, per-minute limiter |
| `src/entities/`, `migration/` | SeaORM entities and migrations |
| `schema/` | The source of truth for the database schema (Drizzle) |
| `frontend/src/routes/+page.svelte` | Landing page, built to static HTML |
| `frontend/src/routes/(app)/` | Signed-in pages: `/drive`, `/view`, `/login` |

## Upload and indexing

1. The browser asks for an upload link. The server checks the storage quota and adds a file row.
2. The browser sends the file straight to the bucket, then confirms.
3. The server compares the stored size with the declared one and queues indexing.
4. Indexing counts the pages, charges them to the monthly limit, and extracts the text. Pages
   without usable text go through OCR.
5. Text is cut into chunks, embedded, and written to Postgres with a full-text vector.

## Search

Hybrid search runs full-text and vector search together and merges the rankings. For short queries
a second request asks a small model for related terms and looks those up by keyword.

## Chat

The server runs the agent loop itself and streams it over SSE. The model can search and read the
user's documents, search the web, and run Python in OpenAI's sandbox. Messages are saved on the
server as they are written, so a reply survives a closed tab and another tab can follow it.

## Who can see what

Sign-in is a separate, self-hosted Better Auth server. This app keeps no users, passwords or sessions.
`require_user` in `src/auth.rs` forwards the session cookie to that server's `get-session`, caches a
valid answer for 30 seconds, and refuses writes that come from another site. Every query is filtered
by the user id it returns. See [Sign-in](self-hosting.md#sign-in).

Document text and scanned
page images go to OpenAI. Voice clips and short search terms go to OpenRouter.
