# `storage` — App Persistence, Policies & File Export

Stores **app-owned metadata, user preferences, and completed file export helpers** using **SQLite via Room** (Java annotation processor).

## Planned Responsibilities (M9–M10)
- **Room Database (SQLite)** — Torrent catalog/display metadata, queue order, completed/seeding history, and versioned schema migrations.
- **User Policies & Preferences** — Network mode (`Wi-Fi only`, `Cellular only`, `Preferred`, `Combined`), daily cellular quotas, speed caps, schedules, battery/thermal rules, and seeding limits.
- **Storage & Export Helpers** — Resolves active download paths in app-specific external storage (`getExternalFilesDir`) for fast random-access Rust writes, checks available disk space, and exports completed files to user-chosen shared storage (`MediaStore` / SAF).

## Why Split Storage Between Java and Rust?
To avoid two conflicting sources of truth:
- **Java (`storage/`):** UI display records, queue order, user policies, and export history.
- **Rust (`bytorrent-core/src/torrent/resume/`):** Authoritative piece completion bitmap, cumulative per-network byte counters, and atomic write-then-rename resume checkpoints.

## Engineering Rules
- Never ask Rust to do random-access writes directly to SAF (`content://`) URIs during active downloads—write to `getExternalFilesDir` first, export after completion.
- Plan every Room schema change with an explicit migration (no destructive migrations in production).

**Status:** Scaffolded — active implementation begins in **M9**.  
**Docs:** [Architecture](../../../../../../../docs/architecture.md)
