<p align="center">
  <img src="frontend/src/lib/assets/favicon.svg" width="64" height="64" alt="Koshadrive mark" />
</p>

<h1 align="center">Koshadrive</h1>

<p align="center">
  <strong>A free, open-source document drive you can ask questions.</strong><br />
  Store your files, search every page by meaning or exact words, and jump straight to the cited passage.
</p>

<p align="center">
  <a href="https://drive.shubhattin.in"><strong>Try Koshadrive at drive.shubhattin.in</strong></a>
  &nbsp;&middot;&nbsp;
  <a href="docs/self-hosting.md">Self-hosting</a>
  &nbsp;&middot;&nbsp;
  <a href="docs/architecture.md">Architecture</a>
  &nbsp;&middot;&nbsp;
  <a href="LICENSE">AGPL-3.0</a>
</p>

<p align="center">
  <img
    src="docs/images/demo.png"
    alt="Koshadrive answering a question about a lease PDF with numbered citations and the matching clause highlighted on page 7"
    width="860"
  />
</p>

*Kosha* (कोश) is Sanskrit for a treasury.

## What it does

- **Store and organize your files:** Upload PDF, Word (`.docx`), plain text, and images, organized in folders with rename, move, and preview. Any other file type can also be stored and downloaded, though it is not searched.
- **OCR on upload:** Scanned PDFs, receipts, and photographed pages are read with OCR automatically so they search like any other document.
- **Hybrid search:** Search by meaning and by exact words in one box. Short queries also pull in related terms, so searching `japan` finds a page that only says Tokyo.
- **Cited answers you can check:** Chat answers from your files with numbered citations. Clicking a citation opens the document at that page with the passage highlighted.
- **Python, charts, diagrams, and math:** For arithmetic and plots, Python runs privately in your own browser with Pyodide instead of guessing. Replies also render Mermaid diagrams and formatted math.
- **Live web search:** Look up current facts with linked sources, kept separate from what came from your own documents.
- **Folder-scoped chats:** Limit a conversation to one folder or chosen files so unrelated projects never mix.
- **Voice input:** Record questions out loud in English, Hindi, or a mix of both.
- **Google and GitHub sign-in:** Sign in through our own self-hosted Better Auth server, with no separate password to manage.

---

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

## Docs

- [Self-hosting](docs/self-hosting.md)
- [Limits](docs/limits.md): what each user gets, and how to change it
- [Development](docs/development.md)
- [Architecture](docs/architecture.md)

## License

[AGPL-3.0](LICENSE). You can use, change, and host it. If you host a changed version for others, you
have to offer them your source.

> Koshadrive started as a project built for internal use. Now it is out here for everyone.
