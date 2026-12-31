// Strict, bounds-checked Bencode parser & encoder (BEP-3).
//
// Bencode has only 4 types:
//   1. Byte string : `<length>:<raw bytes>`     e.g. `4:spam`
//   2. Integer     : `i<base-10 int>e`          e.g. `i42e`, `i-7e`, `i0e`
//   3. List        : `l<items...>e`             e.g. `l4:spami42ee`
//   4. Dictionary  : `d<key><val>...e`          keys are sorted byte strings
//
// Security notes (untrusted `.torrent` / tracker input):
//   - Zero panics or unchecked slicing; every error returns `BencodeError`.
//   - Rejects leading zeros (`i03e`, `03:abc`), negative zero (`i-0e`),
//     truncated lengths, duplicate/unsorted dict keys, and trailing garbage.
//   - Caps nesting depth (`MAX_DEPTH = 64`) to block stack-overflow bombs.

use std::collections::BTreeMap;
use std::fmt;

/// Maximum nesting depth for lists/dictionaries to guard against DoS bombs.
pub const MAX_DEPTH: usize = 64;

/// Decoded bencode value (owned types keep the API simple and portable).
/// `BTreeMap` keeps dictionary keys sorted lexicographically by raw bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BencodeValue {
    Bytes(Vec<u8>),
    Int(i64),
    List(Vec<BencodeValue>),
    Dict(BTreeMap<Vec<u8>, BencodeValue>),
}

impl BencodeValue {
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            BencodeValue::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        self.as_bytes().and_then(|b| std::str::from_utf8(b).ok())
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            BencodeValue::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[BencodeValue]> {
        match self {
            BencodeValue::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_dict(&self) -> Option<&BTreeMap<Vec<u8>, BencodeValue>> {
        match self {
            BencodeValue::Dict(map) => Some(map),
            _ => None,
        }
    }
}

/// Errors produced when decoding malformed or malicious bencode.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BencodeError {
    UnexpectedEof,
    InvalidByte { pos: usize, byte: u8 },
    InvalidInteger { pos: usize },
    InvalidLength { pos: usize },
    MaxDepthExceeded,
    NonStringDictKey { pos: usize },
    DuplicateOrUnsortedKey { pos: usize },
    TrailingBytes { pos: usize },
}

impl fmt::Display for BencodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BencodeError::UnexpectedEof => write!(f, "unexpected end of bencode input"),
            BencodeError::InvalidByte { pos, byte } => {
                write!(f, "unexpected byte 0x{byte:02x} at position {pos}")
            }
            BencodeError::InvalidInteger { pos } => write!(f, "invalid integer at position {pos}"),
            BencodeError::InvalidLength { pos } => {
                write!(f, "invalid string length at position {pos}")
            }
            BencodeError::MaxDepthExceeded => {
                write!(f, "bencode nesting exceeded max depth ({MAX_DEPTH})")
            }
            BencodeError::NonStringDictKey { pos } => {
                write!(f, "dictionary key must be a byte string at position {pos}")
            }
            BencodeError::DuplicateOrUnsortedKey { pos } => {
                write!(f, "dictionary keys must be strictly sorted and unique at position {pos}")
            }
            BencodeError::TrailingBytes { pos } => {
                write!(f, "unexpected trailing bytes starting at position {pos}")
            }
        }
    }
}

impl std::error::Error for BencodeError {}

/// Decodes a complete bencode buffer, rejecting any trailing bytes.
pub fn decode(input: &[u8]) -> Result<BencodeValue, BencodeError> {
    let mut decoder = Decoder { input, pos: 0 };
    let value = decoder.parse_value(0)?;
    if decoder.pos != input.len() {
        return Err(BencodeError::TrailingBytes { pos: decoder.pos });
    }
    Ok(value)
}

/// Finds the exact raw byte slice of a value inside a top-level bencode dictionary.
///
/// Why this exists: BitTorrent's `info_hash` MUST be the SHA-1 hash of the exact
/// original bytes of the `info` dictionary from the `.torrent` file — not a re-encoded copy!
pub fn find_raw_dict_value<'a>(
    input: &'a [u8],
    target_key: &[u8],
) -> Result<Option<&'a [u8]>, BencodeError> {
    let mut decoder = Decoder { input, pos: 0 };
    let first = decoder.peek().ok_or(BencodeError::UnexpectedEof)?;
    if first != b'd' {
        return Err(BencodeError::InvalidByte {
            pos: decoder.pos,
            byte: first,
        });
    }
    decoder.pos += 1; // consume 'd'

    let mut prev_key: Option<Vec<u8>> = None;
    loop {
        let next = decoder.peek().ok_or(BencodeError::UnexpectedEof)?;
        if next == b'e' {
            decoder.pos += 1;
            if decoder.pos != input.len() {
                return Err(BencodeError::TrailingBytes { pos: decoder.pos });
            }
            return Ok(None);
        }

        let key_pos = decoder.pos;
        let key = decoder.parse_bytes()?;
        if let Some(prev) = &prev_key {
            if key <= *prev {
                return Err(BencodeError::DuplicateOrUnsortedKey { pos: key_pos });
            }
        }
        let is_target = key.as_slice() == target_key;
        prev_key = Some(key);

        let val_start = decoder.pos;
        let _val = decoder.parse_value(1)?;
        let val_end = decoder.pos;

        if is_target {
            return Ok(Some(&input[val_start..val_end]));
        }
    }
}

/// Encodes a `BencodeValue` back into canonical bencode bytes.
pub fn encode(value: &BencodeValue) -> Vec<u8> {
    let mut out = Vec::new();
    encode_into(value, &mut out);
    out
}

fn encode_into(value: &BencodeValue, out: &mut Vec<u8>) {
    match value {
        BencodeValue::Bytes(bytes) => {
            out.extend_from_slice(bytes.len().to_string().as_bytes());
            out.push(b':');
            out.extend_from_slice(bytes);
        }
        BencodeValue::Int(n) => {
            out.push(b'i');
            out.extend_from_slice(n.to_string().as_bytes());
            out.push(b'e');
        }
        BencodeValue::List(items) => {
            out.push(b'l');
            for item in items {
                encode_into(item, out);
            }
            out.push(b'e');
        }
        BencodeValue::Dict(map) => {
            out.push(b'd');
            for (k, v) in map {
                out.extend_from_slice(k.len().to_string().as_bytes());
                out.push(b':');
                out.extend_from_slice(k);
                encode_into(v, out);
            }
            out.push(b'e');
        }
    }
}

struct Decoder<'a> {
    input: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    fn peek(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Result<BencodeValue, BencodeError> {
        if depth > MAX_DEPTH {
            return Err(BencodeError::MaxDepthExceeded);
        }
        let byte = self.peek().ok_or(BencodeError::UnexpectedEof)?;
        match byte {
            b'i' => self.parse_int().map(BencodeValue::Int),
            b'l' => self.parse_list(depth + 1).map(BencodeValue::List),
            b'd' => self.parse_dict(depth + 1).map(BencodeValue::Dict),
            b'0'..=b'9' => self.parse_bytes().map(BencodeValue::Bytes),
            _ => Err(BencodeError::InvalidByte { pos: self.pos, byte }),
        }
    }

    fn parse_int(&mut self) -> Result<i64, BencodeError> {
        let start = self.pos;
        self.pos += 1; // consume 'i'

        let rest = self.input.get(self.pos..).ok_or(BencodeError::UnexpectedEof)?;
        let end_rel = rest
            .iter()
            .position(|&b| b == b'e')
            .ok_or(BencodeError::UnexpectedEof)?;
        let digits = &rest[..end_rel];
        self.pos += end_rel + 1; // consume digits and 'e'

        // Empty `ie` is invalid.
        if digits.is_empty() {
            return Err(BencodeError::InvalidInteger { pos: start });
        }
        // Negative zero `i-0e` and bare minus `i-e` are invalid.
        if digits == b"-" || digits == b"-0" {
            return Err(BencodeError::InvalidInteger { pos: start });
        }
        // Leading zeros like `i03e` or `i-03e` are invalid (only `i0e` is allowed).
        if (digits.len() > 1 && digits[0] == b'0')
            || (digits.len() > 2 && digits[0] == b'-' && digits[1] == b'0')
        {
            return Err(BencodeError::InvalidInteger { pos: start });
        }
        // Allow only optional leading '-' followed by ASCII digits (rejects `+5`, spaces, etc.).
        let check = if digits[0] == b'-' { &digits[1..] } else { digits };
        if !check.iter().all(|b| b.is_ascii_digit()) {
            return Err(BencodeError::InvalidInteger { pos: start });
        }

        let s = std::str::from_utf8(digits).map_err(|_| BencodeError::InvalidInteger { pos: start })?;
        s.parse::<i64>()
            .map_err(|_| BencodeError::InvalidInteger { pos: start })
    }

    fn parse_bytes(&mut self) -> Result<Vec<u8>, BencodeError> {
        let start = self.pos;
        let rest = self.input.get(self.pos..).ok_or(BencodeError::UnexpectedEof)?;
        let colon_rel = rest
            .iter()
            .position(|&b| b == b':')
            .ok_or(BencodeError::InvalidLength { pos: start })?;
        let len_bytes = &rest[..colon_rel];

        if len_bytes.is_empty() || !len_bytes.iter().all(|b| b.is_ascii_digit()) {
            return Err(BencodeError::InvalidLength { pos: start });
        }
        // Reject leading zero lengths like `03:abc` (only `0:` is valid).
        if len_bytes.len() > 1 && len_bytes[0] == b'0' {
            return Err(BencodeError::InvalidLength { pos: start });
        }

        let len_str =
            std::str::from_utf8(len_bytes).map_err(|_| BencodeError::InvalidLength { pos: start })?;
        let len = len_str
            .parse::<usize>()
            .map_err(|_| BencodeError::InvalidLength { pos: start })?;

        let data_start = self
            .pos
            .checked_add(colon_rel + 1)
            .ok_or(BencodeError::InvalidLength { pos: start })?;
        let data_end = data_start
            .checked_add(len)
            .ok_or(BencodeError::UnexpectedEof)?;
        let slice = self
            .input
            .get(data_start..data_end)
            .ok_or(BencodeError::UnexpectedEof)?;

        self.pos = data_end;
        Ok(slice.to_vec())
    }

    fn parse_list(&mut self, depth: usize) -> Result<Vec<BencodeValue>, BencodeError> {
        if depth > MAX_DEPTH {
            return Err(BencodeError::MaxDepthExceeded);
        }
        self.pos += 1; // consume 'l'
        let mut items = Vec::new();
        loop {
            let next = self.peek().ok_or(BencodeError::UnexpectedEof)?;
            if next == b'e' {
                self.pos += 1;
                return Ok(items);
            }
            items.push(self.parse_value(depth)?);
        }
    }

    fn parse_dict(
        &mut self,
        depth: usize,
    ) -> Result<BTreeMap<Vec<u8>, BencodeValue>, BencodeError> {
        if depth > MAX_DEPTH {
            return Err(BencodeError::MaxDepthExceeded);
        }
        self.pos += 1; // consume 'd'
        let mut map = BTreeMap::new();
        let mut prev_key: Option<Vec<u8>> = None;

        loop {
            let next = self.peek().ok_or(BencodeError::UnexpectedEof)?;
            if next == b'e' {
                self.pos += 1;
                return Ok(map);
            }
            if !next.is_ascii_digit() {
                return Err(BencodeError::NonStringDictKey { pos: self.pos });
            }

            let key_pos = self.pos;
            let key = self.parse_bytes()?;
            if let Some(prev) = &prev_key {
                if key <= *prev {
                    return Err(BencodeError::DuplicateOrUnsortedKey { pos: key_pos });
                }
            }
            let value = self.parse_value(depth)?;
            prev_key = Some(key.clone());
            map.insert(key, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_valid_primitives() {
        assert_eq!(decode(b"i0e").unwrap(), BencodeValue::Int(0));
        assert_eq!(decode(b"i42e").unwrap(), BencodeValue::Int(42));
        assert_eq!(decode(b"i-17e").unwrap(), BencodeValue::Int(-17));
        assert_eq!(decode(b"0:").unwrap(), BencodeValue::Bytes(vec![]));
        assert_eq!(decode(b"4:spam").unwrap(), BencodeValue::Bytes(b"spam".to_vec()));
    }

    #[test]
    fn decodes_and_roundtrips_nested_dict() {
        let raw = b"d8:announce15:http://a.test/a4:infod6:lengthi1024e4:listl4:spami3eeee";
        let val = decode(raw).unwrap();
        assert_eq!(encode(&val), raw);
        let dict = val.as_dict().unwrap();
        assert_eq!(dict.get(&b"announce"[..]).unwrap().as_str(), Some("http://a.test/a"));
    }

    #[test]
    fn finds_exact_raw_info_slice() {
        let valid = b"d8:announce15:http://a.test/a4:infod6:lengthi1024e4:name4:testee";
        let info = find_raw_dict_value(valid, b"info").unwrap().unwrap();
        assert_eq!(info, b"d6:lengthi1024e4:name4:teste");
    }

    #[test]
    fn rejects_malformed_and_malicious_inputs() {
        assert!(matches!(decode(b"ie"), Err(BencodeError::InvalidInteger { .. })));
        assert!(matches!(decode(b"i03e"), Err(BencodeError::InvalidInteger { .. })));
        assert!(matches!(decode(b"i-0e"), Err(BencodeError::InvalidInteger { .. })));
        assert!(matches!(decode(b"i+5e"), Err(BencodeError::InvalidInteger { .. })));
        assert!(matches!(decode(b"03:abc"), Err(BencodeError::InvalidLength { .. })));
        assert!(matches!(decode(b"99:short"), Err(BencodeError::UnexpectedEof)));
        assert!(matches!(decode(b"i1eextra"), Err(BencodeError::TrailingBytes { .. })));
        assert!(matches!(decode(b"di1e4:spame"), Err(BencodeError::NonStringDictKey { .. })));
        assert!(matches!(decode(b"d1:bi1e1:ai2ee"), Err(BencodeError::DuplicateOrUnsortedKey { .. })));
        assert!(matches!(decode(b"d1:ai1e1:ai2ee"), Err(BencodeError::DuplicateOrUnsortedKey { .. })));

        // Nesting bomb: deeper than MAX_DEPTH must fail cleanly, never stack-overflow!
        let mut bomb = vec![b'l'; MAX_DEPTH + 10];
        bomb.extend(vec![b'e'; MAX_DEPTH + 10]);
        assert!(matches!(decode(&bomb), Err(BencodeError::MaxDepthExceeded)));
    }
}
