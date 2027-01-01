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
user's documents, search the web, and run Python. Messages are saved on the
server as they are written, so a reply survives a closed tab and another tab can follow it.

### Python runs in the browser

The server never runs the model's code. It announces a `python` call on the stream; the page runs it and
posts the output and charts to `POST /api/chats/{id}/tool-results`, where the waiting reply picks them
up. Python is [Pyodide](https://pyodide.org) with numpy, pandas, scipy, sympy and matplotlib. It is
downloaded on first use (about 5 MB, 18 MB with charts) and then cached by the browser.

That code is written by a model that reads documents and web pages, so it is treated as hostile. It
runs in an iframe with `sandbox="allow-scripts"` (`frontend/static/python-sandbox.html`): no origin, so
no cookies, storage or API access, and a content policy that only allows the Pyodide files. Code is
stopped after 60 seconds. If the tab is closed meanwhile, the reply goes on without Python.

## Who can see what

Sign-in is a separate, self-hosted Better Auth server. This app keeps no users, passwords or sessions.
`require_user` in `src/auth.rs` forwards the session cookie to that server's `get-session`, caches a
valid answer for 30 seconds, and refuses writes that come from another site. Every query is filtered
by the user id it returns. See [Sign-in](self-hosting.md#sign-in).

Document text, scanned page
images, voice clips and short search terms go to OpenRouter, which passes them to the model providers.
