// BitTorrent v1 `.torrent` metadata parser (BEP-3 + optional BEP-12 announce-list & BEP-27 private).
//
// Security validations enforced on untrusted `.torrent` files:
//   - Computes `info_hash` from the EXACT raw bencoded bytes of `info` (never re-encoded).
//   - Rejects zero / absurdly large `piece length` (> 128 MiB).
//   - Verifies `pieces` length is a multiple of 20 AND matches `ceil(total_length / piece_length)`.
//   - Rejects path-traversal tricks (`..`, `.`, `/`, `\`, NUL, drive letters like `C:`).
//   - Rejects duplicate file paths within a multi-file torrent.
//   - Uses checked arithmetic so forged file sizes cannot overflow `u64`.

use std::collections::HashSet;
use std::fmt;

use sha1::{Digest, Sha1};

use super::bencode::{self, BencodeError, BencodeValue};

/// Upper sanity cap on `piece length` (128 MiB) to guard against abusive metadata.
pub const MAX_PIECE_LENGTH: u64 = 128 * 1024 * 1024;

/// 20-byte SHA-1 identifier of a BitTorrent v1 swarm (`info_hash`).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct InfoHash(pub [u8; 20]);

impl InfoHash {
    pub fn as_bytes(&self) -> &[u8; 20] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        let mut out = String::with_capacity(40);
        for b in &self.0 {
            use std::fmt::Write;
            let _ = write!(&mut out, "{b:02x}");
        }
        out
    }
}

impl fmt::Display for InfoHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// One file inside a torrent, normalized for both single-file and multi-file torrents.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TorrentFile {
    /// Safe relative path components (e.g. `["subdir", "video.mp4"]`).
    pub path: Vec<String>,
    /// File length in bytes.
    pub length: u64,
    /// Starting byte offset inside the concatenated torrent byte stream.
    pub offset: u64,
}

/// Validated, typed representation of a BitTorrent v1 `.torrent` file.
/// Future optional modules (UI display, selective download, AI summary/risk scan)
/// read this clean struct — never raw bencode bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TorrentMetadata {
    pub info_hash: InfoHash,
    pub name: String,
    pub announce: Option<String>,
    pub announce_list: Vec<Vec<String>>,
    pub piece_length: u64,
    pub piece_hashes: Vec<[u8; 20]>,
    pub files: Vec<TorrentFile>,
    pub total_length: u64,
    pub private: bool,
}

impl TorrentMetadata {
    /// Parses and validates raw `.torrent` file bytes.
    pub fn from_bytes(raw: &[u8]) -> Result<Self, MetainfoError> {
        let root = bencode::decode(raw)?;
        let root_dict = root.as_dict().ok_or(MetainfoError::RootNotDict)?;

        // Compute `info_hash` from the EXACT original bencoded bytes of `info`.
        let raw_info = bencode::find_raw_dict_value(raw, b"info")?
            .ok_or(MetainfoError::MissingField("info"))?;
        let info_hash_bytes: [u8; 20] = Sha1::digest(raw_info).into();
        let info_hash = InfoHash(info_hash_bytes);

        let info_dict = root_dict
            .get(&b"info"[..])
            .and_then(BencodeValue::as_dict)
            .ok_or(MetainfoError::InvalidField("info"))?;

        // Optional tracker fields.
        let announce = match root_dict.get(&b"announce"[..]) {
            Some(v) => Some(
                v.as_str()
                    .ok_or(MetainfoError::InvalidField("announce"))?
                    .to_string(),
            ),
            None => None,
        };
        let announce_list = parse_announce_list(root_dict.get(&b"announce-list"[..]))?;

        // Required `name` (must be a single safe path component).
        let raw_name = info_dict
            .get(&b"name"[..])
            .and_then(BencodeValue::as_str)
            .ok_or(MetainfoError::MissingOrInvalidField("info.name"))?;
        validate_path_component(raw_name)?;
        let name = raw_name.to_string();

        // Required `piece length` (> 0, <= MAX_PIECE_LENGTH).
        let piece_len_i64 = info_dict
            .get(&b"piece length"[..])
            .and_then(BencodeValue::as_int)
            .ok_or(MetainfoError::MissingOrInvalidField("info.piece length"))?;
        if piece_len_i64 <= 0 {
            return Err(MetainfoError::InvalidPieceLength(piece_len_i64));
        }
        let piece_length = piece_len_i64 as u64;
        if piece_length > MAX_PIECE_LENGTH {
            return Err(MetainfoError::InvalidPieceLength(piece_len_i64));
        }

        // Required concatenated SHA-1 `pieces`.
        let pieces_raw = info_dict
            .get(&b"pieces"[..])
            .and_then(BencodeValue::as_bytes)
            .ok_or(MetainfoError::MissingOrInvalidField("info.pieces"))?;
        if pieces_raw.len() % 20 != 0 {
            return Err(MetainfoError::InvalidPiecesLength(pieces_raw.len()));
        }
        let mut piece_hashes = Vec::with_capacity(pieces_raw.len() / 20);
        for chunk in pieces_raw.chunks_exact(20) {
            let mut hash = [0u8; 20];
            hash.copy_from_slice(chunk);
            piece_hashes.push(hash);
        }

        // BEP-27 optional `private` flag (1 = private swarm).
        let private = match info_dict.get(&b"private"[..]) {
            Some(v) => v.as_int().ok_or(MetainfoError::InvalidField("info.private"))? == 1,
            None => false,
        };

        // Single-file (`length`) vs. multi-file (`files`) — never both, never neither.
        let has_length = info_dict.contains_key(&b"length"[..]);
        let has_files = info_dict.contains_key(&b"files"[..]);
        let (files, total_length) = match (has_length, has_files) {
            (true, false) => {
                let len_i64 = info_dict
                    .get(&b"length"[..])
                    .and_then(BencodeValue::as_int)
                    .ok_or(MetainfoError::InvalidField("info.length"))?;
                if len_i64 < 0 {
                    return Err(MetainfoError::NegativeFileLength(len_i64));
                }
                let length = len_i64 as u64;
                let file = TorrentFile {
                    path: vec![name.clone()],
                    length,
                    offset: 0,
                };
                (vec![file], length)
            }
            (false, true) => parse_multi_files(info_dict.get(&b"files"[..]).unwrap())?,
            (true, true) => return Err(MetainfoError::BothLengthAndFiles),
            (false, false) => return Err(MetainfoError::MissingLengthAndFiles),
        };

        // Verify the number of SHA-1 hashes matches `ceil(total_length / piece_length)`.
        let expected_pieces = if total_length == 0 {
            0
        } else {
            total_length.div_ceil(piece_length)
        };
        if piece_hashes.len() as u64 != expected_pieces {
            return Err(MetainfoError::PieceCountMismatch {
                expected: expected_pieces,
                actual: piece_hashes.len() as u64,
            });
        }

        Ok(Self {
            info_hash,
            name,
            announce,
            announce_list,
            piece_length,
            piece_hashes,
            files,
            total_length,
            private,
        })
    }

    /// Number of pieces in this torrent.
    pub fn piece_count(&self) -> usize {
        self.piece_hashes.len()
    }

    /// Exact byte length of piece `index` (the last piece is usually shorter).
    pub fn piece_size(&self, index: usize) -> Option<u64> {
        if index >= self.piece_hashes.len() {
            return None;
        }
        let start = (index as u64).checked_mul(self.piece_length)?;
        let remaining = self.total_length.checked_sub(start)?;
        Some(remaining.min(self.piece_length))
    }
}

fn parse_announce_list(value: Option<&BencodeValue>) -> Result<Vec<Vec<String>>, MetainfoError> {
    let Some(val) = value else {
        return Ok(Vec::new());
    };
    let tiers_raw = val
        .as_list()
        .ok_or(MetainfoError::InvalidField("announce-list"))?;
    let mut tiers = Vec::with_capacity(tiers_raw.len());
    for tier_val in tiers_raw {
        let urls_raw = tier_val
            .as_list()
            .ok_or(MetainfoError::InvalidField("announce-list"))?;
        let mut urls = Vec::with_capacity(urls_raw.len());
        for url_val in urls_raw {
            let url = url_val
                .as_str()
                .ok_or(MetainfoError::InvalidField("announce-list"))?;
            urls.push(url.to_string());
        }
        tiers.push(urls);
    }
    Ok(tiers)
}

fn parse_multi_files(value: &BencodeValue) -> Result<(Vec<TorrentFile>, u64), MetainfoError> {
    let list = value
        .as_list()
        .ok_or(MetainfoError::InvalidField("info.files"))?;
    if list.is_empty() {
        return Err(MetainfoError::EmptyFileList);
    }

    let mut files = Vec::with_capacity(list.len());
    let mut seen_paths: HashSet<Vec<String>> = HashSet::with_capacity(list.len());
    let mut offset: u64 = 0;

    for entry in list {
        let dict = entry
            .as_dict()
            .ok_or(MetainfoError::InvalidField("info.files[]"))?;

        let len_i64 = dict
            .get(&b"length"[..])
            .and_then(BencodeValue::as_int)
            .ok_or(MetainfoError::MissingOrInvalidField("info.files[].length"))?;
        if len_i64 < 0 {
            return Err(MetainfoError::NegativeFileLength(len_i64));
        }
        let length = len_i64 as u64;

        let path_list = dict
            .get(&b"path"[..])
            .and_then(BencodeValue::as_list)
            .ok_or(MetainfoError::MissingOrInvalidField("info.files[].path"))?;
        if path_list.is_empty() {
            return Err(MetainfoError::UnsafePath("empty file path".to_string()));
        }

        let mut path = Vec::with_capacity(path_list.len());
        for part_val in path_list {
            let part = part_val
                .as_str()
                .ok_or(MetainfoError::InvalidField("info.files[].path[]"))?;
            validate_path_component(part)?;
            path.push(part.to_string());
        }

        if !seen_paths.insert(path.clone()) {
            return Err(MetainfoError::DuplicateFilePath(path.join("/")));
        }

        files.push(TorrentFile {
            path,
            length,
            offset,
        });
        offset = offset
            .checked_add(length)
            .ok_or(MetainfoError::TotalLengthOverflow)?;
    }

    Ok((files, offset))
}

/// Blocks path traversal and invalid filename tricks on Android, Windows, and Linux.
fn validate_path_component(part: &str) -> Result<(), MetainfoError> {
    if part.is_empty() || part == "." || part == ".." {
        return Err(MetainfoError::UnsafePath(part.to_string()));
    }
    if part.contains('/') || part.contains('\\') || part.contains('\0') {
        return Err(MetainfoError::UnsafePath(part.to_string()));
    }
    // Block Windows drive-letter prefixes like `C:` or `C:foo`.
    let bytes = part.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(MetainfoError::UnsafePath(part.to_string()));
    }
    Ok(())
}

/// Errors returned when parsing or validating a `.torrent` file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MetainfoError {
    Bencode(BencodeError),
    RootNotDict,
    MissingField(&'static str),
    InvalidField(&'static str),
    MissingOrInvalidField(&'static str),
    InvalidPieceLength(i64),
    InvalidPiecesLength(usize),
    PieceCountMismatch { expected: u64, actual: u64 },
    NegativeFileLength(i64),
    TotalLengthOverflow,
    BothLengthAndFiles,
    MissingLengthAndFiles,
    EmptyFileList,
    UnsafePath(String),
    DuplicateFilePath(String),
}

impl From<BencodeError> for MetainfoError {
    fn from(err: BencodeError) -> Self {
        MetainfoError::Bencode(err)
    }
}

impl fmt::Display for MetainfoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MetainfoError::Bencode(e) => write!(f, "bencode error: {e}"),
            MetainfoError::RootNotDict => write!(f, "torrent root must be a dictionary"),
            MetainfoError::MissingField(field) => write!(f, "missing required field '{field}'"),
            MetainfoError::InvalidField(field) => write!(f, "invalid field '{field}'"),
            MetainfoError::MissingOrInvalidField(field) => {
                write!(f, "missing or invalid field '{field}'")
            }
            MetainfoError::InvalidPieceLength(n) => write!(f, "invalid piece length: {n}"),
            MetainfoError::InvalidPiecesLength(n) => {
                write!(f, "pieces byte length ({n}) is not a multiple of 20")
            }
            MetainfoError::PieceCountMismatch { expected, actual } => {
                write!(f, "piece count mismatch: expected {expected}, got {actual}")
            }
            MetainfoError::NegativeFileLength(n) => write!(f, "negative file length: {n}"),
            MetainfoError::TotalLengthOverflow => write!(f, "total torrent length overflowed u64"),
            MetainfoError::BothLengthAndFiles => {
                write!(f, "info dict cannot contain both 'length' and 'files'")
            }
            MetainfoError::MissingLengthAndFiles => {
                write!(f, "info dict must contain either 'length' or 'files'")
            }
            MetainfoError::EmptyFileList => write!(f, "multi-file torrent has empty 'files' list"),
            MetainfoError::UnsafePath(p) => write!(f, "unsafe path component rejected: '{p}'"),
            MetainfoError::DuplicateFilePath(p) => write!(f, "duplicate file path: '{p}'"),
        }
    }
}

impl std::error::Error for MetainfoError {}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn bstr(s: &[u8]) -> BencodeValue {
        BencodeValue::Bytes(s.to_vec())
    }

    fn make_torrent(
        announce: Option<&str>,
        info: BTreeMap<Vec<u8>, BencodeValue>,
    ) -> (Vec<u8>, [u8; 20]) {
        let info_val = BencodeValue::Dict(info);
        let raw_info = bencode::encode(&info_val);
        let expected_hash: [u8; 20] = Sha1::digest(&raw_info).into();

        let mut root = BTreeMap::new();
        if let Some(url) = announce {
            root.insert(b"announce".to_vec(), bstr(url.as_bytes()));
        }
        root.insert(b"info".to_vec(), info_val);
        (bencode::encode(&BencodeValue::Dict(root)), expected_hash)
    }

    #[test]
    fn parses_single_file_torrent() {
        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), BencodeValue::Int(40_000));
        info.insert(b"name".to_vec(), bstr(b"ubuntu.iso"));
        info.insert(b"piece length".to_vec(), BencodeValue::Int(16_384));
        info.insert(b"pieces".to_vec(), BencodeValue::Bytes(vec![0xAA; 60])); // 3 pieces
        info.insert(b"private".to_vec(), BencodeValue::Int(1));

        let (raw, expected_hash) = make_torrent(Some("http://tracker.example/announce"), info);
        let meta = TorrentMetadata::from_bytes(&raw).unwrap();

        assert_eq!(meta.info_hash.0, expected_hash);
        assert_eq!(meta.name, "ubuntu.iso");
        assert_eq!(meta.announce.as_deref(), Some("http://tracker.example/announce"));
        assert_eq!(meta.total_length, 40_000);
        assert_eq!(meta.piece_count(), 3);
        assert_eq!(meta.piece_size(0), Some(16_384));
        assert_eq!(meta.piece_size(2), Some(7_232)); // 40000 - 32768
        assert!(meta.private);
        assert_eq!(meta.files.len(), 1);
        assert_eq!(meta.files[0].offset, 0);
    }

    #[test]
    fn parses_multi_file_torrent_with_offsets() {
        let file_entry = |len: i64, parts: &[&str]| {
            let mut d = BTreeMap::new();
            d.insert(b"length".to_vec(), BencodeValue::Int(len));
            d.insert(
                b"path".to_vec(),
                BencodeValue::List(parts.iter().map(|p| bstr(p.as_bytes())).collect()),
            );
            BencodeValue::Dict(d)
        };

        let mut info = BTreeMap::new();
        info.insert(
            b"files".to_vec(),
            BencodeValue::List(vec![
                file_entry(1000, &["docs", "readme.txt"]),
                file_entry(2500, &["video", "clip.mp4"]),
                file_entry(500, &["checksum.sha256"]),
            ]),
        );
        info.insert(b"name".to_vec(), bstr(b"bundle"));
        info.insert(b"piece length".to_vec(), BencodeValue::Int(2048));
        info.insert(b"pieces".to_vec(), BencodeValue::Bytes(vec![0x11; 40])); // ceil(4000/2048)=2

        let (raw, expected_hash) = make_torrent(None, info);
        let meta = TorrentMetadata::from_bytes(&raw).unwrap();

        assert_eq!(meta.info_hash.0, expected_hash);
        assert_eq!(meta.total_length, 4000);
        assert_eq!(meta.files[0].offset, 0);
        assert_eq!(meta.files[1].offset, 1000);
        assert_eq!(meta.files[2].offset, 3500);
        assert_eq!(meta.files[1].path, vec!["video", "clip.mp4"]);
    }

    #[test]
    fn rejects_path_traversal_and_unsafe_names() {
        for bad in ["..", ".", "a/b", "a\\b", "C:evil.exe", ""] {
            assert!(
                matches!(validate_path_component(bad), Err(MetainfoError::UnsafePath(_))),
                "expected UnsafePath for '{bad}'"
            );
        }

        let mut d = BTreeMap::new();
        d.insert(b"length".to_vec(), BencodeValue::Int(10));
        d.insert(
            b"path".to_vec(),
            BencodeValue::List(vec![bstr(b".."), bstr(b"evil.so")]),
        );
        let mut info = BTreeMap::new();
        info.insert(b"files".to_vec(), BencodeValue::List(vec![BencodeValue::Dict(d)]));
        info.insert(b"name".to_vec(), bstr(b"attack"));
        info.insert(b"piece length".to_vec(), BencodeValue::Int(16_384));
        info.insert(b"pieces".to_vec(), BencodeValue::Bytes(vec![0; 20]));

        let (raw, _) = make_torrent(None, info);
        assert!(matches!(
            TorrentMetadata::from_bytes(&raw),
            Err(MetainfoError::UnsafePath(_))
        ));
    }

    #[test]
    fn rejects_invalid_pieces_and_duplicate_paths() {
        // Piece count mismatch
        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), BencodeValue::Int(40_000));
        info.insert(b"name".to_vec(), bstr(b"bad.bin"));
        info.insert(b"piece length".to_vec(), BencodeValue::Int(16_384));
        info.insert(b"pieces".to_vec(), BencodeValue::Bytes(vec![0; 20])); // needs 3!
        let (raw, _) = make_torrent(None, info);
        assert!(matches!(
            TorrentMetadata::from_bytes(&raw),
            Err(MetainfoError::PieceCountMismatch { expected: 3, actual: 1 })
        ));

        // Piece length 0
        let mut info2 = BTreeMap::new();
        info2.insert(b"length".to_vec(), BencodeValue::Int(100));
        info2.insert(b"name".to_vec(), bstr(b"zero.bin"));
        info2.insert(b"piece length".to_vec(), BencodeValue::Int(0));
        info2.insert(b"pieces".to_vec(), BencodeValue::Bytes(vec![0; 20]));
        let (raw2, _) = make_torrent(None, info2);
        assert!(matches!(
            TorrentMetadata::from_bytes(&raw2),
            Err(MetainfoError::InvalidPieceLength(0))
        ));

        // Duplicate file path
        let dup = || {
            let mut d = BTreeMap::new();
            d.insert(b"length".to_vec(), BencodeValue::Int(10));
            d.insert(b"path".to_vec(), BencodeValue::List(vec![bstr(b"same.txt")]));
            BencodeValue::Dict(d)
        };
        let mut info3 = BTreeMap::new();
        info3.insert(b"files".to_vec(), BencodeValue::List(vec![dup(), dup()]));
        info3.insert(b"name".to_vec(), bstr(b"dups"));
        info3.insert(b"piece length".to_vec(), BencodeValue::Int(16_384));
        info3.insert(b"pieces".to_vec(), BencodeValue::Bytes(vec![0; 20]));
        let (raw3, _) = make_torrent(None, info3);
        assert!(matches!(
            TorrentMetadata::from_bytes(&raw3),
            Err(MetainfoError::DuplicateFilePath(_))
        ));
    }
}
