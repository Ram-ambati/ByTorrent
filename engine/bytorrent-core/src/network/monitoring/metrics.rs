// Engine-measured per-network telemetry (NEVER OS bandwidth estimates!).
//
// Tracks for each logical `NetworkId`:
//   - Sliding-window download/upload throughput (bytes/sec over 5 s)
//   - EWMA smoothed RTT (milliseconds)
//   - Total cumulative bytes transferred (feeds cellular quotas & resume checkpoints)
//   - Active peer count, consecutive failures, stalled blocks, and stability score

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use crate::network::transport::{NetworkId, NetworkKind};

/// Width of the sliding throughput measurement window.
pub const RATE_WINDOW: Duration = Duration::from_secs(5);

/// Compact, copyable snapshot ready for the Network Monitor UI / JNI bridge.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NetworkSnapshot {
    pub id: NetworkId,
    pub kind: NetworkKind,
    pub available: bool,
    pub metered: bool,
    pub active_peers: u32,
    pub download_bps: u64,
    pub upload_bps: u64,
    pub total_bytes_down: u64,
    pub total_bytes_up: u64,
    pub smoothed_rtt_ms: Option<f64>,
    pub consecutive_failures: u32,
    pub stalled_blocks: u64,
    pub stability: f64,
}

#[derive(Clone, Debug)]
struct RateWindow {
    samples: VecDeque<(Instant, u64)>,
}

impl RateWindow {
    fn new() -> Self {
        Self {
            samples: VecDeque::new(),
        }
    }

    fn record(&mut self, now: Instant, bytes: u64) {
        self.prune(now);
        if bytes > 0 {
            self.samples.push_back((now, bytes));
        }
    }

    fn bytes_per_sec(&mut self, now: Instant) -> u64 {
        self.prune(now);
        let sum: u64 = self.samples.iter().map(|&(_, b)| b).sum();
        let secs = RATE_WINDOW.as_secs_f64();
        (sum as f64 / secs).round() as u64
    }

    fn prune(&mut self, now: Instant) {
        while let Some(&(ts, _)) = self.samples.front() {
            if now.saturating_duration_since(ts) > RATE_WINDOW {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }
}

/// Live metrics state for a single network path.
#[derive(Clone, Debug)]
pub struct NetworkMetrics {
    pub kind: NetworkKind,
    pub available: bool,
    pub metered: bool,
    pub active_peers: u32,
    pub total_bytes_down: u64,
    pub total_bytes_up: u64,
    pub smoothed_rtt_ms: Option<f64>,
    pub consecutive_failures: u32,
    pub stalled_blocks: u64,
    down_window: RateWindow,
    up_window: RateWindow,
}

impl NetworkMetrics {
    pub fn new(kind: NetworkKind, metered: bool) -> Self {
        Self {
            kind,
            available: true,
            metered,
            active_peers: 0,
            total_bytes_down: 0,
            total_bytes_up: 0,
            smoothed_rtt_ms: None,
            consecutive_failures: 0,
            stalled_blocks: 0,
            down_window: RateWindow::new(),
            up_window: RateWindow::new(),
        }
    }

    pub fn record_download(&mut self, now: Instant, bytes: u64) {
        self.total_bytes_down = self.total_bytes_down.saturating_add(bytes);
        self.down_window.record(now, bytes);
        if bytes > 0 {
            self.consecutive_failures = 0;
        }
    }

    pub fn record_upload(&mut self, now: Instant, bytes: u64) {
        self.total_bytes_up = self.total_bytes_up.saturating_add(bytes);
        self.up_window.record(now, bytes);
    }

    /// TCP-style exponential moving average for RTT (`0.8 * old + 0.2 * sample`).
    pub fn record_rtt_ms(&mut self, sample_ms: f64) {
        if sample_ms < 0.0 || !sample_ms.is_finite() {
            return;
        }
        self.smoothed_rtt_ms = Some(match self.smoothed_rtt_ms {
            Some(prev) => prev * 0.8 + sample_ms * 0.2,
            None => sample_ms,
        });
    }

    pub fn record_failure(&mut self) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
    }

    pub fn record_stall(&mut self) {
        self.stalled_blocks = self.stalled_blocks.saturating_add(1);
    }

    /// Stability score in `[0.1, 1.0]` — drops smoothly as consecutive failures grow.
    pub fn stability(&self) -> f64 {
        let penalty = (self.consecutive_failures as f64) * 0.15;
        (1.0 - penalty).max(0.1)
    }

    pub fn snapshot(&mut self, id: NetworkId, now: Instant) -> NetworkSnapshot {
        NetworkSnapshot {
            id,
            kind: self.kind,
            available: self.available,
            metered: self.metered,
            active_peers: self.active_peers,
            download_bps: self.down_window.bytes_per_sec(now),
            upload_bps: self.up_window.bytes_per_sec(now),
            total_bytes_down: self.total_bytes_down,
            total_bytes_up: self.total_bytes_up,
            smoothed_rtt_ms: self.smoothed_rtt_ms,
            consecutive_failures: self.consecutive_failures,
            stalled_blocks: self.stalled_blocks,
            stability: self.stability(),
        }
    }
}

/// Registry holding live metrics for all registered network paths.
#[derive(Default, Debug)]
pub struct NetworkMetricsRegistry {
    entries: BTreeMap<u64, NetworkMetrics>,
}

impl NetworkMetricsRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, id: NetworkId, kind: NetworkKind, metered: bool) {
        self.entries
            .entry(id.0)
            .and_modify(|m| {
                m.kind = kind;
                m.metered = metered;
                m.available = true;
                m.consecutive_failures = 0;
            })
            .or_insert_with(|| NetworkMetrics::new(kind, metered));
    }

    pub fn mark_lost(&mut self, id: NetworkId) {
        if let Some(m) = self.entries.get_mut(&id.0) {
            m.available = false;
            m.active_peers = 0;
        }
    }

    pub fn get(&self, id: NetworkId) -> Option<&NetworkMetrics> {
        self.entries.get(&id.0)
    }

    pub fn get_mut(&mut self, id: NetworkId) -> Option<&mut NetworkMetrics> {
        self.entries.get_mut(&id.0)
    }

    pub fn total_metered_bytes(&self) -> u64 {
        self.entries
            .values()
            .filter(|m| m.metered)
            .map(|m| m.total_bytes_down.saturating_add(m.total_bytes_up))
            .sum()
    }

    pub fn has_available_unmetered(&self) -> bool {
        self.entries.values().any(|m| m.available && !m.metered)
    }

    pub fn snapshots(&mut self, now: Instant) -> Vec<NetworkSnapshot> {
        self.entries
            .iter_mut()
            .map(|(&raw_id, m)| m.snapshot(NetworkId(raw_id), now))
            .collect()
    }

    pub fn combined_download_bps(&mut self, now: Instant) -> u64 {
        self.entries
            .values_mut()
            .filter(|m| m.available)
            .map(|m| m.down_window.bytes_per_sec(now))
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_sliding_window_rate_and_ewma_rtt() {
        let mut reg = NetworkMetricsRegistry::new();
        let wifi = NetworkId(1);
        let cell = NetworkId(2);
        reg.register(wifi, NetworkKind::Wifi, false);
        reg.register(cell, NetworkKind::Cellular, true);

        let t0 = Instant::now();
        reg.get_mut(wifi).unwrap().record_download(t0, 500_000);
        reg.get_mut(cell).unwrap().record_download(t0, 100_000);
        reg.get_mut(wifi).unwrap().record_rtt_ms(100.0);
        reg.get_mut(wifi).unwrap().record_rtt_ms(200.0);

        // Over a 5s window: wifi = 100 KB/s, cell = 20 KB/s, combined = 120 KB/s.
        assert_eq!(reg.combined_download_bps(t0), 120_000);
        assert_eq!(reg.total_metered_bytes(), 100_000);
        assert!(reg.has_available_unmetered());
        let rtt = reg.get(wifi).unwrap().smoothed_rtt_ms.unwrap();
        assert!((rtt - 120.0).abs() < 0.01); // 0.8*100 + 0.2*200 = 120

        // After window expires, measured rate drops cleanly to 0 while totals remain.
        let t_later = t0 + RATE_WINDOW + Duration::from_secs(1);
        assert_eq!(reg.combined_download_bps(t_later), 0);
        assert_eq!(reg.get(wifi).unwrap().total_bytes_down, 500_000);
    }

    #[test]
    fn stability_drops_on_failures_and_recovers_on_data() {
        let mut m = NetworkMetrics::new(NetworkKind::Cellular, true);
        let t0 = Instant::now();
        assert_eq!(m.stability(), 1.0);
        m.record_failure();
        m.record_failure();
        assert!((m.stability() - 0.7).abs() < 0.001);
        m.record_download(t0, 16_384);
        assert_eq!(m.stability(), 1.0);
    }
}
