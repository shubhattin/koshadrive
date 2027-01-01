# Koshadrive

A document drive with search and a cited AI assistant. Rust (axum) API in `src/`, SvelteKit app in
`frontend/`. See `docs/architecture.md` for the map. This is a public, open-source product: no
secrets, personal hostnames or private details in the repo.

## frontend/ (SvelteKit)

- Always use Bun as the package manager, and `bunx` instead of `npx`.
- Use shadcn components. Add missing ones with `bunx shadcn-svelte@latest add <component>`.
- `/` is the public landing page. It is prerendered and must not load the auth client. Signed-in pages live in
  `src/routes/(app)/`.
- The landing page describes real behavior. When a feature or where data is sent changes, update
  `src/routes/+page.svelte`. Limits are shown in the app only, not on the landing page.

## API sync between server and client

- After changing an axum route, regenerate the OpenAPI schema and TypeScript client: run
  `./scripts/sync-api.sh` in the repo root.

## Database schema

- Change `schema/schema.ts` first and generate the SQL migration into `schema/migrations`.
- Then write the matching SeaORM entity (`src/entities`) and migration (`migration/src`) from that
  SQL.

## Sign-in

- Users and sessions live on a separate, self-hosted Better Auth server (`PUBLIC_BETTER_AUTH_URL`).
  There are no user or session tables here.
- The API checks the session cookie with that server (`src/auth.rs`, `require_user`) and refuses
  cross-site writes. Every new route goes behind it, and every query is scoped by `auth.user_id()`.
- In the frontend, read who is signed in from `$lib/session.svelte`. API calls need no token.
- Locally, open everything on `localhost`, never `127.0.0.1`, or the cookie is not shared.

## Limits

- Anything that costs money per call must go through `src/utils/usage.rs`: `require_ai_budget`, then
  `try_consume` before the work, `refund` if it fails, and `add_*_tokens` for tokens used.
- New limits go in `src/utils/limits.rs`, `.env.example` and `docs/limits.md`.

## AI

- OpenRouter is the only AI provider. Don't add another key or call a provider directly.
- `python` runs in the browser, isolated (`frontend/static/python-sandbox.html`). Never give that iframe
  `allow-same-origin`, and never widen its content policy.

## Checks

- `cargo test --workspace`, `bun run check`, `bun run lint`.
- `tests/limits_db.rs` needs `TEST_DATABASE_URL` (a throwaway Postgres) and skips itself without it.
