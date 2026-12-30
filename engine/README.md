# `engine` Folder (Rust Workspace)

## What goes here
This top-level folder holds **all Rust code** for ByTorrent, organized as a **Cargo workspace** (a group of related Rust projects that share settings and dependencies).

It contains three sub-folders:
- **`bytorrent-core/`** — The actual torrent engine brain (works on both desktop and Android)
- **`bytorrent-android/`** — The thin translator that connects `bytorrent-core` to Android Java via JNI
- **`bytorrent-cli/`** — A simple command-line tool to run and test the engine on your computer before putting it on a phone

## Why keep Rust separate from `app/`?
You can build and test the hard networking and BitTorrent logic much faster on your computer than by reinstalling an Android app every time.

## When you'll use it
- **M3:** Create the workspace root (`Cargo.toml`) and first `bytorrent-android` test library
- **M4–M7:** Most of your engine learning and building happens inside here
