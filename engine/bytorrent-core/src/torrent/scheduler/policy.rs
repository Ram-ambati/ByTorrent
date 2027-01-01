// Priority-aware piece & 16 KiB block scheduler.
//
// Powers THREE core ByTorrent features from one single shared state:
//   1. Normal downloads   -> Rarest-first selection (healthy swarm speed).
//   2. Selective files    -> Mark unwanted files `Skip`.
//   3. Play while loading -> Head (~2-5%) + Tail (~1-2%, MP4 `moov` atom) +
//                            sliding `Sequential` window with instant seek preemption!
//
// In M7, the multi-network scheduler plugs straight on top of this shared state.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::torrent::pieces::tracker::{Bitfield, BlockSpec, PieceAssembly};

/// Download priority for one piece (ordered lowest -> highest).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum PiecePriority {
    /// Do not download (e.g., deselected file in a multi-file torrent).
    Skip = 0,
    /// Standard BitTorrent rarest-first order.
    Normal = 1,
    /// Sequential read-ahead window ahead of active video playback.
    Sequential = 2,
    /// Immediate bytes needed RIGHT NOW (head, tail `moov` atom, or active seek).
    Urgent = 3,
}

/// Shared piece/block scheduler across all peers and network interfaces.
pub struct PieceScheduler {
    piece_count: usize,
    piece_length: u64,
    total_length: u64,
    completed: Bitfield,
    priorities: Vec<PiecePriority>,
    availability: Vec<u32>,
    in_progress: BTreeMap<usize, PieceAssembly>,
    /// Tracks which piece indices were boosted by the active streaming seek window
    /// so `seek_to_byte` can cleanly demote old window pieces back to `Normal`.
    active_stream_window: Vec<usize>,
}

impl PieceScheduler {
    pub fn new(piece_count: usize, piece_length: u64, total_length: u64) -> Self {
        Self {
            piece_count,
            piece_length,
            total_length,
            completed: Bitfield::empty(piece_count),
            priorities: vec![PiecePriority::Normal; piece_count],
            availability: vec![0u32; piece_count],
            in_progress: BTreeMap::new(),
            active_stream_window: Vec::new(),
        }
    }

    pub fn completed(&self) -> &Bitfield {
        &self.completed
    }

    pub fn set_completed(&mut self, completed: Bitfield) {
        self.completed = completed;
    }

    pub fn is_complete(&self) -> bool {
        self.completed.is_complete()
    }

    pub fn is_in_progress(&self, index: usize) -> bool {
        self.in_progress.contains_key(&index)
    }

    pub fn piece_priority(&self, index: usize) -> Option<PiecePriority> {
        self.priorities.get(index).copied()
    }

    pub fn set_piece_priority(&mut self, index: usize, priority: PiecePriority) {
        if let Some(slot) = self.priorities.get_mut(index) {
            *slot = priority;
        }
    }

    /// Sets priority for every piece overlapping `[torrent_start, torrent_start + length)`.
    /// Used both for selective downloads (`Skip`) and urgent HTTP Range reads (`Urgent`).
    pub fn set_range_priority(
        &mut self,
        torrent_start: u64,
        length: u64,
        priority: PiecePriority,
    ) {
        let Some((first, last)) = self.pieces_for_range(torrent_start, length) else {
            return;
        };
        for idx in first..=last {
            self.priorities[idx] = priority;
        }
    }

    /// Configures streaming mode for one logical file inside the torrent:
    ///   - Head (~2% of file, min 2 pieces): container headers.
    ///   - Tail (~2% of file, min 2 pieces): MP4 `moov` index atom at EOF.
    ///   - Sliding sequential window ahead of `start_byte`.
    pub fn enable_stream_mode(
        &mut self,
        file_offset: u64,
        file_length: u64,
        start_byte: u64,
        window_pieces: usize,
    ) {
        let Some((file_first, file_last)) = self.pieces_for_range(file_offset, file_length) else {
            return;
        };
        let total_file_pieces = file_last - file_first + 1;
        let head_count = (total_file_pieces / 50).max(2).min(total_file_pieces);
        let tail_count = (total_file_pieces / 50).max(2).min(total_file_pieces);

        // Prioritize head (container headers).
        for idx in file_first..(file_first + head_count) {
            self.priorities[idx] = PiecePriority::Urgent;
        }
        // Prioritize tail (e.g., MP4 `moov` atom at end of file).
        let tail_start = file_last + 1 - tail_count;
        for idx in tail_start..=file_last {
            self.priorities[idx] = PiecePriority::Urgent;
        }

        // Apply initial playback window at `start_byte`.
        self.seek_to_byte(file_offset, file_length, start_byte, window_pieces);
    }

    /// Immediately shifts the active playback window when the user seeks/scrubs.
    /// Head/tail `Urgent` pieces stay prioritized; old window pieces return to `Normal`.
    pub fn seek_to_byte(
        &mut self,
        file_offset: u64,
        file_length: u64,
        byte_in_file: u64,
        window_pieces: usize,
    ) {
        // Demote previous seek-window pieces back to `Normal` (leave head/tail/Skip alone).
        for idx in self.active_stream_window.drain(..) {
            if self.priorities[idx] == PiecePriority::Sequential {
                self.priorities[idx] = PiecePriority::Normal;
            }
        }

        let Some((file_first, file_last)) = self.pieces_for_range(file_offset, file_length) else {
            return;
        };
        let clamped_byte = byte_in_file.min(file_length.saturating_sub(1));
        let abs_byte = file_offset.saturating_add(clamped_byte);
        let seek_piece = ((abs_byte / self.piece_length) as usize).clamp(file_first, file_last);
        let window_end = seek_piece.saturating_add(window_pieces).min(file_last + 1);

        // Immediate seek piece becomes Urgent (unless already completed/Skip).
        if !self.completed.has(seek_piece) && self.priorities[seek_piece] != PiecePriority::Skip {
            self.priorities[seek_piece] = PiecePriority::Urgent;
        }

        // Following pieces become Sequential read-ahead.
        for idx in (seek_piece + 1)..window_end {
            if !self.completed.has(idx) && self.priorities[idx] == PiecePriority::Normal {
                self.priorities[idx] = PiecePriority::Sequential;
                self.active_stream_window.push(idx);
            }
        }
    }

    /// Returns `true` if every piece overlapping `[torrent_start, torrent_start + length)`
    /// is SHA-1 verified and safe to serve from disk.
    pub fn is_range_verified(&self, torrent_start: u64, length: u64) -> bool {
        if length == 0 {
            return true;
        }
        let Some((first, last)) = self.pieces_for_range(torrent_start, length) else {
            return false;
        };
        (first..=last).all(|idx| self.completed.has(idx))
    }

    pub fn add_peer_bitfield(&mut self, bf: &Bitfield) {
        let count = self.piece_count.min(bf.piece_count());
        for idx in 0..count {
            if bf.has(idx) {
                self.availability[idx] = self.availability[idx].saturating_add(1);
            }
        }
    }

    pub fn remove_peer_bitfield(&mut self, bf: &Bitfield) {
        let count = self.piece_count.min(bf.piece_count());
        for idx in 0..count {
            if bf.has(idx) {
                self.availability[idx] = self.availability[idx].saturating_sub(1);
            }
        }
    }

    pub fn record_peer_have(&mut self, piece_index: usize) {
        if let Some(count) = self.availability.get_mut(piece_index) {
            *count = count.saturating_add(1);
        }
    }

    /// Picks the next 16 KiB block for a peer holding `peer_bitfield`:
    ///   1. Prefer highest priority (`Urgent` > `Sequential` > `Normal`; never `Skip`).
    ///   2. Within `Urgent`/`Sequential`, pick lowest piece index (playback order).
    ///   3. Within `Normal`, pick rarest piece first (swarm health).
    ///   4. Prefer finishing already in-progress pieces at the same priority before starting new ones.
    pub fn pick_next_block(&mut self, peer_bitfield: &Bitfield, now: Instant) -> Option<BlockSpec> {
        let mut best_in_progress: Option<(PiecePriority, u32, usize)> = None;
        for (&idx, assembly) in &self.in_progress {
            let prio = self.priorities[idx];
            if prio == PiecePriority::Skip || self.completed.has(idx) || !peer_bitfield.has(idx) {
                continue;
            }
            // Only consider pieces that still have at least one `Missing` block (zero allocation).
            if !assembly.has_missing() {
                continue;
            }
            let tie = match prio {
                PiecePriority::Urgent | PiecePriority::Sequential => idx as u32,
                PiecePriority::Normal => self.availability[idx],
                PiecePriority::Skip => continue,
            };
            let better = match best_in_progress {
                None => true,
                Some((bp, bt, bi)) => (prio > bp) || (prio == bp && (tie, idx) < (bt, bi)),
            };
            if better {
                best_in_progress = Some((prio, tie, idx));
            }
        }

        // Compare against starting a brand-new piece if it has strictly HIGHER priority
        // (e.g., user just scrubbed to a new timestamp!).
        let best_new = self.find_best_new_piece(peer_bitfield);
        let chosen = match (best_in_progress, best_new) {
            (Some((ip, _, _)), Some((np, _, ni))) if np > ip => ni,
            (Some((_, _, ii)), _) => ii,
            (None, Some((_, _, ni))) => ni,
            (None, None) => return None,
        };

        let size = self.piece_size(chosen)?;
        let assembly = self
            .in_progress
            .entry(chosen)
            .or_insert_with(|| PieceAssembly::new(chosen, size));
        assembly.lease_next_missing(now)
    }

    /// Stores one received block. Returns `Ok(Some(piece_bytes))` when all blocks arrive
    /// and the piece is ready for SHA-1 verification.
    pub fn record_block(
        &mut self,
        piece_index: usize,
        begin: u32,
        data: &[u8],
    ) -> Result<Option<Vec<u8>>, &'static str> {
        let size = self.piece_size(piece_index).ok_or("piece index out of range")?;
        let assembly = self
            .in_progress
            .entry(piece_index)
            .or_insert_with(|| PieceAssembly::new(piece_index, size));
        let done = assembly.store_block(begin, data)?;
        if done {
            Ok(Some(assembly.data().to_vec()))
        } else {
            Ok(None)
        }
    }

    /// Marks `piece_index` SHA-1 verified and drops its in-memory assembly buffer.
    pub fn mark_piece_verified(&mut self, piece_index: usize) {
        self.completed.set(piece_index, true);
        self.in_progress.remove(&piece_index);
    }

    /// Resets an in-progress piece after a failed SHA-1 check so blocks re-download cleanly.
    pub fn mark_piece_failed(&mut self, piece_index: usize) {
        if let Some(assembly) = self.in_progress.get_mut(&piece_index) {
            assembly.reset();
        }
    }

    /// Releases one specific in-flight block back to `Missing` (surgical failover on network loss).
    pub fn release_block(&mut self, piece_index: usize, begin: u32) -> bool {
        self.in_progress
            .get_mut(&piece_index)
            .is_some_and(|a| a.release_block(begin))
    }

    /// Releases any stalled block request older than `max_age` across all in-progress pieces.
    pub fn release_stale_blocks(&mut self, now: Instant, max_age: Duration) -> usize {
        self.in_progress
            .values_mut()
            .map(|a| a.release_stale(now, max_age))
            .sum()
    }

    fn find_best_new_piece(&self, peer_bitfield: &Bitfield) -> Option<(PiecePriority, u32, usize)> {
        let mut best: Option<(PiecePriority, u32, usize)> = None;
        for idx in 0..self.piece_count {
            let prio = self.priorities[idx];
            if prio == PiecePriority::Skip
                || self.completed.has(idx)
                || self.in_progress.contains_key(&idx)
                || !peer_bitfield.has(idx)
            {
                continue;
            }
            let tie = match prio {
                PiecePriority::Urgent | PiecePriority::Sequential => idx as u32,
                PiecePriority::Normal => self.availability[idx],
                PiecePriority::Skip => continue,
            };
            let better = match best {
                None => true,
                Some((bp, bt, bi)) => (prio > bp) || (prio == bp && (tie, idx) < (bt, bi)),
            };
            if better {
                best = Some((prio, tie, idx));
            }
        }
        best
    }

    fn pieces_for_range(&self, start: u64, length: u64) -> Option<(usize, usize)> {
        if length == 0 || self.piece_length == 0 || self.piece_count == 0 {
            return None;
        }
        let end_inclusive = start.checked_add(length - 1)?;
        if start >= self.total_length {
            return None;
        }
        let clamped_end = end_inclusive.min(self.total_length - 1);
        let first = (start / self.piece_length) as usize;
        let last = ((clamped_end / self.piece_length) as usize).min(self.piece_count - 1);
        Some((first, last))
    }

    fn piece_size(&self, index: usize) -> Option<usize> {
        if index >= self.piece_count {
            return None;
        }
        let start = (index as u64).checked_mul(self.piece_length)?;
        let remaining = self.total_length.checked_sub(start)?;
        Some(remaining.min(self.piece_length) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_bitfield(n: usize) -> Bitfield {
        let mut bf = Bitfield::empty(n);
        for i in 0..n {
            bf.set(i, true);
        }
        bf
    }

    #[test]
    fn normal_mode_picks_rarest_piece_first() {
        let mut sched = PieceScheduler::new(4, 16_384, 65_536);
        let mut p1 = Bitfield::empty(4);
        p1.set(0, true);
        p1.set(1, true);
        p1.set(2, true);
        let mut p2 = Bitfield::empty(4);
        p2.set(0, true);
        p2.set(2, true);
        // Availability: piece 0 = 2, piece 1 = 1 (rarest!), piece 2 = 2
        sched.add_peer_bitfield(&p1);
        sched.add_peer_bitfield(&p2);

        let block = sched.pick_next_block(&p1, Instant::now()).unwrap();
        assert_eq!(block.piece_index, 1);

        // Removing p1 updates availability cleanly without underflow.
        sched.remove_peer_bitfield(&p1);
        assert_eq!(sched.availability[1], 0);
    }

    #[test]
    fn streaming_prioritizes_head_tail_and_seek_preempts() {
        // 100 pieces of 16 KiB each (1 file).
        let piece_len = 16_384u64;
        let total = 100 * piece_len;
        let mut sched = PieceScheduler::new(100, piece_len, total);
        let peer = full_bitfield(100);
        let t0 = Instant::now();

        sched.enable_stream_mode(0, total, 0, 5);
        // Head (0, 1) and tail (98, 99) must be Urgent for container headers & MP4 `moov` atom.
        assert_eq!(sched.piece_priority(0), Some(PiecePriority::Urgent));
        assert_eq!(sched.piece_priority(1), Some(PiecePriority::Urgent));
        assert_eq!(sched.piece_priority(98), Some(PiecePriority::Urgent));
        assert_eq!(sched.piece_priority(99), Some(PiecePriority::Urgent));
        assert_eq!(sched.piece_priority(2), Some(PiecePriority::Sequential));
        assert_eq!(sched.piece_priority(50), Some(PiecePriority::Normal));

        // First block picked must be piece 0.
        assert_eq!(sched.pick_next_block(&peer, t0).unwrap().piece_index, 0);

        // User seeks to piece 50! Old sequential window demotes, piece 50 becomes Urgent!
        sched.seek_to_byte(0, total, 50 * piece_len, 4);
        assert_eq!(sched.piece_priority(50), Some(PiecePriority::Urgent));
        assert_eq!(sched.piece_priority(51), Some(PiecePriority::Sequential));
        assert_eq!(sched.piece_priority(2), Some(PiecePriority::Normal));

        // Mark piece 0 complete; next Urgent piece should be 1, then 50, then 98.
        sched.mark_piece_verified(0);
        assert!(sched.is_range_verified(0, piece_len));
        assert!(!sched.is_range_verified(0, piece_len + 1));
    }

    #[test]
    fn skip_priority_is_never_requested() {
        let mut sched = PieceScheduler::new(3, 16_384, 3 * 16_384);
        sched.set_range_priority(0, 3 * 16_384, PiecePriority::Skip);
        let peer = full_bitfield(3);
        assert!(sched.pick_next_block(&peer, Instant::now()).is_none());
    }
}
