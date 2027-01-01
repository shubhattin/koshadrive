# Koshadrive

A document drive with search and a cited AI assistant. Rust (axum) API in `src/`, SvelteKit app in
`frontend/`. See `docs/architecture.md` for the map. This is a public, open-source product: no
secrets, personal hostnames or private details in the repo.

## frontend/ (SvelteKit)

- Always use Bun as the package manager, and `bunx` instead of `npx`.
- Use shadcn components. Add missing ones with `bunx shadcn-svelte@latest add <component>`.
- `/` is the public landing page. It is prerendered and must not load Clerk. Signed-in pages live in
  `src/routes/(app)/`.
- The landing page describes real behavior. When a feature, a limit default or where data is sent
  changes, update `src/routes/+page.svelte` and `src/lib/site.ts`.

## API sync between server and client

- After changing an axum route, regenerate the OpenAPI schema and TypeScript client: run
  `./scripts/sync-api.sh` in the repo root.

## Database schema

- Change `schema/schema.ts` first and generate the SQL migration into `schema/migrations`.
- Then write the matching SeaORM entity (`src/entities`) and migration (`migration/src`) from that
  SQL.

## Limits

- Anything that costs money per call must go through `src/utils/usage.rs`: `require_ai_budget`, then
  `try_consume` before the work, `refund` if it fails, and `add_*_tokens` for tokens used.
- New limits go in `src/utils/limits.rs`, `.env.example` and `docs/limits.md`.

## Checks

- `cargo test --workspace`, `bun run check`, `bun run lint`.
- `tests/limits_db.rs` needs `TEST_DATABASE_URL` (a throwaway Postgres) and skips itself without it.
