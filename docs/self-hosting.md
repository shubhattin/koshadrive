# Self-hosting

What you need:

- Postgres with the `pgvector` extension
- an S3-compatible bucket (written for Cloudflare R2), with CORS that allows `PUT` from your site
- a [Better Auth](https://better-auth.com) server for sign-in (see [Sign-in](#sign-in))
- an OpenAI API key for indexing, search by meaning and chat, and an OpenRouter key for voice input
  and related searches. Without them it still stores files and searches by keyword.

Copy `.env.example` to `.env.local`, fill it in, and create the tables with
`cargo run -p migration -- up`. Read [limits.md](limits.md) before you let other people in.

Koshadrive is licensed under the AGPL: if you run a modified version for others, offer them its
source. The landing page links to `SOURCE_URL` in `frontend/src/lib/site.ts`, so point that at your
fork.

## Sign-in

Koshadrive has no accounts of its own. A Better Auth server, which you host separately, signs people
in and keeps the sessions. Set its address as `PUBLIC_BETTER_AUTH_URL`, in the API's environment and
when the frontend is built.

| | Auth server | Koshadrive |
| --- | --- | --- |
| Local | `http://localhost:5199` | `http://localhost:5173` |
| Production | `https://auth.example.com` | `https://drive.example.com` |

How a request is checked:

1. The browser signs in with Google or GitHub on the auth server, which sets a session cookie for
   the parent domain (`.example.com`).
2. The browser sends that cookie to Koshadrive's API as well.
3. The API passes the cookie to `GET {auth server}/api/auth/get-session` and gets the user back. A
   valid answer is kept in memory for 30 seconds.

What the auth server needs:

- **The same parent domain.** With the auth server on `auth.example.com`, Koshadrive has to run on
  `something.example.com`. On an unrelated domain the cookie never arrives, and sign-in loops.
- **Google and GitHub** as social providers. A button for one you leave out shows an error.
- **Shared cookies and a trusted origin** in the Better Auth config:

  ```ts
  betterAuth({
    socialProviders: { google: { /* … */ }, github: { /* … */ } },
    trustedOrigins: ['https://drive.example.com'],
    advanced: {
      crossSubDomainCookies: { enabled: true, domain: '.example.com' },
    },
  });
  ```

- **CORS** on `/api/auth/*` that allows Koshadrive's origin with credentials.

Locally, cookies are shared between ports of `localhost` without any of this. Use `localhost` in the
browser and in the variable, not `127.0.0.1`.

Someone signed out or banned on the auth server loses access here within 30 seconds.

## Docker

The app ships as one container: the axum binary serves the API under `/api/*` and also serves the
static SvelteKit frontend for every other path. The Vercel setup (`vercel.json`, `api/vercel.rs`,
`adapter-vercel`) also works. Docker is a separate build mode, switched on by one env var.

### The `SERVE_STATIC` switch

`SERVE_STATIC=true` is read at **build time** by both halves:

| Where                         | Without it                        | With `SERVE_STATIC=true`                                                 |
| ----------------------------- | --------------------------------- | ------------------------------------------------------------------------ |
| `frontend/vite.config.ts`     | `adapter-vercel` → `.vercel/output` | `adapter-static` → `frontend/build/` (plain files, SPA shell `200.html`) |
| Rust (`build.rs` → `cfg(serve_static)`) | API only, unknown paths → JSON 404 | also serves the files in `STATIC_DIR` (see below)                    |

How the static-enabled binary answers requests (`src/static_files.rs`):

- `/api/*` → API routes. Unknown `/api/*` paths still return the JSON 404.
- An existing file (`/robots.txt`, `/_app/...`) → that file. `/_app/immutable/*` is sent with a
  1-year `immutable` cache header, and everything else with `no-cache`.
- `/` → the landing page, built to static HTML (`index.html`).
- `/drive`, `/login`, `/view` → `drive.html`, `login.html`, `view.html`.
- Anything else → `200.html` (the SPA shell, status 200), so deep links work.

`STATIC_DIR` is a **runtime** env var: the folder holding the bundle (default `./public`; the image
sets `/app/public`).

### Build the image

```sh
./scripts/docker-build.sh            # → koshadrive:latest
./scripts/docker-build.sh -t koshadrive:v1   # extra args go to `docker build`
```

The script reads `PUBLIC_BETTER_AUTH_URL` from
the environment, falling back to `.env.local` / `.env`, and passes it as a build arg. It is
compiled into the frontend bundle. It is a public value, not a secret. Here is the plain
equivalent:

```sh
docker build --build-arg PUBLIC_BETTER_AUTH_URL=https://auth.example.com -t koshadrive .
```

#### What the Dockerfile does (multi-stage)

Every stage starts from a base image, which is a small OS plus tools. Only the last stage becomes
the image you run. The build stages, with their compilers and `node_modules`, are thrown away.

1. **`api`**, from `rust:1.94-alpine`. Alpine uses musl libc, so `cargo build --release` produces a
   fully static binary. OpenSSL, pulled in through reqwest's default TLS, is linked statically from
   `openssl-libs-static`. The stage builds `main` with `SERVE_STATIC=true` and runs `gen-openapi` to
   write `frontend/openapi/schema.json`.
2. **`web`**, from `oven/bun:1.4-alpine`. It runs `bun install`, generates the TS API client from
   that schema, then runs `vite build` with `SERVE_STATIC=true`, which writes `frontend/build/`.
3. **`runtime`**, from `alpine:3.22` plus `ca-certificates` only. It contains `/app/koshadrive` (the
   binary) and `/app/public` (the bundle), runs as a non-root user and exposes port `5778`.

The Rust stage runs first only because the frontend needs the OpenAPI schema the Rust code
generates. The binary itself doesn't embed the frontend. It reads `STATIC_DIR` at startup. Cargo's
registry and `target/` are BuildKit cache mounts, so rebuilds after the first are much faster.

### Run it

Runtime config is the same env as local dev (see `.env.example`): `PG_DATABASE_URL`,
`PUBLIC_BETTER_AUTH_URL`, the S3/R2 vars, `OPENAI_API_KEY`, `OPENROUTER_API_KEY`, and so on.

```sh
docker run --rm -p 5778:5778 --env-file .env.local koshadrive:latest
# open http://localhost:5778
```

| Runtime env   | Default (in image) | Purpose                              |
| ------------- | ------------------ | ------------------------------------ |
| `PORT`        | `5778`             | listen port (change `-p` to match)   |
| `LISTEN_ADDR` | `0.0.0.0`          | bind address                         |
| `STATIC_DIR`  | `/app/public`      | static bundle folder                 |

For example, to listen on 8080 inside the container: `docker run -p 8080:8080 -e PORT=8080 ...`.

`--env-file` takes `KEY=value` lines literally, so quotes stay part of the value. If `.env.local`
quotes a value (e.g. `PG_DATABASE_URL="postgres://..."`), drop the quotes in the file you pass to
Docker:

```sh
sed -E 's/^([A-Z0-9_]+)="(.*)"$/\1=\2/' .env.local | grep -v '^#' > .env.docker
```

**Database on your own machine:** inside a container, `127.0.0.1` means the container itself. If
`PG_DATABASE_URL` points at a Postgres on the host that only listens on localhost, run with host
networking. There's no `-p` then, and the app listens on the host's port 5778 directly:

```sh
docker run --rm --network host --env-file .env.docker koshadrive:latest
```

The same goes for an auth server on `localhost`: the API calls it from inside the container.

A remote database (Neon, RDS, etc.) works with the plain `-p 5778:5778` command.

### Same workflow without Docker

```sh
./scripts/build-static.sh                     # sync API → static frontend → SERVE_STATIC cargo build
STATIC_DIR=frontend/build ./target/release/main   # http://localhost:5778
```

### Notes

- Database migrations aren't run by the container. Run `cargo run -p migration -- up` before starting a new version.
- `frontend/build/` and the generated API client are git-ignored and are rebuilt inside the image.

## Deploy over SSH

`scripts/deploy-prod.sh` builds the image on your machine and ships it to a small server, so the
server never compiles anything. A 512 MB machine with 1 GB of swap is enough.

```sh
./scripts/deploy-prod.sh             # pull env, build, ship, restart
./scripts/deploy-prod.sh --env-only  # only refresh the env and restart
```

It needs `DEPLOY_HOST` (an SSH target such as `root@203.0.113.7`) in the environment or
`.env.local`, and Docker on the server. Then it:

1. pulls the production env from Vercel with `vercel env pull` and writes it to
   `/etc/koshadrive/koshadrive.env` on the server (mode 600). Values Vercel marks *Sensitive* come
   back hidden, so the script keeps the server's current value or uses `.env.local`;
2. builds `koshadrive:prod` with the production `PUBLIC_BETTER_AUTH_URL` baked into the frontend;
3. copies the image with `docker save | ssh … docker load`, keeping the old one as
   `koshadrive:prev`;
4. starts the container on `127.0.0.1:$DEPLOY_PORT` (default 5778) with `--restart unless-stopped`
   and waits until `/` answers.

The container only listens on localhost. Put a reverse proxy (Caddy, nginx) or a Cloudflare Tunnel
in front of it for HTTPS. With a tunnel, add a public hostname of type HTTP pointing to
`localhost:5778`; no firewall port has to be open.

Useful on the server:

```sh
docker logs -f --tail 100 koshadrive
docker restart koshadrive
# back to the previous image:
docker rm -f koshadrive && docker run -d --name koshadrive --restart unless-stopped \
  -p 127.0.0.1:5778:5778 --env-file /etc/koshadrive/koshadrive.env koshadrive:prev
```
