# Owner microVM research

## Decision brief

- Fly.io reports a few hundred milliseconds to resume. Koyeb reports about 200 ms for CPU Light Sleep and 1–5 s for Deep Sleep. [Fly.io][fly] · [Koyeb][koyeb-pricing]
- Firecracker full snapshots capture guest RAM. A paused or snapshotted unlocked guest can expose keys and plaintext to the host. [Firecracker snapshots][fc-snapshot] · [cryptsetup][crypt-suspend]
- Firecracker changes VMGenID on restore. The guest reseed has a race window, and cached user-space state, clocks and network identity need separate handling. [Randomness][fc-random] · [Snapshots][fc-snapshot] · [Networking][fc-net]
- Firecracker support for SEV-SNP or TDX guests was not found. QEMU documents both. Cloud Hypervisor 55 supports SNP and removed TDX. AMD documents SNP on selected EPYC families starting with 7003. [Firecracker][fc-sev] · [QEMU SNP][qemu-snp] · [QEMU TDX][qemu-tdx] · [Cloud Hypervisor 55][ch-55] · [AMD][amd]
- A passkey can authenticate without providing a PRF result. Each unlock path depends on the browser, OS and credential provider. [WebAuthn][webauthn] · [Bitwarden][bw-login]
- A Linux process restart can preserve listeners and volatile state through descriptors. A fully stopped service or host reboot can lose that state. [systemd][sd-fd]
- A relay can send an already scheduled reminder while the owner VM sleeps. A wake-only push still needs a reachable source for its content. [Apple][apple-local] · [ntfy][ntfy]
- Desk research on 2026-11-29. No measurements or hardware or client checks.

## Method

Sources read from hd01 on **2026-11-29**. This date applies to every source link below. I used generic Firecrawl searches and page scrapes, then Context7 to locate the Firecracker, systemd and WebAuthn documentation. I used direct public documentation and web search to fill gaps where Firecrawl returned HTTP 429 or the retrieved excerpt omitted the relevant passage. I used project documentation, specifications, source repositories and vendor engineering reports for findings. The [raw research data](owner-vm-design-2026-11-29-raw.md) records the search inputs, coverage gaps and published values.

| Lane measurement | n | p50 | p95 | max |
| --- | ---: | --- | --- | --- |
| All questions | 0 | — | — | — |

Vendor figures below use the units and scope as published. The historical Firecracker issue supplied five raw observations. Sample counts and distributions were not found for the other latency claims. No provider turns, builds, load checks or guest runs were performed.

## 1. Firecracker snapshot, memory and hardware

Firecracker restores full snapshots and lists differential snapshots as developer preview. [Snapshot support][fc-snapshot]\
A resume restores old guest state and needs separate work for randomness, clocks and network identity. [Randomness][fc-random] · [Clock][fc-snapshot] · [Networking][fc-net]

| Topic | What the source says |
| --- | --- |
| Full and diff | The VMM snapshots a paused guest into a state file and a guest-memory file. Disk backing files are managed separately. A full snapshot is directly loadable. A diff generally needs its base and previous layers applied in order. A diff of a freshly booted VM is an exception. Dirty tracking can narrow the diff to writes. Disk and memory must match the snapshot point. [Snapshot support][fc-snapshot] |
| Restore costs | File-backed restore maps memory privately and faults pages in on demand. A userfaultfd backend can fetch pages separately. The project specification gives 6–60 ms wall time, typically 12 ms, for starting the **VMM API**, and ≤125 ms for the configured minimal **guest boot** endpoint. A 2020 Firecracker issue gave a target under 5 ms for snapshot load and five observed loads from 13.352 to 33.036 ms on one host. A current general end-to-end restore guarantee was not found. The vHive study measured page faults as a major source of response latency after snapshot load. AWS reports single-digit milliseconds per 512 KB chunk from its SnapStart L2 cache. These are distinct endpoints. [Specification][fc-spec] · [Historic load issue][fc-bench] · [Snapshot support][fc-snapshot] · [vHive study][vhive] · [AWS SnapStart][aws-snap] |
| Entropy and repeated state | Firecracker updates a random 16-byte VMGenID before vCPUs resume. Linux support starts at 5.18 for ACPI and 6.10 for Device Tree, subject to backports. The guest handles the notification after resuming, leaving a race before kernel CSPRNG reseeding. Cached random values, tokens and identifiers are copied. Applications need a separate uniqueness plan for copied state and must account for the reseed window. [Snapshot support][fc-snapshot] · [Randomness for clones][fc-random] |
| Clocks | The guest wall clock can continue from snapshot time. A supported x86 KVM-clock setup can request `clock_realtime` at load, with host Linux ≥5.16. The step can affect guests. The creating host must also use a TSC-based clock source for that option. Firecracker advises updating guest wall time on the guest side. [Snapshot support][fc-snapshot] |
| Network identity | TAP names and guest network configuration recur in clones, including IP addresses. The project shows isolated namespaces and NAT as an example. Provisioning a distinct host-side attachment and isolating or replacing copied guest addresses is the operator's job. Network packet loss is possible. Existing TCP may fail, and vsock connections are reset. [Network connectivity for clones][fc-net] · [Snapshot support][fc-snapshot] |
| Balloon and free pages | Balloon inflation returns guest pages at a configured target. Free page reporting is a separate pre-boot setting with a compatible guest kernel. The guest reports unused ranges continuously, and Firecracker discards eligible backing pages. Memory saved varies with workload and page size. Host-triggered free page hinting is developer preview. [Ballooning][fc-balloon] |
| Jailer | The jailer prepares resources including cgroups and a chroot, drops privileges, then starts Firecracker. Firecracker's production guidance also covers host configuration and VMM syscall filtering. [Jailer][fc-jailer] · [Production guidance][fc-prod] |
| Host and restore support | The current kernel policy lists 4 KiB hosts on Linux 5.10 from Firecracker 1.0, 6.1 from 1.5 and 6.18 from 1.16. The minimum support dates for 5.10 and 6.1 have passed. Check the chosen release and CPU and device compatibility. Cross-host-kernel snapshot operations are considered unstable. [Kernel policy][fc-kernel] · [Versioning][fc-version] |
| Nested virtualization | Firecracker uses host KVM. Running **Firecracker inside a VM** needs working nested KVM from the outer host and access to /dev/kvm. Support for exposing VMX/SVM so a **Firecracker guest** can itself host accelerated VMs was not found. A container inside such a guest uses its guest kernel. [Firecracker README][fc-readme] · [KVM nesting][kvm-nesting] · [Guest nesting issue][fc-nested] |
| Confidential guests | A released Firecracker setup for SEV-SNP or TDX guests was not found. QEMU documents `sev-snp-guest` and `tdx-guest`, with compatible firmware and KVM required. Cloud Hypervisor 55.0 supports SNP on KVM, including CPU hotplug, and removes Intel TDX pending a new implementation. Its SNP guide covers KVM and MSHV and lists limits on memory hotplug, huge pages and device options. The Confidential Containers TDX instructions describe a path that used Cloud Hypervisor and TD-Shim. They do not establish TDX support in 55.0. [Firecracker SEV request][fc-sev] · [Firecracker README][fc-readme] · [QEMU SNP][qemu-snp] · [QEMU TDX][qemu-tdx] · [Cloud Hypervisor 55][ch-55] · [Cloud Hypervisor SNP guide][ch-snp] · [Confidential Containers TDX][ch-tdx] |
| AMD CPUs | AMD lists SNP on EPYC 7003, 8004, 9004 and 9005, with later capabilities on 8005 and 9006. 7001 and 7002 preceded SNP. AMD explicitly excludes SEV on EPYC 4004/4005. A consumer Ryzen or Ryzen PRO SKU with AMD-documented guest SEV-SNP was not found. TSME is system memory encryption and has a separate feature definition. [AMD feature table][amd] · [AMD enablement guide][amd-guide] · [EPYC 4004/4005][amd-small] |

## 2. Services that sleep individual VMs

Fly.io Machines and Koyeb instances can wake on traffic from zero active instances. [Fly Proxy][fly-proxy] · [Koyeb engineering][koyeb-eng]\
An accepting ingress path survives the VM's sleep. The providers describe socket readiness races, broken health checks and dropped initial traffic. [Fly resume incident][fly-failure] · [Koyeb engineering][koyeb-eng]

| Service | Ingress and published time | Billing and reported problems |
| --- | --- | --- |
| Fly.io Machines | Fly Proxy can autostart a stopped or suspended Machine on a request. Suspend saves RAM to storage. The docs say a few hundred ms to resume. Cold start and application readiness depend on the app. [Autostop/autostart][fly-proxy] · [Suspend][fly] | Suspended/stopped means storage charges only. Volumes continue to bill. Fly reported about 0.6% failed resumes before fixing a bind-before-listen race on the Firecracker API socket. Clock lag and stale peer connections remain things apps can observe. [Suspend][fly] · [Incident][fly-failure] |
| Koyeb CPU instances | An ingress/router path and node agent detect activity. The engineering account describes eBPF counting real traffic and TCP retransmission after a lost first packet. Light Sleep restores a snapshot in about 200 ms. Deep Sleep performs a cold start in 1–5 s. [Engineering][koyeb-eng] · [Published figures][koyeb-pricing] | Deep Sleep avoids compute charges. The docs describe Light Sleep as free during preview, with the launch post stating a planned GA charge of 15% of the running per-second price. Confirm the price at rollout. The team reported virtio-fs reattachment failure, health checks preventing idle detection and Nomad restarting sleeping workloads after failed probes. [Current docs][koyeb-doc] · [Launch pricing][koyeb-pricing] · [Engineering][koyeb-eng] |
| AWS Lambda MicroVMs | The endpoint can hold an inbound request during auto-resume until the resume hook returns HTTP 200. A numeric general wake time was not found. AWS says latency varies with snapshot size and the hook. [Idle policy][aws-idle] · [MicroVM guide][aws-microvm] | Suspension preserves RAM and disk for up to eight hours. Snapshot storage bills during suspension. AWS describes hooks for flushing pending writes and closing connections before sleep. A public engineering postmortem specific to these resumes was not found. [Guide][aws-microvm] · [Pricing][aws-pricing] |

## 3. Keys in memory and the meaning of an at-rest promise

LUKS suspension wipes the active mapping key and blocks its I/O. Plaintext already cached in memory can remain. [cryptsetup suspend][crypt-suspend]\
An ordinary Firecracker pause leaves guest RAM present, and a snapshot makes RAM part of the saved state. [Firecracker snapshots][fc-snapshot]

- `cryptsetup luksSuspend` applies to active LUKS mappings, including LUKS2. Accesses wait indefinitely until the mapping resumes. The man page warns about suspending the filesystem containing the tool and about plaintext that may remain in filesystem caches or other kernel memory. `luksResume` takes a valid passphrase or key to restore the active key and allow I/O. LUKS keyslots can retain encrypted copies of the volume key. The volatile part of the proposed promise is the usable key. [Suspend][crypt-suspend] · [Resume][crypt-resume] · [LUKS2 format][luks-format]
- A normal plaintext guest-memory snapshot may preserve the key, application buffers, page cache and session state. Firecracker treats the host, API path and snapshot files as trusted and assigns snapshot encryption and authentication to the operator. If the hypervisor can read live or paused memory, encrypting the disk cannot provide a live-operator confidentiality guarantee. That last sentence is a conclusion. [Snapshot support][fc-snapshot] · [Nextcloud encryption matrix][nc-sse]

| Product | Exact promise | Stated scope and limits |
| --- | --- | --- |
| 1Password | “we, AgileBits, never have the ability to decrypt your data” [White paper][one-white] | The white paper describes local decryption with account password and Secret Key and a separate team Recovery Group with access to wrapped vault keys. 1Password also documents recovery codes for supported individual and family configurations. [White paper][one-white] · [Recovery code security][one-recovery] |
| Proton Drive | “Proton can never access files stored or shared with Proton Drive.” [Web guide][proton-web] | It describes encryption on the device and expressly allows recipient access. Current Drive support identifies file size as an unencrypted field. The launch post claimed encrypted file sizes, so the current support page is the clearer limit. [Web guide][proton-web] · [Support][proton-support] · [Launch][proton-launch] |
| Standard Notes | “the actual plain text contents of your notes never leave your devices” [Private notes][sn-private] | Its description covers note content encrypted on one client and decrypted on another. Its password help describes when an already signed-in device can help export data. A blanket promise covering account metadata was not found on that page. [Private notes][sn-private] · [Forgotten password][sn-recovery] |
| Nextcloud | “End-to-End Encryption (E2EE) is for scenarios where server administrators must not access data.” [Admin manual][nc-sse] | The manual puts E2EE keys on clients and scopes it to selected folders and client workflows. Default server-side master-key encryption lets admins decrypt files. Server-side encryption leaves names and folder structure visible. A hosted Nextcloud plan must actually enable the client-side feature for the E2EE claim to apply. That last sentence is a conclusion. [Admin manual][nc-sse] · [User manual][nc-e2e] |
| Hetzner Storage Share (hosted Nextcloud) | “The data on our Storage Shares are by default not encrypted.” [Security FAQ][hetzner] | Hetzner says server-side keys are stored next to the encrypted files on the same device. It says server-side encryption and E2E cannot run in parallel. A provider-wide promise that the operator cannot read stored data was not found. [Security FAQ][hetzner] |

## 4. A disk unlock key from a passkey

WebAuthn PRF returns a credential-bound 32-byte result for a supplied input on a compatible authentication path. [WebAuthn L3][webauthn]\
A synced credential can unlock from another device if the provider preserves the PRF secret and that device returns the same result. [WebAuthn L3][webauthn] · [Bitwarden][bw-prf]

The relying party asks whether PRF is available at registration and checks for a result at authentication. An authenticator may implement the PRF through CTAP `hmac-secret`. The result is separate from the signed assertion. WebAuthn warns against serializing it into the ordinary assertion sent to the relying party. A client can use the result to unwrap a separate, randomly generated key. A different passkey has a different PRF secret even with the same input. [WebAuthn L3][webauthn] · [Bitwarden key wrapping][bw-prf]

| Path | What the sources establish |
| --- | --- |
| Safari and iCloud Keychain | Apple's AuthenticationServices notes document platform PRF in the iOS 18/macOS 15 generation. Safari 26.4 adds the CTAP security-key path. WebKit tracks a 26.4 report of incorrect hardware-key output and says the platform path is unaffected by that report. Apple documents iCloud passkey sync. Apple says local and hybrid paths should match for the same input and matching user verification. Apple reported a bug in this area and pointed to the iOS 18.4/macOS 15.4 betas for the fix. A vendor guarantee for every imported credential was not found. [Apple platform PRF][apple-prf] · [Safari 26.4][webkit26] · [WebKit issue][wk-bug] · [iCloud sync][icloud] · [Apple engineer on PRF parity][apple-parity] |
| Chrome and Android | Chromium shipped the browser PRF extension. A Chromium maintainer confirms PRF for Google Password Manager and says the legacy Chrome profile authenticator lacks it. Google documents passkey sync through Google Password Manager and third-party credential providers on Android 14 and later. Android support still depends on the provider and the Play Services or Credential Manager path. [Chromium intent][chrome-prf] · [Google supported environments][google-passkeys] · [Chromium Android routing][chrome-android] |
| Firefox | Mozilla documents PRF on the macOS 15 platform authenticator path and tracks the macOS 26.4 security-key work separately. Mozilla's PRF tracker records support and a Firefox 135 Windows report where the iOS hybrid path worked while Windows Hello returned no output. A single current Mozilla support table covering Firefox on Windows, Android and Linux, every authenticator and each transport was not found. [macOS implementation][ff-mac] · [macOS security-key tracker][ff-key] · [Mozilla PRF tracker][ff-prf] |
| Windows Hello | Microsoft's WebAuthn API documents HMAC-secret support and separately documents Windows 11 24H2 passkey-manager plugins. Its SDK exposes PRF/HMAC salt and result fields. Bitwarden flags Windows 10 problems. Its issue tracker also records a Windows Hello failure on assertion after a passkey was enrolled for encryption. A guaranteed result across all Windows Hello builds, browsers and credential types was not found. [Microsoft][ms-hello] · [SDK][ms-sdk] · [Bitwarden guide][bw-login] · [Windows Hello report][ms-bw] |
| 1Password as the credential provider | 1Password announced PRF for saved passkeys in the browser extension and Android, initially in beta, and its iOS stable release notes confirm support on iOS 18. Support still depends on whether the requesting client passes the extension through. [1Password announcement][one-prf] · [iOS releases][one-release] |
| Bitwarden as the credential provider | Bitwarden documents saving and supplying passkeys through its extension. Its separate relying-party documentation supports PRF for logging into and decrypting a Bitwarden vault with a compatible authenticator. A Bitwarden primary-source release commitment that its own credential provider returns PRF for arbitrary sites was not found. [Provider internals][bw-provider] · [Vault login][bw-login] |

Bitwarden wraps an account encryption key with a generated public key and wraps the matching private key with the PRF output. A master password remains a separate unlock path. Bitwarden's two-step login recovery code disables the second factor and has no documented role in that PRF wrap. 1Password documents a separate recovery code with email verification and cryptographic recovery for eligible accounts. Its description gives the code its own key material, without requiring the missing passkey's PRF output. SafeHanded documents PRF and a recovery phrase as two independent ways to unlock the browser's identity key. It also describes using the phrase when registering a replacement after loss of the only passkey. A documented requirement to mix a recovery code into normal PRF evaluation was not found in these products. [Bitwarden PRF][bw-prf] · [Bitwarden recovery][bw-recovery] · [1Password recovery][one-recovery] · [SafeHanded recovery][safe-recovery]

**Conclusion.** Enrollment needs to prove that the credential can decrypt, and a second device needs to prove it can open the same envelope. A separate recovery envelope can survive loss of the original credential. The RP ID and origin used for WebAuthn matter to recovery after a change of server address. [WebAuthn L3][webauthn] · [Bitwarden wrapping][bw-prf] · [1Password recovery][one-recovery]

## 5. Linux process upgrade with volatile state

A supervisor or old process can retain the listener and hand descriptors to a replacement. [systemd file descriptor store][sd-fd] · [HAProxy management guide][haproxy]\
A sealed memfd provides a way to carry immutable state through that handoff. Its holders can still read it. [memfd_create][memfd]

- With a Unix-domain socket, `SCM_RIGHTS` transfers a reference to an open file description. Check peer credentials, descriptor type and count. Use close-on-exec for unneeded copies. Ancillary data can be truncated or rejected and descriptor limits apply. With a memfd, allow sealing at creation, then apply seals for writing, shrinking, growing and further seal changes. Existing shared writable mappings can block the write seal. Seals restrict changes. The file lives while references remain, and normal memfd backing is volatile and swappable under ordinary memory policies. [unix(7)][unix] · [memfd_create(2)][memfd] · [seals][seals]
- systemd socket activation can hold the original listener. A service can give systemd named descriptors via `FDSTORE=1` for delivery at the next start. The store needs capacity and the expected lifecycle. A restart job normally keeps it. A separate stop and start can clear it. Preservation modes have unloading and failed-state rules. Stale descriptors need explicit removal and the reboot loses volatile state. [systemd socket][sd-socket] · [systemd fdstore][sd-fd] · [systemd service][sd-service]
- **Conclusion.** A handoff needs the replacement to validate versioned state and report readiness before the old process relinquishes ownership. Drain accepted connections on the old process unless both versions share the app state needed to transfer them. Listener survival covers new connections. It gives no assurance that existing requests finish, shared data has a single writer, or that a rollout survives a bad migration, forced drain or loss of the key holder. The recipient, supervisor and late old process all affect when the last secret copy disappears. [HAProxy management guide][haproxy] · [systemd fdstore][sd-fd] · [unix(7)][unix] · [memfd_create][memfd]

## 6. Extensions, federation and clients with several accounts

Obsidian added its alpha community plugin API five months after its public beta announcement. Nextcloud shipped its first release with apps inherited from ownCloud. [Obsidian public beta][obs-beta] · [Obsidian alpha][obs-alpha] · [Nextcloud 9][nc-first]\
Nextcloud adds external app backends and capability-specific federation. Account switching and client-wide search are separate product choices. [AppAPI][appapi] · [Federation][ocm] · [Thunderbird][thunderbird] · [Nextcloud mobile][nc-mobile]

| Product | Timeline, trust and upgrades |
| --- | --- |
| Obsidian | The changelog shows early builds by April 2020. Obsidian's maker announced public beta on May 27, 2020. Version 0.9.7 on October 26, 2020, announced alpha third-party plugins. Restricted Mode is the default. The current directory automatically scans every version and allows manual review where warranted. Installed plugins can run local code, access files and use the network. The manifest sets a minimum app version. Older app versions lack newer APIs, while plugins using unofficial internals can fail after a host update. [Early changelog][obs-old] · [Public beta][obs-beta] · [0.9.7][obs-alpha] · [Security][obs-security] · [Manifest][obs-manifest] |
| Nextcloud | Nextcloud 9 launched June 14, 2016, as a fork of ownCloud 9. Apps shipped with that release. Its current store has publishing rules and signatures. A signature authenticates the publisher and package integrity. Rule compliance and designations have their own scope. Apps declare Nextcloud and other dependencies. Major upgrades can disable an incompatible app pending an update. [First release][nc-first] · [Store rules][nc-store] · [Code signing][nc-sign] · [Apps and dependencies][nc-app-info] · [Upgrade guide][nc-upgrade] |
| Nextcloud AppAPI / ExApps | Nextcloud announced Docker-based app deployment with Hub 7 in December 2023. The external backend usually runs in a container with a separately configured deploy daemon. AppAPI supplies registration, authentication and lifecycle operations, and lets an app integrate via APIs. The stated reasons include using languages outside PHP, separating dependencies and placing heavy work on other hardware, including GPUs. AppAPI is bundled and enabled by default starting in Nextcloud 30.0.1. The container deployer and the app's API permissions govern the trust boundary. [Hub 7][nc-hub7] · [AppAPI source][appapi] · [Developer manual][appapi-dev] · [Admin manual][appapi-admin] |

- **Open Cloud Mesh.** Nextcloud's OCM work standardizes federated shares such as files and folders, with server support and federation settings on participating instances. File sharing uses remote user identifiers and per-share permissions. Talk federation adds chat and call features with another Nextcloud. A compatible peer and Talk configuration are required. Nextcloud's earlier engineering post excluded remote moderation, attachments and video calls. Its later Hub 26 Winter materials advertise federated chats and calls. A current per-version matrix for those three limits was not found. Nextcloud's Hub 26 Winter adds federation claims for Deck, Calendar and Teams. An interoperability guarantee for all those capabilities across OCM implementations was not found. A federated share gives access to a shared resource. It leaves other server data and search scope governed by the relevant application and permissions. [OCM proposal][ocm] · [Sharing configuration][nc-fed] · [Talk engineering][nc-talk] · [Hub 26 Winter][nc-hub]
- **Client-side aggregation.** Thunderbird indexes mail into a local global database and offers faceted search over indexed messages. It can show unified special folders across accounts and exposes new mail notifications that depend on account syncing. Nextcloud documents multiple accounts in its iOS and Android apps and has a per-device registration with each server. Its Hub Unified Search is a server feature. A documented merged cross-server file search or a single merged mobile notifications feed was not found. The official Mastodon app supports multiple accounts, while the Mastodon API resolves searches and notifications in the context of a server/account. A merged search or notifications feed in the official iOS app was not found. [Thunderbird search][thunderbird] · [Thunderbird folders][tb-folders] · [Thunderbird notifications][tb-notify] · [Nextcloud mobile][nc-mobile] · [Push v2][nc-push] · [Mastodon app][mast-app] · [Mastodon search][mast-search] · [Mastodon notifications][mast-notify]

## 7. Push and reminders when a server sleeps or is locked

A live component needs to originate a remote push. A device can deliver a previously scheduled local reminder without contacting the server. [Apple local notifications][apple-local] · [Android alarms][android-alarms] · [Matrix gateway][matrix]\
A relay can handle a wake hint, encrypted content or a full notification. Each option exposes routing information and timing. [ntfy][ntfy] · [Nextcloud Push v2][nc-push] · [Matrix gateway][matrix]

| Path | What moves through the relay |
| --- | --- |
| ntfy | A self-hosted server sends an upstream poll request containing a message ID and SHA-256 of the topic URL. The upstream sends it via Firebase and APNs for iOS. The phone fetches content from the original server. The upstream can observe the source connection, timing and recurring topic hash. Android can use a direct connection in instant-delivery configurations or Firebase where configured. What Firebase sees depends on which path and payload mode is used. [ntfy configuration][ntfy] · [Phone delivery][ntfy-subscribe] |
| Nextcloud Push Proxy | The app registers a push token with the proxy. The server sends a token hash and a subject encrypted to the device public key. The relay maps that to the Apple or Google push token. It sees the token and routing/timing metadata. The documented conflict retry can include a user and server identifier. Apple and Google receive a message from the proxy. [Push v2 protocol][nc-push] · [Nextcloud engineering][nc-push-blog] |
| Matrix push gateway | A homeserver can send a fuller payload with event type, room, sender and event content, or use `event_id_only` to pass event and room IDs, counts and device routing fields. For an encrypted room the encrypted event content remains ciphertext at the homeserver. Minimal mode still exposes metadata and usually needs a homeserver fetch for details. [Matrix push specification][matrix] · [Matrix encrypted events][matrix-e2e] |

**Conclusion.** A pre-scheduled reminder can be held on the device or by an always-on scheduler with only the fields required for delivery. New reminders derived from locked data need a reachable authorized component. A poll hint delivered while that data is locked cannot supply its contents. Apple background pushes can be throttled and Android exact alarms have permission and scheduling limits. [Apple background pushes][apple-background] · [Apple local notifications][apple-local] · [Android alarms][android-alarms] · [ntfy][ntfy]

## What was not measured or checked

No local or remote benchmarks, builds, machines, guest images, OS/client combinations, passkey enrollments, provider turns or notification delivery were tested. The available pages give no distribution for this owner's workload. Actual snapshot sizes, first-request latency, hardware and firmware behavior, agent-network isolation, secrets in RAM, platform-specific recovery and the bill at the intended fleet size remain unverified.

### Simplification opportunities

**Conclusion.** Reuse a listener across process upgrades and retain the existing in-memory unlock state across that process transition if the host remains up. Drive storage unlock and per-credential recovery through independent envelopes for one volume key. Use account-scoped identities in the client so aggregated views need no federation protocol. [systemd][sd-fd] · [Bitwarden][bw-prf] · [Thunderbird][thunderbird]

## What this means for the design

- **Conclusion.** A cold start can wake a locked VM. Transparent service after that start still depends on who supplies an unlock key. [cryptsetup][crypt-resume] · [Fly Proxy][fly-proxy]
- **Conclusion.** A snapshot made after unlock changes what “key only in memory” promises. A guest pause retains memory. [Firecracker snapshots][fc-snapshot] · [cryptsetup][crypt-suspend]
- **Conclusion.** State what powered-off storage protection covers and name the host's access to live guest memory separately. [Nextcloud encryption matrix][nc-sse] · [Firecracker snapshots][fc-snapshot]
- **Conclusion.** A locked-state snapshot can accelerate startup only if the saved RAM excludes sensitive state, including data cached before locking. [cryptsetup][crypt-suspend] · [Firecracker snapshots][fc-snapshot]
- **Conclusion.** Restore success needs separate checks for fresh identity, correct time, re-established connectivity and application readiness. [Randomness][fc-random] · [Networking][fc-net] · [Fly resume incident][fly-failure]
- **Conclusion.** Separate VM restore, first useful response, and time until owner unlock when comparing the wake paths. [Firecracker snapshots][fc-snapshot] · [Koyeb engineering][koyeb-eng]
- **Conclusion.** Agent VM network isolation needs its own routing and filtering proof. Snapshot uniqueness and VM isolation do not supply that proof. [Firecracker production guidance][fc-prod] · [Clone networking][fc-net]
- **Conclusion.** Test each credential path for decryption and recovery. A successful sign-in proves only authentication. [WebAuthn][webauthn] · [Bitwarden][bw-login]
- **Conclusion.** A rolling process upgrade and a cold VM start have different key lifetimes. Define the service behavior for each. [systemd][sd-fd] · [cryptsetup][crypt-resume]
- **Conclusion.** Per-account authorization and attribution can survive a client-side merge of search and notification results. [Thunderbird global search][thunderbird] · [Nextcloud Push v2][nc-push]
- **Conclusion.** Treat reminder timing, routing metadata and message contents as separate inputs when a relay continues running during lock. [ntfy][ntfy] · [Matrix][matrix] · [Apple local notifications][apple-local]

[fc-snapshot]: https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/snapshot-support.md
[fc-random]: https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/random-for-clones.md
[fc-net]: https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/network-for-clones.md
[fc-spec]: https://github.com/firecracker-microvm/firecracker/blob/main/SPECIFICATION.md
[fc-bench]: https://github.com/firecracker-microvm/firecracker/issues/2027
[fc-balloon]: https://github.com/firecracker-microvm/firecracker/blob/main/docs/ballooning.md
[fc-jailer]: https://github.com/firecracker-microvm/firecracker/blob/main/docs/jailer.md
[fc-prod]: https://github.com/firecracker-microvm/firecracker/blob/main/docs/prod-host-setup.md
[fc-kernel]: https://github.com/firecracker-microvm/firecracker/blob/main/docs/kernel-policy.md
[fc-version]: https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/versioning.md
[fc-readme]: https://github.com/firecracker-microvm/firecracker/blob/main/README.md
[fc-sev]: https://github.com/firecracker-microvm/firecracker/issues/2332
[fc-nested]: https://github.com/firecracker-microvm/firecracker/issues/1721
[vhive]: https://arxiv.org/abs/2101.09355
[aws-snap]: https://aws.amazon.com/blogs/compute/under-the-hood-how-aws-lambda-snapstart-optimizes-function-startup-latency/
[kvm-nesting]: https://docs.kernel.org/virt/kvm/x86/running-nested-guests.html
[qemu-snp]: https://www.qemu.org/docs/master/system/i386/amd-memory-encryption.html
[qemu-tdx]: https://www.qemu.org/docs/master/system/i386/tdx.html
[ch-snp]: https://github.com/cloud-hypervisor/cloud-hypervisor/blob/main/docs/amd_sev_snp.md
[ch-55]: https://github.com/cloud-hypervisor/cloud-hypervisor/releases/tag/v55.0
[ch-tdx]: https://github.com/confidential-containers/documentation/blob/main/quickstart.md
[amd]: https://www.amd.com/en/developer/sev.html
[amd-guide]: https://docs.amd.com/api/khub/documents/INrngTffrROOjZQGHd~2zw/content
[amd-small]: https://www.amd.com/en/products/processors/server/epyc/small-business.html
[fly]: https://docs.fly.io/reference/suspend-resume/
[fly-proxy]: https://fly.io/docs/launch/autostop-autostart/
[fly-failure]: https://community.fly.io/t/more-reliable-machine-resumes/26007
[koyeb-eng]: https://www.koyeb.com/blog/scale-to-zero-wake-vms-in-200-ms-with-light-sleep-ebpf-and-snapshots
[koyeb-doc]: https://www.koyeb.com/docs/run-and-scale/scale-to-zero
[koyeb-pricing]: https://www.koyeb.com/blog/avoid-cold-starts-with-scale-to-zero-light-sleep
[aws-idle]: https://docs.aws.amazon.com/lambda/latest/microvm-api/API_IdlePolicy.html
[aws-microvm]: https://docs.aws.amazon.com/lambda/latest/dg/microvms-launching.html
[aws-pricing]: https://aws.amazon.com/lambda/pricing/
[crypt-suspend]: https://man7.org/linux/man-pages/man8/cryptsetup-lukssuspend.8.html
[crypt-resume]: https://man7.org/linux/man-pages/man8/cryptsetup-luksresume.8.html
[luks-format]: https://gitlab.com/cryptsetup/LUKS2-docs
[one-white]: https://1password.com/files/1Password-White-Paper.pdf
[one-recovery]: https://support.1password.com/recovery-code-security/
[proton-web]: https://proton.me/support/drive-web-guide
[proton-support]: https://proton.me/support/drive
[proton-launch]: https://proton.me/blog/proton-drive-launch
[sn-private]: https://standardnotes.com/help/1/who-can-read-my-private-notes
[sn-recovery]: https://standardnotes.com/help/6/i-ve-forgotten-my-password-what-should-i-do
[nc-sse]: https://docs.nextcloud.com/server/stable/admin_manual/configuration_files/encryption_configuration.html
[nc-e2e]: https://docs.nextcloud.com/server/stable/user_manual/en/files/using_e2ee.html
[webauthn]: https://www.w3.org/TR/webauthn-3/#prf-extension
[apple-prf]: https://developer.apple.com/documentation/updates/authenticationservices
[webkit26]: https://webkit.org/blog/17862/webkit-features-for-safari-26-4/
[wk-bug]: https://bugs.webkit.org/show_bug.cgi?id=311099
[icloud]: https://support.apple.com/en-us/109016
[chrome-prf]: https://groups.google.com/a/chromium.org/g/blink-dev/c/iTNOgLwD2bI/m/-OpmzpHBCAAJ
[chrome-android]: https://chromium.googlesource.com/chromium/src/%2B/HEAD/components/webauthn/android/
[google-passkeys]: https://developers.google.com/identity/passkeys/supported-environments
[ff-mac]: https://bugzilla.mozilla.org/show_bug.cgi?id=1935280
[ff-key]: https://bugzilla.mozilla.org/show_bug.cgi?id=2036607
[ff-prf]: https://bugzilla.mozilla.org/show_bug.cgi?id=1863819
[ms-hello]: https://learn.microsoft.com/en-us/windows/security/identity-protection/hello-for-business/webauthn-apis
[ms-sdk]: https://github.com/microsoft/webauthn/blob/master/webauthn.h
[ms-bw]: https://github.com/bitwarden/clients/issues/23357
[one-prf]: https://1password.com/blog/encrypt-data-saved-passkeys
[one-release]: https://releases.1password.com/ios/stable/
[bw-provider]: https://contributing.bitwarden.com/architecture/deep-dives/passkeys/implementations/provider/browser-extension/
[bw-login]: https://bitwarden.com/help/login-with-passkeys/
[bw-prf]: https://contributing.bitwarden.com/architecture/deep-dives/passkeys/implementations/relying-party/prf/
[bw-recovery]: https://bitwarden.com/blog/how-to-retrieve-your-bitwarden-recovery-code/
[unix]: https://man7.org/linux/man-pages/man7/unix.7.html
[memfd]: https://man7.org/linux/man-pages/man2/memfd_create.2.html
[seals]: https://man7.org/linux/man-pages/man2/F_ADD_SEALS.2const.html
[sd-fd]: https://github.com/systemd/systemd/blob/main/docs/FILE_DESCRIPTOR_STORE.md
[sd-service]: https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html
[sd-socket]: https://www.freedesktop.org/software/systemd/man/latest/systemd.socket.html
[haproxy]: https://www.haproxy.com/documentation/haproxy-configuration-manual/2-7r1/management/
[obs-old]: https://obsidian.md/changelog/page/26/
[obs-alpha]: https://obsidian.md/changelog/2020-10-26-desktop-v0.9.7/
[obs-security]: https://obsidian.md/help/Extending%2BObsidian/Plugin%2Bsecurity
[obs-manifest]: https://docs.obsidian.md/Reference/Manifest
[nc-first]: https://nextcloud.com/blog/press_releases/pr20160614/
[nc-store]: https://docs.nextcloud.com/server/stable/developer_manual/app_publishing_maintenance/publishing.html
[nc-sign]: https://docs.nextcloud.com/server/stable/developer_manual/app_publishing_maintenance/code_signing.html
[nc-app-info]: https://docs.nextcloud.com/server/stable/developer_manual/app_development/info.html
[nc-upgrade]: https://docs.nextcloud.com/server/stable/admin_manual/maintenance/upgrade.html
[appapi]: https://github.com/nextcloud/app_api
[appapi-dev]: https://docs.nextcloud.com/server/stable/developer_manual/exapp_development/Introduction.html
[ocm]: https://nextcloud.com/fr/blog/nextcloud-pushes-forward-open-cloud-mesh-api-with-proposal-for-1-0-release/
[nc-fed]: https://docs.nextcloud.com/server/latest/admin_manual/configuration_files/federated_cloud_sharing_configuration.html
[nc-talk]: https://nextcloud.com/blog/how-federated-chat-works-in-nextcloud-talk/
[nc-hub]: https://nextcloud.com/blog/press_releases/hub26winter/
[thunderbird]: https://support.mozilla.org/en-US/kb/global-search
[tb-folders]: https://support.mozilla.org/en-US/kb/switching-folder-pane-view
[tb-notify]: https://support.mozilla.org/en-US/kb/new-mail-notifications
[nc-mobile]: https://nextcloud.com/features/
[mast-app]: https://apps.apple.com/us/app/mastodon/id1571998974
[mast-search]: https://docs.joinmastodon.org/methods/search/
[mast-notify]: https://docs.joinmastodon.org/methods/notifications/
[ntfy]: https://docs.ntfy.sh/config/#ios-instant-notifications
[ntfy-subscribe]: https://docs.ntfy.sh/subscribe/phone/
[nc-push]: https://github.com/nextcloud/notifications/blob/master/docs/push-v2.md
[nc-push-blog]: https://nextcloud.com/blog/nextclouds-push-notifications-for-ios-and-android/
[matrix]: https://spec.matrix.org/latest/push-gateway-api/
[matrix-e2e]: https://spec.matrix.org/latest/client-server-api/#end-to-end-encryption
[apple-local]: https://developer.apple.com/documentation/usernotifications/scheduling-a-notification-locally-from-your-app
[apple-background]: https://developer.apple.com/documentation/usernotifications/pushing-background-updates-to-your-app
[android-alarms]: https://developer.android.com/develop/background-work/services/alarms
[hetzner]: https://docs.hetzner.com/storage/storage-share/faq/security/
[apple-parity]: https://developer.apple.com/forums/thread/764730
[safe-recovery]: https://docs.safehanded.com/security/devices/
[obs-beta]: https://news.ycombinator.com/item?id=23324697
[nc-hub7]: https://nextcloud.com/blog/press_releases/nextcloud-hub-7-strengthens-platform-with-unified-search-global-out-of-office-and-phone-integration/
[appapi-admin]: https://docs.nextcloud.com/server/stable/admin_manual/exapps_management/AppAPIAndExternalApps.html
