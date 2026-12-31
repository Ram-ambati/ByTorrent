// Crash-safe atomic resume checkpoints stored in canonical bencode.
//
// Why atomic write-then-rename:
//   If the app crashes, loses battery, or is killed by Android mid-save,
//   writing directly over the resume file would corrupt it. Instead we write
//   to `<path>.tmp`, `sync_all()` to disk, and atomically rename over `<path>`.
//
// Stores:
//   - `info_hash` (prevents accidentally loading another torrent's checkpoint)
//   - verified `bitfield` (validated against `piece_count`, including spare bits)
//   - cumulative downloaded/uploaded totals + per-network byte counters (for cellular quotas!)

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::torrent::metadata::bencode::{self, BencodeValue};
use crate::torrent::metadata::metainfo::InfoHash;
use crate::torrent::pieces::tracker::Bitfield;

const CHECKPOINT_VERSION: i64 = 1;

/// Engine-owned resume state for one torrent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResumeCheckpoint {
    pub info_hash: InfoHash,
    pub completed: Bitfield,
    pub bytes_downloaded: u64,
    pub bytes_uploaded: u64,
    /// Maps logical `NetworkId.0` -> cumulative bytes transferred on that network.
    pub bytes_by_network: BTreeMap<u64, u64>,
}

impl ResumeCheckpoint {
    /// Encodes the checkpoint into canonical bencode bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut dict = BTreeMap::new();
        dict.insert(
            b"bitfield".to_vec(),
            BencodeValue::Bytes(self.completed.as_bytes().to_vec()),
        );
        dict.insert(
            b"downloaded".to_vec(),
            BencodeValue::Int(self.bytes_downloaded.min(i64::MAX as u64) as i64),
        );
        dict.insert(
            b"info_hash".to_vec(),
            BencodeValue::Bytes(self.info_hash.as_bytes().to_vec()),
        );

        let mut net_map = BTreeMap::new();
        for (&net_id, &bytes) in &self.bytes_by_network {
            net_map.insert(
                net_id.to_string().into_bytes(),
                BencodeValue::Int(bytes.min(i64::MAX as u64) as i64),
            );
        }
        dict.insert(b"net_bytes".to_vec(), BencodeValue::Dict(net_map));

        dict.insert(
            b"piece_count".to_vec(),
            BencodeValue::Int(self.completed.piece_count() as i64),
        );
        dict.insert(
            b"uploaded".to_vec(),
            BencodeValue::Int(self.bytes_uploaded.min(i64::MAX as u64) as i64),
        );
        dict.insert(b"version".to_vec(), BencodeValue::Int(CHECKPOINT_VERSION));

        bencode::encode(&BencodeValue::Dict(dict))
    }

    /// Decodes and validates a checkpoint against the expected `info_hash` and `piece_count`.
    pub fn from_bytes(
        raw: &[u8],
        expected_hash: &InfoHash,
        expected_piece_count: usize,
    ) -> Result<Self, String> {
        let val = bencode::decode(raw).map_err(|e| format!("corrupt checkpoint bencode: {e}"))?;
        let dict = val
            .as_dict()
            .ok_or_else(|| "checkpoint root must be a dict".to_string())?;

        let version = dict
            .get(&b"version"[..])
            .and_then(BencodeValue::as_int)
            .ok_or_else(|| "missing checkpoint version".to_string())?;
        if version != CHECKPOINT_VERSION {
            return Err(format!("unsupported checkpoint version {version}"));
        }

        let hash_bytes = dict
            .get(&b"info_hash"[..])
            .and_then(BencodeValue::as_bytes)
            .ok_or_else(|| "missing info_hash".to_string())?;
        if hash_bytes != expected_hash.as_bytes() {
            return Err("checkpoint info_hash mismatch".to_string());
        }

        let piece_count = dict
            .get(&b"piece_count"[..])
            .and_then(BencodeValue::as_int)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| "invalid piece_count".to_string())?;
        if piece_count != expected_piece_count {
            return Err("checkpoint piece_count mismatch".to_string());
        }

        let bf_bytes = dict
            .get(&b"bitfield"[..])
            .and_then(BencodeValue::as_bytes)
            .ok_or_else(|| "missing bitfield".to_string())?;
        let completed = Bitfield::from_wire_bytes(bf_bytes, expected_piece_count)
            .map_err(|e| format!("invalid checkpoint bitfield: {e}"))?;

        let bytes_downloaded = dict
            .get(&b"downloaded"[..])
            .and_then(BencodeValue::as_int)
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| "invalid downloaded count".to_string())?;
        let bytes_uploaded = dict
            .get(&b"uploaded"[..])
            .and_then(BencodeValue::as_int)
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| "invalid uploaded count".to_string())?;

        let mut bytes_by_network = BTreeMap::new();
        if let Some(net_dict) = dict.get(&b"net_bytes"[..]).and_then(BencodeValue::as_dict) {
            for (k, v) in net_dict {
                let id = std::str::from_utf8(k)
                    .ok()
                    .and_then(|s| s.parse::<u64>().ok())
                    .ok_or_else(|| "invalid net_bytes key".to_string())?;
                let count = v
                    .as_int()
                    .and_then(|n| u64::try_from(n).ok())
                    .ok_or_else(|| "invalid net_bytes value".to_string())?;
                bytes_by_network.insert(id, count);
            }
        }

        Ok(Self {
            info_hash: *expected_hash,
            completed,
            bytes_downloaded,
            bytes_uploaded,
            bytes_by_network,
        })
    }

    /// Saves atomically via `<path>.tmp` -> `sync_all()` -> `rename()`.
    pub fn save_atomic(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let tmp_path = temp_path_for(path);
        let bytes = self.to_bytes();

        {
            let mut file = File::create(&tmp_path)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }

        fs::rename(&tmp_path, path)
    }

    /// Loads and validates a checkpoint file from disk.
    pub fn load(
        path: &Path,
        expected_hash: &InfoHash,
        expected_piece_count: usize,
    ) -> io::Result<Self> {
        let raw = fs::read(path)?;
        Self::from_bytes(&raw, expected_hash, expected_piece_count)
            .map_err(|msg| io::Error::new(io::ErrorKind::InvalidData, msg))
    }
}

fn temp_path_for(path: &Path) -> PathBuf {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    PathBuf::from(tmp)
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn unique_file(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "bytorrent_resume_{label}_{}_{nanos}.resume",
            std::process::id()
        ))
    }

    #[test]
    fn saves_atomically_and_reloads_checkpoint() {
        let path = unique_file("roundtrip");
        let hash = InfoHash([0xAB; 20]);
        let mut bf = Bitfield::empty(12);
        bf.set(0, true);
        bf.set(5, true);
        bf.set(11, true);

        let mut net = BTreeMap::new();
        net.insert(1, 500_000);
        net.insert(2, 120_000);

        let cp = ResumeCheckpoint {
            info_hash: hash,
            completed: bf,
            bytes_downloaded: 620_000,
            bytes_uploaded: 32_768,
            bytes_by_network: net,
        };

        cp.save_atomic(&path).unwrap();
        let loaded = ResumeCheckpoint::load(&path, &hash, 12).unwrap();
        assert_eq!(loaded, cp);

        // Saving a second time replaces the old file cleanly.
        let mut updated = cp.clone();
        updated.completed.set(2, true);
        updated.save_atomic(&path).unwrap();
        let loaded2 = ResumeCheckpoint::load(&path, &hash, 12).unwrap();
        assert_eq!(loaded2, updated);

        // Wrong info_hash or piece_count must be rejected.
        assert!(ResumeCheckpoint::load(&path, &InfoHash([0xCD; 20]), 12).is_err());
        assert!(ResumeCheckpoint::load(&path, &hash, 13).is_err());

        assert!(!temp_path_for(&path).exists());
        let _ = fs::remove_file(&path);
    }
}
