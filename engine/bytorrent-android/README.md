# `bytorrent-android` Folder

## What goes here
The **Android glue crate** written in Rust. It compiles into a native library (`.so` file) that gets bundled into the Android app.

It has only two jobs:
1. **JNI bindings** — receives calls from Java (`app/.../engine/`) and forwards them to `bytorrent-core`, and sends status snapshots/events back to Java.
2. **Android multinetwork transport** — implements `bytorrent-core`'s transport interface using Android NDK APIs (`android_setsocknetwork` and per-network DNS) so sockets actually travel over Wi-Fi or cellular as requested.

## What does NOT go here
- BitTorrent parsing, piece verification, or scheduling math (keep all of that in `bytorrent-core/`)
- Desktop test code (put that in `bytorrent-cli/`)

## When you'll use it
- **M3:** First "hello world" JNI call from Java to Rust and back
- **M4:** Connect Android's network handles to real Rust sockets
