# `bytorrent-cli` — Desktop Runner & Multi-Link Simulator

A fast **desktop executable** built on `bytorrent-core` and **Tokio**. Lets you develop, debug, and stress-test the engine on Windows/Linux/macOS in seconds without rebuilding an Android APK.

## Current Files
- `Cargo.toml` — Depends on `bytorrent-core` (path dependency) and `tokio`.
- `src/main.rs` — Minimal Tokio entry point verifying workspace compilation (`ByTorrent CLI starting — bytorrent-core 0.1.0`).

## Planned Uses (M4–M8)
- **M4:** First live Tokio `NetworkTransport` probe from desktop (`api.ipify.org`).
- **M5:** Parse `.torrent` files, announce to HTTP trackers, connect to peers, and inspect wire-protocol logs in the terminal.
- **M6:** Download & SHA-1 verify real torrents, test crash-safe resume, and exercise the `127.0.0.1` HTTP Range streaming server with a desktop player (e.g., VLC).
- **M7:** **Simulated multi-link harness** — mock Wi-Fi, Cellular, and Ethernet paths with configurable throughput, RTT, jitter, packet loss, stalls, and sudden disconnects to validate adaptive scheduling, block stealing, failover, and hard cellular quotas deterministically.

## Run Command (from `engine/`)
```powershell
cargo run -p bytorrent-cli
```

## Boundaries
- **Does not belong here:** Android UI, JNI, or NDK code. Any reusable engine logic belongs in `bytorrent-core/`.

**Docs:** [Architecture](../../docs/architecture.md) · [Core Engine](../bytorrent-core/README.md)
