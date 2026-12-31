// Shared piece bitmap & 16 KiB block tracker.
//
// Why block-level tracking (not piece-level):
//   A single piece is often 256 KiB–4 MiB. Tracking every 16 KiB block individually
//   lets multiple peers (and multiple networks in M7!) cooperate on the SAME piece,
//   cancel/steal stalled blocks, and assemble complete pieces safely in memory before
//   SHA-1 verification.

use std::time::Instant;

use crate::torrent::protocol::wire::STANDARD_BLOCK_LEN;

/// MSB-first BitTorrent piece bitfield (BEP-3).
/// Piece `0` is bit `7` (0x80) of byte `0`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bitfield {
    bits: Vec<u8>,
    piece_count: usize,
}

impl Bitfield {
    /// Creates an empty bitfield with all pieces marked missing.
    pub fn empty(piece_count: usize) -> Self {
        let byte_len = piece_count.div_ceil(8);
        Self {
            bits: vec![0u8; byte_len],
            piece_count,
        }
    }

    /// Parses a peer's raw wire `Bitfield` payload, validating exact byte length
    /// and rejecting non-zero spare trailing bits (BEP-3 security rule).
    pub fn from_wire_bytes(bytes: &[u8], piece_count: usize) -> Result<Self, &'static str> {
        let expected_len = piece_count.div_ceil(8);
        if bytes.len() != expected_len {
            return Err("bitfield byte length does not match piece count");
        }
        let spare_bits = expected_len * 8 - piece_count;
        if spare_bits > 0 && expected_len > 0 {
            let mask = (1u8 << spare_bits) - 1;
            if bytes[expected_len - 1] & mask != 0 {
                return Err("bitfield has non-zero spare trailing bits");
            }
        }
        Ok(Self {
            bits: bytes.to_vec(),
            piece_count,
        })
    }

    pub fn piece_count(&self) -> usize {
        self.piece_count
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bits
    }

    pub fn has(&self, index: usize) -> bool {
        if index >= self.piece_count {
            return false;
        }
        let byte = index / 8;
        let bit = 7 - (index % 8);
        (self.bits[byte] & (1 << bit)) != 0
    }

    pub fn set(&mut self, index: usize, value: bool) {
        if index >= self.piece_count {
            return;
        }
        let byte = index / 8;
        let bit = 7 - (index % 8);
        if value {
            self.bits[byte] |= 1 << bit;
        } else {
            self.bits[byte] &= !(1 << bit);
        }
    }

    pub fn completed_count(&self) -> usize {
        self.bits.iter().map(|b| b.count_ones() as usize).sum()
    }

    pub fn is_complete(&self) -> bool {
        self.completed_count() == self.piece_count
    }
}

/// Identifies a single block inside a torrent piece.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct BlockSpec {
    pub piece_index: usize,
    pub begin: u32,
    pub length: u32,
}

/// State of one 16 KiB block inside an in-progress piece.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BlockState {
    Missing,
    Requested { requested_at: Instant },
    Received,
}

/// Assembles all 16 KiB blocks of a single in-progress piece.
#[derive(Clone, Debug)]
pub struct PieceAssembly {
    pub index: usize,
    pub size: usize,
    pub block_len: u32,
    states: Vec<BlockState>,
    buffer: Vec<u8>,
}

impl PieceAssembly {
    pub fn new(index: usize, size: usize) -> Self {
        let block_len = STANDARD_BLOCK_LEN;
        let block_count = if size == 0 {
            0
        } else {
            size.div_ceil(block_len as usize)
        };
        Self {
            index,
            size,
            block_len,
            states: vec![BlockState::Missing; block_count],
            buffer: vec![0u8; size],
        }
    }

    pub fn block_count(&self) -> usize {
        self.states.len()
    }

    /// Returns the `(begin, length)` spec of block `block_idx` (last block may be shorter).
    pub fn block_spec(&self, block_idx: usize) -> Option<BlockSpec> {
        if block_idx >= self.states.len() {
            return None;
        }
        let begin = (block_idx as u32) * self.block_len;
        let remaining = self.size.saturating_sub(begin as usize);
        let length = remaining.min(self.block_len as usize) as u32;
        Some(BlockSpec {
            piece_index: self.index,
            begin,
            length,
        })
    }

    /// Returns `true` if at least one block is still `Missing` (zero allocation).
    pub fn has_missing(&self) -> bool {
        self.states
            .iter()
            .any(|s| matches!(s, BlockState::Missing))
    }

    /// Marks the next `Missing` block as `Requested` and returns its spec.
    pub fn lease_next_missing(&mut self, now: Instant) -> Option<BlockSpec> {
        let idx = self
            .states
            .iter()
            .position(|s| matches!(s, BlockState::Missing))?;
        self.states[idx] = BlockState::Requested { requested_at: now };
        self.block_spec(idx)
    }

    /// Resets one specific `Requested` block back to `Missing` (used when its owning network drops).
    pub fn release_block(&mut self, begin: u32) -> bool {
        if begin % self.block_len != 0 {
            return false;
        }
        let idx = (begin / self.block_len) as usize;
        if let Some(state) = self.states.get_mut(idx) {
            if matches!(state, BlockState::Requested { .. }) {
                *state = BlockState::Missing;
                return true;
            }
        }
        false
    }

    /// Resets any `Requested` block older than `max_age` back to `Missing` so another
    /// peer/network can take it over immediately.
    pub fn release_stale(&mut self, now: Instant, max_age: std::time::Duration) -> usize {
        let mut released = 0;
        for state in &mut self.states {
            if let BlockState::Requested { requested_at } = state {
                if now.saturating_duration_since(*requested_at) >= max_age {
                    *state = BlockState::Missing;
                    released += 1;
                }
            }
        }
        released
    }

    /// Copies one received block into the assembly buffer after strict bounds checking.
    /// Returns `Ok(true)` when this block completes the entire piece (ready for SHA-1 check!).
    pub fn store_block(&mut self, begin: u32, data: &[u8]) -> Result<bool, &'static str> {
        let begin_usize = begin as usize;
        if begin % self.block_len != 0 {
            return Err("block begin offset is not aligned to block length");
        }
        let block_idx = begin_usize / self.block_len as usize;
        let expected = self
            .block_spec(block_idx)
            .ok_or("block index out of range")?;
        if data.len() != expected.length as usize {
            return Err("block payload length does not match expected block size");
        }

        let end = begin_usize
            .checked_add(data.len())
            .ok_or("block offset overflow")?;
        if end > self.size {
            return Err("block exceeds piece bounds");
        }

        if !matches!(self.states[block_idx], BlockState::Received) {
            self.buffer[begin_usize..end].copy_from_slice(data);
            self.states[block_idx] = BlockState::Received;
        }
        Ok(self.is_complete())
    }

    pub fn is_complete(&self) -> bool {
        self.states
            .iter()
            .all(|s| matches!(s, BlockState::Received))
    }

    /// Returns the assembled piece bytes (only meaningful once `is_complete()` is `true`).
    pub fn data(&self) -> &[u8] {
        &self.buffer
    }

    /// Clears all blocks back to `Missing` (e.g., after a SHA-1 verification failure).
    pub fn reset(&mut self) {
        self.states.fill(BlockState::Missing);
        self.buffer.fill(0);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn bitfield_msb_order_and_spare_bits_validation() {
        let mut bf = Bitfield::empty(10);
        assert!(!bf.has(0));
        bf.set(0, true);
        bf.set(9, true);
        assert!(bf.has(0));
        assert!(bf.has(9));
        assert_eq!(bf.as_bytes(), &[0b1000_0000, 0b0100_0000]);
        assert_eq!(bf.completed_count(), 2);
        assert!(!bf.is_complete());

        let parsed = Bitfield::from_wire_bytes(bf.as_bytes(), 10).unwrap();
        assert_eq!(parsed, bf);

        // Spare trailing bit set (bit 0 of byte 1 for 10-piece torrent) must be rejected.
        assert!(Bitfield::from_wire_bytes(&[0x00, 0x01], 10).is_err());
        // Wrong length must be rejected.
        assert!(Bitfield::from_wire_bytes(&[0x00], 10).is_err());
    }

    #[test]
    fn piece_assembly_leases_stores_and_completes() {
        let size = (STANDARD_BLOCK_LEN as usize) * 2 + 500;
        let mut pa = PieceAssembly::new(3, size);
        assert_eq!(pa.block_count(), 3);

        let t0 = Instant::now();
        let b0 = pa.lease_next_missing(t0).unwrap();
        let b1 = pa.lease_next_missing(t0).unwrap();
        let b2 = pa.lease_next_missing(t0).unwrap();
        assert_eq!(b0.begin, 0);
        assert_eq!(b1.begin, STANDARD_BLOCK_LEN);
        assert_eq!(b2.length, 500);
        assert!(pa.lease_next_missing(t0).is_none());

        assert!(!pa.store_block(b0.begin, &vec![1u8; b0.length as usize]).unwrap());
        assert!(!pa.store_block(b2.begin, &vec![3u8; b2.length as usize]).unwrap());
        // Duplicate block arrival is harmless and does not corrupt completion.
        assert!(!pa.store_block(b0.begin, &vec![9u8; b0.length as usize]).unwrap());
        assert!(pa.store_block(b1.begin, &vec![2u8; b1.length as usize]).unwrap());
        assert!(pa.is_complete());
        assert_eq!(pa.data()[0], 1); // original block preserved
        assert_eq!(pa.data()[size - 1], 3);
    }

    #[test]
    fn releases_stale_requests_and_rejects_bad_blocks() {
        let mut pa = PieceAssembly::new(0, 20_000);
        let t0 = Instant::now();
        let _ = pa.lease_next_missing(t0).unwrap();
        let released = pa.release_stale(t0 + Duration::from_secs(10), Duration::from_secs(5));
        assert_eq!(released, 1);
        assert!(pa.lease_next_missing(t0).is_some());

        assert!(pa.store_block(123, &[0u8; 10]).is_err()); // unaligned offset
        assert!(pa.store_block(0, &[0u8; 10]).is_err()); // wrong length
    }
}
