#!/usr/bin/env bash
# Same workflow as the Dockerfile, without Docker (native target):
#   1. regenerate the OpenAPI client
#   2. build the frontend as a static bundle  → frontend/build
#   3. build the axum binary with SERVE_STATIC=true → target/release/main
# Run it with:  STATIC_DIR=frontend/build ./target/release/main
set -euo pipefail
cd "$(dirname "$0")/.."

export SERVE_STATIC=true

./scripts/sync-api.sh --release
(cd frontend && bunx svelte-kit sync && bunx vite build)
cargo build --release --bin main

echo
echo "Built. Run:  STATIC_DIR=frontend/build ./target/release/main   (http://localhost:5778)"
