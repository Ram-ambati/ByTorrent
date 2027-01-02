<div align="center">

# ByTorrent

**Adaptive, cross-platform, multi-network BitTorrent engine powered by Rust + Tokio.**

*Intelligent scheduling across Wi-Fi, Cellular, and Ethernet — built Android-first, Windows-second, with zero core rewrites.*

<p>
  <img src="https://img.shields.io/badge/status-M0--M10%20Verified%20%7C%20M11%20Next-00C853?style=for-the-badge" alt="Status: M0-M10 Verified, M11 Next" />
  <img src="https://img.shields.io/badge/license-AGPL--3.0-blue?style=for-the-badge" alt="License: AGPL-3.0" />
  <a href="https://github.com/Ram-ambati/ByTorrent/commits/main">
    <img src="https://img.shields.io/github/last-commit/Ram-ambati/ByTorrent?style=for-the-badge&color=5E35B1" alt="Last Commit" />
  </a>
</p>

<p>
  <img src="https://img.shields.io/badge/Rust-1.101+-DEA584?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
  <img src="https://img.shields.io/badge/Tokio-1.55-000000?style=flat-square&logo=rust&logoColor=white" alt="Tokio" />
  <img src="https://img.shields.io/badge/Android-API%2029%E2%80%9337-3DDC84?style=flat-square&logo=android&logoColor=white" alt="Android API 29-37" />
  <img src="https://img.shields.io/badge/Java-11-ED8B00?style=flat-square&logo=openjdk&logoColor=white" alt="Java 11" />
  <img src="https://img.shields.io/badge/NDK-30.0-4285F4?style=flat-square&logo=android&logoColor=white" alt="Android NDK" />
  <img src="https://img.shields.io/badge/Bridge-JNI-6A1B9A?style=flat-square" alt="JNI Bridge" />
  <img src="https://img.shields.io/badge/Platforms-Android%20%7C%20Windows%20(planned)-0078D4?style=flat-square" alt="Platforms" />
</p>

[Architecture](docs/architecture.md) · [Test Results](docs/testing-results.md) · [Rust Engine](engine/README.md) · [Roadmap](#roadmap-m0m12) · [Quick Start](#quick-start)

</div>

---

## Why ByTorrent?

Most downloaders treat the device's default network as the only pipe. ByTorrent treats **every available network path**—Wi-Fi, Cellular, and Ethernet—as a first-class transport managed by a single, custom **Rust + Tokio** BitTorrent engine.

| Pillar | What It Means |
|---|---|
| **True Multi-Network Downloading** | Maintains independent peer connections bound to Wi-Fi, Cellular, and Ethernet simultaneously, coordinated by one shared 16 KiB block scheduler. |
| **Platform-Independent Core** | Zero Android or Windows code inside `bytorrent-core`. Only thin OS socket-binding adapters change per platform (**Android first, Windows second**). |
| **Reliability First** | Built to survive mid-transfer disconnects, network switching, IPv6-only NAT64 carriers, process kills, reboots, and low-storage conditions. |
| **Radical Transparency** | Real, engine-measured throughput, active peer counts, per-network data usage, and clear scheduler/policy visibility—never passing off OS estimates as measured speed. |
| **Play While Downloading** | Priority-aware scheduler (head + tail `moov` atom + sliding seek window) paired with a tokenized `127.0.0.1` HTTP Range server (`206 Partial Content`) built in M6 (Media3 player UI planned at M10). |

> **Engineering reality check:** Ordinary TCP connections cannot be split across radios. Aggregation comes from distributing multiple concurrent peer connections across distinct interfaces. Actual throughput gains depend on swarm peer availability, carrier policies, OEM behavior, and radio hardware—so graceful single-network fallback is a core feature.

---

## Verified Proof (M0–M10)

Real measurements captured on physical Android hardware and Windows dual-link tests (full log in [docs/testing-results.md](docs/testing-results.md)):

| Interface | Java `TcpProbe` | Rust (Tokio + NDK) | DNS Type |
|---|---|---|---|
| **Wi-Fi** | `49.204.28.197` (`538 ms`) | **`49.204.28.197` (`473 ms`)** | IPv4 (`104.26.12.205`) |
| **Cellular** | `152.57.163.15` (`544 ms`) | **`152.57.163.15` (`703 ms`)** | **IPv6 NAT64** (`64:ff9b::681a:ccd`) |
| **Cellular Raw IPv4** | — | **`104.26.13.205:80` → `tcp=OK (145 ms)`** | Raw IPv4 via 464XLAT |

- **M1:** Concurrent Wi-Fi + Cellular radios stay active and validated with distinct 64-bit `NetworkHandle` IDs (`2709235093517` vs `2704940126221`).
- **M2:** Simultaneous raw TCP sockets exit through **two different public IP addresses** and caught a live **IPv6-only NAT64 cellular carrier** (`64:ff9b::/96`).
- **M3:** `libbytorrent_android.so` (`cargo-ndk`, NDK `30.0.16248370`, `arm64-v8a`) loads cleanly in Java and passes both live `NetworkHandle` values across JNI.
- **M4:** Portable `NetworkTransport` trait (Tokio) + Android NDK `android_setsocknetwork` / `android_getaddrinfofornetwork` (`-P 29`) matched Java's dual-egress public IPs **and** connected directly to a raw IPv4 literal over cellular in `145 ms`.
- **M5:** From-scratch bencode, `.torrent` v1 metadata (`sha1`), HTTP tracker client, and BEP-3 peer wire protocol (19/19 tests) verified live across **Wi-Fi + Ethernet** against 4 qBittorrent 5.x seeders (`577` seeders, `Bitfield` + `Unchoke` in `3.55 s`).
- **M6:** Full download & streaming foundation (32/32 tests): downloaded, **SHA-1 verified**, wrote across multi-file boundaries, and checkpointed 2 real *Big Buck Bunny* pieces (`524 KB` in `2.54 s`, readable `.en.srt` subtitle) plus tokenized `127.0.0.1` HTTP Range (`206`) server.
- **M7:** Adaptive multi-network scheduler, monitoring, policy/quota enforcement, persistent self-healing workers, and live Material 3 dark Network Monitor UI (39/39 tests). Verified **16/16 pieces (`4,194,304 B`)** SHA-1 OK on both **Windows** (`55.9%` Wi-Fi / `44.1%` Ethernet, `1.43 Mbps`, within 0.5% of inverse-RTT optimum) and an **Android 5-event Wi-Fi + Cellular drop/restore torture test** (`57.8%` Wi-Fi / `42.2%` Cellular, zero crashes).
- **M8:** Magnet URI (hex/Base32), BEP-10/9/11 (`ut_metadata`, `ut_pex`), BEP-15 UDP trackers, BEP-5 Kademlia DHT, bound NDK UDP (`SOCK_DGRAM`), and upload/seeding controls (55/55 tests, zero new crate deps). Verified live on **desktop** (`m8-probe`) and **Android (`fb1ce7242459`)**: UDP IPv4 Wi-Fi (`550 ms`, `200` peers) & IPv6 NAT64 Cellular (`412 ms`, `200` peers), DHT (`15` Wi-Fi + `8` Cell nodes), **BEP-9 SHA-1 OK**, and **7 live `ut_pex` msgs (`+19` peers)**.
- **M9:** Room SQLite (`2.8.5`), `DownloadService` (`dataSync` + Android 15+ `onTimeout`), `BootReceiver`, `StorageHelper` (`StatFs` + `MediaStore.Downloads` export), lock-free stop, auto-resume from `session.resume`, and **Pause / Resume / Reset** UI verified on `fb1ce7242459` (`8/16`, `2.58 MB` restored across reinstall, **`6.84 Mbps`** dual-network peak).
- **M10:** 4-tab Material 3 UI (`Torrents · Files · Network · Settings`), Media3 preview, 7-category Settings, browser `magnet:`/`.torrent` intents, custom ByTorrent adaptive launcher icon, BEP-6 Fast Extension + streaming 24-tracker/80-probe BEP-9 discovery, `removeSession` delete/stop cleanup, and desktop CLI `fetch-magnet` (55/55 core tests + Android unit test). Verified on `fb1ce7242459` (**`361.00 MB / 2.80 GB`**, `361/2865 pcs`, `12.6%`) and Windows CLI (**`34.00 MB / 2.64 GB`**, `34/2703 pcs`, `pool=1855`).

---

## Architecture

```mermaid
flowchart TD
    subgraph App["Android App (Java 11 · XML + Material 3)"]
        UI["Dashboard · Details · Network Monitor · Library · Settings"]
        SVC["Foreground Service & Job Scheduler"]
        NET["NetworkMonitor (ConnectivityManager)"]
        DB["Room (SQLite) & File Export"]
    end

    subgraph Bridge["Platform Adapter (bytorrent-android)"]
        JNI["JNI Entry Points & Batched Snapshots"]
        NDK["NDK multinetwork.h (android_setsocknetwork + DNS / NAT64)"]
    end

    subgraph Core["bytorrent-core (Rust + Tokio · 100% Portable)"]
        TORRENT["torrent/: metadata · trackers · discovery · peers · protocol · pieces · scheduler · storage · verification · upload · resume"]
        NETWORK["network/: transport trait · adaptive scheduler · monitoring · policies & quotas"]
    end

    subgraph Paths["Network Paths"]
        WIFI["Wi-Fi"]
        CELL["Cellular"]
        ETH["Ethernet"]
    end

    UI <--> SVC
    UI <--> DB
    NET -->|"NetworkHandle + flags"| SVC
    SVC <--> JNI
    JNI <--> TORRENT
    JNI <--> NETWORK
    TORRENT <--> NETWORK
    NETWORK <--> NDK
    NDK --> WIFI
    NDK --> CELL
    NDK --> ETH
```

**Planned Cross-Platform Adapters:**
- `bytorrent-android` — Android NDK (`android_setsocknetwork` / `android_getaddrinfofornetwork`) *(first implementation)*
- `bytorrent-windows` — Windows interface binding *(second implementation, planned)*
- `bytorrent-linux` — Linux socket binding *(future)*
- `bytorrent-cli` — Desktop runner & simulated multi-link harness *(active now for rapid testing)*

---

## Key Capabilities

| Area | Highlights |
|---|---|
| **Multi-Network Engine** | Wi-Fi + Cellular + Ethernet, dynamic per-path request pipelining, congestion backoff, automatic failover & recovery, hard cellular quotas & speed caps enforced below the scheduler. |
| **BitTorrent Engine** | Custom from-scratch v1 core (`.torrent`, HTTP/UDP trackers, wire protocol, SHA-1 verification, resume checkpoints), followed by magnets (BEP-9), DHT (BEP-5), PEX (BEP-11), seeding controls, and later uTP / v2 / MSE. |
| **Streaming (M6 / M10)** | Priority-aware scheduler (head + tail `moov` atom + sliding seek window) + tokenized `127.0.0.1` HTTP Range server (`206 Partial Content`) feeding Media3 / ExoPlayer. |
| **User Intelligence & Policies** | Wi-Fi only / Cellular only / Preferred / Combined modes, daily quotas, speed caps, battery/thermal throttling, overnight schedules, and a pre-download **data-cost estimator** *(with honest overhead caveats)*. |
| **5-Section Android UI** | Dashboard · Download Details · **Network Monitor** (signature screen) · Library · Settings. |
| **Security & Reliability** | Untrusted bencode/metadata bounds checks, path-traversal protection, peer message validation, no FFI panics, atomic write-then-rename resume files, loopback-only token-gated streaming. |

---

## Repository Structure

```text
ByTorrent/
├── app/                              # Android app (Java 11, XML + Material 3, Gradle)
│   └── src/main/
│       ├── java/com/example/bytorrent/
│       │   ├── ui/                   # Activities, fragments & screens
│       │   ├── service/              # Foreground service & lifecycle recovery
│       │   ├── network/              # ConnectivityManager discovery & M2 TCP probe
│       │   ├── storage/              # Room DB (SQLite), preferences & export
│       │   └── engine/               # NativeEngine JNI wrapper
│       ├── keepRules/rules.keep      # R8 keep rules for JNI signatures
│       └── res/                      # XML layouts, themes & strings
├── engine/                           # Rust Cargo workspace (Tokio)
│   ├── Cargo.toml
│   ├── bytorrent-core/               # Portable core engine (zero Android deps)
│   │   └── src/
│   │       ├── torrent/              # 11 modular protocol/storage/streaming subsystems
│   │       └── network/              # transport, scheduler, monitoring, policies
│   ├── bytorrent-android/            # JNI cdylib + src/android/ NDK adapter
│   └── bytorrent-cli/                # Desktop runner & multi-link simulator
└── docs/
    ├── architecture.md               # Living system architecture (M0–M12)
    └── testing-results.md            # Verified on-device & simulator test log
```

---

## Roadmap (M0–M12)

| Stage | Objective | Status |
|---|---|---|
| **M0** | Architecture, repo structure & modular layout | ![Done](https://img.shields.io/badge/Done-00C853?style=flat-square) (`30a9c9c`) |
| **M1** | Android concurrent Wi-Fi + Cellular discovery | ![Done](https://img.shields.io/badge/Done-00C853?style=flat-square) (`3525e03`) |
| **M2** | Simultaneous bound TCP probes & live IPv6 NAT64 discovery | ![Done](https://img.shields.io/badge/Done-00C853?style=flat-square) (`0819040`) |
| **M3** | Rust workspace, `cargo-ndk` build & Java ↔ JNI bridge | ![Done](https://img.shields.io/badge/Done-00C853?style=flat-square) (`671298f`) |
| **M4** | Tokio transport, NDK network-bound sockets & NAT64 IPv4-literal validation | ![Done](https://img.shields.io/badge/Done-00C853?style=flat-square) |
| **M5** | Core BitTorrent v1 protocol (bencode, `.torrent`, HTTP trackers, peer wire) | ![Done](https://img.shields.io/badge/Done-00C853?style=flat-square) |
| **M6** | Piece scheduler, SHA-1 verification, storage, resume & **streaming foundation** | ![Done](https://img.shields.io/badge/Done-00C853?style=flat-square) (`687166e`) |
| **M7** | Adaptive multi-network bandwidth aggregation, self-healing failover & live UI | ![Done](https://img.shields.io/badge/Done-00C853?style=flat-square) (`8ca75d6`) |
| **M8** | Magnets (BEP-9), UDP trackers (BEP-15), DHT (BEP-5), PEX (BEP-11) & seeding | ![Done](https://img.shields.io/badge/Done-00C853?style=flat-square) (`e56c53b`) |
| **M9** | Background service (`onTimeout` / transfer jobs), Room SQLite & crash recovery | ![Done](https://img.shields.io/badge/Done-00C853?style=flat-square) |
| **M10** | 4-tab Material 3 UI, real magnet engine, Media3 preview, delete/stop fix & CLI | ![Done](https://img.shields.io/badge/Done-00C853?style=flat-square) (`d7ee18e`) |
| **M11** | Performance, JNI/R8 hardening & multi-OEM/carrier/NAT64 compatibility matrix | ![In Progress](https://img.shields.io/badge/In%20Progress-FFB300?style=flat-square) |
| **M12** | Signed release builds, opt-in crash diagnostics, beta & public release | ![Planned](https://img.shields.io/badge/Planned-546E7A?style=flat-square) |

*Post-release vision (strictly decoupled from any ByTorrent cloud service): Windows companion app, remote/web dashboard, RSS automation, LAN transfer, plugin API, and optional config sync.*

---

## Quick Start

### Prerequisites
- **Android Studio** with SDK `37` and **NDK (Side by side)** (tested with `30.0.16248370`)
- **Rust & Cargo** (`rustc 1.101+`)
- Android Rust target & build helper:
  ```powershell
  rustup target add aarch64-linux-android
  cargo install cargo-ndk
  ```

### Run the Desktop Rust CLI (`bytorrent-cli`)
```powershell
cd engine
cargo run -p bytorrent-cli

# Download any magnet:? URI or local .torrent file (wrap magnet URI in single quotes!)
cargo build -p bytorrent-cli --release
.\target\release\bytorrent-cli.exe fetch-magnet 'magnet:?xt=urn:btih:YOUR_LINK_HERE' '..\temp\my_dl'

# Auto-detect Up Wi-Fi / Ethernet adapters (Windows IP_UNICAST_IF), limit pieces, or pass IPs explicitly
.\target\release\bytorrent-cli.exe fetch-magnet 'magnet:?xt=urn:btih:YOUR_LINK_HERE' '..\temp\my_dl' --auto
.\target\release\bytorrent-cli.exe fetch-magnet 'magnet:?xt=urn:btih:YOUR_LINK_HERE' '..\temp\my_dl' --pieces 16
.\target\release\bytorrent-cli.exe fetch-magnet 'magnet:?xt=urn:btih:YOUR_LINK_HERE' '..\temp\my_dl' --ip 192.168.0.5 --ip 10.73.125.219

# Probe metadata, DHT & PEX without downloading files
.\target\release\bytorrent-cli.exe m8-probe 'magnet:?xt=urn:btih:YOUR_LINK_HERE'
```

### Cross-Compile the Android Native Library (`arm64-v8a`)
```powershell
cd engine
$env:ANDROID_NDK_HOME = "$env:LOCALAPPDATA\Android\Sdk\ndk\30.0.16248370"
cargo ndk -t arm64-v8a -P 29 -o ..\app\src\main\jniLibs build --release
```

Then open the project root in Android Studio and run `:app` on a physical Android device with both Wi-Fi and mobile data enabled.

*(Compiled artifacts `/engine/target/`, `/app/src/main/jniLibs/`, and local screenshots `/temp/` are excluded in `.gitignore`.)*

---

## Documentation

- [docs/architecture.md](docs/architecture.md) — Full system architecture, modular engine layout, security posture, and M0–M12 roadmap
- [docs/testing-results.md](docs/testing-results.md) — Real-device M1/M2/M3 test measurements, NAT64 findings, and carry-forward edge cases
- [engine/README.md](engine/README.md) — Rust Cargo workspace guide

---

## Legal & Responsible Use

BitTorrent is a general-purpose, legitimate file distribution protocol. **ByTorrent is designed strictly for authorized downloads** (such as open-source software, Linux distributions, public-domain media, and academic datasets) and does not host, index, or facilitate copyrighted or unlawful content.

## License

Licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)** — see [LICENSE](LICENSE) for full terms.
