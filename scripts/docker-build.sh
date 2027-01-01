#!/usr/bin/env bash
# Build the single-container image (API + static frontend). See docs/self-hosting.md.
#
#   ./scripts/docker-build.sh                 # tag koshadrive:latest
#   ./scripts/docker-build.sh -t koshadrive:v1     # extra args go to `docker build`
#
# PUBLIC_BETTER_AUTH_URL (baked into the frontend) is read from the environment, else from .env.local / .env.
set -euo pipefail
cd "$(dirname "$0")/.."

read_env() {
  local key="$1" f
  for f in .env.local .env; do
    [[ -f "$f" ]] || continue
    local line
    line="$(grep -E "^${key}=" "$f" | tail -n1 || true)"
    if [[ -n "$line" ]]; then
      line="${line#*=}"; line="${line%\"}"; line="${line#\"}"
      printf '%s' "$line"
      return
    fi
  done
}

: "${PUBLIC_BETTER_AUTH_URL:=$(read_env PUBLIC_BETTER_AUTH_URL)}"
if [[ -z "$PUBLIC_BETTER_AUTH_URL" ]]; then
  echo "PUBLIC_BETTER_AUTH_URL is not set (env, .env.local or .env)" >&2
  exit 1
fi

DOCKER_BUILDKIT=1 docker build \
  --build-arg PUBLIC_BETTER_AUTH_URL="$PUBLIC_BETTER_AUTH_URL" \
  -t koshadrive:latest \
  "$@" \
  .
