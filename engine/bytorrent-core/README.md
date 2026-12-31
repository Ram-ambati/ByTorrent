# `bytorrent-core` — Platform-Agnostic Engine Core

The **heart of ByTorrent**, built with **Rust + Tokio**. Must compile cleanly on Android, Windows, and Linux with **zero Android or OS-specific UI dependencies**.

## Current Files
- `Cargo.toml` — Declares `tokio` (`rt-multi-thread`, `net`, `io-util`, `time`, `macros`, `sync`).
- `src/lib.rs` — Placeholder exposing `engine_version()` until M4 modules are wired up with `mod ...;`.

## Modular Layout (`src/`)

### `torrent/` — Protocol, Storage & Streaming
| Module | Responsibility | Target Stage |
|---|---|---|
| `metadata/` | Bencode, `.torrent` v1 & magnet metadata parsing with strict size/bounds validation | M5 / M8 |
| `trackers/` | HTTP/HTTPS (M5) and UDP (BEP-15, M8) tracker clients | M5 / M8 |
| `discovery/` | Peer discovery orchestration, DHT (BEP-5), PEX (BEP-11) | M8 |
| `peers/` | Peer lifecycle, health scoring, choke/unchoke, rate measurement | M5–M7 |
| `protocol/` | BitTorrent wire framing & safe validation of untrusted messages | M5 |
| `pieces/` | Shared piece & 16 KiB block bitmap and swarm availability | M6 |
| `scheduler/` | Priority-aware scheduler: rarest-first, **head/tail/sliding-window streaming**, seek preemption & endgame stealing | M6–M7 |
| `storage/` | Random-access file I/O, **path-traversal protection**, disk-space checks & tokenized `127.0.0.1` HTTP Range server (`206 Partial Content`) | M6 |
| `verification/` | SHA-1 (later SHA-256) piece integrity verification | M6 |
| `upload/` | Upload/seeding limits & fair tit-for-tat rules | M8 |
| `resume/` | Crash-safe atomic write-then-rename checkpoints & per-network counters | M6 / M9 |

### `network/` — Multi-Network Transport & Intelligence
| Module | Responsibility | Target Stage |
|---|---|---|
| `transport/` | Logical `NetworkId` + `NetworkTransport` trait (mockable on desktop, NDK-backed on Android, future Winsock/Linux adapters) | M4 |
| `scheduler/` | Dynamic request distribution across Wi-Fi, Cellular & Ethernet | M7 |
| `monitoring/` | Engine-measured throughput, RTT, jitter, loss & failure rates | M4 / M7 |
| `policies/` | Quotas, speed caps, metered/battery/thermal rules & hysteresis | M7 |

## Security & Portability Rules
- **No Android imports** (`jni`, NDK, `ConnectivityManager`) anywhere in this crate.
- Treat every byte from peers, trackers, and `.torrent` files as untrusted (bounds-check sizes, block `..`/absolute paths, drop malformed peers).
- Streaming loopback server must bind **only to `127.0.0.1`** with a random secret URL token.

**Docs:** [Architecture](../../docs/architecture.md) · [Test Results](../../docs/testing-results.md)
