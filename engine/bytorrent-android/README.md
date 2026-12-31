# `bytorrent-android` Folder

## What goes here
The **thin Android adapter crate** (compiles to `libbytorrent_android.so` via `cargo-ndk`):

- **`src/lib.rs`** — JNI entry points, batched snapshot marshaling, and safe error handling (no panics across FFI)
- **`src/android/`** — Android NDK multinetwork transport (`android_setsocknetwork`, per-network DNS via `android_getaddrinfofornetwork`, and raw IPv4 NAT64 handling)

## What does NOT go here
- BitTorrent protocol, piece scheduling, storage, or quota math (keep all of that in `bytorrent-core/`).
- Desktop test runners (put those in `bytorrent-cli/`).

## Milestones
- **M3 (Done):** First working Java ↔ JNI ↔ Rust call passing live `NetworkHandle` IDs
- **M4 (Next):** Real Android NDK network-bound sockets & NAT64 IPv4-literal testing
