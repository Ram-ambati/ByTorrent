// Magnet URI parser (BEP-9 / `xt=urn:btih:`).
//
// Supports both standard `info_hash` encodings:
//   - 40-character hex (case-insensitive)
//   - 32-character Base32 (RFC 4648, case-insensitive)
//
// Also extracts optional:
//   - `dn`: display name (percent-decoded UTF-8)
//   - `tr`: tracker URLs (percent-decoded, deduplicated in order)
//   - `x.pe`: direct peer hints (`host:port` or `[ipv6]:port`)
//
// Zero external crates — pure Rust, bounds-checked, zero panics on untrusted URIs.

use std::fmt;

use super::metainfo::InfoHash;

/// Parsed fields of a BitTorrent v1 magnet link.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MagnetLink {
    pub info_hash: InfoHash,
    pub display_name: Option<String>,
    pub trackers: Vec<String>,
    pub peer_hints: Vec<String>,
}

/// Errors produced when parsing malformed magnet URIs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MagnetError {
    InvalidScheme,
    MissingInfoHash,
    InvalidInfoHash(String),
    InvalidEncoding(String),
    ConflictingInfoHashes,
}

impl fmt::Display for MagnetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MagnetError::InvalidScheme => write!(f, "magnet URI must start with 'magnet:?'"),
            MagnetError::MissingInfoHash => write!(f, "magnet URI is missing 'xt=urn:btih:...'"),
            MagnetError::InvalidInfoHash(s) => write!(f, "invalid btih info_hash: '{s}'"),
            MagnetError::InvalidEncoding(s) => write!(f, "invalid percent-encoding in '{s}'"),
            MagnetError::ConflictingInfoHashes => {
                write!(f, "magnet URI contains conflicting btih info_hash values")
            }
        }
    }
}

impl std::error::Error for MagnetError {}

impl MagnetLink {
    /// Parses a `magnet:?...` URI into a validated [`MagnetLink`].
    pub fn parse(uri: &str) -> Result<Self, MagnetError> {
        let trimmed = uri.trim();
        let query = trimmed
            .strip_prefix("magnet:?")
            .ok_or(MagnetError::InvalidScheme)?;

        let mut info_hash: Option<InfoHash> = None;
        let mut display_name: Option<String> = None;
        let mut trackers: Vec<String> = Vec::new();
        let mut peer_hints: Vec<String> = Vec::new();

        for part in query.split('&') {
            if part.is_empty() {
                continue;
            }
            let (key, raw_val) = match part.split_once('=') {
                Some((k, v)) => (k, v),
                None => continue,
            };

            if key == "xt" || key.starts_with("xt.") {
                let decoded = percent_decode_str(raw_val)?;
                if let Some(btih) = decoded
                    .strip_prefix("urn:btih:")
                    .or_else(|| decoded.strip_prefix("URN:BTIH:"))
                {
                    let parsed = parse_info_hash(btih)?;
                    if let Some(existing) = info_hash {
                        if existing != parsed {
                            return Err(MagnetError::ConflictingInfoHashes);
                        }
                    } else {
                        info_hash = Some(parsed);
                    }
                }
            } else if key == "dn" {
                let decoded = percent_decode_str(raw_val)?;
                if !decoded.is_empty() {
                    display_name = Some(decoded);
                }
            } else if key == "tr" || key.starts_with("tr.") {
                let decoded = percent_decode_str(raw_val)?;
                if !decoded.is_empty() && !trackers.contains(&decoded) {
                    trackers.push(decoded);
                }
            } else if key == "x.pe" {
                let decoded = percent_decode_str(raw_val)?;
                if !decoded.is_empty() && !peer_hints.contains(&decoded) {
                    peer_hints.push(decoded);
                }
            }
        }

        let info_hash = info_hash.ok_or(MagnetError::MissingInfoHash)?;
        Ok(Self {
            info_hash,
            display_name,
            trackers,
            peer_hints,
        })
    }

    /// Formats this magnet link back into a canonical `magnet:?xt=urn:btih:...` URI.
    pub fn to_uri(&self) -> String {
        let mut out = format!("magnet:?xt=urn:btih:{}", self.info_hash.to_hex());
        if let Some(name) = &self.display_name {
            out.push_str("&dn=");
            out.push_str(&percent_encode_component(name));
        }
        for tr in &self.trackers {
            out.push_str("&tr=");
            out.push_str(&percent_encode_component(tr));
        }
        for pe in &self.peer_hints {
            out.push_str("&x.pe=");
            out.push_str(&percent_encode_component(pe));
        }
        out
    }
}

/// Parses a 40-char hex or 32-char Base32 BitTorrent v1 info_hash.
pub fn parse_info_hash(raw: &str) -> Result<InfoHash, MagnetError> {
    let s = raw.trim();
    match s.len() {
        40 => decode_hex_20(s)
            .map(InfoHash)
            .ok_or_else(|| MagnetError::InvalidInfoHash(s.to_string())),
        32 => decode_base32_20(s)
            .map(InfoHash)
            .ok_or_else(|| MagnetError::InvalidInfoHash(s.to_string())),
        _ => Err(MagnetError::InvalidInfoHash(s.to_string())),
    }
}

fn decode_hex_20(s: &str) -> Option<[u8; 20]> {
    let bytes = s.as_bytes();
    if bytes.len() != 40 {
        return None;
    }
    let mut out = [0u8; 20];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decodes a 32-character RFC 4648 Base32 string into exactly 20 bytes (160 bits).
fn decode_base32_20(s: &str) -> Option<[u8; 20]> {
    let bytes = s.as_bytes();
    if bytes.len() != 32 {
        return None;
    }
    let mut out = [0u8; 20];
    let mut acc: u64 = 0;
    let mut bits: u32 = 0;
    let mut out_idx = 0usize;

    for &b in bytes {
        let val = match b {
            b'A'..=b'Z' => (b - b'A') as u64,
            b'a'..=b'z' => (b - b'a') as u64,
            b'2'..=b'7' => (b - b'2' + 26) as u64,
            _ => return None,
        };
        acc = (acc << 5) | val;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            if out_idx >= 20 {
                return None;
            }
            out[out_idx] = ((acc >> bits) & 0xFF) as u8;
            out_idx += 1;
        }
    }
    if out_idx == 20 && bits == 0 {
        Some(out)
    } else {
        None
    }
}

fn percent_decode_str(input: &str) -> Result<String, MagnetError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err(MagnetError::InvalidEncoding(input.to_string()));
                }
                let hi = hex_nibble(bytes[i + 1])
                    .ok_or_else(|| MagnetError::InvalidEncoding(input.to_string()))?;
                let lo = hex_nibble(bytes[i + 2])
                    .ok_or_else(|| MagnetError::InvalidEncoding(input.to_string()))?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| MagnetError::InvalidEncoding(input.to_string()))
}

fn percent_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_magnet_with_name_trackers_and_peers() {
        let uri = "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c\
            &dn=Big+Buck%20Bunny\
            &tr=http%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce\
            &tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce\
            &tr=http%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce\
            &x.pe=192.0.2.1%3A6881";

        let m = MagnetLink::parse(uri).unwrap();
        assert_eq!(
            m.info_hash.to_hex(),
            "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c"
        );
        assert_eq!(m.display_name.as_deref(), Some("Big Buck Bunny"));
        assert_eq!(
            m.trackers,
            vec![
                "http://tracker.opentrackr.org:1337/announce",
                "udp://tracker.opentrackr.org:1337/announce",
            ]
        );
        assert_eq!(m.peer_hints, vec!["192.0.2.1:6881"]);

        // Canonical round-trip.
        let reparsed = MagnetLink::parse(&m.to_uri()).unwrap();
        assert_eq!(reparsed, m);
    }

    #[test]
    fn parses_base32_info_hash() {
        // RFC 4648 base32 encoding of [0x01; 20] -> "AEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIB"
        let uri = "magnet:?xt=urn:btih:AEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIB";
        let m = MagnetLink::parse(uri).unwrap();
        assert_eq!(m.info_hash, InfoHash([0x01; 20]));
    }

    #[test]
    fn rejects_invalid_magnet_uris() {
        assert_eq!(
            MagnetLink::parse("http://example.com"),
            Err(MagnetError::InvalidScheme)
        );
        assert_eq!(
            MagnetLink::parse("magnet:?dn=NoHash"),
            Err(MagnetError::MissingInfoHash)
        );
        assert!(matches!(
            MagnetLink::parse("magnet:?xt=urn:btih:1234"),
            Err(MagnetError::InvalidInfoHash(_))
        ));
        assert!(matches!(
            MagnetLink::parse("magnet:?xt=urn:btih:zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"),
            Err(MagnetError::InvalidInfoHash(_))
        ));
        assert_eq!(
            MagnetLink::parse(
                "magnet:?xt=urn:btih:1111111111111111111111111111111111111111\
                 &xt.1=urn:btih:2222222222222222222222222222222222222222"
            ),
            Err(MagnetError::ConflictingInfoHashes)
        );
        assert!(matches!(
            MagnetLink::parse(
                "magnet:?xt=urn:btih:1111111111111111111111111111111111111111&dn=%ZZ"
            ),
            Err(MagnetError::InvalidEncoding(_))
        ));
    }
}
