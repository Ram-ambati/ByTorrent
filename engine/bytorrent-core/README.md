# `bytorrent-core` Folder

## What goes here
The **heart of ByTorrent** — pure Rust code with **no Android dependencies** at all.

Over time, you'll organize modules in here for:
- **Transport interface** (a pluggable way to open sockets and look up DNS per network)
- **Bencode parser** (reading `.torrent` files)
- **Tracker client** (asking HTTP trackers for peer IP addresses)
- **Peer protocol** (talking BitTorrent v1 messages over TCP)
- **Piece & block tracker** (tracking which 16 KiB blocks are downloaded and verified with SHA-1)
- **Adaptive multi-network scheduler** (deciding which network/peer requests which block)
- **Quota & speed limiter** (making sure cellular stays under the user's data budget)
- **Disk & resume manager** (saving downloaded pieces and resume progress safely)

## What does NOT go here
- Anything Android-specific (no JNI, no `ConnectivityManager`, no NDK headers) — keep it portable so it runs on your PC too!

## When you'll use it
- **M4:** Basic Rust networking engine and transport interface
- **M5:** BitTorrent v1 MVP
- **M6:** Multiple torrents at once
- **M7:** Adaptive multi-network scheduling and cellular quotas
