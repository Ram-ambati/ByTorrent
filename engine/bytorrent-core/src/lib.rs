// Platform-agnostic core engine for ByTorrent (built on Tokio).
// Submodules under `src/torrent/` and `src/network/` are wired up
// with `pub mod ...;` as each milestone (M4–M8) is implemented.

pub mod network;
pub mod torrent;

/// Returns the core engine identifier and version.
pub fn engine_version() -> &'static str {
    concat!("bytorrent-core ", env!("CARGO_PKG_VERSION"))
}
