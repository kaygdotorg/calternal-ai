#!/usr/bin/env bash
# Deploy the localhost or VPN HTTPS Chat preview on the developer VM.
set -euo pipefail
umask 077

checkout=$(cd -- "$(dirname -- "$0")/.." && pwd -P)

if [[ ${1:-} == --build-release && $# == 2 ]]; then
    release=$2
    release_name=${release##*/}
    if [[ ! $release_name =~ ^release\.[A-Za-z0-9]{8}$ ]]; then
        printf 'Expected a release.XXXXXXXX directory.\n' >&2
        exit 2
    fi
    tag="localhost/calternal-dev-chat-fake:$release_name"
    build_flag=--build
    run_image=CALTERNAL_RUN_IMAGE
    if [[ ${PREVIEW_SUBSCRIPTION_RELEASE:-0} == 1 ]]; then
        tag="localhost/calternal-chat-preview-sub-real:$release_name"
        build_flag=--build-real
        run_image=CALTERNAL_REAL_RUN_IMAGE
    fi
    printf '%s\n' "$tag" >"$release/image.tag"
    cd "$checkout"
    CALTERNAL_DEV_FAKE_IMAGE="$tag" "$checkout/scripts/dev-chat-host.sh" "$build_flag"
    if (( ${PREVIEW_SUBSCRIPTION_RELEASE:-0} )); then
        git rev-parse HEAD >"$release/commit"
    fi
    image_id=$(podman image inspect --format '{{.Id}}' "$tag")
    if [[ ! $image_id =~ ^(sha256:)?[0-9a-f]{64}$ ]]; then
        printf 'Podman did not report a full image ID.\n' >&2
        exit 1
    fi
    install -m 700 "${CARGO_TARGET_DIR:-$checkout/target}/debug/calternal-host" "$release/calternal-host"
    cp -R apps/web/dist "$release/web"
    mkdir "$release/sdk"
    cp -R packages/plugin-sdk/dist packages/plugin-sdk/package.json "$release/sdk/"
    cp -R plugins-v2/{calternal-chat,calternal-chat-claude-code,calternal-reading-list,calternal-tasks} "$release/"
    printf 'CALTERNAL_WORKER_BWRAP=%s\nCALTERNAL_WORKER_NODE=%s\n%s=%s\n' \
        "$(command -v bwrap)" "$(command -v node)" "$run_image" "$image_id" >"$release/runtime.env"
    if [[ ${PREVIEW_HTTPS_RELEASE:-} == 1 ]]; then
        ln -s "$(command -v caddy)" "$release/caddy"
    fi
    exit
fi

instance=chat-preview
port=24317
origin_args=
export PREVIEW_HTTPS_RELEASE=0 PREVIEW_SUBSCRIPTION_RELEASE=0
subscription_env=
case "${1:-}" in
    "") ;;
    --subscription)
        instance=chat-preview-sub
        port=24321
        preview_origin=https://preview.calternal.cloud:8443
        origin_args=" --origin $preview_origin"
        PREVIEW_SUBSCRIPTION_RELEASE=1
        subscription_env='Environment=CALTERNAL_RUN_SIGN_IN_PROGRAM=calternal-chat-claude-code.calternal-provider-claude-code
Environment=CALTERNAL_RUN_SIGN_IN_FILE=%h/test-login/claude/.credentials.json
Environment=CALTERNAL_RUN_SIGN_IN_HOME_FILE=.claude/.credentials.json'
        shift
        ;;
    --https)
        source "$checkout/scripts/chat-preview-tls.sh"
        instance=$preview_https_instance
        port=24319
        origin_args=" --origin $preview_origin"
        PREVIEW_HTTPS_RELEASE=1
        shift
        ;;
esac
if (( $# )); then
    printf 'Usage: %s [--https|--subscription]\n' "$0" >&2
    exit 2
fi
root="$HOME/Developer/lanes/$instance"
unit="calternal-$instance.service"
unit_root="%h/Developer/lanes/$instance"
units=("$unit")
if (( PREVIEW_HTTPS_RELEASE )); then
    proxy_unit="calternal-$instance-proxy.service"
    units+=("$proxy_unit")
fi

mkdir -p "$root/build" "$root/data" "$HOME/.config/systemd/user"
exec 9>"$root/deploy.lock"
flock 9
check_port() {
    if ! systemctl --user is-active --quiet "$1" && [[ -n $(ss -Hln "sport = :$2") ]]; then
        printf 'Preview port %s is already in use.\n' "$2" >&2
        exit 1
    fi
}
check_port "$unit" "$port"
if (( PREVIEW_HTTPS_RELEASE )); then
    check_port "$proxy_unit" "$preview_tls_port"
fi

release=$(mktemp -d "$root/build/release.XXXXXXXX")
discard_release() {
    local directory=$1 tag
    if [[ -f $directory/image.tag ]]; then
        read -r tag <"$directory/image.tag"
        local repository=localhost/calternal-dev-chat-fake
        if (( PREVIEW_SUBSCRIPTION_RELEASE )); then
            repository=localhost/calternal-chat-preview-sub-real
        fi
        if [[ ! ${directory##*/} =~ ^release\.[A-Za-z0-9]{8}$ ||
              $tag != "$repository:${directory##*/}" ]]; then
            printf 'Invalid preview image tag in %s\n' "$directory" >&2
            return 1
        fi
        if podman image exists "$tag"; then
            podman image rm "$tag" >/dev/null || return 1
        fi
    fi
    find "$directory" -depth -delete
}
discard_unpublished() {
    if [[ $(readlink "$root/current" || true) != "$release" ]]; then
        discard_release "$release"
    fi
}
trap discard_unpublished EXIT
if (( PREVIEW_HTTPS_RELEASE )); then
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$checkout/target}"
else
    export CARGO_TARGET_DIR="$root/build/target"
fi
cd "$checkout"
"$HOME/bin/lock-shared" nix develop --profile "$release/nix-shell" -c "$checkout/scripts/dev-chat-preview.sh" --build-release "$release"

unit_dir="$HOME/.config/systemd/user"
previous=$(readlink "$root/current" || true)
for name in "${units[@]}"; do
    if [[ -e $unit_dir/$name || -L $unit_dir/$name ]]; then
        cp -a -- "$unit_dir/$name" "$release/previous-$name"
    fi
done
cat >"$release/$unit" <<UNIT
[Unit]
Description=Calternal Chat development preview
After=network.target

[Service]
WorkingDirectory=$unit_root
Environment=PATH=/nix/var/nix/profiles/default/bin:/usr/local/bin:/usr/bin:/bin
Environment=CALTERNAL_WORKER_SDK=$unit_root/current/sdk
EnvironmentFile=$unit_root/current/runtime.env
$subscription_env
ExecStart=$unit_root/current/calternal-host preview-serve $unit_root/data $unit_root/current/web $unit_root/current/calternal-chat $unit_root/current/calternal-chat-claude-code $unit_root/current/calternal-reading-list $unit_root/current/calternal-tasks $port$origin_args
Restart=on-failure
RestartSec=3
UMask=0077

[Install]
WantedBy=default.target
UNIT
if (( PREVIEW_HTTPS_RELEASE )); then
    {
        preview_caddyfile "$port"
        printf '\nimport "%s/.config/calternal-preview-sites/*.caddy"\n' "$HOME"
    } >"$release/Caddyfile"
    cat >"$release/$proxy_unit" <<UNIT
[Unit]
Description=TLS proxy for the Calternal Chat development preview
After=network.target $unit
Wants=$unit

[Service]
WorkingDirectory=$unit_root
Environment=XDG_DATA_HOME=$unit_root/caddy-data
Environment=XDG_CONFIG_HOME=$unit_root/caddy-config
ExecStart=$unit_root/current/caddy run --config $unit_root/current/Caddyfile --adapter caddyfile
Restart=on-failure
RestartSec=3
UMask=0077

[Install]
WantedBy=default.target
UNIT
fi
publish() {
    ln -s "$1" "$root/.current.$$" &&
        mv -Tf "$root/.current.$$" "$root/current"
}
stop_installed_units() {
    local name installed=()
    for name in "${units[@]}"; do
        if [[ -e $unit_dir/$name || -L $unit_dir/$name ]]; then
            installed+=("$name")
        fi
    done
    if (( ${#installed[@]} )); then
        systemctl --user stop "${installed[@]}"
    fi
}
# The worker and proxy open files from current, so stop before moving the link.
stop_installed_units
install_units() {
    local name staged
    for name in "${units[@]}"; do
        staged=$(mktemp "$unit_dir/$name.XXXXXXXX") || return 1
        if ! install -m 600 "$release/$name" "$staged" || ! mv -f "$staged" "$unit_dir/$name"; then
            rm -f -- "$staged"
            return 1
        fi
    done
}
preview_ready() {
    systemctl --user is-active --quiet "$unit" &&
        curl -fsS --max-time 1 "http://localhost:$port/v1/auth/status" >/dev/null 2>&1 &&
        { (( ! PREVIEW_HTTPS_RELEASE )) ||
            { systemctl --user is-active --quiet "$proxy_unit" &&
                curl -fsS --max-time 2 --noproxy '*' --resolve "$preview_tls_resolve" \
                    "$preview_origin/v1/auth/status" >/dev/null 2>&1; }; }
}
if install_units && systemctl --user daemon-reload && publish "$release" &&
    systemctl --user start "${units[@]}"; then
    for _ in {1..40}; do
        if preview_ready; then
            systemctl --user enable "${units[@]}"
            for name in "${units[@]}"; do
                rm -f -- "$release/previous-$name"
            done
            for old in "$root"/build/release.*; do
                if [[ -d $old && ! -L $old && $old != "$release" && $old != "$previous" ]]; then
                    discard_release "$old"
                fi
            done
            if (( PREVIEW_HTTPS_RELEASE || PREVIEW_SUBSCRIPTION_RELEASE )); then
                printf 'Address %s/host\n' "$preview_origin"
            else
                printf 'ssh -L %s:127.0.0.1:%s claude@calternal-dev-01-compute02\n' "$port" "$port"
                printf 'Address http://localhost:%s/host\n' "$port"
            fi
            printf 'First-owner code file %s/data/first-owner-code\n' "$root"
            exit
        fi
        sleep 1
    done
fi
stop_installed_units
for name in "${units[@]}"; do
    if [[ -e $release/previous-$name || -L $release/previous-$name ]]; then
        mv -f -- "$release/previous-$name" "$unit_dir/$name"
    else
        rm -f -- "$unit_dir/$name"
    fi
done
if [[ -n $previous ]]; then
    publish "$previous"
elif [[ -L $root/current ]]; then
    unlink "$root/current"
fi
systemctl --user daemon-reload
if [[ -n $previous ]]; then
    for name in "${units[@]}"; do
        if [[ -e $unit_dir/$name ]]; then
            systemctl --user start "$name"
        fi
    done
fi
printf 'Preview did not start. Inspect journalctl --user -u %s.\n' "$unit" >&2
exit 1
