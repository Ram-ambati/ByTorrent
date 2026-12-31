# `network` — Android Connectivity & Network Discovery

Wraps Android's **`ConnectivityManager`** to discover, request, monitor, and expose available network interfaces (**Wi-Fi**, **Cellular**, and later **Ethernet**).

## Current Files
- `NetworkMonitor.java` — Uses `ConnectivityManager.requestNetwork(...)` (requires `CHANGE_NETWORK_STATE`) to keep Wi-Fi and Cellular active simultaneously, tracks validated/metered flags and link estimates, exposes `volatile Network` getters with handle-matched `onLost` cleanup, and prevents label typos via `LABEL_WIFI` / `LABEL_CELL`.
- `TcpProbe.java` — M2 proof-of-concept that performs per-network DNS lookup (`network.getByName`), creates a socket, binds via `network.bindSocket` before connecting, sends raw HTTP/1.1 `GET /`, and measures RTT + resolved DNS IP.

## Verified Real-Device Findings (M1–M2)
- Both Wi-Fi (`handle=2709235093517`) and Cellular (`handle=2704940126221`) stayed active and validated simultaneously.
- Simultaneous probes exited through **two distinct public IP addresses** (`49.204.25.120` vs. `152.57.167.77`).
- Cellular resolved via **IPv6 NAT64** (`64:ff9b::681a:dcd`) while Wi-Fi resolved IPv4 (`172.67.74.152`), proving per-network DNS is mandatory.

## Planned Evolution (M4 / M7 / M9)
- Generalize `LABEL_WIFI` / `LABEL_CELL` strings into a structured `NetworkType` (`WIFI`, `CELLULAR`, `ETHERNET`) + `NetworkInfo` model.
- Forward network add/update/loss events (with handle generations) across JNI into `bytorrent-core`.
- Surface device battery-saver and thermal-status signals so the scheduler can throttle dual-radio usage gracefully.

## Engineering Rules
- Always use `requestNetwork(...)` (not passive `registerNetworkCallback`) when cellular must stay active alongside Wi-Fi.
- Always clear dead `Network` references with handle matching so a delayed `onLost` never wipes a newer connection.
- Keep `TcpProbe.java` as a debugging baseline until M4's Rust NDK probe matches its behavior on device (including NAT64).

**Milestone:** M1–M2 (✅ verified on device) · M7 (Ethernet & policy telemetry)  
**Docs:** [Architecture](../../../../../../../docs/architecture.md) · [Test Results](../../../../../../../docs/testing-results.md)
