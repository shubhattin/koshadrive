# Development

You need Rust (the version in `rust-toolchain.toml`), [Bun](https://bun.sh), and Postgres with
`pgvector`. Copy `.env.example` to `.env.local` and `frontend/.env.example` to
`frontend/.env.local`, and fill them in.

Sign-in needs a [Better Auth](https://better-auth.com) server running at `PUBLIC_BETTER_AUTH_URL`
(`http://localhost:5199` in the example files). Start it first, and open the app on
`http://localhost:5173`, not `127.0.0.1`. See [Sign-in](self-hosting.md#sign-in) for how the two work together.

```bash
bun install
cargo run -p migration -- up
bun run dev:api   # API on :5778, restarts on changes (needs `cargo install cargo-watch`)
bun run dev       # web app, proxies /api to it
```

## Checks

```bash
cargo test --workspace
bun run check     # regenerates the API client, then type-checks
bun run lint
```

The limit tests need a throwaway Postgres, and skip themselves without one:

```bash
TEST_DATABASE_URL=postgres://localhost/koshadrive_test cargo test --test limits_db
```

Set `TEST_S3_ENDPOINT`, `TEST_S3_KEY` and `TEST_S3_SECRET` (an S3 server with a bucket `test`) to
run the upload tests too. Never point either at real data.

## Environment

| Variable | Used by |
|----------|---------|
| `PG_DATABASE_URL` | **`koshadrive`** binaries (`main`, `api`), **`db_*` examples** (default **dev** mode), and **`migrate`** (or pass **`-u`**) |
| `PG_DATABASE_URL1` | **`db_*` examples** with **`--prod`** |
| `DATABASE_SCHEMA` | Optional Postgres search path for **`cargo run -p migration`** (default `public`) |
| `LISTEN_ADDR` / `PORT` | Local `main` server |
| `PUBLIC_BETTER_AUTH_URL` | **Required.** Better Auth server: session checks in the API, sign-in in the frontend (build time) |
| `S3_BUCKET` / `S3_ENDPOINT_URL` | **Required.** R2 bucket + S3 API endpoint |
| `AWS_REGION` | R2 region (default `auto`) |
| `AWS_ACCESS_KEY_ID` / `AWS_SECRET_ACCESS_KEY` | **Required.** R2 credentials |
| `MAX_UPLOAD_BYTES` | Max single-file upload (default 52428800 = 50 MiB) |
| `LIMIT_*`, `UNLIMITED_USER_IDS`, `SIGN_UPLOAD_SIZE` | Usage limits, see [limits.md](limits.md) |
| `OPENAI_API_KEY` | Embeddings + hybrid search + `web_search` + unprefixed OpenAI chat ids (files serve without it; search degrades to FTS) |
| `OPENROUTER_API_KEY` | Default OpenRouter chat model + query expansion + voice input (chat/voice unavailable and no related matches without it) |
| `EMBEDDING_MODEL` | Embedding model id (default `text-embedding-3-large`, stored 1536 dims) |
| `CHAT_MODEL` | Chat model for the RAG assistant (default `gpt-6-luna`; prefixed OpenRouter ids use `OPENROUTER_API_KEY`, unprefixed OpenAI ids use `OPENAI_API_KEY`) |
| `WEB_SEARCH_MODEL` | Model for the `web_search` grounding call (default `gpt-6-luna`) |

## Build & run (Rust)

```bash
cargo check --workspace --all-targets
cargo build --release    # prod-like only when needed
cargo run --bin main
```

## SeaORM migrations

The **`migration`** crate provides the **`migrate`** binary. Set **`PG_DATABASE_URL`**, or pass **`-u`** / **`--database-url`**.

```bash
# Apply pending migrations
cargo run -p migration -- up

# Show status
cargo run -p migration -- status

# Roll back last migration
cargo run -p migration -- down -n 1

# Fresh database (destructive)
cargo run -p migration -- fresh
```

The initial migration mirrors `schema/schema.ts` via the drizzle-generated
`schema/migrations/0000_initial_nanoid.sql` (camelCase columns such as
`s3Key`, `createdAt`). Folder/file PKs are **nanoid** `text` IDs generated
in the app (`koshadrive::utils::id::new_id()`), not UUID / `gen_random_uuid()`.

### `sea-orm-cli` scaffolding (optional)

Install once, then scaffold new migrations from the **`migration`** crate directory:

```bash
cargo install sea-orm-cli
cd migration
sea-orm-cli migrate generate descriptive_name_here
```

Edit the generated `m*_*.rs` and register it inside `migration/src/lib.rs`.

## JSON export / import (dev tooling)

Outputs land under **`./export_out/`** at the Rust project root (**gitignored**; **`db_import`** creates the directory if absent).

| Mode | Flag (default **dev**) | JSON file | DB URL var |
|------|------------------------|-----------|------------|
| **dev** | `--dev` or omit | **`db_data.json`** | **`PG_DATABASE_URL`** |
| **prod** | **`--prod`** | **`db_data_prod.json`** | **`PG_DATABASE_URL1`** |

Pass flags **after** `--` with `cargo run`:

```bash
cargo run --example db_export
cargo run --example db_export -- --prod

cargo run --example db_import
cargo run --example db_import -- --prod
```

Set `KOSHADRIVE_DB_SKIP_CONFIRM=1` to bypass the interactive yes/no prompt.
