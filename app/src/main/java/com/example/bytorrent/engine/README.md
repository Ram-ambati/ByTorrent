# `engine` Folder (Java Side)

## What goes here
The **bridge** on the Java side that talks to your Rust torrent engine using **JNI** (Java Native Interface):
- Loading the compiled Rust native library (`.so` file)
- Declaring the Java `native` methods that call into Rust (start, stop, add torrent, update network handle, get progress snapshot)
- Simple Java data classes ("models") that hold snapshots returned from Rust (speeds, progress, status)
- Minimal callbacks Rust calls back into Java when something important happens (like download finished or quota hit)

> Keep this folder small and focused—just translating messages between Java and Rust.

## What does NOT go here
- BitTorrent protocol logic (that lives in Rust under root `engine/bytorrent-core/`)
- Screens or Android `ConnectivityManager` callbacks

## When you'll use it
- **M3:** First working Java-to-Rust JNI connection
- **M4–M8:** Adding commands and status snapshots as the Rust engine grows
