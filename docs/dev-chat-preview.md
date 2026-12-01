# Persistent Chat preview

## Subscription preview over the VPN

### Enroll and approve Claude Code

1. Connect to the VPN and open [the preview](https://preview.calternal.cloud:8443/host).
2. On the dev VM, privately open
   `~/Developer/lanes/chat-preview-sub/data/first-owner-code`. Enter the code
   on the setup screen, create a passkey, and save your recovery codes.
3. Wait up to a minute for the preview to restart and activate the scoped
   sign-in. Reload the page. If prompted, sign in with your passkey.
4. Open the browser's developer tools and select **Console**. Copy the whole
   block below into the console and press Enter to display the requested
   authority.

   ```js
   const { session } = await (await fetch("/v1/auth/status")).json();
   const plugin = "calternal-chat-claude-code";
   const call = async (name, input) => {
     const response = await fetch(`/v1/spaces/${session.space}/call`, {
       method: "POST",
       headers: { "Content-Type": "application/json" },
       body: JSON.stringify({ call: name, input }),
     });
     if (!response.ok) throw new Error(`${name} failed with HTTP ${response.status}`);
     return (await response.json()).result;
   };
   const review = await call("s.plugins.inspect", { plugin });
   review.requested;
   ```

5. Expand the displayed result. Check that it requests one Claude Code program,
   a runner image ID and an empty list of server-worker destinations. If
   you approve that scope, copy this block into the same console and press Enter.

   ```js
   await call("s.plugins.apply", { plugin, approval: review.approval });
   location.reload();
   ```

6. After the page reloads, open a chat, choose **Claude Code** under
   **Ask an agent**, and send a message.

### Deployment and updates

The service has its own data and builds under
`~/Developer/lanes/chat-preview-sub` and listens on loopback port 24321.
The existing Caddy listener on the VPN IP `10.69.69.237:8443` serves the site
with the certificate in `~/.config/calternal-preview-sub-tls`. Its Caddyfile
imports `~/.config/calternal-preview-sites/*.caddy`. The preview site file
is:

```caddyfile
https://preview.calternal.cloud:8443 {
    bind 10.69.69.237
    tls /home/claude/.config/calternal-preview-sub-tls/fullchain.pem /home/claude/.config/calternal-preview-sub-tls/key.pem
    reverse_proxy 127.0.0.1:24321
}
```

The profile path goes to the built-in scoped runner. The stored grant binds
the profile to the account that used the first-owner setup code, its personal
space and the Claude Code program. Each Claude Code child sets
`DISABLE_TELEMETRY=1`, which disables usage metrics, feature-flag evaluation
and session-quality surveys. Error reporting has a separate setting.
[Anthropic's data usage documentation](https://code.claude.com/docs/en/data-usage#operational-telemetry)

On the dev VM, run the script with no argument to deploy the current
`origin/dev`, or pass a commit already present in its source checkout.

```sh
~/Developer/lanes/chat-preview-sub/update-preview.sh
~/Developer/lanes/chat-preview-sub/update-preview.sh <commit>
```

`calternal-chat-preview-sub-update.timer` runs the same script and checks
`origin/dev` every minute after each run. The script checks out the exact
commit, builds under `~/bin/lock-shared nix develop`, and restarts the
subscription preview against its persistent data. It retains the previous
release and restores it if the new service fails its readiness check.
A repeated update to the same commit skips the build. Use the timer service
journal for update failures.

The release updates the host, web assets and available plugin bundles.
Installed plugin declarations and data stay with the personal space. A
new Claude Code program or provider image may require a fresh Owner approval.
General declaration upgrades for installed plugins are separate from the
preview release.

To verify the live endpoint without enrolling a passkey, run this from
the source checkout on the dev VM after installing the workspace dependencies.

```sh
~/bin/lock-shared nix develop -c scripts/smoke-dev-chat-preview-https.sh --subscription
```

The smoke checks the TLS chain and name, VPN-only bind, Chromium secure
context, and exact Origin validation. The disposable browser suites
exercise passkeys, Chat and run behavior with their own test data.

## Earlier HTTPS preview over the VPN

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

The first completed sign-in installs Chat, Reading List and Tasks in the
Owner's personal space. The harness is available for review through the
[Owner approval calls](../crates/host/README.md#owner-approval-for-programs-and-outbound-destinations).
After the Owner approves the harness, create a chat, choose **Claude Code**
under **Ask an agent**, and send a message. The default provider echoes it.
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


Run the smoke from a clean export on the dev VM. Supply the operator sign-in
directory by path. The smoke creates a disposable personal space, approves the
bundle and image, and sends one prompt.

```sh
~/bin/lock-shared nix develop -c bash -ec '
  npm ci
  npm run build:plugins
  cargo build -p calternal-host --bin calternal-host
  npm run build -w apps/web
  image_tag=localhost/calternal-chat-claude-code-real:preview
  plugins-v2/calternal-chat-claude-code/test/build-real-image.sh --cache-claude "$image_tag"
  CALTERNAL_REAL_RUN_IMAGE="$(podman image inspect --format "{{.Id}}" "$image_tag")" \
    CALTERNAL_RUN_SIGN_IN_DIR=/home/claude/test-login/claude \
    node apps/web/e2e/host-real-provider.mjs
'
```

`--cache-claude` caches the same pinned install that the wrapper uses on
demand. The wrapper uses the image executable when present and installs
into the run home only when the executable is absent. The same proxy carries
package downloads and Claude Code sign-in refresh for both image variants.

The run has an executable 768 MiB tmpfs at `/home/agent`. The wrapper copies
the checked sign-in file from the read-only seed mount into a private,
writable file under `$HOME/.claude`. The host keeps a descriptor for the
bounded tmpfs. The preview uses `.claude/.credentials.json` as its run-home
credential path. After exit, Stop or orderly host shutdown,
the host reads only that configured file after terminating the process family. A changed,
bounded JSON credential is atomically saved to the operator file with private
permissions. The home and other files disappear at container removal.

The host holds the operator profile lock from seed read through write-back.
Overlapping starts for that profile wait up to two seconds, then return busy
if the running chat still holds the sign-in. A later run reads the latest
stored seed. An operator renewal should happen with the runner stopped.

The smoke explicitly calls Stop after it confirms the saved reply. Stop kills
the run's PID namespace so child processes cannot outlive it. Podman exec
can report exit code 137 for that kill. The host records the Podman client's
exit status, so the separate signal field is null when that client exits
normally with code 137. A wrapper that exits on its own can report a clean
exit. The host still tears down the container and any remaining processes.

The host provides public HTTPS through its CONNECT proxy for each run.
`sends out:` describes outbound authority for server worker code. The proxy
checks all fresh DNS answers, rejects private, VPN, LAN, loopback, link-local
and operator-excluded addresses, and dials a checked numeric address.
Use `CALTERNAL_RUN_EGRESS_EXCLUDE` for additional operator CIDRs.
The public policy permits 2 GiB per run across both transfer directions,
8 simultaneous tunnels, 4,096 connections, a 10-second handshake,
90 seconds of inactivity and 30 minutes per tunnel. It logs the destination
and bytes in each direction. The proxy does not carry UDP.

### Rootless networking and the microVM boundary

On the dev VM, unprivileged `pasta:--no-map-gw` and
`slirp4netns:allow_host_loopback=false` both completed a public HTTPS
exchange and a public DNS exchange over UDP. Both reached a disposable
listener on the VM's VPN interface. The slirp test also reached the LAN
listener. Neither reached the loopback listener. Both used an empty
effective capability set and no-new-privileges. Keep CONNECT on rootless
Podman. Public UDP requires the next network backend.

Give the microVM a guest-owned network namespace and a virtual interface.
The host must enforce its rules on the guest interface before forwarding
or NAT. Permit TCP and UDP to public destinations through the approved
uplink. Refuse the host's own addresses and services, the host VPN and LAN
routes, link-local addresses, and metadata endpoints. Apply these rules
to the guest's outer packets. Traffic inside a tunnel that the guest built
with its own identity stays inside that tunnel. Run the same listener
tests and public UDP check before enabling a microVM network.

Persistent workspaces are part of the microVM work. The rootless preview
keeps the credential file across runs with an ephemeral home.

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
