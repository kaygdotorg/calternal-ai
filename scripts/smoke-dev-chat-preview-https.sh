#!/usr/bin/env bash
# Verify the real HTTPS address before deploying the persistent owner service.
set -euo pipefail
umask 077

checkout=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
source "$checkout/scripts/chat-preview-tls.sh"
port=24320
for listener in "$port" "$preview_tls_port"; do
    if [[ -n $(ss -Hln "sport = :$listener") ]]; then
        printf 'HTTPS smoke requires free port %s.\n' "$listener" >&2
        exit 2
    fi
done

bin="${CARGO_TARGET_DIR:-$checkout/target}/debug/calternal-host"
if [[ ! -x $bin || ! -f $checkout/apps/web/dist/index.html ]]; then
    printf 'Build the host and web assets before running the HTTPS smoke.\n' >&2
    exit 2
fi
scratch=$(mktemp -d "$checkout/.preview-https-smoke.XXXXXXXX")
unit="calternal-preview-https-smoke-${scratch##*.}"
cleanup() {
    systemctl --user stop "$unit-proxy.service" "$unit-host.service" 2>/dev/null || true
    rm -rf -- "$scratch"
}
trap cleanup EXIT
mkdir "$scratch/data"
preview_caddyfile "$port" >"$scratch/Caddyfile"

systemd-run --user --collect --unit="$unit-host" --property=UMask=0077 \
    --setenv="CALTERNAL_WORKER_BWRAP=$(command -v bwrap)" \
    --setenv="CALTERNAL_WORKER_NODE=$(command -v node)" \
    --setenv="CALTERNAL_WORKER_SDK=$checkout/packages/plugin-sdk" \
    "$bin" preview-serve "$scratch/data" "$checkout/apps/web/dist" \
    "$checkout/plugins-v2/calternal-chat" "$checkout/plugins-v2/calternal-chat-claude-code" \
    "$port" --origin "$preview_origin"
systemd-run --user --collect --unit="$unit-proxy" --property=UMask=0077 \
    "$(command -v caddy)" run --config "$scratch/Caddyfile" --adapter caddyfile

# Pin the route on this VM. Curl and Chromium still verify the real TLS name.
probe=(curl -fsS --noproxy '*' --resolve "$preview_tls_resolve" --max-time 2)
for _ in {1..40}; do
    if [[ -s $scratch/data/first-owner-code ]] &&
        status=$("${probe[@]}" \
            --output /dev/null --write-out '%{http_version} %{ssl_verify_result} %{remote_ip}' \
            "$preview_origin/host"); then
        break
    fi
    sleep 1
done
if [[ ${status:-} != "1.1 0 $preview_tls_ip" ]]; then
    printf 'Expected HTTP/1.1 and verified TLS at %s (%s).\n' "$preview_origin" "$preview_tls_ip" >&2
    journalctl --user -u "$unit-host" -u "$unit-proxy" -n 30 --no-pager
    exit 1
fi
headers=$("${probe[@]}" --head "$preview_origin/host")
if grep -qi '^Strict-Transport-Security:' <<<"$headers"; then
    printf 'The preview sent HSTS.\n' >&2
    exit 1
fi
if [[ $(ss -Hln "sport = :$preview_tls_port" | awk '{ print $5 }') != "$preview_tls_ip:$preview_tls_port" ]]; then
    printf 'The TLS listener is not limited to the VPN address.\n' >&2
    exit 1
fi
printf 'PASS certificate, VPN-only listener, HTTP/1.1, and no HSTS at %s\n' "$preview_origin"
node "$checkout/apps/web/e2e/host-preview-https.mjs" "$preview_origin" "$preview_tls_ip" \
    <"$scratch/data/first-owner-code"
