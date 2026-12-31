// SHA-1 piece verification (BitTorrent v1).
// Every downloaded piece MUST pass this check before being marked complete
// or served to the streaming HTTP Range server / other peers.

use sha1::{Digest, Sha1};

/// Computes the 20-byte SHA-1 digest of a piece buffer.
pub fn sha1_digest(data: &[u8]) -> [u8; 20] {
    Sha1::digest(data).into()
}

/// Returns `true` only if `data`'s SHA-1 digest matches `expected`.
pub fn verify_piece(data: &[u8], expected: &[u8; 20]) -> bool {
    sha1_digest(data) == *expected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_matching_and_corrupted_piece() {
        let good = b"ByTorrent verified piece payload";
        let hash = sha1_digest(good);
        assert!(verify_piece(good, &hash));

        let mut corrupted = good.to_vec();
        corrupted[0] ^= 0xFF;
        assert!(!verify_piece(&corrupted, &hash));
    }
}
