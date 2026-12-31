# `bytorrent-core` Folder

## What goes here
The **platform-agnostic core engine** built on **Tokio** — **zero Android dependencies**.

### Modular Layout (`src/`)
- **`torrent/`**
  - `metadata/` — `.torrent` & magnet metadata parsing with strict validation (M5 / M8)
  - `trackers/` — HTTP/HTTPS (M5) and UDP (M8) tracker clients
  - `discovery/` — Peer discovery orchestration, DHT (BEP-5), PEX (BEP-11) (M8)
  - `peers/` — Peer lifecycle, scoring, choke/unchoke, rate tracking (M5–M7)
  - `protocol/` — BitTorrent wire framing & safe message parsing (M5)
  - `pieces/` — Shared piece & 16 KiB block bitmap and availability tracking (M6)
  - `scheduler/` — Priority-aware scheduler: rarest-first + head/tail/sliding-window streaming + endgame stealing (M6–M7)
  - `storage/` — Random-access file I/O, path-traversal safety, disk checks, loopback HTTP Range server for streaming (M6)
  - `verification/` — SHA-1 (later SHA-256) piece verification (M6)
  - `upload/` — Upload & seeding limits / tit-for-tat rules (M8)
  - `resume/` — Crash-safe atomic resume checkpoints (M6 / M9)
- **`network/`**
  - `transport/` — Socket & DNS abstraction trait (mockable on desktop, NDK-backed on Android) (M4)
  - `scheduler/` — Dynamic multi-network request distribution across Wi-Fi, Cellular, and Ethernet (M7)
  - `monitoring/` — Measured throughput, RTT, jitter, loss, and failure rates (M4 / M7)
  - `policies/` — Quota, speed cap, metered, battery, and thermal rules (M7)

## What does NOT go here
- Anything Android-specific (no JNI, no `ConnectivityManager`, no NDK headers).
