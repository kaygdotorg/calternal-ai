# Persistent Chat preview

## HTTPS preview over the VPN

Connect to the VPN and open
[https://chat-preview.calternal.cloud:8443/host](https://chat-preview.calternal.cloud:8443/host).
Enroll a separate passkey for this address. The setup code is in
`~/Developer/lanes/chat-preview-https/data/first-owner-code` on the dev VM.
Use the setup code privately. The first sign-in and recovery steps below also
apply to this instance.

The HTTPS host runs as `calternal-chat-preview-https.service` with its own
data, passkeys and loopback port 24319. The
`calternal-chat-preview-https-proxy.service` user unit runs Caddy from the
pinned Nix shell. Caddy listens only on the VM's VPN address
`10.69.69.237`. It serves HTTP/1.1 and passes WebSocket upgrades. HSTS and
automatic certificate management are disabled. The proxy reads the certificate
and key in `~/.config/calternal-preview-tls`. Restart the proxy after the
coordinator renews the certificate.

Run this command from a source checkout on the dev VM to deploy the HTTPS instance.

```sh
scripts/dev-chat-preview.sh --https
```

The script picks port 443 if the kernel permits the user to bind it.
Otherwise it uses port 8443 and includes that port in the exact browser origin.
The host derives the passkey RP ID from the hostname and checks browser
requests against that one origin. The browser receives the same Secure,
HttpOnly, SameSite=Strict `__Host-` session cookie as the localhost preview.

Before the HTTPS proxy is deployed, run the disposable HTTPS smoke from the
source checkout on the dev VM with the selected TLS port free. The smoke takes
the real HTTPS name and certificate and uses a temporary host on port 24320.
The VM smoke pins the VPN address for curl and Chromium while still verifying
TLS for the hostname. On November 29 the authoritative DNS returned the VPN
address, while the dev VM's NetBird resolver returned NXDOMAIN. Clients need
a resolver that returns the VPN address. The smoke stops its own two transient
user services and removes its fixture on exit.

```sh
~/bin/lock-shared nix develop -c bash -e -c '
  npm ci
  npm run build:plugins
  CAL_BASE=/ CAL_OUT=dist npm run web:build
  cargo build --locked -p calternal-host
  scripts/smoke-dev-chat-preview-https.sh
'
```

The smoke checks the certificate and name, the VPN bind, HTTP/1.1, the
absence of HSTS, the secure-context setup and sign-in pages, a Chromium
software passkey, the Secure cookie, an authenticated live WebSocket, and
HTTP 403 for a different Origin. Native Safari and iPhone passkeys need a
device check.

## Localhost preview

The preview runs on the Calternal development VM as the user service
`calternal-chat-preview.service`. Connect from your own computer.

```sh
ssh -L 24317:127.0.0.1:24317 claude@calternal-dev-01-compute02
```

Keep the SSH connection open and visit
[http://localhost:24317/host](http://localhost:24317/host). Use this exact
origin for enrollment and later sign-ins. The browser keeps its Secure,
HttpOnly, SameSite=Strict `__Host-` session cookie.

## First sign-in

Open the first-owner file privately on the VM at
`~/Developer/lanes/chat-preview/data/first-owner-code`. Enter its contents
on the setup screen, create a passkey, and store the recovery codes. The code
file has mode `0600` and a fresh code is issued on service start until the
first account exists. A code lasts 24 hours. If it expires before enrollment,
restart the user service. Once enrolled, use **Sign in with a passkey**.
The code file is removed on the next service start after enrollment.

The first completed sign-in installs Chat, its Claude Code harness, Reading List and Tasks
in the owner's personal space. Create a chat, choose **Claude Code** under
**Ask an agent**, and send a message. The default provider echoes the message.
Reload or restart the user service and sign in again to check that the chat
and passkey survive. Restart stops in-flight runs and clears their live logs.

## Deploy or redeploy

Run `scripts/dev-chat-preview.sh` from a source checkout on the dev VM.
The script builds under `~/bin/lock-shared nix develop`, creates a release
under `~/Developer/lanes/chat-preview/build`, then switches
`~/Developer/lanes/chat-preview/current` to it. The persistent
`~/Developer/lanes/chat-preview/data` directory stays outside the build
and release paths. A failed start rolls the build link back when a previous
release exists. The current and previous build releases are kept for rollback.
Installed plugin versions carry forward with the personal space.

Use these commands on the VM to inspect and restart the preview.

```sh
systemctl --user status calternal-chat-preview
systemctl --user restart calternal-chat-preview
journalctl --user -u calternal-chat-preview
```

## Real provider configuration

The local image `localhost/calternal-claude-code-real:preview` is prepared
with the built adapter and the existing local Claude Code image as its
base. To select it, open an operator drop-in on the VM.

```sh
systemctl --user edit calternal-chat-preview
```

Set the full local image ID, the account and space UUIDs, the qualified
program ID and the absolute single-file path in the drop-in.

```ini
[Service]
Environment="CALTERNAL_REAL_RUN_IMAGE=<full-local-image-id>"
Environment="CALTERNAL_RUN_SIGN_IN_ACCOUNT=<account-uuid>"
Environment="CALTERNAL_RUN_SIGN_IN_SPACE=<space-uuid>"
Environment="CALTERNAL_RUN_SIGN_IN_PROGRAM=calternal-chat-claude-code.calternal-provider-claude-code"
Environment="CALTERNAL_RUN_SIGN_IN_FILE=/absolute/operator-managed/path/.credentials.json"
```

Use a dedicated private credential file of at most 1 MiB containing only what
the trusted adapter needs. The operator controls the file and its ancestor
directories. Install the trusted program through the host's local operator
command. The sandbox mounts the file read-only at its original basename and
uses bounded temporary filesystems for writable run state. A mismatched
account, space or program fails admission. Remove all five settings and
restart to switch back to the fake. The image must already be present locally.

Egress stays at the exact plugin-declared name `api.anthropic.com` on port
443 through the host CONNECT proxy. Valid undeclared hostnames and names
with unsafe DNS answers are logged on rejection. The proxy records only
host names and forwarded byte counts.

A disposable host test on November 27 reached `api.anthropic.com` using
the read-only test sign-in. The CLI's local status reported signed in, but
the provider rejected the turn with `authentication_failed`. The proxy
recorded no refused host names. The next check is to renew the test sign-in
outside the sandbox and retry with the same read-only mount and egress
policy. Credential refresh inside the run can fail if it needs a write or
an undeclared host.

The disposable real-provider smoke predates account and space binding.
The current mount boundary is exercised with a synthetic credential file
and the fake image in the machine run suite.

## Browser verification

The Playwright test uses a disposable owner and chat on the same localhost
origin pattern. It tests browser cookie delivery, setup and sign-in responses,
and persistence across preview restarts. Chromium supplies a real virtual
WebAuthn authenticator. In WebKit, the same-origin Chromium authenticator
signs the test challenges and WebKit submits the credentials itself. Native
Safari passkey hardware requires separate verification.

At `http://localhost:24317`, Chromium passed setup, sign-in, and Secure
cookie delivery. The test kept the same passkey and chat after restarting
the preview. The Playwright WebKit build on the Linux VM reported a secure
context but exposed no native WebAuthn API. The host accepted WebKit's
setup and sign-in requests with the test authenticator's signatures, but
WebKit refused the Secure cookie on HTTP localhost. Use Chromium for the localhost preview. Native Safari behavior has yet to be verified.

The VM needed software EGL for the headless WebKit test. On this VM,
the following ran with port 24317 temporarily handed from the unclaimed
service to the disposable fixture. The service was started again afterward.

```sh
export CARGO_TARGET_DIR="$HOME/Developer/lanes/chat-preview/build/target"
export HOST_BIN="$HOME/Developer/lanes/chat-preview/current/calternal-host"
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
export PREVIEW_TEST_PORT=24317
mesa=/nix/store/z5zn9mxnvik2s9h1bpnr1ipa27qhi9py-mesa-26.2.5
export __EGL_VENDOR_LIBRARY_DIRS="$mesa/share/glvnd/egl_vendor.d"
export LIBGL_DRIVERS_PATH="$mesa/lib/dri" LIBGL_ALWAYS_SOFTWARE=1
~/bin/lock-shared nix develop -c node apps/web/e2e/host-preview-auth.mjs
```

### Smoke the deployed release with Chromium

Run from a separate source checkout on the dev VM after installing the
workspace dependencies with `npm ci` under the same Nix shell.

```sh
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
~/bin/lock-shared nix develop -c scripts/smoke-dev-chat-preview.sh
```

The smoke uses the deployed release at
`~/Developer/lanes/chat-preview/current` and its local fake image. It starts
a disposable systemd user service on port 24318 with separate data and
passkeys. Set `PREVIEW_SMOKE_PORT` to a different unused port if needed.
The script stops the disposable service and removes its data when it exits.

On November 27, 2026, both Chromium suites passed against the deployed
release (host SHA-256 beginning `c3526512b2bd`). Passkey enrollment, sign-in,
chat creation, Claude Code selection, and receipt of the stored fake echo
worked. The renamed chat and its echo survived a service restart and a fresh
passkey sign-in. The run suite also verified ordered live output, Stop via
`s.run.stop`, and the stopped receipt after restart. The worker's bounded
Bubblewrap scope and rootless Podman both worked under the user service.

## Known not to work

- The shipped Chat browser does not show **Stop** for a real Claude Code
  run. A held fake-provider run produced live output with no **Stop** button
  in the open chat. The browser's existing Stop control is wired to its
  local stream demo. The real run still stops through `s.run.stop`; the
  missing browser wiring is independent of systemd or Podman.
- The Linux Playwright WebKit build refuses the Secure session cookie on
  HTTP localhost and lacks a native WebAuthn API. Native Safari passkeys
  remain unverified.
