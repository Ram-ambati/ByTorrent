// BEP-10 Extension Protocol + BEP-9 (`ut_metadata`) + BEP-11 (`ut_pex`).
//
// Security notes:
//   - Caps `metadata_size` at MAX_METADATA_SIZE (16 MiB) before allocating.
//   - Validates exact metadata piece lengths (16 KiB except final piece).
//   - Verifies SHA-1(raw info bytes) == magnet `info_hash` before trusting parsed metadata.
//   - Rejects PEX compact peer lists whose length is not a multiple of 6 (IPv4) or 18 (IPv6).

use std::collections::BTreeMap;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use sha1::{Digest, Sha1};

use crate::torrent::metadata::bencode::{self, BencodeError, BencodeValue};
use crate::torrent::metadata::metainfo::{InfoHash, MetainfoError, TorrentMetadata};

/// BEP-10 extended handshake message ID (inside PeerMessage::Extended).
pub const EXT_HANDSHAKE_ID: u8 = 0;

/// Our locally advertised extension IDs (peers send these IDs when messaging us).
pub const LOCAL_UT_METADATA_ID: u8 = 1;
pub const LOCAL_UT_PEX_ID: u8 = 2;

/// BEP-9 metadata piece size (16 KiB).
pub const METADATA_PIECE_SIZE: usize = 16 * 1024;

/// Maximum metadata (`info` dict) size allowed from untrusted peers (16 MiB).
pub const MAX_METADATA_SIZE: usize = 16 * 1024 * 1024;

/// Errors returned when decoding/handling extended protocol messages.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExtendedError {
    Bencode(BencodeError),
    Metainfo(MetainfoError),
    InvalidField(&'static str),
    MetadataTooLarge(usize),
    InvalidPieceIndex(usize),
    InvalidPieceLength { expected: usize, actual: usize },
    TotalSizeMismatch { expected: usize, actual: usize },
    InfoHashMismatch,
    IncompleteMetadata,
}

impl From<BencodeError> for ExtendedError {
    fn from(e: BencodeError) -> Self {
        ExtendedError::Bencode(e)
    }
}

impl From<MetainfoError> for ExtendedError {
    fn from(e: MetainfoError) -> Self {
        ExtendedError::Metainfo(e)
    }
}

impl fmt::Display for ExtendedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExtendedError::Bencode(e) => write!(f, "extended bencode error: {e}"),
            ExtendedError::Metainfo(e) => write!(f, "metadata validation error: {e}"),
            ExtendedError::InvalidField(k) => write!(f, "invalid extended field '{k}'"),
            ExtendedError::MetadataTooLarge(n) => {
                write!(f, "metadata_size {n} exceeds max ({MAX_METADATA_SIZE})")
            }
            ExtendedError::InvalidPieceIndex(i) => write!(f, "invalid metadata piece index {i}"),
            ExtendedError::InvalidPieceLength { expected, actual } => write!(
                f,
                "metadata piece length {actual} does not match expected {expected}"
            ),
            ExtendedError::TotalSizeMismatch { expected, actual } => write!(
                f,
                "metadata total_size {actual} does not match expected {expected}"
            ),
            ExtendedError::InfoHashMismatch => {
                write!(f, "assembled metadata SHA-1 does not match target info_hash")
            }
            ExtendedError::IncompleteMetadata => write!(f, "metadata assembly is not yet complete"),
        }
    }
}

impl std::error::Error for ExtendedError {}

/// BEP-10 extended handshake dictionary (`ext_id = 0`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ExtendedHandshake {
    pub extensions: BTreeMap<String, u8>,
    pub metadata_size: Option<usize>,
    pub listen_port: Option<u16>,
    pub client: Option<String>,
}

impl ExtendedHandshake {
    /// Builds ByTorrent's default BEP-10 handshake advertising `ut_metadata` and `ut_pex`.
    pub fn local(metadata_size: Option<usize>, listen_port: Option<u16>) -> Self {
        let mut extensions = BTreeMap::new();
        extensions.insert("ut_metadata".to_string(), LOCAL_UT_METADATA_ID);
        extensions.insert("ut_pex".to_string(), LOCAL_UT_PEX_ID);
        Self {
            extensions,
            metadata_size,
            listen_port,
            client: Some("ByTorrent/0.1".to_string()),
        }
    }

    pub fn ut_metadata_id(&self) -> Option<u8> {
        self.extensions.get("ut_metadata").copied().filter(|&id| id != 0)
    }

    pub fn ut_pex_id(&self) -> Option<u8> {
        self.extensions.get("ut_pex").copied().filter(|&id| id != 0)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut root = BTreeMap::new();
        let mut m = BTreeMap::new();
        for (name, &id) in &self.extensions {
            m.insert(name.as_bytes().to_vec(), BencodeValue::Int(id as i64));
        }
        root.insert(b"m".to_vec(), BencodeValue::Dict(m));
        if let Some(size) = self.metadata_size {
            root.insert(b"metadata_size".to_vec(), BencodeValue::Int(size as i64));
        }
        if let Some(port) = self.listen_port {
            root.insert(b"p".to_vec(), BencodeValue::Int(port as i64));
        }
        if let Some(v) = &self.client {
            root.insert(b"v".to_vec(), BencodeValue::Bytes(v.as_bytes().to_vec()));
        }
        bencode::encode(&BencodeValue::Dict(root))
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ExtendedError> {
        let val = bencode::decode(payload)?;
        let dict = val.as_dict().ok_or(ExtendedError::InvalidField("root"))?;

        let mut extensions = BTreeMap::new();
        if let Some(m_val) = dict.get(&b"m"[..]) {
            let m_dict = m_val.as_dict().ok_or(ExtendedError::InvalidField("m"))?;
            for (k, v) in m_dict {
                let name = std::str::from_utf8(k)
                    .map_err(|_| ExtendedError::InvalidField("m key"))?;
                let id_i64 = v.as_int().ok_or(ExtendedError::InvalidField("m value"))?;
                let id = u8::try_from(id_i64).map_err(|_| ExtendedError::InvalidField("m id"))?;
                extensions.insert(name.to_string(), id);
            }
        }

        let metadata_size = match dict.get(&b"metadata_size"[..]) {
            Some(v) => {
                let n = v
                    .as_int()
                    .ok_or(ExtendedError::InvalidField("metadata_size"))?;
                if n <= 0 {
                    return Err(ExtendedError::InvalidField("metadata_size"));
                }
                let size = usize::try_from(n)
                    .map_err(|_| ExtendedError::InvalidField("metadata_size"))?;
                if size > MAX_METADATA_SIZE {
                    return Err(ExtendedError::MetadataTooLarge(size));
                }
                Some(size)
            }
            None => None,
        };

        let listen_port = match dict.get(&b"p"[..]) {
            Some(v) => {
                let n = v.as_int().ok_or(ExtendedError::InvalidField("p"))?;
                Some(u16::try_from(n).map_err(|_| ExtendedError::InvalidField("p"))?)
            }
            None => None,
        };

        let client = dict
            .get(&b"v"[..])
            .and_then(BencodeValue::as_str)
            .map(ToString::to_string);

        Ok(Self {
            extensions,
            metadata_size,
            listen_port,
            client,
        })
    }
}

/// BEP-9 `ut_metadata` message types.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MetadataMessage {
    /// `msg_type = 0` — ask peer for 16 KiB metadata piece `piece`.
    Request { piece: usize },
    /// `msg_type = 1` — deliver one metadata piece followed by raw bytes.
    Data {
        piece: usize,
        total_size: usize,
        data: Vec<u8>,
    },
    /// `msg_type = 2` — peer refused/does not have the requested piece.
    Reject { piece: usize },
}

impl MetadataMessage {
    pub fn encode(&self) -> Vec<u8> {
        let mut dict = BTreeMap::new();
        match self {
            MetadataMessage::Request { piece } => {
                dict.insert(b"msg_type".to_vec(), BencodeValue::Int(0));
                dict.insert(b"piece".to_vec(), BencodeValue::Int(*piece as i64));
                bencode::encode(&BencodeValue::Dict(dict))
            }
            MetadataMessage::Data {
                piece,
                total_size,
                data,
            } => {
                dict.insert(b"msg_type".to_vec(), BencodeValue::Int(1));
                dict.insert(b"piece".to_vec(), BencodeValue::Int(*piece as i64));
                dict.insert(
                    b"total_size".to_vec(),
                    BencodeValue::Int(*total_size as i64),
                );
                let mut out = bencode::encode(&BencodeValue::Dict(dict));
                out.extend_from_slice(data);
                out
            }
            MetadataMessage::Reject { piece } => {
                dict.insert(b"msg_type".to_vec(), BencodeValue::Int(2));
                dict.insert(b"piece".to_vec(), BencodeValue::Int(*piece as i64));
                bencode::encode(&BencodeValue::Dict(dict))
            }
        }
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ExtendedError> {
        // BEP-9 `data` messages concatenate a bencoded dict immediately followed by raw bytes.
        let dict_end = find_bencode_dict_end(payload)?;
        let header = bencode::decode(&payload[..dict_end])?;
        let dict = header
            .as_dict()
            .ok_or(ExtendedError::InvalidField("ut_metadata dict"))?;
        let trailing = &payload[dict_end..];

        let msg_type = dict
            .get(&b"msg_type"[..])
            .and_then(BencodeValue::as_int)
            .ok_or(ExtendedError::InvalidField("msg_type"))?;
        let piece_i64 = dict
            .get(&b"piece"[..])
            .and_then(BencodeValue::as_int)
            .ok_or(ExtendedError::InvalidField("piece"))?;
        let piece = usize::try_from(piece_i64).map_err(|_| ExtendedError::InvalidField("piece"))?;

        match msg_type {
            0 => Ok(MetadataMessage::Request { piece }),
            1 => {
                let total_i64 = dict
                    .get(&b"total_size"[..])
                    .and_then(BencodeValue::as_int)
                    .ok_or(ExtendedError::InvalidField("total_size"))?;
                if total_i64 <= 0 {
                    return Err(ExtendedError::InvalidField("total_size"));
                }
                let total_size = usize::try_from(total_i64)
                    .map_err(|_| ExtendedError::InvalidField("total_size"))?;
                if total_size > MAX_METADATA_SIZE {
                    return Err(ExtendedError::MetadataTooLarge(total_size));
                }
                Ok(MetadataMessage::Data {
                    piece,
                    total_size,
                    data: trailing.to_vec(),
                })
            }
            2 => Ok(MetadataMessage::Reject { piece }),
            _ => Err(ExtendedError::InvalidField("msg_type")),
        }
    }
}

/// Assembles BEP-9 metadata pieces and verifies SHA-1 against the magnet `InfoHash`.
#[derive(Clone, Debug)]
pub struct MetadataAssembler {
    expected_hash: InfoHash,
    total_size: usize,
    piece_count: usize,
    received: Vec<bool>,
    buffer: Vec<u8>,
}

impl MetadataAssembler {
    pub fn new(expected_hash: InfoHash, total_size: usize) -> Result<Self, ExtendedError> {
        if total_size == 0 {
            return Err(ExtendedError::InvalidField("metadata_size"));
        }
        if total_size > MAX_METADATA_SIZE {
            return Err(ExtendedError::MetadataTooLarge(total_size));
        }
        let piece_count = total_size.div_ceil(METADATA_PIECE_SIZE);
        Ok(Self {
            expected_hash,
            total_size,
            piece_count,
            received: vec![false; piece_count],
            buffer: vec![0u8; total_size],
        })
    }

    pub fn piece_count(&self) -> usize {
        self.piece_count
    }

    pub fn total_size(&self) -> usize {
        self.total_size
    }

    pub fn missing_pieces(&self) -> Vec<usize> {
        self.received
            .iter()
            .enumerate()
            .filter_map(|(idx, &done)| if !done { Some(idx) } else { None })
            .collect()
    }

    pub fn is_complete(&self) -> bool {
        self.received.iter().all(|&done| done)
    }

    /// Inserts one BEP-9 piece payload. Returns `Ok(true)` if the entire metadata is now present.
    pub fn add_piece(
        &mut self,
        piece: usize,
        total_size: usize,
        data: &[u8],
    ) -> Result<bool, ExtendedError> {
        if total_size != self.total_size {
            return Err(ExtendedError::TotalSizeMismatch {
                expected: self.total_size,
                actual: total_size,
            });
        }
        if piece >= self.piece_count {
            return Err(ExtendedError::InvalidPieceIndex(piece));
        }
        let start = piece * METADATA_PIECE_SIZE;
        let expected_len = (self.total_size - start).min(METADATA_PIECE_SIZE);
        if data.len() != expected_len {
            return Err(ExtendedError::InvalidPieceLength {
                expected: expected_len,
                actual: data.len(),
            });
        }
        self.buffer[start..start + expected_len].copy_from_slice(data);
        self.received[piece] = true;
        Ok(self.is_complete())
    }

    /// Builds a valid `.torrent` file byte payload preserving the EXACT verified raw `info` bytes.
    pub fn to_torrent_bytes(
        &self,
        announce: Option<String>,
        trackers: &[String],
    ) -> Result<Vec<u8>, ExtendedError> {
        if !self.is_complete() {
            return Err(ExtendedError::IncompleteMetadata);
        }
        let digest: [u8; 20] = Sha1::digest(&self.buffer).into();
        if digest != *self.expected_hash.as_bytes() {
            return Err(ExtendedError::InfoHashMismatch);
        }

        // Build a synthetic top-level `.torrent` dict preserving the EXACT raw `info` bytes.
        let mut out = Vec::with_capacity(self.buffer.len() + 128);
        out.push(b'd');
        if let Some(primary) = announce
            .as_deref()
            .or_else(|| trackers.first().map(String::as_str))
        {
            out.extend_from_slice(&encode_bytes_raw(b"announce"));
            out.extend_from_slice(&encode_bytes_raw(primary.as_bytes()));
        }
        if !trackers.is_empty() {
            out.extend_from_slice(&encode_bytes_raw(b"announce-list"));
            out.push(b'l');
            for tr in trackers {
                out.push(b'l');
                out.extend_from_slice(&encode_bytes_raw(tr.as_bytes()));
                out.push(b'e');
            }
            out.push(b'e');
        }
        out.extend_from_slice(&encode_bytes_raw(b"info"));
        out.extend_from_slice(&self.buffer);
        out.push(b'e');
        Ok(out)
    }

    /// Verifies `SHA-1(info_bytes) == expected_hash` and wraps it into a validated [`TorrentMetadata`].
    pub fn finalize(
        &self,
        announce: Option<String>,
        trackers: &[String],
    ) -> Result<TorrentMetadata, ExtendedError> {
        let out = self.to_torrent_bytes(announce, trackers)?;
        Ok(TorrentMetadata::from_bytes(&out)?)
    }
}

/// BEP-11 Peer Exchange (`ut_pex`) payload.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PexMessage {
    pub added: Vec<SocketAddr>,
    pub dropped: Vec<SocketAddr>,
    pub added_flags: Vec<u8>,
}

impl PexMessage {
    pub fn encode(&self) -> Vec<u8> {
        let mut dict = BTreeMap::new();
        let (added_v4, added_v6) = encode_compact_split(&self.added);
        let (dropped_v4, dropped_v6) = encode_compact_split(&self.dropped);

        if !added_v4.is_empty() {
            dict.insert(b"added".to_vec(), BencodeValue::Bytes(added_v4));
        }
        if !self.added_flags.is_empty() {
            dict.insert(b"added.f".to_vec(), BencodeValue::Bytes(self.added_flags.clone()));
        }
        if !added_v6.is_empty() {
            dict.insert(b"added6".to_vec(), BencodeValue::Bytes(added_v6));
        }
        if !dropped_v4.is_empty() {
            dict.insert(b"dropped".to_vec(), BencodeValue::Bytes(dropped_v4));
        }
        if !dropped_v6.is_empty() {
            dict.insert(b"dropped6".to_vec(), BencodeValue::Bytes(dropped_v6));
        }
        bencode::encode(&BencodeValue::Dict(dict))
    }

    pub fn decode(payload: &[u8]) -> Result<Self, ExtendedError> {
        let val = bencode::decode(payload)?;
        let dict = val
            .as_dict()
            .ok_or(ExtendedError::InvalidField("ut_pex root"))?;

        let mut added = Vec::new();
        let mut dropped = Vec::new();

        if let Some(raw) = dict.get(&b"added"[..]).and_then(BencodeValue::as_bytes) {
            added.extend(decode_compact_v4(raw)?);
        }
        if let Some(raw) = dict.get(&b"added6"[..]).and_then(BencodeValue::as_bytes) {
            added.extend(decode_compact_v6(raw)?);
        }
        if let Some(raw) = dict.get(&b"dropped"[..]).and_then(BencodeValue::as_bytes) {
            dropped.extend(decode_compact_v4(raw)?);
        }
        if let Some(raw) = dict.get(&b"dropped6"[..]).and_then(BencodeValue::as_bytes) {
            dropped.extend(decode_compact_v6(raw)?);
        }
        let added_flags = dict
            .get(&b"added.f"[..])
            .and_then(BencodeValue::as_bytes)
            .map(|b| b.to_vec())
            .unwrap_or_default();

        Ok(Self {
            added,
            dropped,
            added_flags,
        })
    }
}

fn encode_bytes_raw(b: &[u8]) -> Vec<u8> {
    let mut out = format!("{}:", b.len()).into_bytes();
    out.extend_from_slice(b);
    out
}

fn encode_compact_split(addrs: &[SocketAddr]) -> (Vec<u8>, Vec<u8>) {
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    for addr in addrs {
        match addr {
            SocketAddr::V4(a) => {
                v4.extend_from_slice(&a.ip().octets());
                v4.extend_from_slice(&a.port().to_be_bytes());
            }
            SocketAddr::V6(a) => {
                v6.extend_from_slice(&a.ip().octets());
                v6.extend_from_slice(&a.port().to_be_bytes());
            }
        }
    }
    (v4, v6)
}

fn decode_compact_v4(raw: &[u8]) -> Result<Vec<SocketAddr>, ExtendedError> {
    if raw.len() % 6 != 0 {
        return Err(ExtendedError::InvalidField("compact IPv4 peer list"));
    }
    Ok(raw
        .chunks_exact(6)
        .map(|c| {
            let ip = Ipv4Addr::new(c[0], c[1], c[2], c[3]);
            let port = u16::from_be_bytes([c[4], c[5]]);
            SocketAddr::new(IpAddr::V4(ip), port)
        })
        .collect())
}

fn decode_compact_v6(raw: &[u8]) -> Result<Vec<SocketAddr>, ExtendedError> {
    if raw.len() % 18 != 0 {
        return Err(ExtendedError::InvalidField("compact IPv6 peer list"));
    }
    Ok(raw
        .chunks_exact(18)
        .map(|c| {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&c[..16]);
            let port = u16::from_be_bytes([c[16], c[17]]);
            SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), port)
        })
        .collect())
}

/// Finds the exact end offset of a leading bencoded dictionary without rejecting trailing raw bytes.
fn find_bencode_dict_end(input: &[u8]) -> Result<usize, ExtendedError> {
    if input.first() != Some(&b'd') {
        return Err(ExtendedError::InvalidField("expected bencode dict"));
    }
    let mut pos = 0usize;
    skip_bencode_value(input, &mut pos, 0)?;
    Ok(pos)
}

fn skip_bencode_value(input: &[u8], pos: &mut usize, depth: usize) -> Result<(), ExtendedError> {
    if depth > bencode::MAX_DEPTH {
        return Err(ExtendedError::Bencode(BencodeError::MaxDepthExceeded));
    }
    let &b = input
        .get(*pos)
        .ok_or(ExtendedError::Bencode(BencodeError::UnexpectedEof))?;
    match b {
        b'i' => {
            *pos += 1;
            let rel = input
                .get(*pos..)
                .and_then(|s| s.iter().position(|&c| c == b'e'))
                .ok_or(ExtendedError::Bencode(BencodeError::UnexpectedEof))?;
            *pos += rel + 1;
            Ok(())
        }
        b'l' | b'd' => {
            *pos += 1;
            loop {
                let &next = input
                    .get(*pos)
                    .ok_or(ExtendedError::Bencode(BencodeError::UnexpectedEof))?;
                if next == b'e' {
                    *pos += 1;
                    return Ok(());
                }
                skip_bencode_value(input, pos, depth + 1)?;
            }
        }
        b'0'..=b'9' => {
            let rest = input
                .get(*pos..)
                .ok_or(ExtendedError::Bencode(BencodeError::UnexpectedEof))?;
            let colon = rest
                .iter()
                .position(|&c| c == b':')
                .ok_or(ExtendedError::Bencode(BencodeError::InvalidLength { pos: *pos }))?;
            let len_str = std::str::from_utf8(&rest[..colon])
                .map_err(|_| ExtendedError::Bencode(BencodeError::InvalidLength { pos: *pos }))?;
            let len = len_str
                .parse::<usize>()
                .map_err(|_| ExtendedError::Bencode(BencodeError::InvalidLength { pos: *pos }))?;
            let next_pos = pos
                .checked_add(colon + 1)
                .and_then(|n| n.checked_add(len))
                .ok_or(ExtendedError::Bencode(BencodeError::UnexpectedEof))?;
            if next_pos > input.len() {
                return Err(ExtendedError::Bencode(BencodeError::UnexpectedEof));
            }
            *pos = next_pos;
            Ok(())
        }
        byte => Err(ExtendedError::Bencode(BencodeError::InvalidByte {
            pos: *pos,
            byte,
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_info_dict() -> (Vec<u8>, InfoHash) {
        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), BencodeValue::Int(10));
        info.insert(b"name".to_vec(), BencodeValue::Bytes(b"hello.txt".to_vec()));
        info.insert(b"piece length".to_vec(), BencodeValue::Int(16384));
        info.insert(b"pieces".to_vec(), BencodeValue::Bytes(vec![0xAA; 20]));
        let raw = bencode::encode(&BencodeValue::Dict(info));
        let hash = InfoHash(Sha1::digest(&raw).into());
        (raw, hash)
    }

    #[test]
    fn extended_handshake_roundtrip() {
        let hs = ExtendedHandshake::local(Some(21_857), Some(6881));
        let encoded = hs.encode();
        let decoded = ExtendedHandshake::decode(&encoded).unwrap();
        assert_eq!(decoded.ut_metadata_id(), Some(LOCAL_UT_METADATA_ID));
        assert_eq!(decoded.ut_pex_id(), Some(LOCAL_UT_PEX_ID));
        assert_eq!(decoded.metadata_size, Some(21_857));
        assert_eq!(decoded.listen_port, Some(6881));
        assert_eq!(decoded.client.as_deref(), Some("ByTorrent/0.1"));
    }

    #[test]
    fn metadata_message_and_assembler_verify_sha1() {
        let (raw_info, hash) = sample_info_dict();
        let msg = MetadataMessage::Data {
            piece: 0,
            total_size: raw_info.len(),
            data: raw_info.clone(),
        };
        let encoded = msg.encode();
        let decoded = MetadataMessage::decode(&encoded).unwrap();
        assert_eq!(decoded, msg);

        let mut asm = MetadataAssembler::new(hash, raw_info.len()).unwrap();
        assert_eq!(asm.missing_pieces(), vec![0]);
        assert!(asm.add_piece(0, raw_info.len(), &raw_info).unwrap());
        let meta = asm
            .finalize(Some("http://tracker.example/announce".to_string()), &[])
            .unwrap();
        assert_eq!(meta.info_hash, hash);
        assert_eq!(meta.name, "hello.txt");
        assert_eq!(meta.total_length, 10);

        // Wrong info_hash must fail SHA-1 verification.
        let mut bad_asm = MetadataAssembler::new(InfoHash([0x00; 20]), raw_info.len()).unwrap();
        bad_asm.add_piece(0, raw_info.len(), &raw_info).unwrap();
        assert_eq!(
            bad_asm.finalize(None, &[]),
            Err(ExtendedError::InfoHashMismatch)
        );
    }

    #[test]
    fn pex_roundtrips_ipv4_and_ipv6_and_rejects_bad_lengths() {
        let v4: SocketAddr = "203.0.113.10:6881".parse().unwrap();
        let v6: SocketAddr = "[2001:db8::42]:51413".parse().unwrap();
        let pex = PexMessage {
            added: vec![v4, v6],
            dropped: vec![v4],
            added_flags: vec![0x01, 0x02],
        };
        let decoded = PexMessage::decode(&pex.encode()).unwrap();
        assert_eq!(decoded, pex);

        let bad = b"d5:added5:12345e"; // 5 bytes is not a multiple of 6
        assert!(matches!(
            PexMessage::decode(bad),
            Err(ExtendedError::InvalidField(_))
        ));
    }
}
