#!/usr/bin/env bash
# Verify the real HTTPS address before deploying the persistent owner service.
set -euo pipefail
umask 077

checkout=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
if [[ ${1:-} == --subscription && $# == 1 ]]; then
    ip=10.69.69.237
    host=preview.calternal.cloud
    port=8443
    origin="https://$host:$port"
    probe=(curl -sS --noproxy '*' --resolve "$host:$port:$ip" --max-time 5)
    [[ $("${probe[@]}" --output /dev/null --write-out '%{http_code} %{http_version} %{ssl_verify_result} %{remote_ip}' "$origin/host") == "200 1.1 0 $ip" ]]
    headers=$("${probe[@]}" --fail --head "$origin/host")
    if grep -qi '^Strict-Transport-Security:' <<<"$headers"; then
        printf 'The preview sent HSTS.\n' >&2
        exit 1
    fi
    [[ $(ss -Hln "sport = :$port" | awk '$1 == "tcp" { print $5 }') == "$ip:$port" ]]
    logout=("${probe[@]}" --output /dev/null --write-out '%{http_code}'
        --header 'Content-Type: application/json' --data '{}' "$origin/v1/auth/logout")
    [[ $("${logout[@]}" --header "Origin: $origin") == 204 ]]
    [[ $("${logout[@]}" --header 'Origin: https://foreign.invalid') == 403 ]]
    cd "$checkout"
    node --input-type=module - "$origin" "$ip" <<'JS'
import assert from "node:assert/strict";
import { chromium } from "playwright";

const [origin, ip] = process.argv.slice(2);
const { hostname } = new URL(origin);
const browser = await chromium.launch({
  args: ["--no-proxy-server", `--host-resolver-rules=MAP ${hostname} ${ip}`],
});
try {
  const page = await browser.newPage();
  assert.equal((await page.goto(`${origin}/host`)).status(), 200);
  const setup = page.getByRole("heading", { name: "Set up Calternal" });
  const signIn = page.getByRole("button", { name: "Sign in with a passkey" });
  await setup.or(signIn).waitFor();
  assert.ok(await page.evaluate(() => isSecureContext));
} finally {
  await browser.close();
}
JS
    printf 'PASS verified TLS, VPN bind, Chromium secure context and exact Origin at %s\n' "$origin"
    exit
fi
if (( $# )); then
    printf 'Usage: %s [--subscription]\n' "$0" >&2
    exit 2
fi
source "$checkout/scripts/chat-preview-tls.sh"
port=24320
# Share the HTTPS deploy lock so the owner proxy cannot take over during smoke.
mkdir -p "$preview_https_root"
exec 9>"$preview_https_root/deploy.lock"
if ! flock -n 9; then
    printf 'The HTTPS preview is being deployed. Run the smoke when the TLS port is free.\n' >&2
    exit 2
fi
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
    --setenv="PATH=$PATH" \
    --setenv="CALTERNAL_WORKER_BWRAP=$(command -v bwrap)" \
    --setenv="CALTERNAL_WORKER_NODE=$(command -v node)" \
    --setenv="CALTERNAL_WORKER_SDK=$checkout/packages/plugin-sdk" \
    "$bin" preview-serve "$scratch/data" "$checkout/apps/web/dist" \
    "$checkout/plugins-v2/calternal-chat" "$checkout/plugins-v2/calternal-chat-claude-code" \
    "$port" --origin "$preview_origin"
systemd-run --user --collect --unit="$unit-proxy" --property=UMask=0077 \
    --setenv="XDG_DATA_HOME=$scratch" --setenv="XDG_CONFIG_HOME=$scratch" \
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
if [[ $(ss -Hln "sport = :$preview_tls_port" | awk '$1 == "tcp" { print $5 }') != "$preview_tls_ip:$preview_tls_port" ]]; then
    printf 'The TLS listener is not limited to the VPN address.\n' >&2
    exit 1
fi
printf 'PASS certificate, VPN-only listener, HTTP/1.1, and no HSTS at %s\n' "$preview_origin"
logout=(curl -sS --noproxy '*' --resolve "$preview_tls_resolve" --max-time 2
    --output /dev/null --write-out '%{http_code}' --header 'Content-Type: application/json'
    --data '{}' "$preview_origin/v1/auth/logout")
if [[ $("${logout[@]}" --header "Origin: $preview_origin") != 204 ||
      $("${logout[@]}" --header 'Origin: https://foreign.invalid') != 403 ]]; then
    printf 'Expected logout to accept the preview origin and refuse a different Origin.\n' >&2
    exit 1
fi
printf 'PASS a different Origin received HTTP 403\n'
node "$checkout/apps/web/e2e/host-preview-https.mjs" "$preview_origin" "$preview_tls_ip" \
    <"$scratch/data/first-owner-code"
