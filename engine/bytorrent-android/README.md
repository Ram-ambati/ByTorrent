# `bytorrent-android` — Android JNI & NDK Adapter

Thin platform adapter compiling to **`libbytorrent_android.so`** (`crate-type = ["cdylib"]`) via `cargo-ndk`. Connects `bytorrent-core` to Android's Java layer and native multinetwork APIs.

## Current Files
- `Cargo.toml` — `cdylib` target with `jni = "0.21"`.
- `src/lib.rs` — Exports `Java_com_example_bytorrent_engine_NativeEngine_describeNetworks`, receiving both live 64-bit `NetworkHandle` values and returning a formatted string safely without panicking across FFI.
- `src/android/` — Reserved for M4 Android NDK networking code.

## Planned M4 Responsibilities
- Implement `bytorrent-core`'s `NetworkTransport` trait using Android NDK `<android/multinetwork.h>`:
  - `android_setsocknetwork(net_handle, fd)` — bind sockets **before** `connect()`.
  - `android_getaddrinfofornetwork(net_handle, ...)` — per-network DNS lookup.
  - **NAT64 validation** — confirm how raw IPv4 peer literals connect on our IPv6-only cellular test carrier (`64:ff9b::/96`).
- Provide batched snapshot marshaling from Rust back to `NativeEngine.java`.

## FFI Safety Rules
- **Never panic across `extern "system"` JNI boundaries** — catch/match errors and return error codes or `null`.
- Keep all heavy work off Java's calling thread; run I/O on Tokio inside Rust.
- Keep Java method names, signatures, and `app/src/main/keepRules/rules.keep` strictly in sync.

## Build Command (from `engine/`)
```powershell
$env:ANDROID_NDK_HOME = "$env:LOCALAPPDATA\Android\Sdk\ndk\30.0.16248370"
cargo ndk -t arm64-v8a -P 29 -o ..\app\src\main\jniLibs build --release
```

**Milestone:** M3 (✅ verified on device) · M4 (NDK socket binding & NAT64 test)  
**Docs:** [Architecture](../../docs/architecture.md) · [Java Bridge](../../app/src/main/java/com/example/bytorrent/engine/README.md)
