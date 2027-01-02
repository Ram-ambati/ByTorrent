# ByTorrent Architecture

> **Status:** M0–M10 Verified (4-Tab Material 3 UI, Real Magnet Engine, Delete/Stop Fix, Custom Icon & CLI `fetch-magnet`) · Tokio Architecture (M0–M12)  
> **App Language:** Java 11 (Android XML Views + Material 3)  
> **Engine Language:** Rust + **Tokio** (custom, platform-agnostic BitTorrent engine)  
> **Native Bridge:** JNI (initial integration; swappable behind thin adapter if needed)  
> **Database:** SQLite via Room  
> **Test Log:** [testing-results.md](testing-results.md)

---

## 1. Product Identity & Vision

> **ByTorrent:** An intelligent, production-grade BitTorrent client that uses every available network intelligently, maximizes download performance, and remains reliable under real-world conditions.

Three core pillars define everything in this architecture:

1. **True multi-network downloading** — Intelligently schedule peer connections across **Wi-Fi**, **Cellular**, and **Ethernet** (where Android/hardware permits), with graceful fallback to single-network mode.
2. **Reliability** — Transfers survive network switching, disconnects, app process termination, OS limits, device restarts, low storage, and malformed peer traffic.
3. **Transparency** — Users see real, measured per-network speeds, active connection counts, data consumption, and clear reasons for scheduler decisions (never passing off OS estimates as measured throughput).

### Reality Check on Multi-Network Aggregation
Ordinary TCP connections cannot be split across Wi-Fi and cellular. Aggregation comes from maintaining **multiple independent peer connections bound to different network interfaces** sharing one torrent piece/block scheduler. Actual gains depend on swarm peer availability, link stability, carrier policies, OEM behavior, and radio hardware—so graceful single-network fallback is a core requirement, not an edge case.

---

## 2. Locked Technology Stack

| Component | Decision | Rationale |
|---|---|---|
| **Android language** | Java 11 | Matches existing project config and team choice. No Kotlin runtime required. |
| **UI** | XML Views + Material 3 | Builds directly on existing `appcompat` + `material` setup. |
| **Torrent engine** | Custom Rust engine (from scratch) | Full control over socket binding, per-network state, security hardening, and scheduling. |
| **Async runtime** | **Tokio** | Scales cleanly to many concurrent peers, timers, trackers, DHT, and async disk coordination. |
| **Android integration** | JNI (`native` methods in Java) | Thin, direct bridge passing primitives, handles, and batched snapshots. |
| **Network discovery** | Android `ConnectivityManager` | Tracks Wi-Fi, Cellular, Ethernet, metered status, validation, and `NetworkHandle` IDs. |
| **Native network binding** | Android NDK (`multinetwork.h`) | Binds Rust sockets (`android_setsocknetwork`) and resolves DNS per network (`android_getaddrinfofornetwork`). |
| **App database** | SQLite via **Room** (Java annotation processor) | Versioned schema migrations, typed queries, reliable UI/queue persistence. |
| **Background execution** | Foreground Service (+ transfer-job evaluation) | Long-running transfers with `onTimeout` checkpointing on Android 15+ (`targetSdk = 37`). |
| **Build system** | Gradle (AGP `9.5.3`) + Cargo / `cargo-ndk` | Keeps Android and Rust builds cleanly decoupled. |
| **Testing** | Rust unit/integration/simulator tests + Android instrumentation tests | Deterministic desktop testing before on-device validation. |
| **Crash reporting** | Sentry (or equivalent, opt-in/privacy-respecting) | Added in pre-release hardening (M11–M12). |

### Current Project Baseline
- **Package / Namespace:** `com.example.bytorrent`
- **SDK Levels:** `minSdk = 29`, `compileSdk = 37`, `targetSdk = 37`
- **Rust Toolchain (Verified M3):** `rustc 1.101.0`, `aarch64-linux-android`, `cargo-ndk 4.1.2`, Android NDK `30.0.16248370`
- **Keep Rules:** `app/src/main/keepRules/rules.keep` (keeps `NativeEngine` JNI signatures)
- **Ignored Build/Local Artifacts:** `/engine/target/`, `/app/src/main/jniLibs/`, `/temp/`

---

## 3. High-Level System Architecture

The torrent protocol engine stays **strictly independent of Android** so the same Rust core can target Android, Windows, Linux, and future companion apps.

```mermaid
flowchart TD
    subgraph Android["Android App (Java 11 + XML/Material 3)"]
        UI["5-Section UI (Dashboard / Details / Network Monitor / Library / Settings)"]
        SVC["Foreground Service & Job Scheduler"]
        PERM["Permissions & Notifications"]
        NETMON["NetworkMonitor (ConnectivityManager)"]
        ROOM["App DB (SQLite / Room) & File Export UI"]
    end

    subgraph Bridge["JNI Boundary (Thin Adapter)"]
        JNI["NativeEngine (Java native methods & callbacks)"]
        SHIM["bytorrent-android (JNI cdylib + NDK multinetwork)"]
    end

    subgraph Core["bytorrent-core (Rust + Tokio, Platform-Agnostic)"]
        subgraph Torrent["torrent/"]
            META["metadata / trackers / discovery (DHT, PEX)"]
            PEER["peers / protocol / upload"]
            PIECE["pieces / scheduler / verification"]
            STORE["storage / resume"]
        end
        subgraph Net["network/"]
            TRANS["transport trait (socket + DNS)"]
            NSCHED["adaptive multi-network scheduler"]
            MON["per-network monitoring (RTT, loss, throughput)"]
            POL["policies & quota enforcer"]
        end
    end

    subgraph Paths["Multiple Network Paths"]
        WIFI["Wi-Fi"]
        CELL["Cellular"]
        ETH["Ethernet"]
    end

    UI <--> SVC
    UI <--> ROOM
    SVC <--> PERM
    NETMON -->|"NetworkHandle + metadata"| SVC
    SVC <--> JNI
    JNI <--> SHIM
    SHIM <--> Torrent
    SHIM <--> Net

    Torrent <--> NSCHED
    NSCHED --> POL
    NSCHED <--> MON
    PEER --> TRANS
    META --> TRANS
    TRANS --> SHIM

    SHIM --> WIFI
    SHIM --> CELL
    SHIM --> ETH
```

---

## 4. Repository & Modular Engine Layout

```text
ByTorrent/
├── app/                                      # Android application module (Java 11)
│   └── src/main/
│       ├── java/com/example/bytorrent/
│       │   ├── ui/                           # Dashboard, Details, Network Monitor, Library, Settings
│       │   ├── service/                      # Foreground service, notifications, lifecycle/timeout recovery
│       │   ├── network/                      # ConnectivityManager callbacks, handles, device telemetry
│       │   ├── storage/                      # Room DB (SQLite), preferences, completed file export
│       │   └── engine/                       # NativeEngine JNI wrapper & snapshot models
│       ├── res/                              # XML layouts, Material 3 themes, strings, drawables
│       ├── keepRules/rules.keep              # R8 keep rules for JNI methods/callbacks
│       └── AndroidManifest.xml
│
├── engine/                                   # Rust Cargo workspace
│   ├── Cargo.toml
│   ├── bytorrent-core/                       # Platform-agnostic engine (Tokio, zero Android deps)
│   │   └── src/
│   │       ├── torrent/
│   │       │   ├── metadata/                 # .torrent & magnet metadata parsing + strict validation
│   │       │   ├── trackers/                 # HTTP/HTTPS (then UDP) tracker clients
│   │       │   ├── discovery/                # Peer discovery orchestration, DHT (BEP-5), PEX (BEP-11)
│   │       │   ├── peers/                    # Peer lifecycle, scoring, choke/unchoke, rate tracking
│   │       │   ├── protocol/                 # BitTorrent wire framing & safe message parsing
│   │       │   ├── pieces/                   # Shared piece/block bitmap & availability tracking
│   │       │   ├── scheduler/                # Rarest-first, block leases, pipelining, endgame stealing
│   │       │   ├── storage/                  # Random-access file I/O, path safety, disk checks
│   │       │   ├── verification/             # SHA-1 (later SHA-256) piece integrity checks
│   │       │   ├── upload/                   # Upload/seeding limits & fair tit-for-tat rules
│   │       │   └── resume/                   # Crash-safe atomic resume checkpoints
│   │       └── network/
│   │           ├── transport/                # Socket/DNS abstraction trait (mockable on desktop)
│   │           ├── scheduler/                # Dynamic multi-network request distribution
│   │           ├── monitoring/               # Measured throughput, RTT, loss, failure rates
│   │           └── policies/                 # Cost/quota/metered/battery/thermal rules
│   │
│   ├── bytorrent-android/                    # Android JNI cdylib + NDK transport adapter
│   │   └── src/
│   │       ├── lib.rs                        # JNI entry points & batched snapshot marshaling
│   │       └── android/                      # NDK multinetwork binding, per-network DNS, NAT64 handling
│   │
│   └── bytorrent-cli/                        # Desktop runner & simulated multi-link test harness
│
└── docs/
    ├── architecture.md                       # This document
    └── testing-results.md                    # Verified on-device & simulator test log
```

*(Today `bytorrent-android` exists from M3; `bytorrent-core` and `bytorrent-cli` are added starting in M4.)*

---

## 5. Multi-Network Engine Design

### 5.1 Lifecycle & Binding Sequence

```mermaid
sequenceDiagram
    participant User as User / Policy
    participant Net as Java NetworkMonitor
    participant CM as Android ConnectivityManager
    participant JNI as JNI Bridge
    participant Core as Rust Engine (Tokio)
    participant NDK as Android NDK (multinetwork.h)

    User->>Net: Select "Wi-Fi + Cellular" (or Ethernet)
    Net->>CM: Request available transports
    CM-->>Net: onAvailable(wifi) -> wifiHandle
    Net->>JNI: registerNetwork(WIFI, wifiHandle, metered=false)
    CM-->>Net: onAvailable(cell) -> cellHandle
    Net->>JNI: registerNetwork(CELLULAR, cellHandle, metered=true)
    CM-->>Net: onAvailable(eth) -> ethHandle (if present)
    Net->>JNI: registerNetwork(ETHERNET, ethHandle, metered=false)

    Core->>NDK: Resolve host per network handle
    Core->>NDK: Create socket & android_setsocknetwork(handle, fd)
    Note over Core,NDK: Separate DNS, socket binding & accounting per path

    CM-->>Net: onLost(wifi)
    Net->>JNI: removeNetwork(WIFI, wifiHandle)
    JNI->>Core: Fail Wi-Fi sockets, release block leases, keep Cellular/Ethernet going
    Core->>Core: Reassign unfinished blocks & open replacement peers on healthy paths
```

### 5.2 Hard Networking Rules (Including M2 Real-Device Findings)

1. **Per-network DNS is mandatory (verified in M2).** On our test phone, Wi-Fi resolved `api.ipify.org` to IPv4 (`172.67.74.152`) while cellular resolved it to an **IPv6 NAT64** address (`64:ff9b::681a:dcd`); see [testing-results.md](testing-results.md). Always resolve hostnames using the target network's handle (`android_getaddrinfofornetwork` or per-network Java lookup).
2. **Raw IPv4 peer connects on NAT64 cellular (M4 validation item).** Compact tracker responses and DHT return raw IPv4 peer addresses without hostnames. On IPv6-only NAT64 cellular carriers, validate NAT64 address synthesis (`android_getaddrinfofornetwork` on numeric IPv4 literals or NAT64 prefix lookup) during M4.
3. **Bind before `connect()`.** Every TCP (and future UDP) socket must be bound to its logical network handle via `android_setsocknetwork` prior to connecting.
4. **Assume cellular is outbound-only.** Strict CGNAT prevents inbound peer connections on most carriers. Keep listener sockets and inbound discovery primarily on Wi-Fi/Ethernet.
5. **Treat `NetworkHandle` as ephemeral.** Carry a generation/handle on every registration and removal event so stale `onLost` callbacks never evict a newer network.
6. **Continuous failure recovery (verified in M7).** Losing Wi-Fi or cellular mid-transfer (even if both radios drop briefly) must release in-flight block leases, keep surviving transfers running, re-announce when peer lists run dry, and automatically re-adopt restored interfaces with new `NetworkHandle` values—with zero user intervention. Per-network workers run as **persistent, self-healing loops** that pause cleanly while `handle == 0` or policy denies and never exit permanently on `ECONNABORTED` / `onLost` (only on explicit cancel or target completion).

### 5.3 Intelligent Network Manager & Adaptive Scheduler

**Measured signals tracked per network:**
- Availability & validation state
- Measured download & upload throughput *(distinct from Android's rough estimates)*
- Latency (RTT), jitter, and connection stability
- Packet loss / failed connects / stalled requests
- Metered vs. unmetered flag
- User data limits & speed caps
- Device battery saver & thermal pressure signals

**Adaptive allocation & shared piece/block scheduler:**
- One **shared view** of pieces and **16 KiB blocks** across all peer connections on every network.
- Dynamically adjust per-network request pipelines as throughput/RTT changes (e.g., if Wi-Fi congests, reduce new Wi-Fi assignments and shift work to Cellular/Ethernet; ramp Wi-Fi back up gradually as it recovers).
- Track block leases to prevent unnecessary duplicate requests, reassign stalled requests, clear orphaned leases & per-network contribution records on SHA-1 failure (`on_piece_failed`), prioritize rare/useful pieces, and use endgame stealing near completion.
- Detect when adding a secondary network *hurts* performance (excessive retries, stalling, high latency overhead) and back off automatically.
- **Hard quota enforcement lives below the scheduler:** count payload, framing, tracker traffic, and retries against cellular budgets with soft-warning and hard-stop thresholds (plus hysteresis to prevent flapping).

### 5.4 User Policies & Data-Cost Estimator

| Policy | Example |
|---|---|
| Network modes | Wi-Fi only · Cellular only · Wi-Fi preferred · Wi-Fi + Cellular (+ Ethernet where available) |
| Cellular quota | e.g., Max 2 GB/day (separate warning & hard-stop) |
| Cellular speed cap | e.g., Max 5 Mbps |
| Battery saver | Reduce background activity / avoid dual-radio boost |
| Performance mode | Prioritize maximum combined throughput |
| Schedule | Download during selected hours (e.g., overnight) |
| Seeding | Disabled, limited (ratio/speed/time), or unlimited |

**Data-cost estimator:** Before starting a torrent, estimate likely cellular consumption under the active policy based on remaining size and current network share/speed ratios. Clearly communicate that it is an *estimate* (protocol overhead, retries, peer churn, and changing speeds prevent exact prediction).

---

## 6. BitTorrent Engine Capabilities & Scope

Built modularly inside `bytorrent-core/src/torrent/`:

| Capability | Priority | Target Stage |
|---|---|---|
| `.torrent` parsing (v1, single & multi-file) | Essential | M5 |
| HTTP/HTTPS tracker communication | Essential | M5 |
| Peer handshake & core messaging | Essential | M5 |
| Piece downloading & SHA-1 verification | Essential | M5–M6 |
| Random-access file storage, pause/resume & recovery | Essential | M6 & M9 |
| File selection (selective downloads) | Essential | M6 / M10 |
| Streaming / play while downloading (priority scheduler + loopback HTTP Range server) | High | M6 (engine) · M10 (player UI) |
| Magnet links & metadata exchange (BEP-9) | Essential | M8 |
| UDP trackers (BEP-15) | High | M8 |
| DHT (BEP-5) & Peer Exchange / PEX (BEP-11) | High | M8 |
| Uploading and seeding controls | High | M8 |
| uTP transport (BEP-29) | Later | Post-M8 / Future |
| BitTorrent v2 (SHA-256 / hybrid) | Later | Post-M8 / Future |
| Protocol encryption (MSE / PE) | Later | Post-M8 / Future |

*(Key standards: BitTorrent v1, BEP-5 DHT, BEP-9 Metadata Exchange, BEP-11 PEX, BEP-15 UDP Trackers, Magnet URI.)*

### 6.1 Streaming / Play While Downloading

Designed as a scheduling mode + loopback stream—no separate download engine required:

- **Priority-aware piece scheduler (built in M6):**
  - Supports **urgent**, **sequential window**, **normal (rarest-first)**, and **skip** piece priorities.
  - When streaming a file, prioritizes:
    1. **Head (~2–5%)** of the file (container headers),
    2. **Tail (~1–2%)** of the file (many MP4 files store the `moov` index atom at the end),
    3. **Sliding playback window** ahead of the active seek position (re-prioritized immediately on seek),
    4. Normal rarest-first for spare bandwidth.
- **Local HTTP Range server (Tokio, `127.0.0.1`):**
  - Serves the active file with HTTP `206 Partial Content` / `Accept-Ranges: bytes` so seeking works natively.
  - Verified bytes on disk are served immediately; missing bytes register as **urgent** with the scheduler and wait asynchronously until SHA-1 verified.
- **Multi-network boost (M7+):** Urgent playback/seek pieces can pull from Wi-Fi + Cellular simultaneously to reduce buffering—subject to user cellular quota/warning policies.
- **Player integration (M10):** Android **Media3 / ExoPlayer** consumes the loopback URL (with optional handoff to external players like VLC).
- **Honest limitations:** Playback smoothness depends on swarm speed exceeding video bitrate; non-playable archives (`.zip`/`.rar`) cannot stream directly; video decode + dual radios increase battery and thermal load.

---

## 7. Android Application Architecture (5 Core Sections)

1. **Dashboard** — Active downloads, total measured download/upload speed, ETA, network utilization summary, available storage, queue control.
2. **Download Details** — Overall progress, downloaded/remaining size, per-file progress & selection, connected peers, piece availability, speeds, tracker status, per-network share.
3. **Network Monitor** *(signature screen)* — Real-time, **engine-measured** status per interface (Wi-Fi, Cellular, Ethernet): status, speed, active peer connections, data transferred, combined throughput, and scheduler state/policy decisions.
4. **Library** — Completed, incomplete, and seeding torrents; search, filtering, and file export/management.
5. **Settings** — Network preferences, data limits, speed caps, download directories, battery/thermal policies, privacy controls, and advanced torrent tuning.

### Android Platform Constraints (`targetSdk = 37`)
- **Permissions:** `INTERNET`, `ACCESS_NETWORK_STATE`, `CHANGE_NETWORK_STATE` (verified M1), plus `POST_NOTIFICATIONS` (Android 13+) and foreground-service permissions in M9.
- **Background execution:** Android 15+ enforces strict runtime caps on `dataSync` foreground services (6 h / 24 h window with `onTimeout`). Checkpoint/pause cleanly on `onTimeout`, and evaluate User-Initiated Data Transfer jobs (`JobInfo.Builder.setUserInitiated(true)`) alongside Foreground Service in M9.
- **Storage:** Write active random-access torrent files in app-specific external storage (`getExternalFilesDir`); export completed files via `MediaStore` / SAF when requested.
- **JNI boundary:** Coarse-grained commands & batched snapshots only; never block the UI thread or fire per-block JNI callbacks. Preserve native entry points & callbacks in `app/src/main/keepRules/rules.keep`.

---

## 8. Production Reliability, Security & Observability

### Reliability & Persistence
Must recover cleanly from process termination, phone restarts, disconnects, network switching, engine crashes, low storage, and interrupted writes:
- **Engine-owned state (Rust):** Metadata snapshot, verified piece bitmap, cumulative per-network byte counters, atomic write-then-rename resume files, disk-space pre-checks, and corruption detection/re-hashing.
- **App-owned state (Java / Room SQLite):** Queue order, user policies/quotas, UI history, versioned schema migrations, and export references.

### Security (Untrusted Attack Surface)
A torrent client parses bytes from anonymous internet peers—treat the entire engine as an exposed attack surface:
- Strict bounds checking on untrusted bencode, `.torrent` metadata, piece counts, and file sizes (prevent OOM/DoS bombs).
- **Path traversal protection** on every file path in multi-file torrents (reject `..`, absolute paths, invalid/symlink escapes).
- Safe bounds/state validation on all peer wire messages; drop misbehaving peers immediately.
- Strict input validation across JNI boundaries; avoid panicking across FFI (`extern "system"`).
- **Loopback streaming server safety:** Bind strictly to `127.0.0.1` (never `0.0.0.0`) on an ephemeral port and require a random unguessable URL token so other apps/devices cannot read active downloads.
- No sensitive logging in release builds; safe handling/exporting of downloaded files.

### Performance Targets
- Tune memory pools, bounded peer-connection caps, Tokio task counts, batched disk I/O, Room query batching, socket buffer sizes, and battery/radio wake discipline.

### Testing, Observability & Release Readiness
- **Automated Rust tests:** Unit tests (bencode, paths, bitmaps, SHA-1, quotas) + simulated peers + mock multi-link harness (latency, jitter, loss, stalls, sudden disconnects, NAT64 scenarios).
- **Device compatibility matrix:** Android versions, OEMs, Wi-Fi/Cellular/Ethernet combinations, IPv4/IPv6/NAT64, poor connectivity, large multi-GB downloads, concurrent torrents, low-memory devices.
- **Observability (privacy-respecting, opt-in):** Download success rate, average throughput, failover recovery time, crash frequency, memory/battery usage, storage error rates.
- **Distribution:** Signed release builds, Play compliance & privacy policy, clear permission disclosures, beta rollout, database migrations, update/rollback plan, and a clear policy against copyright infringement (authorized distribution only).

---

## 9. Development Roadmap (M0–M12)

> Notice: **Multi-network aggregation is NOT implemented before a working single-network torrent engine.** We already proved concurrent interfaces and separate TCP egress in M1–M2 and Rust↔JNI in M3; now we build a reliable Tokio torrent core before aggregating across paths.

| Stage | Main Objective | Status | Notes / Exit Criteria |
|---|---|---|---|
| **M0–M2** | Architecture, Android setup, network discovery & TCP validation | ✅ Done | Commits `30a9c9c`, `3525e03`, `0819040`. Dual public IPs + live IPv6 NAT64 verified on device ([testing-results.md](testing-results.md)). |
| **M3** | Rust integration & JNI bridge | ✅ Done | Commit `671298f`. `bytorrent-android` `cdylib` (`cargo-ndk`, NDK `30.0.16248370`) passes live `NetworkHandle` IDs across JNI; R8 keep rule added. |
| **M4** | Tokio transport, NDK network-bound sockets & NAT64 validation | ✅ Done | Portable `NetworkTransport` trait + `DefaultTransport` (2 tests passing); `AndroidTransport` (`android_setsocknetwork` + `android_getaddrinfofornetwork` with `-P 29`); matched Java dual public IPs + raw IPv4 `104.26.13.205:80` connected in `145 ms` over cellular ([testing-results.md](testing-results.md)). |
| **M5** | Core BitTorrent protocol implementation | ✅ Done | 19/19 unit tests + clean Android `-P 29` build; live multi-network *Big Buck Bunny* announce (`577` seeders) & concurrent handshakes/bitfields/unchokes over **Wi-Fi + Ethernet** ([testing-results.md](testing-results.md)). |
| **M6** | Piece scheduling, verification, storage & streaming foundation | ✅ Done | Commit `687166e`. 32/32 unit tests + clean Android `-P 29` build; downloaded & SHA-1 verified 2 real *Big Buck Bunny* pieces (`524 KB`, `1.65 Mbps`), reloaded atomic `session.resume`, and verified `127.0.0.1` HTTP Range `206` server ([testing-results.md](testing-results.md)). |
| **M7** | Multi-network bandwidth aggregation | ✅ Done | Commit `8ca75d6`. 39/39 unit tests + clean Android `-P 29` build. `AdaptiveScheduler`, `NetworkMetricsRegistry`, `NetworkPolicy`/quotas, `on_piece_failed` lease cleanup, persistent self-healing per-network workers, `fetch-multi` CLI, and live Material 3 dark Network Monitor UI. Verified on Windows (`16/16`, `55.9% / 44.1%`, `1.43 Mbps`) and Android 5-event drop/restore torture test (`4,194,304 / 4,194,304 B`, `57.8% / 42.2%`, 0 crashes) ([testing-results.md](testing-results.md)). |
| **M8** | DHT, PEX, magnet metadata & advanced protocol support | ✅ Done | Commits `ab6857e`, `e56c53b`. 55/55 unit tests + bound NDK UDP (`SOCK_DGRAM`). Verified live on **both desktop and Android (`fb1ce7242459`)**: UDP IPv4 Wi-Fi (`550 ms`) & IPv6 NAT64 Cellular (`412 ms`), DHT (`15` Wi-Fi + `8` Cell nodes), BEP-9 SHA-1 OK, and `7` live `ut_pex` msgs (`+19` peers) ([testing-results.md](testing-results.md)). |
| **M9** | Background downloads, persistence & recovery | ✅ Done | Room `2.8.5`, `DownloadService` (`dataSync` + Android 15+ `onTimeout`), `BootReceiver`, `StorageHelper` (`StatFs` + `MediaStore.Downloads`), lock-free `ACTIVE_CANCEL`, `session.resume` auto-resume, and **Pause / Resume / Reset** UI verified on `fb1ce7242459` (`8/16`, `2.58 MB` restored across reinstall, `6.84 Mbps` peak) ([testing-results.md](testing-results.md)). |
| **M10** | Full UI, monitoring & user policies | ✅ Done | Commit `d7ee18e`. 4-tab Material 3 UI (`Torrents · Files · Network · Settings`), Media3 preview, 7-category Settings, `magnet:`/`.torrent` `ACTION_VIEW` intents, custom adaptive launcher icon, BEP-6/streaming discovery, `removeSession` delete/stop fix (verified live on `fb1ce7242459`), and CLI `fetch-magnet` (`361.00 MB / 2.80 GB` on phone; `34.00 MB / 2.64 GB` on Windows CLI) ([testing-results.md](testing-results.md)). |
| **M11** | Performance, security & compatibility testing | 🔄 In Progress | Windows `IP_UNICAST_IF` + `--auto` CLI detection, JNI bounded-copy/exception hardening, `56/56` core tests, and `:app:assembleRelease` + `:app:analyzeReleaseR8Config` (`10.66 MB` APK keeps `NativeEngine` & `removeSession`). Remaining: memory/battery profiling, signed R8 runtime smoke test, multi-OEM/carrier/NAT64 matrix. |
| **M12** | Beta testing & public release | Pending | Signed builds, crash reporting, opt-in diagnostics, privacy policy, Play compliance, beta rollout & update/rollback plan. |

---

## 10. Post-Release / Future Expansion

Kept strictly decoupled—**the core torrent engine must never depend on ByTorrent cloud servers**:
- Desktop companion app (reusing `bytorrent-core`)
- Remote management & browser web dashboard
- RSS feed automation & advanced schedules
- LAN transfer of completed files
- Plugin system & public integration API
- Optional cloud configuration sync
