# `service` — Background Execution & Orchestration

Manages download execution **outside the Activity lifecycle** so transfers keep running when the user switches apps, locks the screen, or hits OS background limits.

## Planned Responsibilities (M9)
- **Foreground Service & Notifications** — Ongoing transfer notifications (progress, speeds, pause/resume/stop actions).
- **Android 15+ Timeout Safety (`targetSdk = 37`)** — Handles `dataSync` foreground service runtime limits (6 h / 24 h window) by checkpointing engine state cleanly inside `onTimeout(...)` to avoid ANRs/crashes.
- **User-Initiated Data Transfer Jobs** — Evaluates `JobInfo.Builder.setUserInitiated(true)` alongside Foreground Service for long-running transfers.
- **System Coordinator** — Connects `NetworkMonitor` (`network/`), user policies (`storage/`), notifications, and the Rust engine (`engine/`).
- **Recovery Hooks** — Coordinates clean pause/resume on app shutdown, device reboot, low-storage warnings, and thermal/battery-saver transitions.

## Engineering Rules
- Treat pause + checkpoint as a first-class operation that can be invoked at any time by the OS.
- Hold WakeLocks/WifiLocks only while active transfers genuinely require them.
- Never leak `Activity` references into long-lived services; use application context.

## Boundaries
- **Does not belong here:** Screen layouts or click listeners (`ui/`), raw BitTorrent logic (`engine/bytorrent-core/`), or SQL/preference storage details (`storage/`).

**Status:** Scaffolded — active implementation begins in **M9**.  
**Docs:** [Architecture](../../../../../../../docs/architecture.md)
