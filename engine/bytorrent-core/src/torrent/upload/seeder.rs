// Upload & seeding manager for ByTorrent (M8).
//
// Responsibilities:
//   - Enforces user seeding policy (`Disabled`, `Limited`, `Unlimited`) and
//     strictly respects cellular safety (`allow_cellular_seeding = false` by default).
//   - Implements BEP-3 tit-for-tat unchoking: up to `MAX_UNCHOKED_SLOTS` (4) regular
//     uploaders ranked by measured download rate + 1 optimistic unchoke slot rotating
//     every 30 seconds.
//   - Provides a deterministic token-bucket `UploadRateLimiter`.
//   - Safely validates and serves `Request { index, begin, length }` blocks from
//     `DiskStorage`, rejecting missing pieces, out-of-bounds slices, or oversize lengths.

use std::collections::HashSet;
use std::io;
use std::time::{Duration, Instant};

use crate::torrent::pieces::tracker::Bitfield;
use crate::torrent::protocol::wire::STANDARD_BLOCK_LEN;
use crate::torrent::storage::disk::DiskStorage;

/// Classic BEP-3 regular unchoke slot count.
pub const MAX_UNCHOKED_SLOTS: usize = 4;

/// How often the optimistic unchoke slot rotates.
pub const OPTIMISTIC_ROTATE_INTERVAL: Duration = Duration::from_secs(30);

/// High-level user seeding preference.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum SeedingMode {
    /// Never upload pieces to peers.
    Disabled,
    /// Upload until `ratio` is reached (if set), capped at `max_upload_bps` (if set).
    Limited {
        max_ratio: Option<f64>,
        max_upload_bps: Option<u64>,
    },
    /// Upload without ratio or speed cap (still respects cellular rule!).
    Unlimited,
}

/// Complete upload/seeding policy evaluated before serving peer block requests.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SeedingPolicy {
    pub mode: SeedingMode,
    /// Defaults to `false` so ByTorrent never silently burns mobile data seeding.
    pub allow_cellular_seeding: bool,
}

impl Default for SeedingPolicy {
    fn default() -> Self {
        Self {
            mode: SeedingMode::Limited {
                max_ratio: Some(1.0),
                max_upload_bps: None,
            },
            allow_cellular_seeding: false,
        }
    }
}

impl SeedingPolicy {
    /// Returns `Ok(())` if uploading on this link is permitted, or `Err(reason)` otherwise.
    pub fn check_allowed(
        &self,
        is_metered: bool,
        uploaded_bytes: u64,
        downloaded_bytes: u64,
    ) -> Result<(), &'static str> {
        if is_metered && !self.allow_cellular_seeding {
            return Err("seeding disabled on metered/cellular network");
        }
        match self.mode {
            SeedingMode::Disabled => Err("seeding disabled by policy"),
            SeedingMode::Unlimited => Ok(()),
            SeedingMode::Limited { max_ratio, .. } => {
                if let Some(limit) = max_ratio {
                    // If nothing has been downloaded yet, allow seeding only if limit > 0.
                    if downloaded_bytes > 0 {
                        let ratio = (uploaded_bytes as f64) / (downloaded_bytes as f64);
                        if ratio >= limit {
                            return Err("share ratio limit reached");
                        }
                    } else if limit <= 0.0 {
                        return Err("share ratio limit reached");
                    }
                }
                Ok(())
            }
        }
    }

    pub fn max_upload_bps(&self) -> Option<u64> {
        match self.mode {
            SeedingMode::Limited { max_upload_bps, .. } => max_upload_bps,
            _ => None,
        }
    }
}

/// Deterministic token-bucket rate limiter for outgoing upload bytes.
#[derive(Clone, Debug)]
pub struct UploadRateLimiter {
    rate_bps: Option<u64>,
    tokens: f64,
    capacity: f64,
    last_refill: Instant,
}

impl UploadRateLimiter {
    pub fn new(rate_bps: Option<u64>, now: Instant) -> Self {
        let cap = rate_bps.map(|r| r.max(STANDARD_BLOCK_LEN as u64) as f64).unwrap_or(0.0);
        Self {
            rate_bps,
            tokens: cap,
            capacity: cap,
            last_refill: now,
        }
    }

    /// Consumes `bytes` tokens if available under the configured upload rate cap.
    pub fn try_consume(&mut self, bytes: u64, now: Instant) -> bool {
        let Some(rate) = self.rate_bps else {
            return true; // Unlimited
        };
        if rate == 0 {
            return false;
        }
        let elapsed = now.saturating_duration_since(self.last_refill).as_secs_f64();
        self.last_refill = now;
        self.tokens = (self.tokens + elapsed * (rate as f64)).min(self.capacity);
        let needed = bytes as f64;
        if self.tokens >= needed {
            self.tokens -= needed;
            true
        } else {
            false
        }
    }
}

/// Per-peer snapshot passed to the tit-for-tat choking selector.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct PeerUploadCandidate {
    pub peer_id: u64,
    pub peer_interested: bool,
    pub download_bps_from_peer: u64,
}

/// Selects which peers should be unchoked: top `max_slots` interested peers by
/// download contribution + 1 rotating optimistic unchoke slot.
pub struct ChokeManager {
    max_slots: usize,
    optimistic_peer: Option<u64>,
    last_rotate: Option<Instant>,
    rotate_cursor: usize,
}

impl ChokeManager {
    pub fn new(max_slots: usize) -> Self {
        Self {
            max_slots,
            optimistic_peer: None,
            last_rotate: None,
            rotate_cursor: 0,
        }
    }

    pub fn select_unchoked(&mut self, candidates: &[PeerUploadCandidate], now: Instant) -> HashSet<u64> {
        let mut interested: Vec<&PeerUploadCandidate> = candidates
            .iter()
            .filter(|c| c.peer_interested)
            .collect();
        // Sort highest uploader-to-us first (tie-break by peer_id for determinism).
        interested.sort_by(|a, b| {
            b.download_bps_from_peer
                .cmp(&a.download_bps_from_peer)
                .then_with(|| a.peer_id.cmp(&b.peer_id))
        });

        let mut unchoked = HashSet::new();
        for c in interested.iter().take(self.max_slots) {
            unchoked.insert(c.peer_id);
        }

        // Remaining interested peers are candidates for the optimistic unchoke slot.
        let waiting: Vec<u64> = interested
            .iter()
            .skip(self.max_slots)
            .map(|c| c.peer_id)
            .collect();

        if waiting.is_empty() {
            self.optimistic_peer = None;
        } else {
            let need_rotate = match (self.optimistic_peer, self.last_rotate) {
                (None, _) => true,
                (Some(id), _) if !waiting.contains(&id) => true,
                (_, None) => true,
                (_, Some(t)) => now.saturating_duration_since(t) >= OPTIMISTIC_ROTATE_INTERVAL,
            };
            if need_rotate {
                let pick = waiting[self.rotate_cursor % waiting.len()];
                self.rotate_cursor = self.rotate_cursor.wrapping_add(1);
                self.optimistic_peer = Some(pick);
                self.last_rotate = Some(now);
            }
            if let Some(opt) = self.optimistic_peer {
                unchoked.insert(opt);
            }
        }
        unchoked
    }
}

/// Validates and reads a single requested block from verified local storage.
pub fn serve_block_request(
    policy: &SeedingPolicy,
    is_metered: bool,
    uploaded_bytes: u64,
    downloaded_bytes: u64,
    bitfield: &Bitfield,
    storage: &mut DiskStorage,
    index: u32,
    begin: u32,
    length: u32,
) -> io::Result<Vec<u8>> {
    policy
        .check_allowed(is_metered, uploaded_bytes, downloaded_bytes)
        .map_err(|msg| io::Error::new(io::ErrorKind::PermissionDenied, msg))?;

    if length == 0 || length > STANDARD_BLOCK_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("block request length {length} outside 1..={STANDARD_BLOCK_LEN}"),
        ));
    }

    let piece_idx = index as usize;
    if !bitfield.has(piece_idx) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("piece {piece_idx} not verified locally"),
        ));
    }

    let piece_bytes = storage.read_piece(piece_idx)?;
    let start = begin as usize;
    let end = start
        .checked_add(length as usize)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "block range overflow"))?;
    if end > piece_bytes.len() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "requested block exceeds piece size",
        ));
    }
    Ok(piece_bytes[start..end].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cellular_seeding_and_ratio_limits_enforced() {
        let policy = SeedingPolicy::default();
        assert!(policy.check_allowed(true, 0, 1024).is_err()); // cellular blocked by default
        assert!(policy.check_allowed(false, 512, 1024).is_ok());
        assert!(policy.check_allowed(false, 1024, 1024).is_err()); // ratio 1.0 reached

        let disabled = SeedingPolicy {
            mode: SeedingMode::Disabled,
            allow_cellular_seeding: true,
        };
        assert!(disabled.check_allowed(false, 0, 1024).is_err());

        let unlimited_cell = SeedingPolicy {
            mode: SeedingMode::Unlimited,
            allow_cellular_seeding: true,
        };
        assert!(unlimited_cell.check_allowed(true, 99999, 100).is_ok());
    }

    #[test]
    fn token_bucket_limits_and_refills() {
        let t0 = Instant::now();
        let mut lim = UploadRateLimiter::new(Some(32_768), t0);
        // Starts filled to 32 KiB capacity.
        assert!(lim.try_consume(16_384, t0));
        assert!(lim.try_consume(16_384, t0));
        assert!(!lim.try_consume(16_384, t0)); // empty

        // After 500 ms at 32 KiB/s, 16 KiB is available again.
        assert!(lim.try_consume(16_384, t0 + Duration::from_millis(500)));
    }

    #[test]
    fn choke_manager_picks_top_uploaders_and_rotates_optimistic() {
        let t0 = Instant::now();
        let mut mgr = ChokeManager::new(2);
        let peers = vec![
            PeerUploadCandidate { peer_id: 1, peer_interested: true, download_bps_from_peer: 100 },
            PeerUploadCandidate { peer_id: 2, peer_interested: true, download_bps_from_peer: 500 },
            PeerUploadCandidate { peer_id: 3, peer_interested: true, download_bps_from_peer: 300 },
            PeerUploadCandidate { peer_id: 4, peer_interested: true, download_bps_from_peer: 50 },
            PeerUploadCandidate { peer_id: 5, peer_interested: false, download_bps_from_peer: 9999 },
        ];

        let s1 = mgr.select_unchoked(&peers, t0);
        assert!(s1.contains(&2) && s1.contains(&3)); // top 2 interested
        assert!(!s1.contains(&5)); // not interested
        assert_eq!(s1.len(), 3); // 2 regular + 1 optimistic
        assert!(s1.contains(&1)); // first waiting peer

        // After 30s, optimistic slot rotates from peer 1 to peer 4.
        let s2 = mgr.select_unchoked(&peers, t0 + OPTIMISTIC_ROTATE_INTERVAL);
        assert!(s2.contains(&2) && s2.contains(&3) && s2.contains(&4));
        assert!(!s2.contains(&1));
    }
}
