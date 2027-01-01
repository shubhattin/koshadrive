# <img src="frontend/src/lib/assets/favicon.svg" width="32" align="center" alt=""> Koshadrive

A document drive you can ask questions. Koshadrive stores your files, makes every page searchable,
scans included, and answers with a link to the passage it used.

*Kosha* (कोश) is Sanskrit for a treasury.

- **Search by meaning or by exact words**, in one box
- **OCR** for scanned PDFs and photos
- **Chat with sources:** each citation opens the document at that page, with the passage marked
- **Python, charts and diagrams** in replies, and live web search with links
- **Scoped chats** that only read one folder or a few files
- **Voice input**
- **Fair-use limits** per user and a daily AI budget for the whole server, so you can open it to
  others

## Run it

You need Rust, [Bun](https://bun.sh), Postgres with `pgvector`, an S3-compatible bucket, a
[Better Auth](https://better-auth.com) server for sign-in, and an OpenRouter key.

```bash
cp .env.example .env.local     # fill it in
cp frontend/.env.example frontend/.env.local
bun install
cargo run -p migration -- up   # create the tables
bun run dev:api                # API; needs cargo-watch
bun run dev                    # web app, in a second terminal
```

To run it for other people, see [Self-hosting](docs/self-hosting.md): it ships as one Docker
container.

## How it is built

| Part | What we use |
| --- | --- |
| API | Rust, [axum](https://github.com/tokio-rs/axum), SeaORM |
| Web app | SvelteKit (Svelte 5), Tailwind CSS, shadcn-svelte |
| Sign-in | Our own self-hosted [Better Auth](https://better-auth.com) server |
| Database and search | Postgres: full-text search and `pgvector` |
| Files | S3-compatible storage, such as Cloudflare R2 |
| AI models | [OpenRouter](https://openrouter.ai) for everything: chat, OCR, search vectors, web search, voice |
| Python in chat | Runs in the user's own browser with [Pyodide](https://pyodide.org) |

**Sign-in is self-hosted.** Koshadrive relies on a Better Auth instance we run ourselves instead of a
paid sign-in service. It is a separate server that our other apps share, so one account works
everywhere. People sign in with Google or GitHub there, it sets a session cookie for the parent
domain, and Koshadrive's API asks it who each cookie belongs to. Koshadrive itself stores no
passwords and no user table, only the user id next to each file. To run your own copy, point
`PUBLIC_BETTER_AUTH_URL` at any Better Auth server; see
[what it needs](docs/self-hosting.md#sign-in).

## Docs

- [Self-hosting](docs/self-hosting.md)
- [Limits](docs/limits.md): what each user gets, and how to change it
- [Development](docs/development.md)
- [Architecture](docs/architecture.md)

## License

[AGPL-3.0](LICENSE). You can use, change and host it. If you host a changed version for others, you
have to offer them your source.
