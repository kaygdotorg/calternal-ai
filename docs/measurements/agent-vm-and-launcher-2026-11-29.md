# Agent VM and launcher measurements, 2026-11-29

## Decision summary

- The guest reached public HTTPS, DNS and STUN. All 14 protected-address probes failed. Host rules still blocked the probes after guest root changed its own rules and routes. Guest HTTPS reached 29.3 MiB/s versus 77.2 MiB/s on the host. Reused HTTPS round trips were 4.25 versus 3.41 ms p50.
- The agent VM used 154, 278, 443 and 980 MiB of host PSS with 0, 1, 3 and 10 idle Node containers. Cold start to those states took 0.88, 1.11, 1.51 and 2.95 s p50.
- Claude Code reached its sign-in menu in 0.77 s p50. Guest used RAM there was 276 MiB p50, against 184 MiB before launch. No sign-in or model turn ran.
- The 8 GiB workspace occupied 198 MiB plain or 214 MiB with LUKS2 when empty. The 32 GiB workspace occupied 774 or 662 MiB. A 1 GiB write added about 1 GiB to each.
- The TCP front door answered in 0.96 ms awake, 1.02 ms paused, 48 ms from snapshot and 1.02 s cold, at p50. All 20 requests in each simultaneous wake test answered within 24 ms paused, 643 ms from snapshot and 4.12 s cold. A WebSocket echo passed.
- LUKS suspend took 6 ms p50. The full snapshot took 3.02 s, restore took 4 ms, and key delivery plus resume took 733 ms. All five writes passed. Guest RAM can still hold plaintext and other copies of the key.
- The sealed-memfd handoff with request draining answered all 2,398 probes. The longest interval between answers was 2.25 ms.
- Two restores of one snapshot gave different sampled random bytes, the same boot ID and a stale wall clock. Both guests logged VMGenID reseeding.

## Method

The measurements ran on `calternal-perf-02-backup01` under `/usr/local/bin/perf-lock.sh`. The outer VM has four cores and 7.7 GiB of RAM. Firecracker 1.16.1 ran on nested KVM. The coordinator confirmed that the idle VPN and Docker services were expected. The run left them in place. Perf-01 supplied read-only reference scripts. No timings came from perf-01 or hd01.

The harness adapted the earlier Firecracker API, serial and vsock control, rootless cgroup delegation, and median and nearest-rank p95 methods. The kernel, Linux 6.1.188+, came from the staged perf-02 guest image. The lock test's kernel is identified separately. Host PSS is the Firecracker process's `smaps_rollup` PSS. Guest used RAM is `MemTotal − MemAvailable`. All tables report elapsed measurements including their stated transport. Very small sample counts make p95 close to or equal to max. Raw observations, failed attempts and lifecycle evidence are in the [JSON companion](agent-vm-and-launcher-2026-11-29.json). Prototype scripts and logs are in `~/calternal-ai-agent-vm` on perf-02. [Hybrid benchmark](sandbox-hybrid.md) · [Container and VM benchmark](sandbox-containers-vs-microvms.md) · [Earlier VM launcher harness](https://git.kayg.org/kayg/calternal-ai/src/branch/lane/vm-measure/perf/vm-final)

## 1. Agent network

The agent had a host-owned TAP in a dedicated host network namespace. Kernel masquerading took place in that namespace. A second TAP and slirp4netns carried permitted traffic to the host uplink. The existing Docker IPv4 forwarding policy is DROP. This setup kept the test separate from Docker and the overlay services. Guest IPv6 was enabled for the negative probes. The host policy denied all guest IPv6. The limits include public IPv6 egress, broad destination coverage, and every possible network layout.

The guest got HTTP 200, a DNS answer over UDP from 1.1.1.1, and a STUN binding success with the matching transaction ID. All 13 locally bound canaries answered their positive controls. No guest connected to the TAP gateway, host LAN, VPN or Docker addresses, the isolated VPN-, LAN- and link-local-range canaries, IPv4 or IPv6 loopback, IPv6 host addresses or the slirp gateway. The loopback literals resolved inside the guest and were refused there. The slirp gateway probe covered the alias for host loopback. All other protected probes timed out. No canary registered a connection from the guest. The ingress filter dropped protected-address traffic before forwarding.

Guest root flushed its own nftables rules and changed loopback routes before the negative probes. A separate attempt used a different guest source address and timed out on an otherwise reachable HTTPS target. The host source check counted its packets. The main run counted 21 IPv6 and eight blocked IPv4 packets at ingress. These are checks against controlled listeners and the recorded routing configuration. They establish no general guest escape result.

Curl downloaded 10,000,000 bytes from the same CDN URL in alternating host and guest trials. The IP could change between requests. Reused HTTPS round trips were timed from request dispatch to full response over a warm TLS socket to the same fixed IPv4 endpoint. They include the remote handler and application stack.

| Path and metric | n | p50 | p95 | max |
| --- | ---: | ---: | ---: | ---: |
| Direct host throughput, MiB/s | 7 | 77.24 | 79.69 | 79.69 |
| Guest throughput, MiB/s | 7 | 29.34 | 29.55 | 29.55 |
| Direct host connect phase, ms | 7 | 1.90 | 2.06 | 2.06 |
| Guest connect phase, ms | 7 | 204.51 | 205.52 | 205.52 |
| Direct host HTTPS round trip, ms | 20 | 3.41 | 4.22 | 4.39 |
| Guest HTTPS round trip, ms | 20 | 4.25 | 5.31 | 5.87 |

The full rules loaded into the host network namespace follow. The JSON has the live rules with counters.

```nft
table inet avm2911 {
    set blocked4 {
        type ipv4_addr
        flags interval
        elements = { 0.0.0.0/8, 10.0.0.0/8, 100.64.0.0/10, 127.0.0.0/8,
                     169.254.0.0/16, 172.16.0.0/12, 192.0.0.0/24, 192.0.2.0/24,
                     192.168.0.0/16, 198.18.0.0/15, 198.51.100.0/24,
                     203.0.113.0/24, 224.0.0.0/3 }
    }
    chain ingress_guest {
        type filter hook prerouting priority raw; policy accept;
        iifname "avm0" meta nfproto ipv6 counter drop
        iifname "avm0" ip saddr != 192.0.2.2 counter drop
        iifname "avm0" ip daddr @blocked4 counter drop
        iifname "avm0" fib daddr type local counter drop
    }
    chain input_guest {
        type filter hook input priority filter; policy accept;
        iifname "avm0" counter drop
    }
    chain forward_guest {
        type filter hook forward priority filter; policy drop;
        iifname "avm0" oifname "tap0" ip protocol { tcp, udp } ct state { new, established } counter accept
        iifname "tap0" oifname "avm0" ct state { established, related } counter accept
        counter drop
    }
    chain nat_egress {
        type nat hook postrouting priority srcnat; policy accept;
        oifname "tap0" ip saddr 192.0.2.2 counter masquerade
    }
}
```

## 2. Agent VM size

The main fixture used two vCPUs and 1 GiB guest RAM. Each container ran an idle Node 24.22.2 process with a touched 64 MiB buffer. The buffer represents a working-set assumption. Rootless Podman 6.1.4 used a shared read-only tool closure and an ext4 backing disk. The size runs created the 1-, 3- and 10-container cohorts sequentially in each fresh VM, with removal between cohorts. The timer for each cohort included starting them and checking `podman exec true`. Five memory samples per cohort per VM were taken after two seconds.

Cold timing started before backing disk creation and ended when Podman was ready or all containers passed the readiness command. Each cold profile used a fresh VM. The PSS and used-RAM samples come from a separate set of three boots with five samples per state per boot.

| Idle Node containers | Cold n | Cold start ms p50 / p95 / max | Memory n | Guest used MiB p50 / p95 / max | VMM PSS MiB p50 / p95 / max |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 3 | 882 / 894 / 894 | 15 | 143 / 143 / 143 | 154 / 156 / 156 |
| 1 | 3 | 1,109 / 1,161 / 1,161 | 15 | 243 / 243 / 243 | 278 / 278 / 278 |
| 3 | 3 | 1,511 / 1,549 / 1,549 | 15 | 401 / 408 / 408 | 443 / 446 / 446 |
| 10 | 3 | 2,953 / 2,961 / 2,961 | 15 | 917 / 930 / 930 | 980 / 980 / 980 |

The public npm package Claude Code 2.1.332 ran in a clean rootless container. It used a PTY and a fresh temporary home. The harness accepted only the default theme. Startup needed unauthenticated access to Anthropic's connectivity check. Two versions failed before sign-in with container networking disabled. Install and package reads warmed this 1.5 GiB guest before the measurements. The before-launch PSS was 646 MiB and guest used memory was 184 MiB. The login menu stayed open in all five trials. No sign-in files were supplied, no sign-in option was chosen and no model turn ran.

| Claude Code metric | n | p50 | p95 | max |
| --- | ---: | ---: | ---: | ---: |
| Container start to sign-in menu, ms | 5 | 773 | 860 | 860 |
| Guest used RAM while waiting, MiB | 15 | 276 | 286 | 286 |
| VMM PSS while waiting, MiB | 15 | 646 | 650 | 650 |
| Container cgroup memory while waiting, MiB | 15 | 443 | 450 | 450 |

VMM PSS includes pages touched during installation. Container cgroup memory also includes file cache. These totals do not isolate the CLI process's resident working set.

The earlier hybrid study used a 2-vCPU, 4-GiB guest for its published memory table. It measured 271, 354, 407 and 634 MiB VMM PSS at 0, 1, 3 and 10 idle threads. Those threads mainly held a timer and a checkout. This run used a smaller guest with a different base image and larger per-Node working set. The earlier 2-vCPU, 1-GiB variant took 4.87 s p50 to runtime readiness and 6.69 s to its first container, including disk preparation. The current timer includes disk preparation and Podman fixture setup. The two runs were on different outer hosts. [Hybrid benchmark](sandbox-hybrid.md)

## 3. Workspace disk

Plain and encrypted images were sparse files on the host ext4 filesystem. The LUKS2 format used Argon2id with a fixed 4 iterations, 32 MiB and one lane. Creation includes truncate, opening or attaching the backing device, ext4 format and sync. ext4 had eager journal and inode-table initialization. The warm replay wrote the same 1 GiB actually downloaded from the public Linux source archive, repeating the archive and using a partial last transfer. This measures allocation and synced writes for fixed bytes across the four layouts. Download time is separate. The Nix store used a path on an attached workspace disk inside a rootless container.

The host fetched 1 GiB in 13.75 s including its final sync (n=1). Allocated bytes were identical within each layout, so the displayed size is also its p95 and max. The reason for the lower allocated baseline of the 32 GiB LUKS2 image was not isolated.

| Logical GiB | Layout | n | Create ms p50 / p95 / max | Write and sync ms p50 / p95 / max | Empty MiB | Filled MiB |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 8 | ext4 | 3 | 302 / 457 / 457 | 4,323 / 4,948 / 4,948 | 198.2 | 1,222.2 |
| 8 | LUKS2 + ext4 | 3 | 1,114 / 1,348 / 1,348 | 4,620 / 4,641 / 4,641 | 214.0 | 1,238.0 |
| 32 | ext4 | 3 | 243 / 249 / 249 | 4,327 / 4,712 / 4,712 | 774.4 | 1,798.5 |
| 32 | LUKS2 + ext4 | 3 | 2,317 / 3,211 / 3,211 | 4,539 / 5,330 / 5,330 | 662.4 | 1,686.5 |

Nix 2.35.6 copied the GNU Hello 2.12.3 closure from the public binary cache through the guest filter. The first invocation used an empty workspace store. The second used the same on-disk store. Both checked for the installed executable. Timings include Podman launch and the file check.

| GNU Hello installation | n | p50 ms | p95 ms | max ms |
| --- | ---: | ---: | ---: | ---: |
| Empty destination store | 4 | 738 | 884 | 884 |
| Existing destination store | 4 | 404 | 454 | 454 |

## 4. Front door

The TCP front door listened on the host namespace's loopback. Each stand-in ran a resident Node HTTP server reached by a private TAP. Each VM had one vCPU and 256 MiB of configured RAM. Requests selected the VM by name. The proxy forwarded raw bytes after reading the request headers. Timing ended on receipt of the full two-byte HTTP body. Warm direct and proxied requests alternated in pairs. The WebSocket check sent a masked client text frame and checked the echoed text and handshake. There was one burst of twenty simultaneous client requests per sleep state. Burst samples share the same host and are correlated. Snapshot restore used files on local storage and the host page cache was left alone.

| State | Single n | Single ms p50 / p95 / max | Burst n | Burst per-owner ms p50 / p95 / max |
| --- | ---: | ---: | ---: | ---: |
| Awake | 40 | 0.96 / 2.32 / 3.63 | — | — |
| Paused in RAM | 8 | 1.02 / 2.28 / 2.28 | 20 | 15.88 / 22.76 / 23.79 |
| Restored snapshot | 8 | 47.65 / 58.37 / 58.37 | 20 | 540.29 / 637.50 / 642.66 |
| Cold | 8 | 1,024 / 1,030 / 1,030 | 20 | 3,783 / 4,066 / 4,114 |

| Warm baseline and overhead | n | p50 ms | p95 ms | max ms |
| --- | ---: | ---: | ---: | ---: |
| Direct to guest | 40 | 0.72 | 2.32 | 4.28 |
| Paired added proxy latency | 40 | 0.15 | 1.80 | 2.54 |

The listening proxy and lifecycle process used 13.18 MiB PSS (n=1), including the Python runtime. All measured TCP requests returned a complete response. The proxy also logged nine backend connection resets. The cold timing used a provisioned image and excluded passkey and disk unlock.

There was a separate vsock-backed prototype. Existing listeners accepted new traffic after snapshot restore. A bare pause and resume timed out on the single-owner and burst tests. The old hybrid benchmark observed the same failure. The TCP prototype used new backend connections throughout. Existing streams across sleep, production authentication, TLS, public routing, and storage-cold snapshot restore were outside this test. [Firecracker snapshot and vsock behavior](https://github.com/firecracker-microvm/firecracker/blob/v1.16.1/docs/snapshotting/snapshot-support.md#vsock-device-reset)

## 5. Lock before sleep

The original 6.1.188+ guest lacked dm-crypt. This sequence used the existing Debian 6.12.117 kernel and a small initramfs with the needed modules. The 1 GiB guest opened a disposable LUKS2 volume. After suspend and snapshot, the VMM exited. A fresh VMM restored from disk. The host transferred the disposable unlock passphrase to `luksResume` over a new vsock connection. A synced write and readback passed in all five trials.

| Step | n | p50 ms | p95 ms | max ms |
| --- | ---: | ---: | ---: | ---: |
| LUKS suspend | 5 | 6.14 | 6.27 | 6.27 |
| VMM pause | 5 | 0.34 | 0.36 | 0.36 |
| Write full RAM snapshot | 5 | 3,018 | 3,989 | 3,989 |
| VMM exit | 5 | 63.63 | 63.71 | 63.71 |
| Start VMM and load snapshot | 5 | 4.32 | 4.52 | 4.52 |
| Connect vsock, deliver key and resume | 5 | 733 | 776 | 776 |
| Write, sync and read back | 5 | 30.99 | 51.37 | 51.37 |

`luksSuspend` clears the active dm-crypt key and blocks volume I/O. A process holding the key or passphrase, a keyring entry, and buffers in IPC or unlock code can retain copies. Open application buffers, filesystem page cache, in-kernel metadata and freed pages can retain plaintext. Firecracker's memory snapshot captures guest RAM, so closing a process or dropping page cache alone cannot establish that the snapshot is clear. A server would have to quiesce requests, flush and unmount the volume, clear credential holders and IPC, and establish that all affected guest pages were wiped, including freed pages, before storing RAM. A snapshot made before the data volume is unlocked gives a simpler source of clean guest state. A snapshot taken after using the disk needs a verified scrubbing design if it is required to contain neither credential material nor plaintext. No memory was searched for either. [cryptsetup luksSuspend](https://github.com/mbroz/cryptsetup/blob/main/man/cryptsetup-luksSuspend.8.adoc) · [Firecracker snapshot contents](https://github.com/firecracker-microvm/firecracker/blob/v1.16.1/docs/snapshotting/snapshot-support.md#overview)

## 6. Key handoff

Process A sealed a memfd holding 32 fixture bytes. A passed the memfd and the existing TCP listener over a Unix socket using `SCM_RIGHTS`. B ran under a different Python executable, checked the bytes and seals, started accepting, and acknowledged. A stopped accepting, drained its worker and exited. The no-drain attempt lost 30 probes across 30 handoffs. The drained version answered all 2,398 probes across 30 handoffs. The probe reports the observed interval between answers. It cannot resolve an outage shorter than the sampling interval that does not affect a probe.

| Metric | n | p50 ms | p95 ms | max ms |
| --- | ---: | ---: | ---: | ---: |
| Upgrade trigger to B acknowledgement | 30 | 19.85 | 20.91 | 21.86 |
| Longest inter-answer interval in each trial | 30 | 0.51 | 2.03 | 2.25 |

Descriptor passing works within one kernel. A full guest replacement needs an owner of the external listening socket that survives either guest, exclusive transfer of writable disk ownership, and a channel to deliver the unlock material to the new guest. An authorized host process can hold that material in RAM through the switchover and deliver it over a bound, authenticated channel after validating the new guest. If the handoff has no live key holder, the owner must unlock again. Outstanding requests and any stream state need their own drain or reconnect behavior. Seals protect the memfd against writes, resizing and seal changes. File descriptor access still permits reads.

## 7. Snapshot safety

Both restores of the exact same snapshot printed different first sampled 32-byte strings from `/dev/urandom`. They printed the same boot ID as before the snapshot. The 6.1.188+ guest had VMGenID and VMClock compiled in. Both guests logged a kernel CSPRNG reseed after their VMGenID notification. They used `kvm-clock`. Guest epoch time still showed the snapshot-time second and was about 8 and 9 seconds behind the host. No wall-clock correction was invoked.

Firecracker advises deleting saved boot seed files before snapshotting and synchronizing the guest wall clock after restore. The optional `clock_realtime` load flag can advance x86 KVM-clock on a compatible host. VMGenID triggers kernel reseeding after the guest handles the interrupt. It leaves a short race and does not refresh copied user-space state. Applications that need uniqueness must wait for reseed before use and reset their own cached randomness, tokens and identifiers. The two samples test post-restore behavior at the first probe and do not establish behavior in the interrupt race window. The earlier launcher harness used a kernel reseed acknowledgement and explicitly refreshed the Node/OpenSSL state. [Firecracker clone entropy](https://github.com/firecracker-microvm/firecracker/blob/v1.16.1/docs/snapshotting/random-for-clones.md) · [Firecracker clock and snapshot state](https://github.com/firecracker-microvm/firecracker/blob/v1.16.1/docs/snapshotting/snapshot-support.md#loading-snapshots)

## Limits and cleanup

The runs measured nested KVM, one test host, public IPv4 egress, and disposable workloads. They did not cover paid agent turns, overlay enrollment, alternate address layouts, production ingress or authentication, bare-metal performance, durability across power loss, or loaded-fleet capacity.

The JSON contains full `nft list ruleset` and `ip link` output before and after. The root nftables rules differed only in packet and byte counters. Root `ip link`, loop-device and device-mapper inventories matched byte-for-byte. Both temporary host namespaces, the VMMs, the slirp process and the fixture images were gone at the final check.

## Simplification opportunities

The launcher used one new backend connection for all wake paths. The disk allocation comparison reused one downloaded byte stream across all layouts. The TCP and WebSocket checks used the same listener and route.
