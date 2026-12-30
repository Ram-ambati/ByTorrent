# `service` Folder

## What goes here
Code that keeps downloads running **in the background** even when the user closes the screen or switches apps:
- **Foreground Service** (shows the ongoing download notification and tells Android not to kill the app immediately)
- **Job Scheduling** (for long-running transfers and safely resuming later if Android pauses you)
- **Lifecycle handling** (cleanly pausing and saving progress on shutdown or Android `onTimeout` limits)

Think of this as the **manager** that connects the UI, the network monitor, and the Rust engine.

## What does NOT go here
- UI layout/button click code (put that in `ui/`)
- Low-level socket or BitTorrent logic (that lives in Rust under `engine/`)

## When you'll use it
- **M3 / M4:** Basic start/stop lifecycle for the Rust engine
- **M8:** Full background download service, notifications, and timeout recovery
