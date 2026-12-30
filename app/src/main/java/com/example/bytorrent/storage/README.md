# `storage` Folder

## What goes here
Code that saves **app-level settings and history** on the phone:
- User preferences (Wi-Fi only, combined mode, speed limits, cellular data quota)
- Local database (torrent list display info, queue order, completed history)
- Helpers for finding the app's download folder and exporting finished files so the user can open them easily

## What does NOT go here
- The actual torrent piece data and resume bitmaps (the Rust engine writes and verifies those directly for speed and crash safety)

## When you'll use it
- **M6:** Basic tracking for multiple torrents
- **M8:** Full saved settings, quota rules, history, and file export
