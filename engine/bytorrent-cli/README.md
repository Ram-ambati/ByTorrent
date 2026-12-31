# `bytorrent-cli` Folder

## What goes here
A **desktop command-line runner** in Rust using `bytorrent-core` and **Tokio** (no phone or emulator needed).

Use it to:
- Run fast networking and BitTorrent tests on your PC
- Inspect live protocol logs, piece verification, and speeds
- Simulate multiple network paths (Wi-Fi, Cellular, Ethernet) with configurable throughput, latency, jitter, packet loss, stalls, and sudden disconnects before testing on Android hardware

## What does NOT go here
- Android UI, JNI, or NDK code
- Reusable engine logic (put that in `bytorrent-core/`)

## Milestones
- **M4 (Next):** Desktop Tokio transport check
- **M5–M8:** Protocol tests, streaming Range server test, simulated multi-network aggregation & failover
