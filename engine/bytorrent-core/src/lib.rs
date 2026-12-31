// Platform-agnostic core engine for ByTorrent (built on Tokio).
// Submodules under `src/torrent/` and `src/network/` will be wired up
// with `mod ...;` as each milestone (M4–M8) is implemented.

/// Returns the core engine identifier and version (placeholder for M4 scaffolding).
pub fn engine_version() -> &'static str {
    concat!("bytorrent-core ", env!("CARGO_PKG_VERSION"))
}
