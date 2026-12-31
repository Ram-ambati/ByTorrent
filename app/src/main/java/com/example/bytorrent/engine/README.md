# `engine` (Java Side) — Thin JNI Bridge

The Java-side doorway to the compiled Rust native library (`libbytorrent_android.so`). Keep this package **small, flat, and command/snapshot oriented**.

## Current Files
- `NativeEngine.java` — Loads `bytorrent_android` automatically inside a `static { ... }` block and declares:
  - `public static native String describeNetworks(long wifiHandle, long cellHandle);`

## Matching Rust Side
Every `native` method here maps to an exact `#[no_mangle] pub extern "system"` symbol in `engine/bytorrent-android/src/lib.rs`:

- Java: `com.example.bytorrent.engine.NativeEngine.describeNetworks`
- Rust: `Java_com_example_bytorrent_engine_NativeEngine_describeNetworks`

## R8 / Release Build Requirement
Whenever you add a `native` class/method or a Java callback invoked from Rust, keep it preserved in:
- `app/src/main/keepRules/rules.keep`

Currently kept:
- `com.example.bytorrent.engine.NativeEngine { native <methods>; }`

## Planned Evolution (M4–M9)
- Coarse-grained lifecycle/control calls (`start`, `shutdown`, `registerNetwork`, `removeNetwork`, `setPolicy`, `addTorrent`, `pause`, `resume`).
- Compact **snapshot models** polled/delivered periodically (speeds, progress, per-network stats, scheduler state) rather than high-frequency per-block callbacks.
- Minimal event callbacks (completed, error, quota exhausted, timeout checkpoint finished).

## Boundaries
- **Does not belong here:** BitTorrent protocol logic, scheduling math, socket creation, or Android UI/View code.

**Milestone:** M3 (✅ verified on device) · M4+ (growing JNI command/snapshot contract)  
**Docs:** [Architecture](../../../../../../../docs/architecture.md) · [Rust Adapter](../../../../../../../engine/bytorrent-android/README.md)
