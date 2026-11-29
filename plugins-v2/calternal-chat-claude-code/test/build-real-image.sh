#!/bin/sh
set -eu

repo_root=$(CDPATH= cd -- "$(dirname -- "$0")/../../.." && pwd)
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

cat >> "$context/Containerfile" <<'CONTAINER'

RUN package=$(node -p 'require("/opt/calternal-provider/dist/runtime.json").source') \
    && npm install --global --no-audit --no-fund --registry=https://registry.npmjs.org "$package" \
    && claude --version \
    && npm cache clean --force
CONTAINER

printf '{"auths":{}}\n' > "$context/auth.json"
podman build --authfile "$context/auth.json" --build-arg "BASE_IMAGE=$base" -t "$image" "$context"
podman image inspect --format '{{.Id}}' "$image"
