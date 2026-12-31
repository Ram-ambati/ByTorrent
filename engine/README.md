# `engine` — ByTorrent Rust Cargo Workspace

Contains the **cross-platform Rust + Tokio** engine for ByTorrent. Designed **Android-first, Windows-second** so protocol, storage, streaming, and scheduling code is written **once** and reused everywhere.

## Workspace Crates

| Crate | Purpose | Platform Dependencies |
|---|---|---|
| [`bytorrent-core/`](bytorrent-core/README.md) | Portable BitTorrent engine, streaming Range server, adaptive multi-network scheduler, quotas, and resume manager | **None** (pure Rust + Tokio) |
| [`bytorrent-android/`](bytorrent-android/README.md) | Thin JNI `cdylib` (`libbytorrent_android.so`) + Android NDK multinetwork adapter | Android NDK (`multinetwork.h`), `jni` |
| [`bytorrent-cli/`](bytorrent-cli/README.md) | Desktop CLI runner and simulated multi-link test harness | Desktop (Windows / Linux / macOS) |

*(Planned later: `bytorrent-windows` and `bytorrent-linux` platform socket adapters.)*

## Common Commands (PowerShell, inside `engine/`)

**Run the desktop CLI:**
```powershell
cargo run -p bytorrent-cli
```

**Check the entire workspace:**
```powershell
cargo check --workspace
```

**Cross-compile Android library (`arm64-v8a`):**
```powershell
$env:ANDROID_NDK_HOME = "$env:LOCALAPPDATA\Android\Sdk\ndk\30.0.16248370"
cargo ndk -t arm64-v8a -P 29 -o ..\app\src\main\jniLibs build --release
```

## Ignored Artifacts
- `/engine/target/` — Cargo build cache
- `/app/src/main/jniLibs/` — Compiled `.so` binaries

**Docs:** [Architecture](../docs/architecture.md) · [Test Results](../docs/testing-results.md)
