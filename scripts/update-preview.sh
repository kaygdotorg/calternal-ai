#!/usr/bin/env bash
# Deploy an exact source commit to the subscription preview on the dev VM.
set -euo pipefail
umask 077

if (( $# > 1 )); then
    printf 'Usage: %s [commit]\n' "$0" >&2
    exit 2
fi
root="$HOME/Developer/lanes/chat-preview-sub"
source="$root/source"
unit=calternal-chat-preview-sub.service
mkdir -p "$root"
exec 9>"$root/update.lock"
flock -n 9 || exit 0

if [[ ! -d $source/.git ]]; then
    git clone --no-checkout https://git.kayg.org/kayg/calternal-ai.git "$source"
fi
cd "$source"

# Check the setup state without reading the owner's code. The first restart
# after enrollment activates the existing account/space-scoped run sign-in.
if [[ -e $root/data/first-owner-code ]] &&
    curl -fsS --noproxy '*' --max-time 2 http://127.0.0.1:24321/v1/auth/status |
        grep -q '"setup":false'; then
    systemctl --user restart "$unit"
fi

git fetch --quiet origin refs/heads/dev:refs/remotes/origin/dev
if (( $# )); then
    commit=$(git rev-parse --verify --end-of-options "$1^{commit}")
else
    commit=$(git rev-parse refs/remotes/origin/dev)
    # The explicit bootstrap commit runs until the deploy script reaches dev.
    git cat-file -e "$commit:scripts/update-preview.sh" 2>/dev/null || exit 0
fi
if [[ -f $root/current/commit && $(<"$root/current/commit") == "$commit" ]]; then
    exit 0
fi

git switch --quiet --detach "$commit"
export CARGO_TARGET_DIR="$root/target"
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
scripts/dev-chat-preview.sh --subscription

# Keep the timer entry point current with the deployed release.
staged=$(mktemp "$root/.update-preview.XXXXXXXX")
trap 'rm -f -- "$staged"' EXIT
install -m 700 scripts/update-preview.sh "$staged"
mv -f "$staged" "$root/update-preview.sh"
