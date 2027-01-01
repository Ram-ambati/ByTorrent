# ByTorrent UI Reference Analysis & Redesign Architecture

> **Source material:** 25 screenshots analyzed locally from gitignored `temp/UI imgs/` (intentionally excluded from Git).  
> **Apps audited:** Legacy BitTorrent-style Android client (promo), **BitTorrent** (`com.bittorrent.client`), **uTorrent** (`com.utorrent.client`), **Flud** (Play Store promo), and **LibreTorrent** (`org.proninyaroslav.libretorrent`).  
> **Goal:** Replace ByTorrent's cramped M10 card-stack prototype with a **clean, calm, ad-free, Material 3 flagship UI** that blends **Flud's torrent ergonomics** + **LibreTorrent's M3 architecture** + **ByTorrent's signature multi-network (Wi-Fi + Cellular + Ethernet) transparency**.

---

## 1. Complete Inventory & Component Audit (All 25 Screenshots)

### A. Legacy Open-Source-Style Torrent Promo (`Screenshot 2027-01-01 112825.png`)
5-panel Play Store showcase:
- **Torrent List (Light & Dark):** Green app bar, hamburger drawer, `+`, search, overflow menu; compact rows with **thumbnail**, title, slim progress bar, `% · size · state`.
- **Torrent Details:** Flat key–value stats list (`ETA`, `Ratio`, `Upload Speed`, `Download Speed`, `Peers`, `Date`, `Seeds`) with top-bar Pause / Menu actions.
- **Settings:** Grouped sections (`PRO`, `BANDWIDTH`, `OTHERS`) with checkboxes (`Wifi Networks Only`, `Auto-Start`), numeric pills (`Download Limit`, `Upload Limit`, `Active Torrent Limit`, `Incoming Port`), folder picker (`CHANGE`).
- **Inline Video Player:** Play-while-downloading frame showing transport controls (`prev/rew/play/fwd/next`), scrub bar, elapsed/total timestamps (`01:26 / 10:35`).

### B. BitTorrent Android (`Screenshot 2027-01-01 112916.png` + 3 device screenshots)
- **Play Store Showcase (`112916`):**
  - Clean `Torrents` header, hamburger menu, search, `+` button.
  - Top filter tabs: **`All` | `In Progress` | `Completed`**, count label (`All (5)`), quick `Resume All` action.
  - Card row with **rounded thumbnail**, title, `size · state`, inline progress bar, pause/play/download icon button.
  - **Video Player overlay:** Full-bleed dark media view, playback speed chip, PiP/fullscreen icon, floating bottom file pill (`TheNatureDocumentary.mp4` progress).
  - **Organized Media View:** Square category tiles (Video / Audio / Disc) paired with media previews.
  - **Bottom Sheet Limit Picker:** Inline `Download Limit` modal with numeric input + purple accent bar.
- **Live App Screenshots (`11-42-48`, `11-43-06`, `11-43-10`):**
  - **Home:** Top ad banner *(anti-pattern)*, `All / In Progress / Completed` tabs, illustrated empty state + pill CTA (`Start Downloading`).
  - **Bottom Navigation (4 tabs):** `Torrents`, `Media`, `Games` *(bloat)*, `Remote`.
  - **Settings:** `Theme` radio group (`Light / Dark / Use system default`), `Bandwidth` (`Wifi Networks Only` switch, `Download Limit`, `Upload Limit`, `Active Torrent Limit`), `Others` (`Default Download Folder`, `Incoming Port`, `Try to silence ads` *(anti-pattern)*), `Video` (`Play video while in background`, `Resume music queue after video`).

### C. uTorrent Android (`11-43-31`, `11-43-37`, `11-44-00`)
- Identical codebase/layout to BitTorrent with green brand tint:
  - Top banner ads, `All / In Progress / Completed` tabs, `All(0)` count, empty-state box + `Start Downloading`.
  - Bottom nav: `Torrents`, `Media`, `Games`, `Remote`.
  - **Search Bar (`11-44-00`):** Typing redirects to `"Results are shown in a web browser"` *(poor UX anti-pattern — never leave users stranded outside the app)*.

### D. Flud Play Store Showcase (`112958`, `113012`)
Widely loved Android torrent UI — **best torrent list & details ergonomics**:
- **Main Screen (Light & Dark):**
  - Clean header: drop icon + app name, search, sort/filter icon, overflow.
  - Top tabs: **`ALL` | `QUEUED` | `FINISHED`**.
  - **Dense, scannable torrent rows:** **Circular Play/Pause state button** on the left (filled teal/blue when paused, outlined pause ring when active), bold title, colored status line (`Downloading · 64% · 4m 28s · 48/144`, `Seeding · 100% · 9/27`), `size/total · speed`, and **thin integrated progress bar** underneath.
  - **Extended FAB (`+ Add torrent`)** anchored bottom-right.
- **Details Screen (`ubuntu-26.04-desktop-amd64.iso`):**
  - Top bar: back, filename, pause, refresh/force-check, overflow.
  - Horizontal scrollable tabs: **`DETAILS` | `STATUS` | `FILES` | `TRACKERS` | `PEERS` | `PIECES`**.
  - **Status Tab:** Pill state badge (`Downloading`), big right-aligned percentage (`67.9%`), prominent progress bar, inline speed/ETA summary (`12.6 MB/s ↓ · 1.4 MB/s ↑ · 2m 58s left`), **2-column metric grid** (`DOWNLOADED / UPLOADED`, `LEECHERS / SEEDERS`, `SHARE RATIO / AVAILABILITY`, `ACTIVE TIME / SEEDING TIME`, `PIECES`).
  - **Pieces Tab:** Visual **Piece Map Grid** (filled cyan squares for completed pieces vs empty white/dark squares for missing pieces) with `1,055/1,550` and `PIECE SIZE 4.0 MB`.
  - **Files Tab (`113012`):** Search bar, **`Select all` / `Select none`** actions, per-file **checkboxes**, file-type icons, per-file progress bars, sizes, and priority tags (`High priority`, `Normal priority`, `Finished`).
  - **Adaptive Tablet Layout (`113012`):** Automatic **two-pane master–detail** (torrent list on left, full details pane on right).

### E. LibreTorrent (`org.proninyaroslav.libretorrent`, 15 device screenshots)
Textbook **Material You (M3) dark architecture** — **best settings, drawer & zero-clutter feel**:
- **Torrents Home (`11-44-57`):**
  - **Floating M3 Search Pill Top Bar** combining: hamburger drawer icon, `Search` input hint, inline **Pause All**, **Resume All**, and overflow menu (`⋮`) — saves massive vertical space!
  - Calm centered empty state (`No torrents`).
  - Compact square-rounded **FAB (`+`)** bottom-right.
  - **Clean 3-tab Bottom Navigation:** `Torrents`, `RSS`, `Settings`.
- **Stats & Filter Drawer (`11-47-04`, `11-47-07`):**
  - **Live Stats Header:** `Listening port: 51607`, **`DHT nodes: 74`**, total down/up (`2.55 kB · 4 B/s`).
  - **Filters (Toggle Chips):** `Downloading...`, `Downloaded`, `Downloading metadata...`, `Error`.
  - **Sorting Chips + Asc/Desc toggles:** `Date added`, `Name`, `Size`, `Progress`, `ETA`, `Popularity`.
  - **Date Added Chips:** `Today`, `Yesterday`, `Week`, `Month`, `Year`.
  - **Tags Section:** `+` add tag chip + `Without tags` filter.
- **Settings Hub (`11-45-05`) — clean categorized drill-down list:**
  1. `Appearance` (Theme: Light/Dark/System, dynamic colors)
  2. `Behavior` (`11-45-16`, `11-45-21`): `Only unmetered connections`, `Roaming` (pause while roaming), `Auto-start` (on boot), `Default trackers`, **Power management** (`Keep running`, `Keep device awake`, `Only download and upload when charging`, `Battery control` toggle + **custom battery % slider** defaulting to 21%)
  3. `Network` (`11-45-52`, `11-45-59`, `11-46-04`): `Proxy settings`, `I2P`, `Anonymous mode`, `DHT`, `LSD`, `µTP`, `UPnP`, `NAT-PMP`, `Show NAT errors`, `Outgoing connections for seeding`, `Validate HTTPS tracker certs`, `Use random port` + port range (`37000–57010`), `Encryption` (incoming/outgoing: `Prefer`), `IP filtering` (`.dat`/`.p2p`)
  4. `Storage` (`11-46-15`, `11-46-19`): `POSIX Disk I/O`, `Save torrents in...`, **`Watch directory`** (auto-add `.torrent` files + `Delete .torrent file after adding`), **`Move after download`**, `Save .torrent files`
  5. `Limitations` (`11-46-24`): `Auto-manage`, `Max connections` (`200`), `Max connections per torrent` (`40`), `Max upload slots per torrent` (`4`), `Max ↓ speed`, `Max ↑ speed`
  6. `Scheduling` (`11-46-30`): `Start-time` (`9:00 am`), `Shutdown-time` (`9:00 pm`), `Toggle Wi-Fi`, `Only run once`
  7. `RSS` (`11-46-39`): `Auto-refresh channels`, `Keep articles (4 days)`, `Auto-start torrents`, `No duplication`
  8. `Streaming` (`11-46-54`): Signature **M3 pill switch banner** (`Enable streaming`), `Hostname` (`127.0.0.1`), `Port` (`8800`), clear info note explaining HTTP streaming to players/browsers!

---

## 2. What's Good & Top-Notch vs. What to Avoid

### Adopt (Top-Notch Patterns)
| Pattern | Source | Why It Works for ByTorrent |
|---|---|---|
| **Floating M3 Search Pill with inline Pause All / Resume All** | LibreTorrent | Single compact bar handles navigation, search, and bulk control without wasting vertical space. |
| **Calm, airy M3 dark palette + pill navigation indicator** | LibreTorrent | Feels native, modern, zero-clutter, and battery-friendly on OLED phones. |
| **Dense torrent rows with circular Play/Pause button + integrated progress bar** | Flud | Immediately scannable — users control individual downloads with one thumb tap. |
| **Tabbed Torrent Details (`Status · Files · Trackers · Peers · Pieces · Network`)** | Flud (+ ByTorrent twist!) | Keeps every metric organized without scrolling through one giant wall of cards. |
| **Visual Piece Map Grid** | Flud | Makes piece downloading, SHA-1 verification, and streaming head/tail priority **visually unmistakable**! |
| **Selective File Picker with checkboxes + priority tags** | Flud | Essential for large multi-file torrents (especially media + subtitles). |
| **Slide-out Stats + Filter/Sort/Tags Drawer** | LibreTorrent | Shows live DHT nodes, listening port, total throughput, and instant chip filters without cluttering the list. |
| **Categorized Settings Drill-Down List (not one giant scroll page)** | LibreTorrent | Clean, calm, discoverable — scales naturally as policies grow. |
| **Signature M3 Pill Toggle Banner** (e.g., for Streaming & Multi-Network Boost) | LibreTorrent | Gives ByTorrent's flagship features unmistakable visual prominence. |
| **Battery % slider + Charging-only + Roaming + Unmetered-only guards** | LibreTorrent | Directly strengthens ByTorrent's reliability & mobile-data safety story. |
| **Media3 Player with speed chip & floating file bar** | BitTorrent Play Store | Elevates our M6 `StreamServer` into a polished watch-while-downloading experience. |
| **Responsive Tablet Two-Pane Layout** | Flud | Easy future win using fragment containers on wide screens. |

### Strictly Avoid (Anti-Patterns Spotted)
- **Banner ads & fake "silence ads" toggles** (BitTorrent / uTorrent) — destroys trust and visual calm.
- **Unrelated tabs (`Games`, bloatware)** (BitTorrent / uTorrent) — keep navigation laser-focused on downloads, networks, and settings.
- **Redirecting search to an external web browser** (uTorrent) — search should filter the user's own torrents/files locally.
- **One giant single-page card stack** (our first M10 draft!) — too noisy, too much telemetry forced onto Home, hard to scale beyond 1 torrent.

---

## 3. Additional & Later Features (Inspired by References)

### Build in M10 Redesign (High Impact, Uses Existing Core)
- **Multi-torrent home list** backed by Room (`ALL | ACTIVE | COMPLETED` tabs + circular Play/Pause/Resume button + integrated thin bar + `+ Add` FAB opening Magnet / `.torrent` file picker sheet).
- **Floating M3 search pill top bar** (drawer icon + live local filter + Pause All / Resume All).
- **Stats & Filter Drawer:** live DHT nodes, total down/up, **live Wi-Fi + Cellular status pills**, status/sort filter chips.
- **Tabbed Torrent Details screen:**
  - `Overview / Status` (pill badge, big `%`, 2-column metric grid, ETA, ratio, piece count)
  - **`Network`** *(ByTorrent's unique superpower!)* — live Wi-Fi vs Cellular vs Ethernet share bars, EWMA RTT, pipeline depth, policy decision, cellular quota meter, **mode toggle**
  - `Pieces` — **live Piece Map Grid** (verified cyan/emerald, streaming urgent amber, downloading blue, empty dark)
  - `Files` — checkboxes, sizes, priority selector (`Skip / Normal / High / Stream`) + **Preview (Media3)** & **Export to `Downloads/ByTorrent/`**
  - `Trackers` & `Peers` — tracker status + connected peer list (tagged with which radio `Wi-Fi` / `Cellular` owns each peer!)
- **Categorized Settings Drill-Down:**
  - `Multi-Network & Quotas` *(signature screen + **Data-Cost Estimator**)*
  - `Appearance` (Dark / Light / System + dynamic color)
  - `Behavior & Battery` (Unmetered only, Roaming off, Charging only, Battery % threshold slider, Keep running, Boot recovery)
  - `Network & Protocol` (DHT, PEX, UDP trackers, port range, HTTPS cert check, cellular seeding OFF default)
  - `Storage` (download path, free space via `StatFs`, export target)
  - `Streaming` (`127.0.0.1` loopback pill toggle, port, security token info)
  - `Limitations & Scheduling` (speed caps, max connections, upload slots, start/stop times)

### Reserve for M11–M12 & Post-Release
- **Tags / Categories** & Date-added filter chips (`Today / Week / Month / Year`).
- **Watch Directory** (auto-add `.torrent` files dropped into a chosen folder + delete option).
- **Move After Download** (automatically relocate completed files out of incomplete staging).
- **Default Tracker List** editor (auto-append trackers when adding magnet links).
- **RSS Feed Automation** tab (auto-refresh interval, keep articles N days, auto-start, deduplication).
- **Advanced Protocol Toggles** (`µTP`, `LSD`, `UPnP / NAT-PMP`, `IP filtering .dat/.p2p`, `Proxy / I2P`, protocol encryption).
- **Tablet / Foldable Adaptive Two-Pane Layout** (list + details side-by-side).
- **Remote / Web Dashboard & Desktop Companion** (reusing `bytorrent-core`).

---

## 4. Color Theory, Borderless Depth & 26 UX Rules We Will Build By

### 4.1 Why Our First UI Felt "Cut" (And How M3 Fixes It)
Putting a visible `1dp` light border (`strokeColor`) around every card slices a dark screen into rigid rectangles — the eye stops at every fence instead of reading content smoothly.

**The Fix — Tonal Elevation, Zero Card Borders:**
- **No box fences:** Remove `1dp` strokes from all cards (`strokeWidth = 0dp`). Group information using **subtle tonal background steps** and generous whitespace (`16–24dp` rhythm), just like LibreTorrent.
- **Hairline dividers only for lists:** Use ultra-soft `1dp` horizontal dividers (`#1FFFFFFF` / 8% white, `16dp` inset) only between stacked list rows — never around boxes.
- **60 / 30 / 10 Color Theory (OLED Calm):**
  - **60% Base Canvas (`#0D1015`):** Near-black slate (avoids pure `#000000` black smear while keeping high contrast).
  - **30% Tonal Surfaces (`#141922` cards · `#1B222E` floating pills/bars):** +3–5% lightness steps separate regions without harsh borders.
  - **10% Desaturated Semantic Accents (zero eye-burn / halation):** Never put pure neon colors on dark gray.
    - Primary Brand / Progress / FAB / Active Pill: **Soft Periwinkle (`#8AB4F8`)**
    - Wi-Fi Path: **Soft Sage Emerald (`#4ADE80` / `#34D399`)**
    - Cellular Path: **Soft Sky Cyan (`#38BDF8`)**
    - Pause / Stop Destructive: **Muted Rose Coral (`#F87171`)**
    - Warning / Quota: **Muted Amber (`#FBBF24`)**
    - Primary Text: **Warm Off-White (`#EAECEF`, never glaring `#FFFFFF`)** · Secondary (`#9AA4B2`) · Muted (`#667085`).

---

### 4.2 26 Concrete UX & Visual Craft Rules
1. **Kill the fences:** Zero stroked card boxes; depth comes from surface lightness + padding.
2. **One hero focal point per screen:** Never put 4 equal-weight boxed numbers fighting each other.
3. **0.3-second instant recognition:** On launch, the user immediately sees *what is downloading, how fast, and whether Wi-Fi + Cell are helping*.
4. **Soft off-white text (`#EAECEF`):** Eliminates dark-mode glare/halation vs `#FFFFFF`.
5. **Desaturated accents:** Bright neon saturated greens/blues vibrate on dark surfaces; pastelized accents calm the eye.
6. **Consistent spacing grid (`4 / 8 / 12 / 16 / 24 dp`):** Outer page padding (`16–20dp`), inner card padding (`16dp`), vertical gap (`12dp`).
7. **Full-bleed visual flow:** Lists extend cleanly edge-to-edge or across wide tonal panels without nested boxes inside boxes.
8. **Rounded corners by hierarchy:** Floating search pill (`28dp`), cards (`16–20dp`), chips & buttons (`12–16dp`), thin progress bars (`3–4dp`).
9. **Tabular numerals (`fontFeatureSettings="tnum"`):** Live `Mbps`, `%`, `MB`, and `RTT` digits stay rock-steady instead of shaking horizontally every 250 ms.
10. **Circular state button = single glance status (Flud pattern):** Left circular Play/Pause ring lets thumbs control rows without opening sub-screens.
11. **Dual-path micro-bars instead of long labels:** Tiny Wi-Fi emerald + Cell cyan dot/segment right beside each torrent shows multi-network activity at a glance.
12. **Progressive disclosure:** Hide `info_hash`, peer `ip:port`, and pipeline depth inside Torrent Details tabs — never dump dev telemetry onto Home.
13. **Max 2–3 data lines per list row:** Title (line 1), Progress/Speed/ETA (line 2), thin integrated progress bar (line 3). Anything more clutters.
14. **Floating Top Search Pill (`LibreTorrent` pattern):** Merges Drawer + Local Search + Pause All / Resume All into one cohesive capsule.
15. **Top filter tabs stay tight (`All · Active · Completed`):** Never wrap or scroll vertically on normal phones.
16. **Thumb-zone bottom controls:** Put the 3 BottomNav destinations (`Torrents · Network · Settings`) and bottom-right `+ Add` FAB inside easy one-handed reach.
17. **3 bottom tabs, never 5:** Fewer top-level tabs = wider targets, zero label truncation, clearer mental model.
18. **Live empty states feel inviting, not broken:** Clean icon, 1 short sentence, and 1 action CTA (plus quick **Try Sample Torrent** for first-run testing).
19. **Honest labels ("Pause" vs "Stop"):** Action names match reality (`Pause` keeps `session.resume`; `Delete / Reset` clears it).
20. **Instant button feedback:** Tapping Pause/Resume/Mode flips UI state immediately while Rust flushes asynchronously behind the scenes.
21. **Non-jumping lists:** Keep card order stable while numbers tick (`RecyclerView` / keyed updates, never `removeAllViews()` flashes during downloads).
22. **Touch targets `>= 48dp` everywhere:** Circular play buttons, chips, switches, and drawer toggles must all have generous hit areas.
23. **Scroll clearance above bottom bars:** Always add `80–96dp` bottom padding on scroll lists so the `+ Add` FAB never hides the last row or button.
24. **Category drill-down Settings (`LibreTorrent` pattern):** Top-level Settings has 7 calm rows (`Multi-Network`, `Appearance`, `Behavior & Battery`, `Network & Protocol`, `Storage`, `Streaming`, `About`); zero giant walls of switches.
25. **Consistent icon language:** Clean single-weight vector icons (`Material Symbols` style) replacing legacy Android `ic_menu_*` icons.
26. **Dark theme as cohesive system:** Status bar, navigation bar (`edge-to-edge`), dialogs, bottom sheets, and Media3 player all share the exact `#0D1015 / #141922 / #1B222E` palette with zero white flashes.

---

## 5. Screen-by-Screen Spatial Placement & Instant Recognition Map

### What the User Sees First (Eye-Scan Flow)
- **At 0.3 seconds (Instinct):** Clean dark canvas + **Floating Search Pill** on top + **Torrent List** (or calm empty state) + **Wi-Fi / Cell live badges** + **`+` FAB** in bottom-right thumb corner. User knows *immediately*: *"This is a serious torrent downloader."*
- **At 1.0 second (Understanding):** Left **circular Play/Pause** + `%` + **combined speed** + **emerald Wi-Fi / cyan Cell dots** tell them *how fast* and *which networks* are working.
- **On Tap (Power):** Tapping a torrent opens **Flud-style Tabbed Details** (`Status · Network · Files · Pieces · Peers`); tapping bottom tab **`Network`** opens ByTorrent's flagship multi-path speed monitor; tapping **`Settings`** opens LibreTorrent-style categories.

### Spatial Wireframes (Brief Screen Maps)

#### Screen A — `Tab 1: Torrents` (Primary Launch Screen)
```text
+-----------------------------------------------+
|  [ =   Search torrents...               (:) ] | <- Clean Floating Search Pill (NO Pause/Play icons)
|     All         Active         Completed       | <- Slim M3 TabRow
|  All (1)                        [ || Pause All ]| <- Header strip above list (flips to > Resume All!)
+-----------------------------------------------+
|  (II) Big Buck Bunny              67.9%   ● ● | <- Circular Pause + Title + % + Wi-Fi/Cell dots
|       2.58 / 4.00 MB · 6.84 Mbps · 2s left     |
|       =========================----------      |
|  -------------------------------------------  |
|                                   [ + Add ]   | <- Opens Add Magnet / .torrent / Sample Sheet
+-----------------------------------------------+
|  [Torrents*]  [Files]   [Network]  [Settings] | <- 4 calm M3 BottomNav items
+-----------------------------------------------+
```

#### Screen B — `Tab 2: Files` (Dedicated File Browser & Instant Media Preview)
- Replaces the cramped "Preview Video" button buried inside Details.
- Top search/sort bar + **File-Type Filter Chips** moved cleanly out of the sidebar (`All · Video · Audio · Docs · Other`) + sort pill (`Recent / Name / Size`).
- Lists all downloaded files across active & completed torrents with file icon, parent torrent, size, and `Export` icon.
- **Play-on-Tap:** Tapping any video/audio file immediately opens fullscreen Media3 ExoPlayer (`PlayerActivity`) — even **while downloading** via our M6 `127.0.0.1` HTTP Range `StreamServer`!

#### Screen C — `Slide-Out Sidebar Drawer` (Navigation + Quick Health — No File Filters!)
```text
+----------------------------------+
|  ByTorrent                       |
|  ● Wi-Fi Active  ● Cell Ready    | <- Live dual-radio health badges
|  ↓ 6.84 Mbps · DHT · Port 6881   |
|----------------------------------|
|  >  Torrents                     | <- Quick section navigation
|  >  Files & Media                |
|  >  Network Telemetry            |
|  >  Add Magnet / .torrent        |
|  >  Settings                     |
|----------------------------------|
|  Multi-Network Mode              | <- Quick 1-tap policy shortcut
|  [Wi-Fi]  [Combined*]  [Cell]    |
+----------------------------------+
```

#### Screen D — `Tab 3: Network` (Pure Live Multi-Network Telemetry — No Testing-Phase Controls!)
- **Removed:** Mode & Quota testing boxes (those live properly inside **Settings -> Multi-Network & Limits**).
- **What stays on Screen D (pure, transparent real-time telemetry):**
  - **Hero Combined Measured Throughput** (`Mbps ↓` + `Mbps ↑`) + stacked dual-color bar (Wi-Fi emerald vs Cellular cyan).
  - **Per-Interface Live Cards (Wi-Fi · Cellular · Ethernet):** Link status (`Active / Standby / Offline`), measured speed, session MB, share %, EWMA RTT, stability %, pipeline depth, and active peer `ip:port`.
  - **Live Engine Allocation & Failover Feed:** Clean concise timeline showing why the scheduler shifted blocks (`Wi-Fi RTT 410ms -> Pipe 6`, `Cell resumed #294...`, `Quota 80% warning`).

#### Screen E — `Tab 4: Settings` (Full Drill-Down Settings Hub — Real Screens, Not Tiny Dialogs)

##### Complete Audit of Every Setting Across All Reference Screenshots
| Group | Reference Setting | Decision | Why / Target Milestone |
|---|---|---|---|
| **Appearance** | Theme (`Light / Dark / System`), Dynamic Color | **Keep (M10)** | Calm Obsidian Dark default + System/Light switch |
| **Multi-Network (ByTorrent)** | Mode (`Wi-Fi Only / Combined / Cellular Only`), Cellular Daily Quota, Cellular Speed Cap, **Cellular Seeding OFF default**, **Data-Cost Estimator** | **Keep (M10)** | Core ByTorrent multi-network identity |
| **Behavior & Battery** | Unmetered only, Roaming pause, **Auto-start on boot**, **Keep running**, Keep screen/CPU awake, **Only when charging**, **Pause below Battery % slider (`21%`)**, Default trackers | **Keep (M10)** | Essential mobile reliability & battery safety |
| **Network & Protocol** | **DHT toggle**, **PEX toggle**, **UDP trackers**, Listen port / Random range (`37000–57010`), Validate HTTPS certs, Encryption (`Prefer / Require / Off`), Outgoing seeding | **Keep (M10)** | Core protocol toggles; wire directly to engine |
| **Network (Later)** | `µTP`, `LSD`, `UPnP / NAT-PMP`, `Proxy / I2P`, `IP Filter (.dat/.p2p)` | **Reserve (M11–M12)** | Protocol features planned later in roadmap |
| **Storage** | Download directory path, Free space indicator (`StatFs`), Export to `Downloads/ByTorrent/` | **Keep (M10)** | Real on-device storage + scoped export |
| **Storage (Later)** | POSIX Disk I/O, Watch `.torrent` directory, Move after download, Save `.torrent` copy | **Reserve (M11–M12)** | Power-user folder automation |
| **Limits & Scheduling** | Max download/upload speed, Max connections (`200`), Max upload slots (`4`), **Start time / Stop time overnight schedule** | **Keep (M10)** | Prevents background thermal & bandwidth starvation |
| **Streaming** | **Enable `127.0.0.1` HTTP streaming**, Port (`8800` / ephemeral), Background audio | **Keep (M10)** | Drives play-while-downloading Media3 |
| **RSS / Media Bloat** | Ad-silencing toggle, Games tab, Browser search redirect, RSS channels | **Reject / Defer** | Reject ads/bloat; RSS cleanly reserved post-M10 |

Opening **Settings** opens real, scrollable **`SettingsCategoryActivity`** sub-screens matching LibreTorrent's clean layout (switches, sliders, numeric rows, M3 pill toggle banner on Streaming!).

---

## 6. Full Real Magnet Engine & Intent Architecture

### Real Browser Magnet Link Handling (`magnet:` + `.torrent`)
- Register `<intent-filter>` on `MainActivity` for:
  - `ACTION_VIEW` (`DEFAULT`, `BROWSABLE`) with `android:scheme="magnet"` so **ByTorrent** appears directly beside uTorrent, LibreTorrent, BitTorrent, and Flud in Android's `Open with` chooser!
  - `.torrent` MIME (`application/x-bittorrent`) and `.torrent` file extensions.
- Clicking a magnet link in any browser launches `AddTorrentBottomSheet` pre-filled with the clicked `magnet:?` URI — showing parsed name/hash + live **Cellular Data-Cost Estimate** + one-tap **`Download Full Torrent`**.

### Real End-to-End Magnet Pipeline in Rust (`bytorrent-android` + `bytorrent-core`)
1. `MagnetLink::parse(uri)` extracts `info_hash`, `display_name`, HTTP/UDP trackers, and `x.pe` hints.
2. **Metadata Resolution:** If `metadata.torrent` is not cached locally yet, bound workers announce via **HTTP + BEP-15 UDP (both Wi-Fi & Cellular NDK-bound!) + BEP-5 DHT**, connect to peers over bound TCP, complete **BEP-9 `ut_metadata`**, **verify SHA-1 == `info_hash`**, save `metadata.torrent` atomically, and update Room with the real `name`, `totalBytes`, `pieceCount`, and file list!
3. **Full Multi-Network Download (No 4 MB / 16-piece cap!):** Downloads **every piece** (`0..piece_count`) across Wi-Fi + Cellular with `AdaptiveScheduler`, SHA-1 checks every piece, writes multi-file data via `DiskStorage`, and checkpoints `session.resume`.
4. **Live `StreamServer` (`127.0.0.1` HTTP Range `206`):** Exposes any playable video file inside the torrent over a tokenized loopback URL so **tapping a downloading video in `Files` starts Media3 playback right away while pieces stream in!**

---

## 7. Layer Contracts & Implementation Sequence

```mermaid
flowchart LR
    subgraph UI["Presentation (Java 11 · M3 Obsidian · 4-Tab Shell)"]
        TOR["Torrents Tab (+ Pause/Resume All strip + FAB)"]
        FIL["Files Tab (Type Filter Chips + Tap-to-Play Media3 + Export)"]
        NET["Network Telemetry Tab (Pure Live Link Stats + Event Feed)"]
        SET["Settings Hub -> SettingsCategoryActivity Sub-Screens"]
        DET["TorrentDetailsActivity (Status · Network · Files · Pieces · Peers)"]
    end

    subgraph Platform["Android Services & Persistence"]
        SVC["DownloadService (FGS dataSync + onTimeout + M6 StreamServer URL)"]
        BOOT["BootReceiver"]
        NM["NetworkMonitor"]
        ROOM["Room 2.8.5 + AppSettings"]
    end

    subgraph Native["bytorrent-android (JNI + NDK multinetwork.h)"]
        JNI["startRealDownload (magnet OR .torrent) · togglePause · reset · streamUrl · snapshotJson"]
    end

    TOR & FIL & NET & SET & DET --> SVC & ROOM
    SVC --> NM & JNI
    FIL & DET -->|"Media3 ExoPlayer (local or 127.0.0.1 stream)"| SVC
```


