# Owner microVM research data

Collected on hd01 on **2026-11-29**. See the [report](owner-vm-design-2026-11-29.md) for interpretation. These are source observations and query notes. There are no lane-generated measurements.

## Published values as collected

| Source | Endpoint or condition | Values in source | Published sample count |
| --- | --- | --- | --- |
| [Firecracker specification](https://github.com/firecracker-microvm/firecracker/blob/main/SPECIFICATION.md) | VMM start to API socket availability | ≤8 CPU ms. 6–60 ms wall time, typically ~12 ms. | Not found |
| [Firecracker specification](https://github.com/firecracker-microvm/firecracker/blob/main/SPECIFICATION.md) | InstanceStart to minimal guest endpoint on specified hosts | ≤125 ms | Not found |
| [Firecracker issue 2027](https://github.com/firecracker-microvm/firecracker/issues/2027) | Snapshot load, i7-8700, 2 vCPU, 512 MB guest, 2020 | 13.352, 29.512, 29.562, 31.069, 33.036 ms. Target <5 ms. | 5 |
| [AWS SnapStart engineering](https://aws.amazon.com/blogs/compute/under-the-hood-how-aws-lambda-snapstart-optimizes-function-startup-latency/) | Snapshot L2 cache fetch per 512 KB chunk | Typically single-digit ms | Not found |
| [Firecracker ballooning](https://github.com/firecracker-microvm/firecracker/blob/main/docs/ballooning.md) | Guest delay for free page reporting | ~2 s. Host-triggered free page hinting averages ~200 ms for a 1 GB VM in the project's example. | Not found |
| [Fly.io suspend](https://docs.fly.io/reference/suspend-resume/) | Machine resume | A few hundred ms | Not found |
| [Fly.io incident](https://community.fly.io/t/more-reliable-machine-resumes/26007) | Resumes affected by API socket race before fix | ~0.6% | Not found |
| [Koyeb release](https://www.koyeb.com/blog/avoid-cold-starts-with-scale-to-zero-light-sleep) | CPU Light Sleep / Deep Sleep, incoming request to app ready as described | ~200 ms / 1–5 s. Planned Light Sleep GA price 15% of active price per second. | Not found |
| [AWS MicroVM pricing](https://aws.amazon.com/lambda/pricing/) | Maximum quoted suspension interval | 8 hours. Snapshot storage charges during suspend. | Not applicable |
| [Firecracker kernel policy](https://github.com/firecracker-microvm/firecracker/blob/main/docs/kernel-policy.md) | 4 KiB host kernels | 5.10 since Firecracker 1.0.0, minimum support through 2024-01-31. 6.1 since 1.5.0, through 2025-10-12. 6.18 since 1.16.0, through 2028-05-28. | Not applicable |

The five historical snapshot-load samples yield n = 5, p50 = 29.562 ms, p95 = 33.036 ms and max = 33.036 ms by nearest rank. With five samples, p95 is the maximum. This is a calculation from the source's samples. [Firecracker issue 2027](https://github.com/firecracker-microvm/firecracker/issues/2027)

## Source retrieval log

Firecrawl used a five-result limit. Example query strings below reproduce the first search pass. An HTTP 429 marks the requests that returned no result list. Direct reading and web search supplemented those requests. All linked pages in this ledger were read on the date above.

| Question | Firecrawl inputs and result notes |
| --- | --- |
| Firecracker | `Firecracker snapshotting full diff restore latency VMGenID entropy clocks jailer free page reporting host kernel` surfaced snapshot support. `AMD SEV-SNP supported CPU EPYC Ryzen Cloud Hypervisor QEMU Intel TDX Firecracker nested virtualization` surfaced the two VMM issue trackers. The [Cloud Hypervisor 55.0 release notes](https://github.com/cloud-hypervisor/cloud-hypervisor/releases/tag/v55.0) superseded the older issue thread for support status. Firecrawl scraped [snapshot-support](https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/snapshot-support.md). |
| Sleeping VMs | `Fly.io Machines suspend resume autostop engineering suspend latency issues billing Northflank Koyeb scale zero microVM` surfaced [Fly suspend docs](https://docs.fly.io/reference/suspend-resume/). `Koyeb deep sleep light sleep microVM wake 200ms billing engineering Scale to Zero` surfaced the engineering write-up and docs. Both [Fly suspend](https://docs.fly.io/reference/suspend-resume/) and [Koyeb engineering](https://www.koyeb.com/blog/scale-to-zero-wake-vms-in-200-ms-with-light-sleep-ebpf-and-snapshots) were scraped. A narrower Fly incident query returned HTTP 429. |
| Encryption | `cryptsetup luksSuspend luksResume kernel memory key cache plaintext filesystem pages` and `Proton Drive 1Password Standard Notes Nextcloud zero access encryption cannot read data limitations metadata wording` returned HTTP 429. Read the [cryptsetup man page](https://man7.org/linux/man-pages/man8/cryptsetup-lukssuspend.8.html) and the product sources in the report. |
| Passkeys | `WebAuthn PRF support Safari iOS macOS Chrome Firefox Android Windows Hello iCloud Keychain 1Password Bitwarden passkeys PRF` surfaced an independent compatibility lead. `WebAuthn PRF encryption recovery code passkey Bitwarden PRF recovery key second device synced` surfaced [Bitwarden's vault-unlock guide](https://bitwarden.com/help/login-with-passkeys/). Scraped it and [WebAuthn L3](https://www.w3.org/TR/webauthn-3/). A narrower WebKit/Firefox query returned HTTP 429. |
| Process handoff | `Linux zero downtime upgrade SCM_RIGHTS memfd seals systemd file descriptor store restart failure HAProxy` surfaced [HAProxy's management guide](https://www.haproxy.com/documentation/haproxy-configuration-manual/2-7r1/management/). Context7 found the systemd lifecycle rules. |
| Plugins and clients | `Obsidian first public release 2020 plugin API 0.9.7 community plugin review minimum app version` had mostly secondary results. A second Obsidian search returned HTTP 429. `Nextcloud first release 2016 app API inherited ownCloud ExApps AppAPI rationale Open Cloud Mesh federation apps limits` surfaced [AppAPI](https://github.com/nextcloud/app_api) and [OCM](https://nextcloud.com/fr/blog/nextcloud-pushes-forward-open-cloud-mesh-api-with-proposal-for-1-0-release/). `Nextcloud Android iOS multiple accounts notifications search Thunderbird global search all accounts Element multi accounts Mastodon` surfaced [Nextcloud feature descriptions](https://nextcloud.com/features/). Scraped the [sharing configuration](https://docs.nextcloud.com/server/latest/admin_manual/configuration_files/federated_cloud_sharing_configuration.html). |
| Push | `ntfy iOS upstream push Nextcloud push proxy encrypted Matrix push gateway event_id_only APNs FCM` and the narrower Nextcloud push/federation search returned HTTP 429. Firecrawl scrapes returned [ntfy configuration](https://docs.ntfy.sh/config/) and [Matrix Push Gateway API](https://spec.matrix.org/latest/push-gateway-api/). Read [Nextcloud Push v2](https://github.com/nextcloud/notifications/blob/master/docs/push-v2.md) directly. |

| Context7 lookup | Result |
| --- | --- |
| `firecracker` → `/firecracker-microvm/firecracker` | Snapshot and randomness sections. The linked [randomness guide](https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/random-for-clones.md) records the kernel reseed window. |
| `systemd` → `/systemd/systemd` | [Descriptor store lifecycle](https://github.com/systemd/systemd/blob/main/docs/FILE_DESCRIPTOR_STORE.md). Restart jobs preserve descriptors. Stop and start can lose them. Explicit preservation modes vary at terminal failure or unit unload. |
| `webauthn` → `/go-webauthn/webauthn` | Registration PRF capability probe and per-credential input options. The source library points to the [W3C extension](https://www.w3.org/TR/webauthn-3/#prf-extension) for behavior. |
| `nextapp` | No relevant library index found. Read the [AppAPI repository](https://github.com/nextcloud/app_api) and [developer manual](https://docs.nextcloud.com/server/stable/developer_manual/exapp_development/Introduction.html) directly. |
