# ByTorrent Architecture

> **Status:** M0–M3 Verified on Device — Living Architecture Document  
> **App Language:** Java 11 (Android Views, AppCompat, Material Components)  
> **Engine Language:** Rust (custom from-scratch BitTorrent v1 MVP)  
> **Native Bridge:** JNI  
> **Test Log:** [testing-results.md](testing-results.md)

---

## 1. Purpose & Core Decisions

ByTorrent is an Android-native BitTorrent downloader that combines **Wi-Fi** and **cellular data** simultaneously using a custom Rust engine and adaptive block-level scheduling.

### Locked Architectural Decisions

| Area | Decision | Rationale |
|---|---|---|
| **Android language** | Java 11 | Matches project configuration (`sourceCompatibility` / `targetCompatibility` = Java 11) and team choice. No Kotlin runtime or compiler plugin required. |
| **Android UI** | XML Views + Material Components | Matches existing dependencies (`appcompat`, `material`). Keeps build surface minimal during early milestones. |
| **Torrent engine** | Custom Rust engine, built from scratch (Option A) | Full control over socket binding, per-network state, and block scheduling; maximizes systems/protocol learning. |
| **Protocol scope (MVP)** | BitTorrent v1 only | Prevents protocol creep from blocking multi-network validation. Extensions (magnets, DHT, uTP, v2) are deferred past M5. |
| **Native boundary** | JNI (`native` methods in Java) | Direct, dependency-light fit for Java; passes primitive values, strings, byte arrays, and compact snapshots without extra code-generation layers. |
| **Multi-network binding** | Android `Network.getNetworkHandle()` + NDK multinetwork APIs | Avoids wrapping raw file descriptors into Java `FileDescriptor` objects and keeps socket creation and DNS resolution inside Rust. |
| **Development workflow** | Desktop-first engine validation | Transport abstraction lets the Rust engine run and be stress-tested on desktop before deploying to Android hardware. |

### Current Project Baseline

- **Package / Namespace:** `com.example.bytorrent`
- **SDK Levels:** `minSdk = 29`, `compileSdk = 37`, `targetSdk = 37`
- **Build System:** Gradle (AGP `9.5.3`) with single `:app` module
- **Release Optimization:** Enabled with keep rules scoped in `app/keepRules/rules.keep` (must preserve JNI entry points and callback signatures once added)
- **Existing Dependencies:** `androidx.appcompat`, `com.google.android.material`, JUnit, Espresso

---

## 2. High-Level System Architecture

```mermaid
flowchart TD
    subgraph Android["Android App Layer (Java 11)"]
        UI["Activities / Fragments (XML + Material)"]
        SVC["Download Foreground Service / Transfer Jobs"]
        NET["NetworkMonitor (ConnectivityManager)"]
        STORE["App DB & Preferences"]
    end

    subgraph Bridge["JNI Boundary"]
        JNI["NativeEngine (Java native methods & callbacks)"]
        SHIM["Rust JNI Crate (bytorrent-android)"]
    end

    subgraph Engine["Rust Core Engine (Platform-Agnostic)"]
        SESS["Session & Lifecycle Manager"]
        SCHED["Adaptive Multi-Network Block Scheduler"]
        QUOTA["Bandwidth & Cellular Quota Enforcer"]
        BT["BitTorrent v1 Protocol Layer"]
        DISK["Storage, Hashing & Resume Manager"]
        IFACE["Transport Trait (Socket & DNS Abstraction)"]
    end

    subgraph Platform["OS / Native Networking"]
        NDK["Android NDK (multinetwork.h)"]
        WIFI["Wi-Fi Interface"]
        CELL["Cellular Interface"]
    end

    UI <--> SVC
    SVC <--> STORE
    NET -->|"NetworkHandle + capabilities"| SVC
    SVC <--> JNI
    JNI <--> SHIM
    SHIM <--> SESS

    SESS --> SCHED
    SESS --> BT
    SESS --> DISK
    SCHED --> QUOTA
    SCHED <--> BT
    BT --> IFACE

    IFACE --> NDK
    NDK --> WIFI
    NDK --> CELL
```

---

## 3. Planned Repository Layout

The repository separates the Android application from platform-agnostic Rust crates so the core engine can be built, unit-tested, and simulated on desktop without Android tooling.

```text
ByTorrent/
├── app/                              # Android application module (Java 11)
│   └── src/main/
│       ├── java/com/example/bytorrent/
│       │   ├── ui/                   # Activities, fragments, adapters, view state
│       │   ├── service/              # Background download service & job scheduling
│       │   ├── network/              # ConnectivityManager callbacks & network state
│       │   ├── storage/              # App-owned metadata DB, preferences, file export
│       │   └── engine/               # JNI wrapper class & Java-side snapshot models
│       ├── res/                      # XML layouts, themes, strings, drawables
│       ├── keepRules/                # ProGuard / R8 keep rules (incl. JNI signatures)
│       └── AndroidManifest.xml
├── engine/                           # Proposed Rust Cargo workspace
│   ├── Cargo.toml
│   ├── bytorrent-core/               # Platform-agnostic engine (bencode, BT v1, scheduler, disk)
│   ├── bytorrent-android/            # JNI cdylib wrapper + Android NDK multinetwork transport
│   └── bytorrent-cli/                # Desktop CLI runner & dual-link simulator (M4–M7 testing)
├── docs/
│   └── architecture.md               # This document
├── gradle/
├── build.gradle.kts
└── settings.gradle.kts
```

*(Exact crate names and Gradle Cargo-NDK integration details are finalized before M3.)*

---

## 4. Layer Responsibilities

### 4.1 Android App Layer (Java)

- **UI (`ui/`):** Displays torrent list, per-torrent progress, per-network speeds (Wi-Fi vs. cellular), connection states, quota usage, and network mode controls. Polls or subscribes to throttled engine snapshots; never drives protocol logic.
- **Network Monitor (`network/`):**
  - Registers default and explicit network requests with `ConnectivityManager`.
  - Explicitly requests cellular (`TRANSPORT_CELLULAR` + `NET_CAPABILITY_INTERNET`) when the user selects a mode permitting cellular alongside Wi-Fi.
  - Tracks availability, metered status, downstream/upstream estimates, and `Network.getNetworkHandle()` (`long`) for each active network.
  - Pushes network additions, updates, and losses across JNI into the engine.
- **Download Service (`service/`):** Owns the engine lifecycle across UI closures, handles foreground notifications, coordinates pause/resume on OS timeouts or shutdown signals, and manages WakeLock/WifiLock policies where justified.
- **App Storage (`storage/`):** Stores user settings, network preferences, quota configurations, UI history, and pointers to active download directories.

### 4.2 JNI Boundary

Keep the JNI surface **coarse-grained and command/snapshot oriented**:

- **Java → Rust commands:** Initialize/shutdown engine, register/update/remove network handle, set network mode and speed/quota caps, add/pause/resume/remove torrent, query progress snapshot.
- **Rust → Java callbacks (minimal):** Critical state transitions (completed, error, quota exhausted, engine stopped) and optional structured log forwarding.
- **Snapshot-based UI updates:** Prefer periodic batched snapshots (e.g., byte arrays or flat structs) over firing high-frequency per-block JNI callbacks into Java.
- **Thread safety:** Keep all hot-path socket I/O, hashing, and disk writes strictly inside Rust threads; never hold UI or main-thread locks across JNI calls.
- **R8 / ProGuard safety:** Keep every Java class/method referenced from Rust (both `native` declarations and callback targets) in `app/keepRules/rules.keep`.

### 4.3 Rust Core Engine (`bytorrent-core`)

Must compile cleanly with **no Android dependencies**. Organized into distinct internal modules:

- **Transport abstraction:** Trait/interface for opening TCP streams (and later UDP sockets) and resolving DNS names *scoped to a specific logical network ID*.
- **Bencode & metadata parser:** Strict decoding of `.torrent` files (single-file and multi-file v1 layout, piece length, concatenated SHA-1 hashes, announce URLs).
- **Tracker client (MVP: HTTP):** Compact peer-list announcements, interval scheduling, error backoff, and per-network announce separation where appropriate.
- **Peer wire state machine:** Handshake, keep-alive, choke/unchoke, interested/not-interested, bitfield, have, request, piece, cancel, and timeout handling.
- **Session manager:** Coordinates multiple concurrent torrents, peer lifecycle, global limits, and shutdown/checkpoint orchestration.
- **Shared piece/block state:** Single source of truth for piece completion, verified SHA-1 status, and in-flight 16 KiB block leases across *all* networks.
- **Adaptive multi-network scheduler:** Assigns block requests across active networks based on measured throughput, RTT, queue health, and policy constraints.
- **Quota & rate-limit enforcer:** Enforces per-network byte budgets and speed caps *below* the scheduler (including protocol overhead and retries).
- **Disk & resume manager:** Random-access piece reads/writes, SHA-1 verification, crash-safe bitfield/resume state persistence, and graceful handling of I/O errors (e.g., disk full).

---

## 5. Multi-Network Architecture

### 5.1 Lifecycle & Binding Sequence

```mermaid
sequenceDiagram
    participant User as User / Policy
    participant Net as Java NetworkMonitor
    participant CM as Android ConnectivityManager
    participant JNI as JNI Bridge
    participant Engine as Rust Engine
    participant NDK as Android NDK (multinetwork.h)

    User->>Net: Select "Combined Mode"
    Net->>CM: Request Wi-Fi & Cellular networks
    CM-->>Net: onAvailable(wifiNet) -> wifiHandle
    Net->>JNI: onNetworkAvailable(WIFI, wifiHandle, metered=false)
    JNI->>Engine: Register logical network WIFI
    CM-->>Net: onAvailable(cellNet) -> cellHandle
    Net->>JNI: onNetworkAvailable(CELLULAR, cellHandle, metered=true)
    JNI->>Engine: Register logical network CELLULAR

    Engine->>NDK: Resolve tracker/peer host via network handle
    Engine->>NDK: Create socket & bind via android_setsocknetwork(handle, fd)
    Note over Engine,NDK: Separate DNS and sockets per logical network

    CM-->>Net: onLost(cellNet)
    Net->>JNI: onNetworkLost(CELLULAR)
    JNI->>Engine: Drain cellular peers & release in-flight block leases
    Engine->>Engine: Reassign unfinished blocks to remaining WIFI peers
```

### 5.2 Key Networking Rules

1. **Per-network DNS is mandatory (verified in M2).** Never resolve a hostname using the device default resolver and then connect over a bound cellular socket. On real-device M2 testing, Wi-Fi resolved `api.ipify.org` to IPv4 (`172.67.74.152`) while cellular resolved it to an IPv6 NAT64 address (`64:ff9b::681a:dcd`); see [testing-results.md](testing-results.md). Use NDK's per-network resolver (`android_getaddrinfofornetwork`) or pass resolved addresses per `Network` from Java.
2. **Handle raw IPv4 BitTorrent peers on IPv6-only NAT64 cellular (M4 risk item).** Compact tracker responses and DHT return raw IPv4 peer addresses without hostnames. On NAT64 cellular carriers (confirmed on our test device), Rust must not assume raw IPv4 sockets can connect directly—validate NAT64 synthesis via `android_getaddrinfofornetwork` (or network NAT64 prefix lookup) during M4.
3. **Socket binding happens before `connect()`.** Every TCP socket (and future UDP socket) created for a peer or tracker on a given interface must be bound to that interface's `net_handle` via `android_setsocknetwork` prior to connecting.
4. **Assume cellular is outbound-only.** Cellular connections typically sit behind strict Carrier-Grade NAT (CGNAT) and cannot accept unsolicited inbound peer connections. Keep listener sockets and future DHT/discovery traffic on Wi-Fi unless explicitly configured otherwise.
5. **Treat `net_handle` as ephemeral.** Android can tear down, replace, or revalidate networks at any time (e.g., Wi-Fi roaming, switching LTE ↔ 5G). Every network event carries a generation/handle so stale sockets can be closed cleanly and never rebound blindly.
6. **Graceful fallback.** On devices or carrier plans where Android refuses concurrent cellular alongside Wi-Fi, the engine must degrade seamlessly to single-network mode while surfacing the actual active network state to the user.

### 5.3 Network Preference Modes

| Mode | Wi-Fi | Cellular | Behavior |
|---|---|---|---|
| **Wi-Fi Only** | Enabled | Disabled | Do not request cellular network. Pause if Wi-Fi is lost. |
| **Cellular Only** | Disabled | Enabled | Only bind to cellular; strictly enforces cellular quota. |
| **Wi-Fi Preferred** | Primary | Standby / Fallback | Use Wi-Fi whenever validated; shift to cellular only when Wi-Fi is unavailable or unusable (respecting quota). |
| **Combined** | Active | Active | Maintain peers on both interfaces; scheduler stripes blocks adaptively while enforcing cellular quota and budget rules. |

---

## 6. Adaptive Block Scheduler & Quota Enforcement

### 6.1 Why Block-Level (Not Piece-Level)

Statically assigning whole pieces (e.g., even pieces on Wi-Fi, odd pieces on cellular) causes head-of-line blocking: if one interface slows down or stalls, completion waits indefinitely for the last few blocks of its assigned piece.

Instead, ByTorrent uses a **shared torrent state** across all networks and schedules at the **16 KiB block level**:

- Every peer connection is tagged with its logical network (`WIFI`, `CELLULAR`, or future virtual test link).
- Block leases track which peer/network currently owns each requested block and when it was dispatched.
- A slow or dropped network releases its uncompleted block leases so other peers—on the same or another network—can immediately take over.

### 6.2 Core Scheduling Principles (M7)

- **Adaptive request pipelining:** Adjust per-peer/per-network in-flight request queue depth based on measured throughput and RTT (bandwidth-delay product awareness) rather than fixed constants.
- **Slow-link protection & stealing (endgame):** When nearing completion—or when a block lease exceeds an adaptive timeout—allow a faster interface to issue duplicate requests and cancel the losing request upon arrival.
- **Cost-aware preference:** Even in Combined mode, avoid spending cellular budget on idle chatter, duplicate speculative requests, or seeding unless explicitly enabled.
- **Rarest-first selection:** Preserve healthy swarm piece distribution while allowing fast-start/sequential bias only if explicitly requested later.

### 6.3 Cellular Quota Enforcement

Quota checks live **below the scheduler** at the transport accounting boundary:

- Count **all** bytes transferred over cellular (payload, BitTorrent framing, tracker traffic, and retried blocks; note clearly in UI that OS/carrier L2/L3 overhead may cause small variance).
- Support configurable **soft warning** threshold and **hard stop** threshold (with hysteresis so oscillating measurements don't flap connections).
- Separate download quota from optional upload/seeding policy.
- Default behavior on quota exhaustion: stop new cellular requests, close cellular peer connections cleanly, and continue on Wi-Fi if available.

---

## 7. BitTorrent v1 MVP Scope & Non-Goals

Deliberate scope boundary for **M5**:

| In Scope (M5 MVP) | Deferred (Post-M5 / Future) |
|---|---|
| Bencode parser & encoder | BitTorrent v2 (SHA-256 / hybrid torrents) |
| `.torrent` metadata parsing (v1, single & multi-file) | Magnet links & metadata exchange (BEP-9) |
| HTTP/HTTPS tracker announces (compact peers) | UDP trackers (BEP-15) |
| TCP peer wire protocol (handshake, bitfield, have, choke/unchoke, interested, request, piece, cancel, keep-alive) | DHT (BEP-5) and PEX (BEP-11) |
| 16 KiB block pipelining & basic rarest-first + endgame | uTP / LEDBAT congestion control (BEP-29) |
| Random-access disk I/O & SHA-1 piece verification | Protocol encryption (MSE / PE) |
| Persistent resume bitmap & partial-download recovery | Advanced seeding ratios & super-seeding |
| Selective file download (later M6/M8) | AI-assisted discovery module |

---

## 8. Android Platform Constraints (`targetSdk = 37`)

- **Permissions:**
  - `INTERNET` and `ACCESS_NETWORK_STATE` (normal)
  - `CHANGE_NETWORK_STATE` (normal — required for `ConnectivityManager.requestNetwork` to bring up cellular alongside Wi-Fi)
  - `POST_NOTIFICATIONS` (runtime on Android 13+)
  - Foreground service permission matching chosen type (e.g., `FOREGROUND_SERVICE` + `FOREGROUND_SERVICE_DATA_SYNC` or User-Initiated Data Transfer job requirements)
- **Background Execution Limits:**
  - On Android 15+ (API 35+), `dataSync` foreground services are subject to strict runtime time limits (6 hours per 24-hour window) and receive `onTimeout` callbacks—failing to stop cleanly triggers an ANR/crash.
  - Architecture must treat pause/checkpoint as a first-class operation invoked from `onTimeout`, and evaluate Android's **User-Initiated Data Transfer jobs** (`JobInfo.Builder.setUserInitiated(true)`) for long-running transfers in M8.
- **Storage & Scoped Storage:**
  - Random-access writes from Rust directly to SAF (`content://`) URIs are complex and slow.
  - During active downloads, write to **app-specific external storage** (`getExternalFilesDir`), then optionally copy/export to user-chosen shared locations (`MediaStore` / SAF) after completion.
- **Thermal & Battery Considerations:**
  - Running Wi-Fi and LTE/5G radios simultaneously increases power draw and device heat. Keep telemetry hooks open so later milestones can throttle cellular usage under battery-saver or thermal pressure.
- **Policy & Distribution Hygiene:**
  - If optional AI discovery is added later, restrict it to clearly authorized/public catalogs (e.g., open-source ISOs, public-domain datasets, academic torrents).

---

## 9. Persistence & Recovery Strategy

Split ownership cleanly to avoid duplicated sources of truth:

- **Engine-owned state (Rust, stored per torrent in app-private storage):**
  - Parsed torrent metadata snapshot (or copy of `.torrent` file)
  - Piece completion / verified bitmap
  - Cumulative per-network byte counters (for resume continuity and quota accuracy)
  - Atomic write-then-rename checkpoint updates so process death never corrupts resume data
- **App-owned state (Java, local DB / `SharedPreferences`):**
  - User network preferences, speed limits, and quota rules
  - Queue order, UI display metadata, and completed/exported file history

On restart after a crash or OS kill, the engine loads its checkpoint, reconciles missing/truncated files (re-hashing suspect pieces if needed), and resumes from the last verified state.

---

## 10. Testing Strategy

1. **Desktop unit tests (`bytorrent-core`):** Bencode edge cases, torrent parsing, piece-to-file offset mapping (especially multi-file boundaries), SHA-1 verification, bitfield math, and quota accounting.
2. **Desktop simulated dual-link harness (`bytorrent-cli`):** Implement two mock transports with configurable bandwidth caps, RTT, jitter, stalls, and sudden disconnects. Validate M7 adaptive scheduling, block stealing, failover, and hard cellular quota stops deterministically *before* running on a phone.
3. **On-device Android integration tests (M1–M3, M8):** Verify simultaneous Wi-Fi + cellular acquisition, per-network DNS on real carriers (including IPv6/NAT64), mid-transfer network loss recovery, `onTimeout` checkpointing, and R8 release-build JNI calls.

---

## 11. Milestone Mapping (M0–M8)

| Milestone | Goal | Status | Key Deliverable / Exit Criteria |
|---|---|---|---|
| **M0** | Finalize architecture & project structure | ✅ Done (`30a9c9c`) | Approved `docs/architecture.md`, repo layout, folder READMEs, v1 MVP boundary, and JNI/transport contract. |
| **M1** | Android network discovery | ✅ Done (`3525e03`) | Java `NetworkMonitor` discovers Wi-Fi & cellular concurrently with distinct handles, validated/metered flags, and speed estimates. Verified on device ([testing-results.md](testing-results.md)). |
| **M2** | Simultaneous Wi-Fi + cellular TCP connections | ✅ Done (`0819040`) | `TcpProbe` confirmed simultaneous dual-egress public IPs and live IPv6 NAT64 DNS on cellular ([testing-results.md](testing-results.md)). |
| **M3** | Rust integration through JNI | ✅ Done | `bytorrent-android` `cdylib` built with `cargo-ndk` (`arm64-v8a`, NDK `30.0.16248370`), loaded via `NativeEngine`, passes live `NetworkHandle` values across JNI; R8 keep rule added. |
| **M4** | Basic Rust networking engine | ⏭ Next | Platform-agnostic transport trait + async/threaded I/O runtime running on desktop (`bytorrent-cli`) and Android using NDK `android_setsocknetwork` (incl. NAT64 IPv4-literal check). |
| **M5** | BitTorrent protocol implementation | Pending | Complete v1 MVP (Section 7): downloads and verifies a real single- and multi-file torrent end-to-end with resume support. |
| **M6** | Multiple torrent downloads | Pending | Concurrent session management, queuing, per-torrent limits, shared disk/connection budgets, and selective file groundwork. |
| **M7** | Adaptive multi-network scheduling | Pending | Block-level shared state, BDP-aware pipelining, endgame/block stealing, failover, and hard cellular quota enforcement verified on simulator + device. |
| **M8** | Complete Android application | Pending | Polished Java/Material UI, background service with `onTimeout` / transfer-job handling, persistent settings & quotas, storage export, and optional post-MVP extensions. |

---

## 12. Remaining Open Decisions (Lock Before M4)

- [ ] **Rust concurrency model:** Async runtime (e.g., `tokio` with custom socket binding) vs. event loop / dedicated worker threads (`mio` or blocking threads).
- [x] **Initial Cargo-to-Android build toolchain (M3):** `cargo-ndk 4.1.2` + NDK `30.0.16248370` targeting `arm64-v8a` (can add `x86_64` / Gradle automation later).
- [ ] **Per-network DNS & NAT64 strategy:** Call NDK `android_getaddrinfofornetwork` directly in Rust (including verifying IPv4-literal NAT64 synthesis) vs. Java `Network.getAllByName()` across JNI.
- [ ] **Background execution primitive for M8:** Foreground service (`dataSync` with `onTimeout` checkpointing) vs. User-Initiated Data Transfer jobs (or hybrid).
- [ ] **App-side metadata store:** SQLite directly, Room (usable from Java via annotation processor), or lightweight JSON/SharedPreferences for early milestones.
