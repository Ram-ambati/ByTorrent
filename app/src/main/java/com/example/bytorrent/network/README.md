# `network` Folder

## What goes here
Android-specific networking code using `ConnectivityManager`:
- Requesting **Wi-Fi** and **cellular** networks at the same time
- Listening for when a network connects, changes, or drops (`NetworkCallback`)
- Checking details like whether a network is metered (cellular) and getting its **network handle** (a unique ID number Android gives to each connection)
- Forwarding network updates to your service/engine

## What does NOT go here
- Downloading torrent files or talking to peers (that happens in Rust under `engine/bytorrent-core/`)
- Screens or buttons (put those in `ui/`)

## When you'll use it
- **M1:** Discover Wi-Fi and cellular networks and observe their state changes
- **M2:** Test opening simultaneous TCP connections bound to Wi-Fi and cellular
