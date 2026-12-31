# `ui` — Android Presentation Layer

Contains all **Java 11** screens, adapters, and view-state code using **XML Views + Material 3**.  
*(Visual layouts, themes, icons, and strings stay in `app/src/main/res/`.)*

## Current Files
- `MainActivity.java` — M1–M3 validation screen displaying live Wi-Fi/Cellular status, simultaneous TCP probe results (public IP, RTT, DNS), and the JNI response from Rust.

## Planned Architecture (M10)
The app UI is organized around **5 core sections**:
1. **Dashboard** — Active downloads, total measured down/up speed, ETA, network utilization, storage, and queue.
2. **Download Details** — Overall progress, file list & selective download toggles, peer list, piece availability, tracker status, and per-network share.
3. **Network Monitor** *(signature screen)* — Real-time, **engine-measured** stats per interface (Wi-Fi, Cellular, Ethernet): speeds, active peer connections, transferred data, combined throughput, and scheduler state.
4. **Library** — Completed, incomplete, and seeding torrents with search, filtering, and file export.
5. **Settings** — Network modes, daily cellular quotas, speed caps, directories, battery/thermal policies, privacy controls, and advanced settings.
6. **Streaming Player (M10)** — Media3 / ExoPlayer view consuming the tokenized `127.0.0.1` HTTP Range stream from `bytorrent-core`.

## Engineering Rules
- Never run sockets, DNS lookups, hashing, or disk I/O on the main UI thread.
- Always marshal background callbacks onto the UI thread (`runOnUiThread(...)`).
- Never display Android's rough link-bandwidth estimates as measured download throughput.
- Keep business/protocol logic out of Activities and Fragments.

## Boundaries
- **Does not belong here:** `ConnectivityManager` callbacks (`network/`), background lifecycle (`service/`), Room/preferences (`storage/`), JNI calls (`engine/`), or BitTorrent logic (Rust `engine/bytorrent-core/`).

**Milestone:** M1–M3 (validation screen ✅) · M10 (full Material 3 UI & Media3 player)  
**Docs:** [Architecture](../../../../../../../docs/architecture.md) · [Test Results](../../../../../../../docs/testing-results.md)
