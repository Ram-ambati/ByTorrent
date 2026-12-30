# `ui` Folder

## What goes here
Everything the user **sees and taps** in the Android app (written in Java):
- **Activities** (screens, like the main torrent list screen or settings screen)
- **Fragments** (reusable screen sections, if used)
- **Adapters** (connect your list of torrents to scrolling lists like `RecyclerView`)
- **Simple screen state classes** (holding what the screen should display)

> Note: The visual design files (XML layouts, colors, icons, text strings) stay in `app/src/main/res/`.

## What does NOT go here
- Torrent protocol logic (that lives in Rust under `engine/bytorrent-core/`)
- Raw networking or `ConnectivityManager` code (put that in `network/`)
- Direct JNI calls into Rust (go through `engine/` and `service/`)

## When you'll use it
- **M1 / M2:** A very basic test screen to show Wi-Fi/cellular status and test results
- **M8:** The full polished Android UI
