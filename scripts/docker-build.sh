#!/usr/bin/env bash
# Build the single-container image (API + static frontend). See docs/self-hosting.md.
#
#   ./scripts/docker-build.sh                 # tag koshadrive:latest
#   ./scripts/docker-build.sh -t koshadrive:v1     # extra args go to `docker build`
#
# PUBLIC_CLERK_PUBLISHABLE_KEY (+ optional PUBLIC_CLERK_SIGN_UP_URL) is read
# from the environment, else from .env.local / .env.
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

: "${PUBLIC_CLERK_PUBLISHABLE_KEY:=$(read_env PUBLIC_CLERK_PUBLISHABLE_KEY)}"
: "${PUBLIC_CLERK_SIGN_UP_URL:=$(read_env PUBLIC_CLERK_SIGN_UP_URL)}"
if [[ -z "$PUBLIC_CLERK_PUBLISHABLE_KEY" ]]; then
  echo "PUBLIC_CLERK_PUBLISHABLE_KEY is not set (env, .env.local or .env)" >&2
  exit 1
fi

DOCKER_BUILDKIT=1 docker build \
  --build-arg PUBLIC_CLERK_PUBLISHABLE_KEY="$PUBLIC_CLERK_PUBLISHABLE_KEY" \
  --build-arg PUBLIC_CLERK_SIGN_UP_URL="$PUBLIC_CLERK_SIGN_UP_URL" \
  -t koshadrive:latest \
  "$@" \
  .
