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
| **M3** | Rust Cargo workspace & Java ↔ JNI integration | Passed (on device) | *(pending commit)* | 2026-12-31 |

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

## Remaining Untested Edge Cases (Carry Forward)

These scenarios are not yet recorded as tested and should be checked during upcoming milestones (especially M4 and M7):

- [ ] **R8 release-build JNI test (M8):** Confirm `NativeEngine` works when release minification/shrinking runs.
- [ ] **Single-network toggle tests (M2 follow-up):** Tap **Test Both Connections** with Wi-Fi off (cellular active) and with mobile data off (Wi-Fi active) to verify clean `"No network available"` / error reporting.
- [ ] **Mid-transfer disconnect recovery (M4):** Close/drop Wi-Fi or cellular *while* bytes are actively streaming.
- [ ] **Raw IPv4 peer connect on NAT64 cellular (M4):** Confirm how Rust + `android_setsocknetwork` connects to an IPv4-only peer literal over the `64:ff9b::/96` cellular carrier.
- [ ] **Sustained parallel throughput & battery/thermals (M4/M7):** Verify real combined download speed under multi-megabyte transfers rather than a single small HTTP echo request.
- [ ] **Android background execution / `onTimeout` checkpointing (M8):** Verify behavior on `targetSdk = 37` when app leaves foreground.
