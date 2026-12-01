#!/bin/sh
set -eu

repo_root=$(CDPATH= cd -- "$(dirname -- "$0")/../../.." && pwd)
cache_claude=false
if [ "${1:-}" = "--cache-claude" ]; then
  cache_claude=true
  shift
fi
if [ "$#" -gt 1 ]; then
  echo "Usage: $0 [--cache-claude] [image-tag]" >&2
  exit 2
fi
image=${1:-localhost/calternal-chat-claude-code-real:preview}
adapter="$repo_root/plugins/calternal-claude-code"
base=docker.io/library/node:22-bookworm-slim@sha256:47725aca53d3295ec2d3be8f62726599b3033cc262edc2c7e429909b3ac599fc

if [ ! -f "$adapter/dist/main.js" ]; then
  echo "Build the adapter first with npm run build:plugins (on the dev VM)." >&2
  exit 1
fi

context=$(mktemp -d)
trap 'rm -rf "$context"' EXIT
trap 'exit 1' HUP INT TERM

mkdir -p "$context/plugins/calternal-claude-code"
cp -R "$adapter/dist" "$adapter/bin" "$context/plugins/calternal-claude-code/"
cp "$adapter/Containerfile" "$context/Containerfile"

if "$cache_claude"; then
  cat >> "$context/Containerfile" <<'CACHE'

RUN npm_config_cache=/tmp/calternal-npm-cache /opt/calternal-provider/bin/install-claude /opt/calternal-claude-cache \
    && rm -rf /tmp/calternal-npm-cache \
    && /opt/calternal-claude-cache/node_modules/.bin/claude --version
ENV PATH="/opt/calternal-claude-cache/node_modules/.bin:${PATH}"
CACHE
fi

printf '{"auths":{}}\n' > "$context/auth.json"
podman build --authfile "$context/auth.json" --build-arg "BASE_IMAGE=$base" -t "$image" "$context"
podman image inspect --format '{{.Id}}' "$image"
