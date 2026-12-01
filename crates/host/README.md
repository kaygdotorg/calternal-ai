# Calternal host

`calternal-host` serves personal spaces through one session-authenticated
call route. It keeps items in Markdown and stores the authoritative item
heads, record authors, private viewer state and retry receipts in a
per-space SQLite ledger. The query index can be rebuilt from the ledger
and the Markdown.

Run `calternal-host serve ROOT ORIGIN ADDRESS [BUNDLES...]` with a dedicated root.
`calternal-host install ROOT ORIGIN OWNER SPACE DIRECTORY [--official]`
installs a bundle with no declared programs or outbound destinations from
the local operator's terminal when the serving process has released the space. The owner must already have an account
and a personal space in the root's auth directory. Set
`CALTERNAL_RECEIPT_RETENTION_DAYS` to a positive whole number to override
the seven-day default.

Serve the web bundle and proxy `/v1` (including WebSocket upgrades) from
the configured public HTTPS origin. The browser uses `GET /v1/auth/status`,
the passkey ceremonies under `/v1/auth/login` and `/v1/auth/setup`, and
`POST /v1/auth/logout`. The auth service issues a Strict, Secure, HttpOnly
host cookie. It is also required by `GET /v1/spaces/{space}/live`.
First-owner enrollment requires an operator-issued setup code. If the proxy
sets `X-Forwarded-For`, set `CALTERNAL_TRUSTED_PROXIES` to the actual proxy
networks in CIDR notation so passkey rate limits use the transport client.

The [call contract](../../docs/reviews/host-call-route-2026-11-27.md)
describes worker and browser messages. The
[verification and findings](../../docs/reviews/host-core-findings-2026-11-27.md)
track format-engine integration and append recovery.

## Declaration-only apps

Outside-editable kinds have built-in add, change and remove actions. An
item-field assignment uses `s.write` with an entry such as
`{"op":"perform","item":"<uuid>","operation":"<name>","fields":{}}`.
Send only values declared as `ask`, and include `base` when changing a
field in a declared group. The host evaluates the operation condition
against the current row and publishes the patch as one item version.

An owner-approved local bundle can declare pure `refuses:` conditions on
another installed plugin's operations. The host checks them after ordinary
authorization and input checks and before publication or worker dispatch.
A refusal names the declaring plugin and quotes its reason. An author can
always remove their own work. The owner can read each rule's index and
status in `s.declarations` and set it with
`s.refusals.set` and `{"plugin":"<id>","index":0,"enabled":false}`.
The ledger keeps selections across restarts. Viewer state actions keep a
separate install gate because the viewer state route sets keys directly.

A kind extension adds namespaced fields, menu actions and presentation
entries to an installed visible kind. Dotted extension fields stay on the
item and are visible to the person and to their provider when authorized.
A person can change added keys on outside-editable kinds. A worker needs
read permission on the target and can write only its own added keys.
Named coded contributions register as `owner.kind.operation` in their own
worker and are called as `owner.kind.provider.operation`. An added open
operation returns a query page and creates no items. Sidebar extensions and
coded operations on dynamic selectors still require host support.

A kind or collection query accepts optional `search` text. It matches
declared stored and computed fields and the Markdown body when declared.
Grouped collections return per-row group keys and group totals over all
matched rows, before pagination. The catalogue supplies field types,
collection views, operations and declared presentation metadata. Formula
reads accept a civil clock such as
`"clock":{"date":"2026-11-29","zone":"America/New_York"}`. The host
checks that date in the named IANA zone. A person's latest accepted
zone is saved. Each person with a live window has one timer for the next
midnight in their saved zone. Live query refreshes reuse the subscription's
zone. An unconfigured zone starts at UTC.

## Coded plugins on the personal-space host

The operator can enable the isolated worker runtime for both `install` and
`serve` by setting all three paths:

- `CALTERNAL_WORKER_BWRAP` is the absolute Bubblewrap executable.
- `CALTERNAL_WORKER_NODE` is the absolute Nix store Node 24 executable.
- `CALTERNAL_WORKER_SDK` is the absolute SDK package directory with its built
  `dist/` and `package.json`.

The install probe reads exported selectors from the sandbox. The host
checks those selectors against the installed declarations and saves them
with the verified bundle. The runtime starts a worker for the space and
plugin on demand and kills it after idling. Only the read-only runtime,
SDK and code snapshot are mounted for the worker. The host route checks
current space and plugin authority on each callback. An existing data-only
installation has no probed registrations and coded calls stay disabled
for it.

The ordinary workspace gate builds the SDK before running the Linux
sandbox tests. For a focused dev VM run:

```sh
~/bin/lock-shared nix develop -c bash -c '
  set -e
  npm run build --workspace @calternal/plugin-sdk
  cargo test --locked -p calternal-host --test coded
'
```

Bubblewrap and Node come from the pinned dev shell. Set
`CALTERNAL_TEST_BWRAP` or `CALTERNAL_TEST_NODE` to override their paths.

## Owner approval for programs and outbound destinations

Supply trusted local bundle directories, named by plugin ID, after the
address in the serve command. These calls require the space Owner's current
`plugins.manage` grant. Delegated callers cannot use them.
The web client's approval screen uses them for a harness: a chat offers the
review under **Ask an agent** (`apps/web/src/host/HostApproval.svelte`).

- `s.plugins.list` with `{}` returns the operator's candidate IDs and whether
  each is installed.
- `s.plugins.inspect` with `{"plugin":"<id>"}` returns the name, version,
  description, source, and the current and requested program bindings,
  server-worker destinations and runner image ID. The authority also includes
  `reads` (qualified kinds), `writes` (direct append and reply operations),
  `calls` (other callable operations), and `slots` (qualified places filled).
  These are derived from the checked bundle and are subject to the run's
  session scope. Show the bundle fingerprint change when
  executable bytes change under the same binding. `current` is null for a new install.
  Show the requested authority and wait for the Owner to approve it.
- `s.plugins.apply` with `{"plugin":"<id>","approval":"<value from inspect>"}`
  applies the exact inspected bundle. An expired review returns a conflict.
  Fetch a new review and ask the Owner again. The person selects the harness
  separately when sending a message.

The review binds a bounded bundle snapshot, the immutable runner image ID
and the current installation revision. The ledger keeps one approval row
per privileged plugin, with the installation digest stored only in the
installation row. An update replaces the approval in the same durable
publication as the new digest. The program update path accepts changes to
programs, destinations, version, and description. Kind definitions and
worker code updates need the general plugin upgrade path. Apply a program
update after active runs in the space stop. A program cannot start until
the Owner has approved it with the configured image ID. Runs can reach public
HTTPS hosts through the machine proxy. The proxy blocks the service's private
networks and operator exclusions.

## Harness runs on Linux

Set `CALTERNAL_RUN_IMAGE` to a local provider image to enable the Podman
runner. The host locks its runs directory and clears leftover containers
for that root when serving starts. Install Chat before installing the
harness. A fresh developer VM checkout can use the
[fake provider image](../../plugins-v2/calternal-chat-claude-code/README.md).

Start, input and Stop use the [host call route](../../docs/reviews/host-call-route-2026-11-27.md).
Run output uses the [live window socket](../../docs/reviews/live-window-protocol-2026-11-27.md).
Input receipts report `queued` when the adapter channel accepts them. Stop
fences host callbacks before terminating the process family. Removing the
target also fences and terminates its runs. A stopped `run_log` frame
carries `terminal` with `code`, `signal`, `process_error` and `replies`.
`replies.expected` indicates a bound reply operation. `replies.stored`
counts host-confirmed reply appends. `replies.failed` counts attempted
replies that the host could not confirm. A zero stored count means the
browser has no confirmed reply. Leave the active run state on any terminal
frame. The summary is also present when reconnecting at its final offset.
After a host restart, a repeated start request returns the original run ID
with status `stopped`. The host retains the terminal result after restart.
Earlier stream chunks are ephemeral.

A finished reply stores its tool steps in the same authenticated Markdown
record. An item read or live record delivers each step's name, summary, result
and output byte count when reported, along with its UI state and UTF-16 text
offset. A reply retains the first 32 steps that fit, with at most 4 KiB encoded
per step and 32 KiB of Markdown metadata per reply. The step limits keep
descriptions short and the reply limit bounds the growth of transcript files
and record frames. Result text is the adapter's bounded description, capped
at 512 UTF-8 bytes. The raw tool output is never included. The metadata stays
with the record through edits and is removed with it.

## Disposable Chat preview

On the dev VM, run `scripts/dev-chat-host.sh` from this checkout. The script
builds the web client, standalone host and fake provider under the shared
build lock. It serves the client on a free loopback port and prints its URL
and a private first-owner code file path. Open the URL locally or forward
that same port over SSH. Complete passkey enrollment with the code from the
file. The host seeds Chat, Reading List and Tasks at sign-in or on an
authenticated session-status check. The harness is a candidate for Owner
approval. Stop the preview with Ctrl+C.

The [persistent development preview](../../docs/dev-chat-preview.md) uses a
loopback user service and immutable release image IDs. A temporary failure to
install a bundle leaves the committed sign-in result and first enrollment's
recovery codes available. An authenticated status check or later sign-in
retries missing bundles. The fake image is the default. Real sign-in requires
explicit account, space, program, image ID and credential-file settings.

### Change and run recovery

A write reserves its complete change-delivery batch before publication.
The batch can contain up to 128 deliveries and use up to 8 MiB. Each space
can hold up to 32 queued batches. A refused write leaves no queue entries.
The host retries due work during startup and maintenance. Each delivery gets
up to six attempts with exponential back-off. The space ledger keeps the
latest 128 failure records with the event key, attempt count and reason.

A handler can run twice after a host stops. Give each write, state setter
and nested operation in a change handler or its nested calls a stable
`effectKey`. Keep the same name and input when retrying the same effect.
Pending deliveries retain their effect receipts until acknowledgment
or terminal failure, even after the normal request retention window.
The host checks current account, installation, plugin and run authority.
Work whose authority has ended can reach the failure record.

The run engine removes containers from its previous host instance on
startup. The host records the stopped outcome and appends one notice to
the target chat in the same durable append. The outcome remains available
if the chat was removed, changed outside the host or has reached its limit.
The ledger retains at most 4,096 run outcomes. A start expires old outcomes
using the configured receipt retention.

A browser composer send includes an `idempotency_key`. The client keeps
that key, the operation, the input and the slot selection until it has
a definite response. A retry after a lost response sends the same values.
A new Send gesture creates a new key.
