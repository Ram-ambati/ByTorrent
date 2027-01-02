// Adaptive multi-network 16 KiB block scheduler.
//
// Sits between `NetworkMetricsRegistry` + `NetworkPolicy` and the shared `PieceScheduler`:
//   - Computes BDP-aware pipeline depth per network from REAL measured throughput & RTT
//     (faster/healthier links automatically receive more concurrent blocks).
//   - Tracks exactly which network owns every in-flight block lease.
//   - On network loss (`on_network_lost`), surgically frees ONLY that network's blocks so
//     surviving networks continue without stalling.
//   - Reaps stalled block leases (`reap_stalled_leases`) so healthy links steal slow work.
//   - Enforces policies & hard cellular quotas BELOW the scheduler.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::network::monitoring::metrics::{NetworkMetricsRegistry, NetworkSnapshot};
use crate::network::policies::rules::{NetworkPolicy, PolicyDecision};
use crate::network::transport::{NetworkId, NetworkKind};
use crate::torrent::pieces::tracker::{Bitfield, BlockSpec};
use crate::torrent::protocol::wire::STANDARD_BLOCK_LEN;
use crate::torrent::scheduler::policy::PieceScheduler;

pub const MIN_PIPELINE_DEPTH: usize = 2;
pub const MAX_PIPELINE_DEPTH: usize = 32;
const DEFAULT_RTT_MS: f64 = 150.0;

#[derive(Copy, Clone, Debug)]
struct LeaseInfo {
    network: NetworkId,
    requested_at: Instant,
}

/// Summary row for the Network Monitor UI / CLI dashboard.
#[derive(Clone, Debug, PartialEq)]
pub struct NetworkScheduleReport {
    pub snapshot: NetworkSnapshot,
    pub share_pct: f64,
    pub target_pipeline: usize,
    pub in_flight: usize,
    pub decision: PolicyDecision,
}

/// Coordinates block requests across Wi-Fi, Cellular, Ethernet (or mock links).
pub struct AdaptiveScheduler {
    pub metrics: NetworkMetricsRegistry,
    pub policy: NetworkPolicy,
    active_leases: HashMap<BlockSpec, LeaseInfo>,
}

impl AdaptiveScheduler {
    pub fn new(policy: NetworkPolicy) -> Self {
        Self {
            metrics: NetworkMetricsRegistry::new(),
            policy,
            active_leases: HashMap::new(),
        }
    }

    pub fn register_network(&mut self, id: NetworkId, kind: NetworkKind, metered: bool) {
        self.metrics.register(id, kind, metered);
    }

    /// Computes how many concurrent 16 KiB blocks `net_id` should keep in flight
    /// using Bandwidth-Delay Product (`throughput * RTT`), scaled by stability.
    pub fn target_pipeline_depth(&mut self, id: NetworkId, now: Instant) -> usize {
        let Some(m) = self.metrics.get_mut(id) else {
            return MIN_PIPELINE_DEPTH;
        };
        let snap = m.snapshot(id, now);
        if !snap.available {
            return 0;
        }
        let rtt_secs = snap.smoothed_rtt_ms.unwrap_or(DEFAULT_RTT_MS).max(10.0) / 1000.0;
        let bdp_bytes = (snap.download_bps as f64) * rtt_secs;
        let raw_blocks = (bdp_bytes / STANDARD_BLOCK_LEN as f64).ceil() as usize;
        let scaled = ((raw_blocks as f64) * snap.stability).round() as usize;
        scaled.clamp(MIN_PIPELINE_DEPTH, MAX_PIPELINE_DEPTH)
    }

    /// Counts currently in-flight block leases assigned to `id`.
    pub fn in_flight_for(&self, id: NetworkId) -> usize {
        self.active_leases
            .values()
            .filter(|l| l.network == id)
            .count()
    }

    /// Evaluates policy, quota, speed cap, and adaptive pipeline depth before leasing a block.
    pub fn next_block_for_network(
        &mut self,
        id: NetworkId,
        peer_bitfield: &Bitfield,
        pieces: &mut PieceScheduler,
        now: Instant,
    ) -> Result<Option<BlockSpec>, &'static str> {
        let has_unmetered = self.metrics.has_available_unmetered();
        let used_metered = self.metrics.total_metered_bytes();

        let (kind, available, metered, measured_bps) = {
            let m = self
                .metrics
                .get_mut(id)
                .ok_or("Unknown network")?;
            let snap = m.snapshot(id, now);
            (snap.kind, snap.available, snap.metered, snap.download_bps)
        };

        if let PolicyDecision::Deny(reason) =
            self.policy
                .evaluate_download(kind, available, metered, has_unmetered, used_metered)
        {
            return Err(reason);
        }

        if !self.policy.within_speed_cap(kind, metered, measured_bps) {
            return Ok(None); // Smooth backoff until measured rate drops below cap.
        }

        let target = self.target_pipeline_depth(id, now);
        if self.in_flight_for(id) >= target {
            return Ok(None);
        }

        let Some(block) = pieces.pick_next_block(peer_bitfield, now) else {
            return Ok(None);
        };
        self.active_leases.insert(
            block,
            LeaseInfo {
                network: id,
                requested_at: now,
            },
        );
        Ok(Some(block))
    }

    /// Records a received block's real measured bytes and RTT, and clears its lease.
    /// Returns `Ok(Some(full_piece_bytes))` when all blocks of the piece are complete.
    pub fn on_block_received(
        &mut self,
        id: NetworkId,
        piece_index: usize,
        begin: u32,
        data: &[u8],
        pieces: &mut PieceScheduler,
        now: Instant,
    ) -> Result<Option<Vec<u8>>, &'static str> {
        let spec = BlockSpec {
            piece_index,
            begin,
            length: data.len() as u32,
        };
        let rtt_ms = self
            .active_leases
            .remove(&spec)
            .map(|lease| now.saturating_duration_since(lease.requested_at).as_secs_f64() * 1000.0);

        if let Some(m) = self.metrics.get_mut(id) {
            m.record_download(now, data.len() as u64);
            if let Some(rtt) = rtt_ms {
                m.record_rtt_ms(rtt);
            }
        }

        pieces.record_block(piece_index, begin, data)
    }

    /// Handles a failed SHA-1 piece: clears ALL active leases belonging to `piece_index`,
    /// records a failure on networks with in-flight leases for it, and resets the piece
    /// so healthy peers can retry it cleanly without orphaned leases.
    pub fn on_piece_failed(&mut self, piece_index: usize, pieces: &mut PieceScheduler) -> usize {
        let to_clear: Vec<(BlockSpec, NetworkId)> = self
            .active_leases
            .iter()
            .filter(|(spec, _)| spec.piece_index == piece_index)
            .map(|(spec, lease)| (*spec, lease.network))
            .collect();

        for (spec, net_id) in &to_clear {
            self.active_leases.remove(spec);
            if let Some(m) = self.metrics.get_mut(*net_id) {
                m.record_failure();
            }
        }
        pieces.mark_piece_failed(piece_index);
        to_clear.len()
    }

    /// Releases specific in-flight block leases (e.g., when one peer closes while
    /// sibling peers on the same network remain active).
    pub fn release_blocks(&mut self, blocks: &[BlockSpec], pieces: &mut PieceScheduler) -> usize {
        let mut released = 0;
        for spec in blocks {
            if self.active_leases.remove(spec).is_some()
                && pieces.release_block(spec.piece_index, spec.begin)
            {
                released += 1;
            }
        }
        released
    }

    /// Handles a lost network cleanly: marks it unavailable and releases ONLY its
    /// unfinished block leases so surviving networks pick them up immediately.
    pub fn on_network_lost(&mut self, id: NetworkId, pieces: &mut PieceScheduler) -> usize {
        self.metrics.mark_lost(id);
        let to_release: Vec<BlockSpec> = self
            .active_leases
            .iter()
            .filter(|(_, lease)| lease.network == id)
            .map(|(spec, _)| *spec)
            .collect();

        let mut released = 0;
        for spec in to_release {
            self.active_leases.remove(&spec);
            if pieces.release_block(spec.piece_index, spec.begin) {
                released += 1;
            }
        }
        released
    }

    /// Releases stalled block leases older than `max_age` so healthy networks can steal them.
    pub fn reap_stalled_leases(
        &mut self,
        now: Instant,
        max_age: Duration,
        pieces: &mut PieceScheduler,
    ) -> usize {
        let stalled: Vec<(BlockSpec, NetworkId)> = self
            .active_leases
            .iter()
            .filter(|(_, lease)| now.saturating_duration_since(lease.requested_at) >= max_age)
            .map(|(spec, lease)| (*spec, lease.network))
            .collect();

        let mut released = 0;
        for (spec, net_id) in stalled {
            self.active_leases.remove(&spec);
            if let Some(m) = self.metrics.get_mut(net_id) {
                m.record_stall();
                m.record_failure();
            }
            if pieces.release_block(spec.piece_index, spec.begin) {
                released += 1;
            }
        }
        released
    }

    /// Produces a complete transparent snapshot for the Network Monitor UI or CLI logs.
    pub fn report(&mut self, now: Instant) -> Vec<NetworkScheduleReport> {
        let has_unmetered = self.metrics.has_available_unmetered();
        let used_metered = self.metrics.total_metered_bytes();
        let snaps = self.metrics.snapshots(now);
        let combined: u64 = snaps
            .iter()
            .filter(|s| s.available)
            .map(|s| s.download_bps)
            .sum();

        snaps
            .into_iter()
            .map(|snap| {
                let share_pct = if combined == 0 || !snap.available {
                    0.0
                } else {
                    (snap.download_bps as f64 / combined as f64) * 100.0
                };
                let decision = self.policy.evaluate_download(
                    snap.kind,
                    snap.available,
                    snap.metered,
                    has_unmetered,
                    used_metered,
                );
                let target_pipeline = self.target_pipeline_depth(snap.id, now);
                let in_flight = self.in_flight_for(snap.id);
                NetworkScheduleReport {
                    snapshot: snap,
                    share_pct,
                    target_pipeline,
                    in_flight,
                    decision,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_bf(n: usize) -> Bitfield {
        let mut bf = Bitfield::empty(n);
        for i in 0..n {
            bf.set(i, true);
        }
        bf
    }

    #[test]
    fn bdp_scales_pipeline_with_speed_and_handles_failover() {
        let mut sched = AdaptiveScheduler::new(NetworkPolicy::default());
        let wifi = NetworkId(1);
        let cell = NetworkId(2);
        sched.register_network(wifi, NetworkKind::Wifi, false);
        sched.register_network(cell, NetworkKind::Cellular, true);

        let t0 = Instant::now();
        // Simulate Wi-Fi at ~4 MB/s (20 MB in 5 s), 100 ms RTT -> ~25 blocks!
        sched.metrics.get_mut(wifi).unwrap().record_download(t0, 20_000_000);
        sched.metrics.get_mut(wifi).unwrap().record_rtt_ms(100.0);
        // Simulate Cellular at ~200 KB/s (1 MB in 5 s), 150 ms RTT -> MIN_PIPELINE_DEPTH (2)!
        sched.metrics.get_mut(cell).unwrap().record_download(t0, 1_000_000);
        sched.metrics.get_mut(cell).unwrap().record_rtt_ms(150.0);

        let wifi_depth = sched.target_pipeline_depth(wifi, t0);
        let cell_depth = sched.target_pipeline_depth(cell, t0);
        assert!(wifi_depth >= 20, "expected large Wi-Fi pipeline, got {wifi_depth}");
        assert_eq!(cell_depth, MIN_PIPELINE_DEPTH);

        // Lease one block on Wi-Fi, one on Cellular — same shared PieceScheduler!
        let mut pieces = PieceScheduler::new(2, 65_536, 131_072);
        let bf = full_bf(2);
        let b_wifi = sched.next_block_for_network(wifi, &bf, &mut pieces, t0).unwrap().unwrap();
        let b_cell = sched.next_block_for_network(cell, &bf, &mut pieces, t0).unwrap().unwrap();
        assert_ne!(b_wifi, b_cell);
        assert_eq!(b_wifi.piece_index, 0);
        assert_eq!(b_cell.piece_index, 0); // Same piece cooperatively split!

        // Wi-Fi dies mid-transfer -> ONLY Wi-Fi's block is released for Cellular to finish!
        let released = sched.on_network_lost(wifi, &mut pieces);
        assert_eq!(released, 1);
        assert_eq!(sched.in_flight_for(wifi), 0);
        assert_eq!(sched.in_flight_for(cell), 1);

        // Cellular immediately steals Wi-Fi's dropped block!
        let stolen = sched.next_block_for_network(cell, &bf, &mut pieces, t0).unwrap().unwrap();
        assert_eq!(stolen, b_wifi);
    }

    #[test]
    fn reaps_stalled_leases_and_stops_cellular_at_quota() {
        let policy = NetworkPolicy {
            cellular_quota_bytes: Some(16_384),
            ..Default::default()
        };
        let mut sched = AdaptiveScheduler::new(policy);
        let wifi = NetworkId(1);
        let cell = NetworkId(2);
        sched.register_network(wifi, NetworkKind::Wifi, false);
        sched.register_network(cell, NetworkKind::Cellular, true);

        let mut pieces = PieceScheduler::new(1, 32_768, 32_768);
        let bf = full_bf(1);
        let t0 = Instant::now();

        let b1 = sched.next_block_for_network(cell, &bf, &mut pieces, t0).unwrap().unwrap();
        // Cellular receives 16 KiB -> hits exact hard quota!
        let _ = sched
            .on_block_received(cell, b1.piece_index, b1.begin, &vec![0u8; 16_384], &mut pieces, t0)
            .unwrap();
        assert_eq!(
            sched.next_block_for_network(cell, &bf, &mut pieces, t0),
            Err("Cellular quota exhausted")
        );

        // Wi-Fi is unaffected and leases the next block.
        let b2 = sched.next_block_for_network(wifi, &bf, &mut pieces, t0).unwrap().unwrap();
        assert_ne!(b1, b2);

        // Stall reaping releases Wi-Fi's slow block cleanly.
        let reaped = sched.reap_stalled_leases(t0 + Duration::from_secs(10), Duration::from_secs(5), &mut pieces);
        assert_eq!(reaped, 1);
        assert_eq!(sched.metrics.get(wifi).unwrap().stalled_blocks, 1);
    }

    #[test]
    fn on_piece_failed_clears_orphaned_leases_and_resets_piece() {
        let mut sched = AdaptiveScheduler::new(NetworkPolicy::default());
        let wifi = NetworkId(1);
        let cell = NetworkId(2);
        sched.register_network(wifi, NetworkKind::Wifi, false);
        sched.register_network(cell, NetworkKind::Cellular, true);

        let mut pieces = PieceScheduler::new(1, 32_768, 32_768);
        let bf = full_bf(1);
        let t0 = Instant::now();

        let _b1 = sched.next_block_for_network(wifi, &bf, &mut pieces, t0).unwrap().unwrap();
        let _b2 = sched.next_block_for_network(cell, &bf, &mut pieces, t0).unwrap().unwrap();
        assert_eq!(sched.in_flight_for(wifi), 1);
        assert_eq!(sched.in_flight_for(cell), 1);

        let cleared = sched.on_piece_failed(0, &mut pieces);
        assert_eq!(cleared, 2);
        assert_eq!(sched.in_flight_for(wifi), 0);
        assert_eq!(sched.in_flight_for(cell), 0);

        // Fresh retry immediately succeeds from block 0!
        let retry = sched.next_block_for_network(wifi, &bf, &mut pieces, t0).unwrap().unwrap();
        assert_eq!(retry.piece_index, 0);
        assert_eq!(retry.begin, 0);
    }

    #[test]
    fn release_blocks_frees_only_specified_peer_leases() {
        let mut sched = AdaptiveScheduler::new(NetworkPolicy::default());
        let wifi = NetworkId(1);
        sched.register_network(wifi, NetworkKind::Wifi, false);

        let mut pieces = PieceScheduler::new(1, 32_768, 32_768);
        let bf = full_bf(1);
        let t0 = Instant::now();

        let b1 = sched.next_block_for_network(wifi, &bf, &mut pieces, t0).unwrap().unwrap();
        let b2 = sched.next_block_for_network(wifi, &bf, &mut pieces, t0).unwrap().unwrap();
        assert_eq!(sched.in_flight_for(wifi), 2);

        let released = sched.release_blocks(&[b1], &mut pieces);
        assert_eq!(released, 1);
        assert_eq!(sched.in_flight_for(wifi), 1);

        // Next lease re-issues b1 while b2 stays owned by the surviving peer!
        let reissued = sched.next_block_for_network(wifi, &bf, &mut pieces, t0).unwrap().unwrap();
        assert_eq!(reissued, b1);
        assert_ne!(reissued, b2);
    }
}
