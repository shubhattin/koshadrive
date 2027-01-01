# syntax=docker/dockerfile:1
#
# Single-container build: axum API + static SvelteKit frontend, on Alpine.
# See docs/self-hosting.md for the workflow, env vars and how to run it.
#
#   stage 1  api      rust:alpine  → static musl binary (SERVE_STATIC=true) + OpenAPI schema
#   stage 2  web      bun:alpine   → frontend/build (adapter-static, SERVE_STATIC=true)
#   stage 3  runtime  alpine       → /app/koshadrive + /app/public   (only this stage ships)

ARG RUST_VERSION=1.94
ARG BUN_VERSION=1.4
ARG ALPINE_VERSION=3.22

# ---------- 1. Rust API (musl) ----------
FROM rust:${RUST_VERSION}-alpine AS api
# musl-dev: libc headers; openssl-*: reqwest's default native-tls (via aisdk), linked statically.
RUN apk add --no-cache musl-dev pkgconf openssl-dev openssl-libs-static
WORKDIR /src
# rust-toolchain.toml is intentionally not copied: the image already pins RUST_VERSION.
COPY Cargo.toml Cargo.lock build.rs ./
COPY migration ./migration
COPY src ./src
COPY api ./api
ENV SERVE_STATIC=true \
    OPENSSL_STATIC=1
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --bin main --bin gen-openapi \
 && cp target/release/main /usr/local/bin/koshadrive \
 && ./target/release/gen-openapi

# ---------- 2. Static frontend ----------
FROM oven/bun:${BUN_VERSION}-alpine AS web
WORKDIR /src
COPY package.json bun.lock ./
COPY frontend/package.json frontend/
COPY schema/package.json schema/
RUN --mount=type=cache,target=/root/.bun/install/cache \
    bun install --frozen-lockfile --ignore-scripts
COPY frontend ./frontend
COPY --from=api /src/frontend/openapi/schema.json frontend/openapi/schema.json
# Baked into the bundle at build time ($env/static/public) — public values, not secrets.
ARG PUBLIC_CLERK_PUBLISHABLE_KEY
ARG PUBLIC_CLERK_SIGN_UP_URL=""
ENV SERVE_STATIC=true \
    PUBLIC_CLERK_PUBLISHABLE_KEY=${PUBLIC_CLERK_PUBLISHABLE_KEY} \
    PUBLIC_CLERK_SIGN_UP_URL=${PUBLIC_CLERK_SIGN_UP_URL}
RUN test -n "$PUBLIC_CLERK_PUBLISHABLE_KEY" || { echo "missing --build-arg PUBLIC_CLERK_PUBLISHABLE_KEY" >&2; exit 1; }
WORKDIR /src/frontend
RUN bun run openapi-ts && bunx svelte-kit sync && bunx vite build

# ---------- 3. Runtime ----------
FROM alpine:${ALPINE_VERSION} AS runtime
# ca-certificates: TLS to Postgres / R2 / OpenAI / Clerk.
RUN apk add --no-cache ca-certificates \
 && adduser -D -H -u 10001 app
WORKDIR /app
COPY --from=api /usr/local/bin/koshadrive /app/koshadrive
COPY --from=web /src/frontend/build /app/public
ENV LISTEN_ADDR=0.0.0.0 \
    PORT=5778 \
    STATIC_DIR=/app/public
EXPOSE 5778
USER app
CMD ["/app/koshadrive"]
