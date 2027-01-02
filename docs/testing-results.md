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
| **M6** | Piece scheduler, SHA-1 verification, storage, resume & HTTP Range server | Passed (32 unit tests + live SHA-1 download) | `687166e` | 2027-01-01 |
| **M7** | Adaptive multi-network bandwidth aggregation, self-healing failover & live Android UI | Passed (39 unit tests + Windows & Android 5-event torture test) | `8ca75d6` | 2027-01-01 |
| **M8** | Magnet URI, BEP-10/9/11 extensions, BEP-15 UDP trackers, BEP-5 multi-hop DHT & seeding policy | Passed (55 unit tests + live desktop & **Android** probe) | `e56c53b` | 2027-01-01 |
| **M9** | Foreground Service (`onTimeout`), Room `2.8.5`, `BootReceiver`, `StorageHelper`, auto-resume & Pause/Resume/Reset | Passed (on device) | `d7ee18e` | 2027-01-01 |
| **M10** | 4-tab Material 3 UI, real magnet engine, BEP-6/streaming discovery, delete/stop fix, custom icon & CLI `fetch-magnet` | Passed (Android + Windows CLI) | `d7ee18e` | 2027-01-01 |
| **M11** *(in progress)* | Windows `IP_UNICAST_IF` + `--auto`, JNI boundary hardening, BEP-6/`release_blocks` tests, R8 release APK & live active-delete proof | Passed (desktop + Android) | *(this commit)* | 2027-01-02 |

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

## M7 — Adaptive Multi-Network Bandwidth Aggregation & Live Android UI

### Components Implemented
- **Network Monitoring (`bytorrent-core/src/network/monitoring/`):** `NetworkMetrics`, `NetworkSnapshot`, and `NetworkMetricsRegistry` tracking a 5 s sliding window (`download_bps` / `upload_bps`), EWMA RTT (`0.8 * old + 0.2 * new`), stability score (`0.1..=1.0`), `total_metered_bytes`, and `has_available_unmetered`.
- **Policy & Quota Enforcement (`bytorrent-core/src/network/policies/`):** `NetworkMode` (`WifiOnly`, `CellularOnly`, `WifiPreferred`, `Combined`), `QuotaState` (`Ok`, `Warning` at 80%, `Exhausted`), `NetworkPolicy`, `PolicyDecision`, speed-cap checks, and cellular seeding default-off.
- **Adaptive Scheduler (`bytorrent-core/src/network/scheduler/`):** `AdaptiveScheduler` with BDP-aware `target_pipeline_depth` (clamped `2..=32`), per-block `active_leases`, `on_network_lost`, `reap_stalled_leases`, `on_piece_failed`, and live `report()`. Added surgical `release_block` support in `pieces/tracker.rs` and `scheduler/policy.rs`.
- **Desktop Multi-Network Harness (`bytorrent-cli fetch-multi`):** Runs independent bound workers across local interfaces (e.g., Wi-Fi + Ethernet) sharing one piece scheduler, `DiskStorage`, and `ResumeCheckpoint`.
- **Android Live JNI Bridge (`bytorrent-android/src/lib.rs`):** Exports `startMultiDownload`, `stopMultiDownload`, `updateNetworks`, and `getDownloadSnapshot` over a `DynamicAndroidTransport` mapping `WIFI_ID = NetworkId(1)` and `CELL_ID = NetworkId(2)` to live Android handles, with persistent, self-healing per-network workers.
- **Material 3 Dark Network Monitor UI (`MainActivity.java`, `activity_main.xml`):** Edge-to-edge layout showing a combined hero speed card, per-network Wi-Fi (emerald) and Cellular (cyan) cards, mode toggle (`Wi-Fi | Combined | Cellular`), quota toggle (`Unlimited | 1 MB | 2 MB`), Start/Stop button, and a live activity log polling JSON snapshots every `250 ms` via `org.json.JSONObject`. Uses bundled Creative Commons metadata (`app/src/main/assets/big-buck-bunny.torrent`, 21,857 B).

### Unit Tests & Android Build
- `cargo test -p bytorrent-core`: **39 passed, 0 failed, 0 ignored** in `0.02 s` (includes new monitoring, policy/quota, adaptive scheduler, `release_block`, and `on_piece_failed_clears_orphaned_leases_and_resets_piece` tests).
- `cargo ndk -t arm64-v8a -P 29 -o app\src\main\jniLibs build --release -p bytorrent-android`: **0 errors, 0 warnings** (`2.85 s`, `[libandroid.so]` confirmed in `DT_NEEDED`).
- `:app:assembleDebug`: `Build finished successfully.`

### Windows Live Multi-Network Tests (`bytorrent-cli fetch-multi`)

#### Run 1 — 8 Pieces (2 MB) with Live `early eof` Failover
- **Interfaces & peers:** `net#1` Wi-Fi (`192.168.0.9`) → `45.87.213.213:60629`; `net#2` Ethernet (`10.73.125.45`) → `217.138.216.172:48195`.
- **Cooperative split & failover:**
  - Pieces `#0` (`8+8`), `#1` (`8+8`), `#2` (`9+7`) split cooperatively across both links.
  - `net#2` (Ethernet) dropped with `early eof` → released **`3` in-flight blocks** back to the shared scheduler.
  - `net#1` (Wi-Fi) rescued piece `#3` (`8+8`), `#4` (`15+1`), and finished `#5`–`#7` (`16+0`).

| Network | Bytes Downloaded | Share | EWMA RTT | Pipeline | Final Policy |
|---|---:|---:|---:|---:|---|
| **Wi-Fi** (`net#1`) | `1,572,864 B` | `75.0%` | `533 ms` | `4` | `Allow` |
| **Ethernet** (`net#2`) | `524,288 B` | `25.0%` | `448 ms` | `0` | `Deny("Network unavailable")` |

- **Result:** `8/8` pieces SHA-1 verified (`2,097,152 B` total) in `19,075 ms` (`0.88 Mbps`), zero corrupted pieces.

#### Run 2 — 16 Pieces (4 MB) Sustained Dual-Link Aggregation
- **Interfaces & peers:** `net#1` Wi-Fi (`192.168.0.9`) → `149.245.84.90:58088`; `net#2` Ethernet (`10.73.125.45`) → `162.35.188.168:6881`.
- **Cooperative split:** All `16/16` pieces split across both paths (`10/6` on `#0`–`#2` & `#14`; `9/7` on `#3`–`#5`, `#7`–`#8`, `#10`, `#12`; `8/8` on `#6`, `#9`, `#11`, `#13`, `#15`), `0` drops, `0` SHA-1 errors.

| Network | Bytes Downloaded | Share | EWMA RTT | Pipeline |
|---|---:|---:|---:|---:|
| **Wi-Fi** (`net#1`) | `2,342,912 B` | `55.9%` | `506 ms` | `4` |
| **Ethernet** (`net#2`) | `1,851,392 B` | `44.1%` | `628 ms` | `4` |

- **Result:** `16/16` pieces SHA-1 verified (`4,194,304 B` total) in `23,501 ms` (`1.43 Mbps`). Measured share (**`55.9% / 44.1%`**) landed within **0.5%** of the theoretical inverse-RTT optimum (`55.4% / 44.6%`).

### Android Live Device Tests (`fb1ce7242459`)

#### Baseline Runs (4/4 OK, 0 Crashes)
- All 4 launches (`01:09:12`, `01:11:41`, `01:12:24`, `01:13:19`) logged `startMultiDownload -> OK` with zero `AndroidRuntime` or `libc` crashes.
- **`session.resume` (`01:13`):** `downloaded = 4,194,304 B` (`16/16` pieces SHA-1 verified, `piece_count = 1055`, `version = 1`):
  - **Wi-Fi** (`1`, handle `2928278425613`): `1,753,088 B` (`41.8%`)
  - **Cellular** (`2`, handle `2919688491021`, IPv6 NAT64): `2,441,216 B` (`58.2%`)
- **Sparse storage verified** in `/sdcard/Android/data/com.example.bytorrent/files/downloads/m7_live/Big Buck Bunny/`:
  - Logical sizes: `Big Buck Bunny.mp4` (`276,134,947 B`), `poster.jpg` (`310,380 B`), `Big Buck Bunny.en.srt` (`140 B`).
  - Actual disk allocation: **`4110 KB`** (~4.1 MB), confirming sparse multi-file writes on Android storage.
- **Content integrity:** `Big Buck Bunny.en.srt` read verbatim from the device: *"Hello, there... I'm Big Buck Bunny"*.

#### Bugs Caught & Fixed During Live Android Testing
1. **`SHA-1 FAIL` retry stall loop:** During the initial gap between runs (`01:09:12` → `01:11:41`), `mark_piece_failed` reset `PieceAssembly` without clearing `AdaptiveScheduler::active_leases` or `piece_contribs[piece_idx]`, and workers did not rotate away from a bad or silent peer. **Fix:** Added `AdaptiveScheduler::on_piece_failed(piece_index, pieces)` (with regression unit test), cleared `piece_contribs` on SHA-1 failure, and rotated peers on SHA-1 failure, error, or silence `> 10 s`.
2. **Permanent worker exit on `os error 103` (`ECONNABORTED`) / `onLost`:** Turning Wi-Fi off mid-download exposed that workers executed `return;` permanently after tracker/peer errors or `onLost`, leaving no surviving worker when Wi-Fi dropped or returned with a new handle. **Fix:** Converted `run_network_worker` into a persistent, self-healing loop that only exits on `cancel` or `verified_pieces >= target_pieces`, pauses cleanly while `handle == 0` or policy denies, re-announces when peers are exhausted, and keeps `available = true` across peer rotation.

#### 5-Event Mid-Download Torture Test (Post-Fix)
Toggled both radios repeatedly while downloading 16 pieces (`4,194,304 B`) on `fb1ce7242459`:

| Timestamp | Event | Detail |
|---|---|---|
| `01:25:06` | Download started | Wi-Fi `#2936868360205` + Cellular `#2919688491021` active |
| `01:25:12` | Cellular lost | In-flight cellular work released; Wi-Fi kept downloading |
| `01:25:17` | Cellular restored | Re-adopted with new handle `#2941163327501` |
| `01:25:27` | Wi-Fi lost | In-flight Wi-Fi work released; Cellular kept downloading |
| `01:25:36` | Cellular lost (both radios off) | Workers paused cleanly without exiting |
| `01:25:39` | Wi-Fi restored | Re-adopted with new handle `#2945458294797` and finished transfer |

- **Final `session.resume`:** `16/16` pieces SHA-1 verified, exact sum `2,424,832 + 1,769,472 = 4,194,304 B`, **zero crashes**:
  - **Wi-Fi** (`1`): `2,424,832 B` (`57.8%`)
  - **Cellular** (`2`): `1,769,472 B` (`42.2%`)

---

## M8 — Magnets, Extensions (BEP-10/9/11), UDP Trackers (BEP-15), DHT (BEP-5) & Upload Controls

### Components Implemented
- **Magnet URI parser (`bytorrent-core/src/torrent/metadata/magnet.rs`):** 40-char hex and 32-char Base32 `xt=urn:btih:`, percent-decoded `dn`, deduplicated `tr`, `x.pe` peer hints, and canonical `to_uri()`.
- **BEP-10 / BEP-9 / BEP-11 (`bytorrent-core/src/torrent/protocol/wire.rs`, `extended.rs`):** `Handshake::with_extensions`, `PeerMessage::Port(u16)` (ID `9`), `PeerMessage::Extended` (ID `20`), `ExtendedHandshake`, `MetadataMessage`, `MetadataAssembler` (16 KiB pieces, 16 MiB cap, SHA-1 verified against magnet `InfoHash`), and `PexMessage` (compact IPv4/IPv6).
- **BEP-15 UDP tracker client (`bytorrent-core/src/torrent/trackers/udp.rs`):** Binary `connect` + `announce`, `transaction_id` validation, compact peer length checks, and exponential backoff retries.
- **BEP-5 Kademlia DHT (`bytorrent-core/src/torrent/discovery/dht.rs`):** 160-bit `NodeId` XOR distance & bucket indexing, 26-byte compact node codec, bounded `RoutingTable` (`k = 8`), KRPC codec (`ping`, `find_node`, `get_peers`, `announce_peer`), and async `query_get_peers`.
- **Upload & seeding controls (`bytorrent-core/src/torrent/upload/seeder.rs`):** `SeedingPolicy` (`Disabled`, `Limited` ratio/speed caps, `Unlimited`; **cellular seeding OFF by default**), deterministic token-bucket `UploadRateLimiter`, `ChokeManager` (top uploaders + 30 s optimistic rotation), and bounds-checked `serve_block_request`.
- **Live probe CLI (`bytorrent-cli m8-probe`):** Exercises magnet parsing, UDP/HTTP announce, 3-round iterative DHT lookup, and concurrent BEP-10/9/11 peer probing.

*(Zero new external crate dependencies added — `bytorrent-core` remains strictly `tokio` + `sha1`.)*

### Unit Tests & Android Build
- `cargo test -p bytorrent-core`: **55 passed, 0 failed, 0 ignored** in `0.03 s` (up from 39; includes magnet hex/Base32, BEP-10/9/11, loopback UDP tracker, Kademlia routing/KRPC + loopback `get_peers`, cellular seeding policy, token bucket, and tit-for-tat choking).
- `cargo ndk -t arm64-v8a -P 29 -o app\src\main\jniLibs build --release -p bytorrent-android`: **0 errors, 0 warnings** (`5.14 s`).

### Live Internet Verification (`bytorrent-cli m8-probe`)
Started from a bare *Big Buck Bunny* `magnet:?` URI (`info_hash = dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c`, no `.torrent` file):

#### Initial Single-Hop Run
- **UDP tracker (BEP-15):** `udp://tracker.opentrackr.org:1337/announce` (`298 ms`) → `seeders=574`, `leechers=149`, `peers=200`.
- **HTTP tracker:** `http://tracker.opentrackr.org:1337/announce` (`287 ms`) → `seeders=574`, `leechers=149`, `peers=50`.
- **DHT bootstrap:** `router.bittorrent.com:6881` (`52.72.45.48:6881`, `235 ms`) → `nodes=8`.
- **BEP-9 metadata fetch:** `193.181.35.214:52083` (`qBittorrent/5.1.4`, `ut_metadata=Some(2)`, `meta_size=21307`) → **`[BEP-9 SHA-1 OK]`** `'Big Buck Bunny'` (`276,445,467 B`, `1055` pieces, `3` files).

#### Deeper Concurrent Run (Multi-Hop DHT + Live `ut_pex`, `10.25 s` total)
- **UDP tracker (BEP-15):** `305 ms` → `seeders=571`, `leechers=151`, `peers=200`.
- **HTTP tracker:** `282 ms` → `seeders=571`, `leechers=151`, `peers=50`.
- **Multi-hop BEP-5 DHT (3 rounds, `15` nodes queried in `4,253 ms`):**
  - Round 1: `replies=2`, `+nodes=16`, `+values=0`, `table=9`, `tokens=0`
  - Round 2: `replies=5`, `+nodes=4`, `+values=0`, `table=13`, `tokens=5`
  - Round 3: `replies=1`, `+nodes=0`, **`+values=1`**, `table=13`, **`tokens=6`**
- **BEP-9 `ut_metadata` + BEP-10:** `4/4` peers completed extended handshake; **`[BEP-9 SHA-1 OK]`** from `116.117.53.64:49200` (`qBittorrent/5.3.1`) — `'Big Buck Bunny'` (`276,445,467 B`, `1055` pieces, `3` files).
- **Live BEP-11 `ut_pex` received (`4` msgs, `+10` peers added):**

| Peer | Client | PEX Received |
|---|---|---|
| `116.117.53.64:49200` | `qBittorrent/5.3.1` | `1 msg`, **`+4 peers`** |
| `198.16.167.218:51413` | `qBittorrent/5.2.3` | `1 msg`, **`+1 peer`** |
| `162.35.188.168:6881` | `qBittorrent/5.3.0` | `1 msg`, **`+3 peers`** |
| `146.70.123.114:55215` | `qBittorrent/5.1.0` | `1 msg`, **`+2 peers`** |

#### Android On-Device Live Probe (`fb1ce7242459`, `NativeEngine.probeM8`)
Wired bound UDP (`android_setsocknetwork` on `SOCK_DGRAM` + `AF_UNSPEC` DNS) into `bytorrent-android/src/android/mod.rs` and added the **`Test M8 (Magnet · UDP · DHT · PEX)`** button in `MainActivity.java`.

- **Run 1 (Hotspot Wi-Fi `handle=3022767706125` + Cellular `handle=3018472738829`, both IPv6 NAT64):**
  - `[UDP Wi-Fi OK]` `653 ms` · `[64:ff9b::5d9e:d55c]:1337` · `seed=570`, `peers=200`
  - `[UDP Cell OK]` `473 ms` · `[64:ff9b::5d9e:d55c]:1337` · `seed=571`, `peers=200`
  - `[DHT Wi-Fi]` `6644 ms` · `q=13`, `nodes=11`, `tok=6`
  - `[DHT Cell]` `2208 ms` · `q=2`, `nodes=3`, `tok=0`
  - Initial 28-peer single-handle batch returned `hs_ok=0` → increased to 80 peers alternating Wi-Fi & Cellular with TCP/handshake diagnostics.
- **Run 2 (Unmetered Wi-Fi IPv4 `handle=3039947575309` + Cellular NAT64 `handle=3018472738829`):**
  - `[UDP Wi-Fi OK]` `550 ms` · **`93.158.213.92:1337`** (IPv4) · `seed=575`, `peers=200`
  - `[UDP Cell OK]` `412 ms` · **`[64:ff9b::5d9e:d55c]:1337`** (IPv6 NAT64) · `seed=576`, `peers=200`
  - `[DHT Wi-Fi]` `4354 ms` · `q=17`, `nodes=15`, `tok=9`
  - `[DHT Cell]` `2153 ms` · `q=2`, `nodes=8`, `tok=0`
  - **`[BEP-9 OK]`** `185.98.168.84:36147` → **`'Big Buck Bunny'` (`276,445,467 B`, `1055 pcs`)**
  - **`[BEP-11 PEX]`** **`msgs=7`, `added=19`** (`tcp=15`, `hs=7`)

---

## M9 — Background Downloads, Room Persistence & Recovery

### Components Implemented
- **Room SQLite (`2.8.5`, Java annotation processor):** `DownloadRecord`, `DownloadDao`, `ByTorrentDatabase`, and background-threaded `DownloadRepository` (`app/src/main/java/com/example/bytorrent/data/`).
- **Foreground Service (`DownloadService.java`):** `foregroundServiceType="dataSync"` owning `NetworkMonitor` + active Tokio downloads independently of `MainActivity`; posts live progress notification with **Pause** action and handles Android 15+ **`onTimeout(int, int)`** by triggering lock-free shutdown so `session.resume` flushes atomically.
- **Reboot Recovery (`BootReceiver.java`):** Handles `ACTION_BOOT_COMPLETED`, marks interrupted `DOWNLOADING` records as `INTERRUPTED`, and posts a tap-to-resume notification (never silently burns mobile data after reboot).
- **Storage Safety & Export (`StorageHelper.java`):** `StatFs` pre-flight free-space check (`+32 MiB` margin) and scoped-storage `MediaStore.Downloads` export (`Downloads/ByTorrent/`).
- **Rust Reliability Upgrades (`bytorrent-android/src/lib.rs`):** Lock-free `ACTIVE_CANCEL` stop flag, instant `PAUSING` snapshot state, and automatic reload of incomplete `session.resume` checkpoints (verified pieces + prior Wi-Fi/Cellular byte totals).

### On-Device Verification (`fb1ce7242459`)
- **Notification & permission flow:** Android 13+ `POST_NOTIFICATIONS` prompt shown and granted; live `ByTorrent Downloads` notification appeared with progress and **Pause** action.
- **Room persistence across rebuilds:** After pausing mid-transfer and reinstalling an updated build, Room restored exact state:
  - **`8 / 16 pieces · 2.58 / 4.00 MB · Restored from Room`**
  - Wi-Fi: `2.00 MB (76.2%, RTT 591 ms)` · Cellular: `0.63 MB (23.8%, RTT 453 ms)`
  - Combined speed peaked at **`6.84 Mbps`** during dual-network transfer.
- **Bugs Caught & Fixed During Live Testing:**
  1. **Notification stayed pinned after tapping Stop:** `STOP_FOREGROUND_DETACH` kept the notification visible. **Fix:** Switched Pause / `onTimeout()` to **`STOP_FOREGROUND_REMOVE`** + explicit `nm.cancel(NOTIFICATION_ID)` (completion still keeps the summary notification).
  2. **App stayed stuck showing "Stop Download" after notification Stop:** `last_snapshot_json` briefly stayed `"running": true` while Rust flushed. **Fix:** `session::stop()` immediately writes `"running":false,"status":"PAUSING"`; `DownloadService` tracks `isActive()` and broadcasts app-private `ACTION_STATE_CHANGED`; `MainActivity` listens with `RECEIVER_NOT_EXPORTED`.
  3. **Speed stayed frozen at `6.84 Mbps` while paused & "Stop" acted like "Pause":** **Fix:** `resetUiToIdle()` & `restoreLatestRecord()` reset throughput to **`0.00 Mbps`**, renamed actions to **`Pause Download`** / **`Resume Download`**, added **`Reset`** button to delete `session.resume` + clear Room back to `0 / 16`, and verified **`0.00 Mbps`** + **`Resume Download` | `Reset`** live on screen.

---

## M10 — Material 3 UI, Real Magnet Engine, Delete/Stop Fix, App Icon & CLI `fetch-magnet`

### Components Implemented
- **4-Tab Material 3 UI (`docs/ui-reference-analysis.md`):** Replaced the single test screen with `Torrents · Files · Network · Settings`, a clean navigation drawer with 1-tap `Multi-Network Mode` chips, uTorrent-style `Pause All / Resume All` strip, `FilesFragment` with file-type filters and tap-to-play Media3 preview, telemetry-focused `NetworkMonitorFragment`, 7-category `SettingsCategoryActivity`, and browser `magnet:` / `.torrent` `ACTION_VIEW` intent filters.
- **Custom ByTorrent App Icon:** Replaced the default Android robot icon with a dark obsidian-navy adaptive icon (`ic_launcher_background.xml`, `ic_launcher_foreground.xml`, `ic_launcher_monochrome.xml`) featuring converging Wi-Fi emerald + Cellular cyan streams feeding into a central download chevron and dock tray, plus regenerated `mipmap-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}/ic_launcher*.webp`.
- **Real Swarm Engine Hardening (`wire.rs`, `adaptive.rs`, `discovery.rs`, `lib.rs`):**
  - Added BEP-6 Fast Extension message IDs `13..=17` (`SuggestPiece`, `HaveAll`, `HaveNone`, `RejectRequest`, `AllowedFast`) so modern seeders stop disconnecting after handshake.
  - Added `AdaptiveScheduler::release_blocks` so individual peer drops only release that peer's in-flight leases instead of losing the whole network.
  - Upgraded `discovery.rs` to IPv4-first UDP DNS sorting (`1800ms` connect timeout), streaming tracker/DHT peer harvesting (`harvest_peers_streaming`, up to 24 trackers), 80 concurrent BEP-9 probes (`2.5s` TCP timeout), and prioritizing BEP-9 winners + `ut_pex` peers at the front of the download queue.
  - Upgraded `lib.rs` with `ByTorrentRust` `logcat` logging, background `run_peer_harvester`, 3 concurrent Wi-Fi + 2 Cellular download slots (`120`-peer batches), 10s idle watchdog across non-`Piece` frames, and atomic `metadata.torrent` save when starting from `.torrent` bytes.
- **Torrent Delete & Stop Fix:** Added `session::remove` / `NativeEngine.removeSession(key)` backed by `deleted: Arc<AtomicBool>` (cancels workers, drops `sessions_store()` entry, clears `PRIMARY_KEY`, skips saving `session.resume`, closes `disk` + `stream_server`, deletes `out_path`), `DownloadService.ACTION_DELETE_ONE` + `deletedKeys` guard + empty-session notification shutdown, shared `StorageHelper.deleteRecursive`, `MainActivity.onStart` reload, and long-press delete confirmation on `TorrentsFragment` rows.
- **Desktop CLI `fetch-magnet` (`engine/bytorrent-cli/src/magnet_fetch.rs`):** Added `fetch-magnet <magnet-uri-or-.torrent> <out-dir> [--pieces N] [--ip IP ...]` with Tokio `signal` `Ctrl+C` checkpoint saves, streaming tracker/DHT/BEP-9 discovery, BEP-6/PEX support, and 1s live telemetry.

### Verification Results
- **Automated Tests & Builds:**
  - `cargo test --workspace --all-targets`: **55 passed, 0 failed** in `bytorrent-core` (`0` tests in `bytorrent-android` and `bytorrent-cli`).
  - `cargo ndk -t arm64-v8a -P 29 -o ../app/src/main/jniLibs build --release -p bytorrent-android`: built cleanly (`7.41s`).
  - `cargo build -p bytorrent-cli --release`: built cleanly (`15.64s`).
  - `:app:assembleDebug` + `:app:testDebugUnitTest`: **1 passed, 0 skipped, 0 failed**.
  - `studio_analyze_file` on edited Java files: **0 errors**.
- **On-Device Verification (`fb1ce7242459`):**
  - Live `ByTorrentRust` logs confirmed real swarm downloads (`SHA-1 OK #471`, `#637`, `#296` across `10,412` pooled peers).
  - UI screenshot verified **Alias Rukmini (2.8GB)** reached **`361.00 MB / 2.80 GB (361/2865 pcs, 12.6%)`** with both Wi-Fi and Cellular dots active.
  - Updated APK deployed to `fb1ce7242459`; UI tree confirmed `long-clickable="true"` on torrent rows. *(Interactive delete tap was not triggered via `adb` because HyperOS blocks `INJECT_EVENTS`.)*
- **Windows CLI Live Run (`fetch-magnet`):**
  - User's `2.64 GB` (`2703` pcs) magnet resolved via BEP-9 + DHT (`dht=41`, `pool=1855`), connected 3 concurrent peers (`31.21.225.180:36726`, `2.237.201.68:23752`, `144.86.10.142:26900`), and SHA-1 verified **`34.00 MB (34/2703 pcs)`** at **`0.66–0.68 Mbps`** on `Ethernet` (`10.73.125.219`).
  - **Windows Multi-Interface Finding:** `Wi-Fi` (`192.168.0.2`, `ifIndex=18`) stayed at `0.00 MB` because `netsh wlan show interfaces` reported `State: disconnected` (stale IP, `WinError 10065`). Additionally, when both adapters are up, `Ethernet` (`metric 25`) beats `Wi-Fi` (`metric 35`), so `LocalBindTransport` should set Windows `IP_UNICAST_IF` (`setsockopt` option `31`) alongside `bind()` in a follow-up.

---

## M11 (In Progress) — CLI `IP_UNICAST_IF`, JNI Hardening, R8 Release Build & Live Active Delete Proof

### Changes Implemented
- **Windows `IP_UNICAST_IF` + `--auto` CLI Detection (`engine/bytorrent-cli/src/main.rs`, `magnet_fetch.rs`):** Added `win_net` calling `ws2_32` `setsockopt` (`IP_UNICAST_IF` / `IPV6_UNICAST_IF`) so Windows sockets exit through the requested adapter even when another interface has a lower route metric. Added `--auto` live-adapter detection (filtering out disconnected and virtual adapters) and `BYTORRENT_IPS` env var fallback on `fetch-magnet`, plus `[NET WARN]` if an explicit `--ip` is offline.
- **Core Unit Test Coverage (`adaptive.rs`, `wire.rs`):** Added `release_blocks_frees_only_specified_peer_leases` and BEP-6 Fast Extension roundtrip assertions (`SuggestPiece`, `HaveAll`, `HaveNone`, `RejectRequest`, `AllowedFast`).
- **JNI Boundary Hardening (`engine/bytorrent-android/src/lib.rs`):** Added `read_bounded_bytes` (`24 MiB` cap, null check, `exception_clear()`) and `read_bounded_string` (`64 KiB` magnet, `4 KiB` key/path caps) on `startRealSession` and `startMultiDownload`, plus null checks on optional strings. Verified `jni` uses UTF-16 `env.new_string` (safe vs. Modified UTF-8 `NewStringUTF`) and no hardcoded keys exist.

### Verification Results
- **Automated Tests & Release Builds:**
  - `cargo test --workspace --all-targets`: **56 passed, 0 failed** in `bytorrent-core` (`0` tests in `bytorrent-android` and `bytorrent-cli`).
  - `cargo ndk -t arm64-v8a -P 29 -o ../app/src/main/jniLibs build --release -p bytorrent-android`: succeeded (`12.48s`).
  - `cargo build -p bytorrent-cli --release`: succeeded (`13.18s`).
  - `:app:testDebugUnitTest :app:assembleRelease :app:analyzeReleaseR8Config`: succeeded (`2m7s`).
  - Verified `app-release-unsigned.apk` (`10,658,627 B`) retains `lib/arm64-v8a/libbytorrent_android.so` (`2,913,112 B`), `com/example/bytorrent/engine/NativeEngine`, and `removeSession` in `classes.dex`; R8 report generated at `app/build/reports/r8/r8-config-analyzer-release.html`.
- **Windows Live `IP_UNICAST_IF` Probe:**
  - `192.168.0.5 -> Wi-Fi (ifIndex=18, IP_UNICAST_IF bound) -> 49.204.30.50 (245 ms)`. *(Ethernet had no IPv4 assigned during the probe.)*
- **On-Device Live Active-Delete Proof (`fb1ce7242459`):**
  - Fresh hardened build deployed cleanly (`libbytorrent_android.so` loaded OK; prior deleted torrents stayed cleared with `BootReceiver: marked 0 interrupted; 0 resumable`).
  - Ran *Big Buck Bunny* 4 MB demo (`dd8255ec`) with both Wi-Fi (`3168796594189`) and Cellular (`3185976463373`, `metered=true`) active: connected 3 concurrent Wi-Fi peers (`5.79.67.34:42231`, `205.147.16.121:41758`, `185.149.90.14:20038`), rotated choked peer to `109.207.117.199:51413`, `Tracker/DHT pool: 244 peers`, verified `SHA-1 OK #1`, `#2`, `#3` (`W:16 + C:0` under `Wi-Fi Only`), and rotated silent peer (`>10s`) to `83.35.191.251:46881`.
  - Tapped Trash in `TorrentDetailsActivity` mid-download:
    - `DownloadService: Delete torrent requested: dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c`
    - `NetworkMonitor: Stopped monitoring`
    - `ByTorrentRust: [dd8255ec] Wi-Fi freed 2 in-flight blocks`
    - `ByTorrentRust: [dd8255ec] Session removed & files deleted`
  - UI returned cleanly to **`"No torrents yet"`** (no resurrection).

---

## Remaining Untested Edge Cases (Carry Forward)

These scenarios are not yet recorded as tested and should be checked during upcoming milestones:

- [x] **Mid-transfer disconnect recovery (M7):** Verified on Windows (`early eof` released 3 blocks) and Android (5-event Wi-Fi + Cellular drop/restore torture test, `4,194,304 / 4,194,304 B` exact).
- [x] **Sustained parallel multi-MB transfer (M7):** Verified across 16 pieces (`4 MB`) on both Windows (`55.9% / 44.1%`, `1.43 Mbps`) and Android (`41.8% / 58.2%` baseline, `57.8% / 42.2%` torture test).
- [x] **Multi-hop DHT & live `ut_pex` (M8):** Verified live on both desktop (`15` DHT nodes, `6` tokens, `values=1`; `4` `ut_pex` msgs, `+10` peers) and **Android (`fb1ce7242459`)** (`15` Wi-Fi + `8` Cell DHT nodes; `7` `ut_pex` msgs, `+19` peers; BEP-9 SHA-1 OK).
- [x] **Android per-network UDP socket binding (M8):** Verified live on both IPv4 Wi-Fi (`93.158.213.92:1337`) and IPv6 NAT64 Cellular/hotspot (`[64:ff9b::5d9e:d55c]:1337`).
- [x] **Room persistence, Pause/Resume & notification removal (M9):** Verified live on `fb1ce7242459` (`8/16`, `2.58 MB` restored across reinstall; `0.00 Mbps` idle reset; `Resume Download` + `Reset` UI verified).
- [x] **Mobile real magnet engine & CLI `fetch-magnet` (M10):** Verified on Android (`361.00 MB / 2.80 GB`, `361/2865 pcs`, `12.6%`) and Windows CLI (`34.00 MB / 2.64 GB`, `34/2703 pcs`, `pool=1855`).
- [x] **Active delete-while-downloading & file cleanup (M10/M11):** Verified live on `fb1ce7242459` (`dd8255ec`: `Delete torrent requested` → `Stopped monitoring` → `Session removed & files deleted` → `"No torrents yet"`).
- [x] **Windows `IP_UNICAST_IF` & `--auto` live-adapter detection (M10/M11):** Implemented and verified on `Wi-Fi` (`ifIndex=18`, `49.204.30.50`, `245 ms`). Dual-adapter re-test pending Ethernet reconnection.
- [x] **R8 release-build APK & JNI symbol check (M11):** `:app:assembleRelease` + `:app:analyzeReleaseR8Config` succeeded (`10.66 MB` APK retains `libbytorrent_android.so`, `NativeEngine`, and `removeSession`).
- [ ] **Android `onTimeout` stress simulation & `BootReceiver` reboot test (M9/M11):** Trigger `ACTION_BOOT_COMPLETED` / `dataSync` timeout on test device.
- [ ] **Cellular quota hard-stop UI run (M7/M11 follow-up):** Switch to `Combined` + `1 MB` / `2 MB` quota cap and run 4 MB demo on device to confirm live cutoff UI state.
- [ ] **Single-network toggle tests (M2/M4 follow-up):** Verify `Wi-Fi` and `Cellular` single-mode toggles end-to-end with the opposite radio disabled.
- [ ] **Signed release build & runtime R8 smoke test (M11/M12):** Install signed release APK and smoke-test JNI calls on device.
- [ ] **Non-464XLAT IPv6-only carriers (M11):** Verify raw IPv4 peer fallback across multiple OEMs/carriers.
- [ ] **Battery/thermal throttling (M11):** Measure radio power draw and thermal throttling during multi-hundred-MB downloads.
