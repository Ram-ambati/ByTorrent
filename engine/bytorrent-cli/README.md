# `bytorrent-cli` Folder

## What goes here
A small **desktop command-line app** in Rust that runs `bytorrent-core` directly on your computer (no phone or emulator needed!).

Use it to:
- Test reading a `.torrent` file and downloading it on your PC
- Print clear logs showing peer messages, pieces, speeds, and errors
- Build a **fake two-network simulator** (two virtual links with different speeds, delays, and disconnects) so you can safely test adaptive scheduling and cellular data limits

## What does NOT go here
- Android UI or JNI code
- Production engine logic (if you write something useful for the engine, move it to `bytorrent-core/`)

## When you'll use it
- **M4:** Test basic Rust networking on your computer first
- **M5:** Download and verify your first real torrent from the terminal
- **M7:** Test multi-network scheduling and failover reliably before testing on a phone
