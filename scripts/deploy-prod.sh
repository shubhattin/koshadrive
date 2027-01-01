#!/usr/bin/env bash
# Deploy to a small server over SSH (see docs/self-hosting.md → "Deploy over SSH").
#
#   ./scripts/deploy-prod.sh            # env + build + ship + restart
#   ./scripts/deploy-prod.sh --env-only # only refresh the server env + restart
#
# 1. Pull the Vercel *production* env, drop Vercel/Turbo system vars.
#    Sensitive vars Vercel won't return ("[SENSITIVE]") keep the server's
#    current value, else fall back to .env.local.
# 2. Build koshadrive:prod locally (a small server can't compile Rust).
# 3. Copy the image over SSH (docker save | docker load), no registry.
# 4. Restart the container on 127.0.0.1:$DEPLOY_PORT, --restart unless-stopped.
#    Put a tunnel or reverse proxy in front of it.
#
# Settings (env or .env.local):
#   DEPLOY_HOST   SSH target, e.g. root@203.0.113.7 (required)
#   DEPLOY_PORT   port on the server (default 5778)
set -euo pipefail
cd "$(dirname "$0")/.."

ENV_ONLY=0
[[ "${1:-}" == "--env-only" ]] && ENV_ONLY=1

IMAGE=koshadrive:prod
CONTAINER=koshadrive
REMOTE_ENV=/etc/koshadrive/koshadrive.env

local_env() { # value of KEY in .env.local, unquoted
  [[ -f .env.local ]] || return 0
  grep -E "^$1=" .env.local | tail -n1 | cut -d= -f2- | sed -E 's/^"(.*)"$/\1/'
}

HOST="${DEPLOY_HOST:-$(local_env DEPLOY_HOST)}"
[[ -n "$HOST" ]] || { echo "DEPLOY_HOST (SSH target, e.g. root@203.0.113.7) is not set" >&2; exit 1; }
PORT="${DEPLOY_PORT:-$(local_env DEPLOY_PORT)}"
PORT="${PORT:-5778}"
SSH=(ssh -o BatchMode=yes -o ConnectTimeout=15 "$HOST")

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
chmod 700 "$tmp"

echo "==> Pulling Vercel production env"
vercel env pull --environment=production --yes "$tmp/vercel.env" >/dev/null
"${SSH[@]}" "cat $REMOTE_ENV 2>/dev/null || true" >"$tmp/current.env"

remote_env() { grep -E "^$1=" "$tmp/current.env" | tail -n1 | cut -d= -f2- || true; }

: >"$tmp/prod.env"
while IFS= read -r line; do
  [[ "$line" =~ ^([A-Z0-9_]+)=(.*)$ ]] || continue
  key="${BASH_REMATCH[1]}"
  val="${BASH_REMATCH[2]}"
  # Vercel / Turbo / Nx system vars are injected by Vercel; not ours.
  [[ "$key" == VERCEL || "$key" =~ ^(VERCEL|TURBO|NX)_ ]] && continue
  val="${val#\"}"; val="${val%\"}" # docker --env-file keeps quotes literally
  if [[ "$val" == "[SENSITIVE]" ]]; then
    val="$(remote_env "$key")"
    [[ -n "$val" ]] || val="$(local_env "$key")"
    if [[ -z "$val" ]]; then
      echo "warning: $key is sensitive in Vercel and not on the server or in .env.local; leaving it out" >&2
      continue
    fi
  fi
  printf '%s=%s\n' "$key" "$val" >>"$tmp/prod.env"
done <"$tmp/vercel.env"
echo "    vars: $(cut -d= -f1 "$tmp/prod.env" | tr '\n' ' ')"

if [[ "$ENV_ONLY" -eq 0 ]]; then
  echo "==> Building $IMAGE"
  PUBLIC_CLERK_PUBLISHABLE_KEY="$(grep -E '^PUBLIC_CLERK_PUBLISHABLE_KEY=' "$tmp/prod.env" | cut -d= -f2-)" \
    ./scripts/docker-build.sh -t "$IMAGE" --quiet >/dev/null

  echo "==> Shipping image to $HOST"
  # Keep the running image as koshadrive:prev for a quick manual rollback.
  "${SSH[@]}" "docker image inspect $IMAGE >/dev/null 2>&1 && docker tag $IMAGE koshadrive:prev || true"
  docker save "$IMAGE" | gzip -1 | "${SSH[@]}" 'gunzip | docker load -q'
fi

echo "==> Writing $REMOTE_ENV"
"${SSH[@]}" "install -d -m 700 $(dirname $REMOTE_ENV) && umask 077 && cat > $REMOTE_ENV" <"$tmp/prod.env"

echo "==> Restarting container"
"${SSH[@]}" bash -s <<EOF
set -e
docker rm -f $CONTAINER >/dev/null 2>&1 || true
docker run -d --name $CONTAINER \
  --restart unless-stopped \
  -p 127.0.0.1:$PORT:5778 \
  --env-file $REMOTE_ENV \
  --log-opt max-size=10m --log-opt max-file=3 \
  $IMAGE >/dev/null
for i in \$(seq 30); do
  code=\$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:$PORT/ || true)
  [ "\$code" = 200 ] && break
  sleep 1
done
if [ "\$code" != 200 ]; then
  echo "container did not become healthy (last status: \$code)" >&2
  docker logs --tail 30 $CONTAINER >&2
  exit 1
fi
docker image prune -f >/dev/null
echo "    up: http://127.0.0.1:$PORT → 200"
EOF

echo "==> Done."
