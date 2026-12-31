# `engine` Folder (Rust Workspace)

## What goes here
All Rust code for ByTorrent, organized as a **Cargo workspace** running on **Tokio** (async runtime):

- **`bytorrent-core/`** — Platform-agnostic torrent & multi-network engine (zero Android dependencies; portable to Android, Windows, Linux)
- **`bytorrent-android/`** — Thin JNI `cdylib` adapter + Android NDK multinetwork binding (`android_setsocknetwork`, per-network DNS, NAT64)
- **`bytorrent-cli/`** — Desktop CLI runner and simulated multi-link test harness

## Why keep Rust separate from `app/`?
- You can compile, unit-test, and simulate multi-network behavior on your PC in seconds.
- `bytorrent-core` stays reusable for future desktop/remote companions.

## Milestones
- **M3 (Done):** Workspace root & first `bytorrent-android` JNI bridge
- **M4 (Next):** Tokio transport, NDK network-bound sockets & NAT64 validation
- **M5–M8:** Protocol, scheduling/storage/streaming, multi-network aggregation, DHT/PEX/magnets
