# ByTorrent Testing & Validation Results

> Living log of on-device and desktop verification results across milestones.  
> For design context, see [architecture.md](architecture.md).

---

## Summary

| Milestone | Scope | Result | Commit | Date |
|---|---|---|---|---|
| **M0** | Architecture, repo structure, folder READMEs | Completed | `30a9c9c` | 2026-12-30 |
| **M1** | Android concurrent Wi-Fi + cellular discovery | Passed (on device) | `3525e03` | 2026-12-30 |
| **M2** | Simultaneous bound TCP connections & per-network DNS | Passed (on device) | `0819040` | 2026-12-31 |
| **M3** | Rust Cargo workspace & Java ↔ JNI integration | Passed (on device) | `671298f` | 2026-12-31 |
| **M4** | Tokio transport, NDK multinetwork binding & NAT64 IPv4-literal test | Passed (Android + Windows) | `026fbd7` | 2027-01-01 |
| **M5** | Core BitTorrent v1 protocol (bencode, metainfo, HTTP tracker, peer wire) | Passed (19 unit tests + live multi-network swarm) | `efa01f3` | 2027-01-01 |
| **M6** | Piece scheduler, SHA-1 verification, storage, resume & HTTP Range server | Passed (32 unit tests + live SHA-1 download) | *(pending commit)* | 2027-01-01 |

> Screenshots referenced during verification were stored locally in gitignored `temp/` (`temp/screenshot.jpeg` and `temp/m2_screenshot.jpeg`) and are intentionally excluded from version control.

---

## M1 — Android Network Discovery

### Test Setup
- **App implementation:** `NetworkMonitor.java` (`ConnectivityManager.requestNetwork(...)` for both `TRANSPORT_WIFI` and `TRANSPORT_CELLULAR` with `NET_CAPABILITY_INTERNET`), wired to `MainActivity.java`.
- **Permissions declared:** `INTERNET`, `ACCESS_NETWORK_STATE`, `CHANGE_NETWORK_STATE`.
- **Environment:** Physical Android phone with both Wi-Fi and mobile data enabled simultaneously.
- **Lifecycle:** Requests started in `onStart()`, released in `onStop()`.

### Observed Results

| Interface | State | Network Handle | Validated | Metered | Est. Down | Est. Up |
|---|---|---|---|---|---|---|
| **Wi-Fi** | Connected | `2709235093517` | `true` | `false` | `37511 kbps` (~37.5 Mbps) | `2477 kbps` (~2.5 Mbps) |
| **Cellular** | Connected | `2704940126221` | `true` | `true` | `3170 kbps` (~3.2 Mbps) | `2269 kbps` (~2.3 Mbps) |

### Key Takeaways
1. **Concurrent radios work on target hardware:** Android kept cellular active and internet-validated alongside Wi-Fi using `requestNetwork(...)` without needing runtime permission dialogs.
2. **Distinct `NetworkHandle` values confirmed:** Two separate 64-bit handles are available to pass over JNI to Rust in M3/M4.
3. **Accurate metered classification:** Wi-Fi reported `metered=false` and cellular reported `metered=true`, providing a reliable input for cellular quota policies.
4. **Asymmetric link reality:** Real-world bandwidth differed by more than an order of magnitude (~37.5 Mbps vs. ~3.2 Mbps), reinforcing the M7 decision to schedule at the 16 KiB block level rather than statically splitting pieces.

---

## M2 — Simultaneous Wi-Fi + Cellular TCP Connections

### Test Setup
- **App implementation:**
  - `NetworkMonitor.java` exposes live `volatile Network` references (`getWifiNetwork()`, `getCellNetwork()`) with handle-matched cleanup in `onLost(...)` and constant labels (`LABEL_WIFI`, `LABEL_CELL`).
  - `TcpProbe.java` performs: per-network DNS lookup (`network.getByName("api.ipify.org")`) → `new Socket()` → `network.bindSocket(socket)` → TCP connect (port `80`, 5 s timeout) → raw HTTP/1.1 `GET /` with `Connection: close` → read public IP and measure elapsed time.
  - `MainActivity.java` launches both probes concurrently on separate background threads when tapping **Test Both Connections**.
- **Environment:** Same physical Android phone with both Wi-Fi and mobile data active.

### Observed Results

**Active Network Status (at time of probe):**

| Interface | State | Network Handle | Validated | Metered | Est. Down | Est. Up |
|---|---|---|---|---|---|---|
| **Wi-Fi** | Connected | `2709235093517` | `true` | `false` | `37511 kbps` | `2506 kbps` |
| **Cellular** | Connected | `2704940126221` | `true` | `true` | `5044 kbps` | `5044 kbps` |

**Concurrent TCP Probe Output:**

| Interface | Public IP Observed | Round-Trip Time (DNS + TCP + HTTP) | DNS Resolved Address | Address Type |
|---|---|---|---|---|
| **Wi-Fi** | `49.204.25.120` | `383 ms` | `172.67.74.152` | IPv4 |
| **Cellular** | `152.57.167.77` | `503 ms` | `64:ff9b::681a:dcd` | **IPv6 NAT64** |

### Key Takeaways & Architectural Impact
1. **True dual-network egress verified:** Both TCP sockets executed simultaneously and exited through two distinct public IP addresses (`49.204.25.120` vs. `152.57.167.77`).
2. **IPv6-only NAT64 carrier confirmed live:**
   - Cellular DNS resolved `api.ipify.org` to `64:ff9b::681a:dcd` (the well-known NAT64 prefix `64:ff9b::/96`), whereas Wi-Fi resolved to IPv4 `172.67.74.152`.
   - This validates the architectural rule that **per-network DNS is mandatory**. Reusing Wi-Fi's IPv4 DNS answer on a cellular-bound socket would fail on this carrier.
3. **Important implication for M4 / M5 (raw IPv4 BitTorrent peers):**
   - BitTorrent compact tracker responses and DHT return peers as **raw IPv4 addresses** (no hostname to look up via DNS).
   - On an IPv6-only NAT64 cellular interface, connecting directly to a raw IPv4 literal may fail unless the engine resolves/synthesizes a NAT64 IPv6 address for that network (e.g., testing NDK `android_getaddrinfofornetwork` on numeric IPv4 literals or reading the network's NAT64 prefix).
   - This behavior must be explicitly tested on-device during **M4**.
4. **Bugs caught during M2 implementation review (good engineering notes):**
   - Case-sensitive label mismatch (`"WI-FI"` vs. `"Wi-Fi"`) eliminated via `LABEL_WIFI` / `LABEL_CELL` constants.
   - Hostname typo (`api.ipfy.org` → `api.ipify.org`) caught and moved to a constant.
   - `try-with-resources` used to prevent socket/file-descriptor leaks; `IOException` returned as user-visible error text instead of crashing via `RuntimeException`.

---

## M3 — Rust Integration Through JNI

### Toolchain & Build Setup
- **Rust / Cargo:** `1.101.0` with `aarch64-linux-android` target installed.
- **Cross-compiler:** `cargo-ndk 4.1.2` + Android NDK `30.0.16248370`.
- **Workspace:** `engine/Cargo.toml` (workspace root) + `engine/bytorrent-android` (`cdylib`, `jni = "0.21"`).
- **Build output:** `app/src/main/jniLibs/arm64-v8a/libbytorrent_android.so` (clean release compile in ~13.35 s; `/engine/target/` and `/app/src/main/jniLibs/` excluded in `.gitignore`).
- **Java bridge:** `NativeEngine.java` loads `bytorrent_android` in a `static { ... }` initializer and declares `public static native String describeNetworks(long wifiHandle, long cellHandle)`.
- **R8 keep rule:** Added `-keep class com.example.bytorrent.engine.NativeEngine { native <methods>; }` to `app/src/main/keepRules/rules.keep`.

### Observed Results
- Compiled cleanly with `cargo ndk -t arm64-v8a build --release` and built/launched cleanly in Android Studio.
- Tapping **Test Both Connections** passed both live 64-bit `NetworkHandle` values from Java across JNI into Rust (`Java_com_example_bytorrent_engine_NativeEngine_describeNetworks`) and displayed the returned string (`Hello from Rust!` with matching Wi-Fi & cellular handles) on device.

---

## M4 — Tokio Transport, NDK Network-Bound Sockets & NAT64 Validation

### Desktop Verification (`bytorrent-core` + `bytorrent-cli`)
- Implemented portable `NetworkId`, `NetworkKind`, `NetworkTransport` trait (`BoxFuture`), `DefaultTransport`, and async `probe_public_ip(...)` (5 s timeouts, 16 KiB response cap) with zero Android dependencies.
- `cargo test -p bytorrent-core`: **2 passed, 0 failed**.
- `cargo run -p bytorrent-cli`: Public IP `49.204.28.197`, DNS `104.26.13.205:80`, elapsed `256 ms`.

### On-Device Verification (Rust Tokio + Android NDK `multinetwork.h`)
- Implemented `AndroidTransport` in `engine/bytorrent-android/src/android/mod.rs` using `android_getaddrinfofornetwork` (inside `spawn_blocking`, with RAII `AddrInfoGuard` calling `freeaddrinfo`) and `android_setsocknetwork` (before `TcpSocket::connect(...).await`).
- Exposed `NativeEngine.probeNetworks(long wifiHandle, long cellHandle)` running all 3 probes concurrently via `tokio::join!` on a reused `OnceLock<Runtime>`.
- **Important NDK bug caught & fixed:** Initial build lacked `-P 29`, causing `cargo-ndk` to link against the API 21 `libandroid.so` stub (where `android_setsocknetwork` did not exist yet). The linker dropped `libandroid.so` from `DT_NEEDED`, triggering `UnsatisfiedLinkError` at runtime. Clean-relinking with **`cargo ndk -t arm64-v8a -P 29`** restored `[libandroid.so]` in `DT_NEEDED` (verified via `llvm-readelf`) and eliminated the crash.

**Side-by-Side Device Results (Java `TcpProbe` vs. Rust Tokio + NDK):**

| Check | Java `TcpProbe` | Rust (Tokio + NDK) |
|---|---|---|
| **Wi-Fi Public IP** | `49.204.28.197` (`538 ms`) | `49.204.28.197` (`473 ms`) |
| **Wi-Fi DNS** | `104.26.12.205` (IPv4) | `104.26.12.205:80` (IPv4) |
| **Cellular Public IP** | `152.57.163.15` (`544 ms`) | `152.57.163.15` (`703 ms`) |
| **Cellular DNS** | `64:ff9b::ac43:4a98` (IPv6 NAT64) | `[64:ff9b::681a:ccd]:80` (IPv6 NAT64) |
| **Cellular Raw IPv4 Literal** | — | **`addr=104.26.13.205:80, tcp=OK (145 ms)`** |

### Windows Dual-Network Verification (`bytorrent-cli` — Wi-Fi + Ethernet)
- Added `LocalBindTransport` inside `engine/bytorrent-cli/src/main.rs` (**zero changes to `bytorrent-core`**), binding outgoing sockets to each local interface IP via `socket.bind(SocketAddr::new(ip, 0))` and spawning concurrent probes on Tokio.
- Command: `cargo run -p bytorrent-cli -- 192.168.0.9 10.73.125.45`

| Adapter | Local IP | InterfaceIndex | Link Speed | Public IP Observed | RTT | DNS Addr |
|---|---|---|---|---|---:|---|
| **Wi-Fi** (`net#1`) | `192.168.0.9` | `18` | `866.7 Mbps` | **`49.204.28.197`** | `388 ms` | `104.26.13.205:80` |
| **Ethernet** (USB tether, `net#2`) | `10.73.125.45` | `46` | `426.0 Mbps` | **`152.57.225.108`** | `983 ms` | `104.26.13.205:80` |

- **Note for future `bytorrent-windows` adapter:** Windows auto-disconnected Wi-Fi once Ethernet connected until manually reconnected. For production routing, pair `socket.bind(local_ip)` with `IP_UNICAST_IF` / `IPV6_UNICAST_IF` and per-interface DNS.

### Key Takeaways
1. **Cross-platform `NetworkTransport` proven on TWO operating systems:** The exact same `bytorrent-core::network::transport::probe_public_ip` ran simultaneously over Wi-Fi + Cellular on **Android** and Wi-Fi + Ethernet on **Windows** with zero core changes.
2. **Rust matches Java egress 100%:** Both interfaces exited through distinct public IPs directly from Tokio + NDK sockets.
3. **Raw IPv4 peers work on our NAT64 cellular carrier:** Dialing `104.26.13.205:80` over the bound cellular socket succeeded in `145 ms` (handled transparently via Android's 464XLAT/CLAT layer on this device).
4. **Carry-forward caution:** Non-464XLAT IPv6-only carriers should still be tested during M11 compatibility checks.

---

## M5 — Core BitTorrent v1 Protocol

### Unit Tests & Android Build
- `cargo test -p bytorrent-core`: **19 passed, 0 failed** in `0.02 s` (bencode security/bounds checks, single/multi-file metainfo + path-traversal blocking + `info_hash`, compact IPv4/IPv6 + chunked HTTP tracker, 68-byte handshake + all 10 peer wire messages + 2 MiB OOM-bomb guard).
- `cargo ndk -t arm64-v8a -P 29 build --release -p bytorrent-android`: **0 errors, 0 warnings** (`4.06 s`–`6.71 s`).

### Live Real-World Multi-Network Swarm Test (`bytorrent-cli inspect`)
- **Test torrent:** Creative Commons *Big Buck Bunny* (`temp/big-buck-bunny.torrent`, gitignored, 21 KB metadata only — zero media payload downloaded).
- **Parsed metadata:** `info_hash = dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c` (exact canonical hash), `276,445,467` bytes (`263.64 MB`), `1055` pieces (`262144` B each), 3 files with verified offsets.
- **Tracker note:** Debian's `bttracker.debian.org:6969` (and `:80`) timed out on this ISP. That test caught a real dual-stack issue, so `http::announce` was updated to try **every** resolved DNS address in order instead of stopping at `addrs.first()`.
- **Command:** `cargo run -p bytorrent-cli -- inspect ..\temp\big-buck-bunny.torrent http://tracker.opentrackr.org:1337/announce 192.168.0.9 10.73.125.45` (`3.55 s` total)

| Network | Local IP | Tracker Result | Live Peer Handshakes (qBittorrent 5.x) | Messages Received |
|---|---|---|---|---|
| **Wi-Fi** (`net#1`) | `192.168.0.9` | OK (`577` seeders, `181` leechers, `50` peers) | `205.147.16.121:41758` (`-qB5310-`), `78.72.234.67:52598` (`-qB5240-`) | `Bitfield (132 B)`, `Unchoke` |
| **Ethernet** (`net#2`) | `10.73.125.45` | OK (`577` seeders, `182` leechers, `50` peers) | `82.67.153.77:43107` (`-qB5100-`), `46.29.25.123:45546` (`-qB5310-`) | `Bitfield (132 B)`, `Unchoke` |

*(Exact bitfield math: `ceil(1055 / 8) = 132` bytes.)*

---

## M6 — Piece Scheduling, Verification, Storage, Resume & Streaming Foundation

### Unit Tests & Android Build
- `cargo test -p bytorrent-core`: **32 passed, 0 failed** in `0.04 s` (MSB `Bitfield` + spare-bit checks, 16 KiB `PieceAssembly` + zero-alloc `has_missing`, SHA-1 verification, multi-file `DiskStorage` + symlink/path confinement, `PieceScheduler` rarest-first + head/tail/sliding-window streaming + seek preemption, atomic `ResumeCheckpoint`, tokenized `127.0.0.1` HTTP Range `StreamServer`).
- `cargo ndk -t arm64-v8a -P 29 build --release -p bytorrent-android`: **0 errors, 0 warnings** (`3.98 s`).

### Live End-to-End Swarm Download (`bytorrent-cli fetch-sample`)
- **Command:** `cargo run -p bytorrent-cli -- fetch-sample ..\temp\big-buck-bunny.torrent http://tracker.opentrackr.org:1337/announce 2 ..\temp\m6_sample`
- **Connected peer:** `78.72.234.67:52598` (unchoked, holds target pieces)
- **Verified output:**
  - `[SHA-1 OK]` piece `#0` (`262144` bytes verified & written across `.en.srt` + `.mp4`)
  - `[SHA-1 OK]` piece `#1` (`262144` bytes verified & written)
  - Total: `524,288` bytes in `2542 ms` (`1.65 Mbps`), 8× pipelined 16 KiB block requests
  - Atomic `ResumeCheckpoint` saved & reloaded cleanly (`2/1055` pieces verified)
  - File #0 (`Big Buck Bunny.en.srt`, 140 bytes at offset 0) read back verbatim: *"Hello, there... I'm Big Buck Bunny"*.

---

## Remaining Untested Edge Cases (Carry Forward)

These scenarios are not yet recorded as tested and should be checked during upcoming milestones (especially M7 and M11):

- [ ] **R8 release-build JNI test (M11):** Confirm `NativeEngine` works when release minification/shrinking runs.
- [ ] **Single-network toggle tests (M2/M4 follow-up):** Tap **Test Both Connections** with Wi-Fi off (cellular active) and with mobile data off (Wi-Fi active) to verify clean error reporting.
- [ ] **Mid-transfer disconnect recovery (M7):** Close/drop Wi-Fi or cellular *while* bytes are actively streaming.
- [ ] **Non-464XLAT IPv6-only carriers (M11):** Verify raw IPv4 peer fallback across multiple OEMs/carriers.
- [ ] **Sustained parallel throughput & battery/thermals (M7):** Verify real combined download speed under multi-megabyte transfers.
- [ ] **Android background execution / `onTimeout` checkpointing (M9):** Verify behavior on `targetSdk = 37` when app leaves foreground.
