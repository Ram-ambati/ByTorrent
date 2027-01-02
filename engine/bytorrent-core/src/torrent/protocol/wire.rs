// BitTorrent v1 Peer Wire Protocol (BEP-3):
//   - 68-byte handshake
//   - Length-prefixed peer messages over async Tokio streams
//
// Security notes (untrusted internet peers):
//   - Checks the 4-byte length prefix against MAX_MESSAGE_LEN (2 MiB) BEFORE allocating,
//     preventing OOM bombs from forged length headers (e.g. 0xFFFFFFFF).
//   - Strictly validates exact payload sizes for every message ID.
//   - Verifies remote peer `info_hash` matches our torrent during handshake.

use std::fmt;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;

use crate::torrent::metadata::metainfo::InfoHash;

/// Standard BitTorrent protocol header string (19 bytes).
pub const PROTOCOL_STRING: &[u8; 19] = b"BitTorrent protocol";

/// Fixed size of a BitTorrent v1 handshake: 1 + 19 + 8 + 20 + 20 = 68 bytes.
pub const HANDSHAKE_LEN: usize = 68;

/// Standard BitTorrent block request size (16 KiB).
pub const STANDARD_BLOCK_LEN: u32 = 16 * 1024;

/// Maximum allowed peer message body length (2 MiB) to block OOM DoS attacks.
pub const MAX_MESSAGE_LEN: u32 = 2 * 1024 * 1024;

/// Maximum allowed block length inside a `Request` or `Cancel` message (128 KiB).
pub const MAX_BLOCK_LEN: u32 = 128 * 1024;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// 68-byte BitTorrent v1 handshake.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Handshake {
    /// 8 extension/feature bytes (zeroed for v1 MVP; preserved for M8 DHT/PEX/BEP-10).
    pub reserved: [u8; 8],
    pub info_hash: InfoHash,
    pub peer_id: [u8; 20],
}

impl Handshake {
    pub fn new(info_hash: InfoHash, peer_id: [u8; 20]) -> Self {
        Self {
            reserved: [0u8; 8],
            info_hash,
            peer_id,
        }
    }

    /// Creates a handshake advertising BEP-10 extension protocol (`reserved[5] |= 0x10`)
    /// and optionally BEP-5 DHT (`reserved[7] |= 0x01`).
    pub fn with_extensions(info_hash: InfoHash, peer_id: [u8; 20], enable_dht: bool) -> Self {
        let mut reserved = [0u8; 8];
        reserved[5] |= 0x10; // BEP-10 Extended Messaging
        if enable_dht {
            reserved[7] |= 0x01; // BEP-5 DHT
        }
        Self {
            reserved,
            info_hash,
            peer_id,
        }
    }

    pub fn supports_extensions(&self) -> bool {
        (self.reserved[5] & 0x10) != 0
    }

    pub fn supports_dht(&self) -> bool {
        (self.reserved[7] & 0x01) != 0
    }

    pub fn encode(&self) -> [u8; HANDSHAKE_LEN] {
        let mut buf = [0u8; HANDSHAKE_LEN];
        buf[0] = PROTOCOL_STRING.len() as u8; // 19
        buf[1..20].copy_from_slice(PROTOCOL_STRING);
        buf[20..28].copy_from_slice(&self.reserved);
        buf[28..48].copy_from_slice(self.info_hash.as_bytes());
        buf[48..68].copy_from_slice(&self.peer_id);
        buf
    }

    pub fn decode(buf: &[u8; HANDSHAKE_LEN]) -> Result<Self, WireError> {
        if buf[0] != PROTOCOL_STRING.len() as u8 {
            return Err(WireError::InvalidHandshake(format!(
                "invalid pstrlen: {} (expected 19)",
                buf[0]
            )));
        }
        if &buf[1..20] != PROTOCOL_STRING {
            return Err(WireError::InvalidHandshake(
                "protocol string mismatch".to_string(),
            ));
        }

        let mut reserved = [0u8; 8];
        reserved.copy_from_slice(&buf[20..28]);

        let mut hash_bytes = [0u8; 20];
        hash_bytes.copy_from_slice(&buf[28..48]);

        let mut peer_id = [0u8; 20];
        peer_id.copy_from_slice(&buf[48..68]);

        Ok(Self {
            reserved,
            info_hash: InfoHash(hash_bytes),
            peer_id,
        })
    }
}

/// Core BitTorrent v1 peer wire messages (BEP-3).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PeerMessage {
    /// Length 0 (no ID byte) — keeps idle TCP connections alive.
    KeepAlive,
    /// ID 0 — sender will not fulfill our block requests.
    Choke,
    /// ID 1 — sender is ready to fulfill our block requests.
    Unchoke,
    /// ID 2 — sender wants pieces we have.
    Interested,
    /// ID 3 — sender does not want pieces we have.
    NotInterested,
    /// ID 4 — sender finished verifying `piece_index`.
    Have { piece_index: u32 },
    /// ID 5 — bitmask of pieces the sender currently holds.
    Bitfield(Vec<u8>),
    /// ID 6 — request one block (`begin` byte offset, `length` usually 16 KiB).
    Request { index: u32, begin: u32, length: u32 },
    /// ID 7 — delivers one downloaded block payload.
    Piece {
        index: u32,
        begin: u32,
        block: Vec<u8>,
    },
    /// ID 8 — cancels a previously sent block request (used in endgame / stealing).
    Cancel { index: u32, begin: u32, length: u32 },
    /// ID 9 — BEP-5 DHT listening port advertised by the peer.
    Port(u16),
    /// ID 13 — BEP-6 Fast Extension piece suggestion.
    SuggestPiece(u32),
    /// ID 14 — BEP-6 Fast Extension: sender has every piece.
    HaveAll,
    /// ID 15 — BEP-6 Fast Extension: sender has zero pieces.
    HaveNone,
    /// ID 16 — BEP-6 Fast Extension: rejects a previously requested block.
    RejectRequest { index: u32, begin: u32, length: u32 },
    /// ID 17 — BEP-6 Fast Extension: piece allowed even while choked.
    AllowedFast(u32),
    /// ID 20 — BEP-10 extension protocol message (`ext_id = 0` is handshake).
    Extended { ext_id: u8, payload: Vec<u8> },
}

impl PeerMessage {
    /// Serializes a message into its BEP-3 length-prefixed wire bytes.
    pub fn encode(&self) -> Result<Vec<u8>, WireError> {
        let mut out = Vec::new();
        match self {
            PeerMessage::KeepAlive => {
                out.extend_from_slice(&0u32.to_be_bytes());
            }
            PeerMessage::Choke => push_simple(&mut out, 0),
            PeerMessage::Unchoke => push_simple(&mut out, 1),
            PeerMessage::Interested => push_simple(&mut out, 2),
            PeerMessage::NotInterested => push_simple(&mut out, 3),
            PeerMessage::Have { piece_index } => {
                out.extend_from_slice(&5u32.to_be_bytes());
                out.push(4);
                out.extend_from_slice(&piece_index.to_be_bytes());
            }
            PeerMessage::Bitfield(bits) => {
                let len = u32::try_from(bits.len())
                    .ok()
                    .and_then(|n| n.checked_add(1))
                    .ok_or(WireError::MessageTooLarge(u32::MAX))?;
                if len > MAX_MESSAGE_LEN {
                    return Err(WireError::MessageTooLarge(len));
                }
                out.extend_from_slice(&len.to_be_bytes());
                out.push(5);
                out.extend_from_slice(bits);
            }
            PeerMessage::Request {
                index,
                begin,
                length,
            } => {
                if *length == 0 || *length > MAX_BLOCK_LEN {
                    return Err(WireError::InvalidBlockLength(*length));
                }
                push_request_like(&mut out, 6, *index, *begin, *length);
            }
            PeerMessage::Piece {
                index,
                begin,
                block,
            } => {
                let len = u32::try_from(block.len())
                    .ok()
                    .and_then(|n| n.checked_add(9))
                    .ok_or(WireError::MessageTooLarge(u32::MAX))?;
                if len > MAX_MESSAGE_LEN {
                    return Err(WireError::MessageTooLarge(len));
                }
                out.extend_from_slice(&len.to_be_bytes());
                out.push(7);
                out.extend_from_slice(&index.to_be_bytes());
                out.extend_from_slice(&begin.to_be_bytes());
                out.extend_from_slice(block);
            }
            PeerMessage::Cancel {
                index,
                begin,
                length,
            } => {
                if *length == 0 || *length > MAX_BLOCK_LEN {
                    return Err(WireError::InvalidBlockLength(*length));
                }
                push_request_like(&mut out, 8, *index, *begin, *length);
            }
            PeerMessage::Port(port) => {
                out.extend_from_slice(&3u32.to_be_bytes());
                out.push(9);
                out.extend_from_slice(&port.to_be_bytes());
            }
            PeerMessage::SuggestPiece(piece) => {
                out.extend_from_slice(&5u32.to_be_bytes());
                out.push(13);
                out.extend_from_slice(&piece.to_be_bytes());
            }
            PeerMessage::HaveAll => push_simple(&mut out, 14),
            PeerMessage::HaveNone => push_simple(&mut out, 15),
            PeerMessage::RejectRequest { index, begin, length } => {
                push_request_like(&mut out, 16, *index, *begin, *length);
            }
            PeerMessage::AllowedFast(piece) => {
                out.extend_from_slice(&5u32.to_be_bytes());
                out.push(17);
                out.extend_from_slice(&piece.to_be_bytes());
            }
            PeerMessage::Extended { ext_id, payload } => {
                let len = u32::try_from(payload.len())
                    .ok()
                    .and_then(|n| n.checked_add(2))
                    .ok_or(WireError::MessageTooLarge(u32::MAX))?;
                if len > MAX_MESSAGE_LEN {
                    return Err(WireError::MessageTooLarge(len));
                }
                out.extend_from_slice(&len.to_be_bytes());
                out.push(20);
                out.push(*ext_id);
                out.extend_from_slice(payload);
            }
        }
        Ok(out)
    }

    /// Decodes a message body (`id` + payload bytes, excluding the 4-byte length prefix).
    pub fn decode_body(body: &[u8]) -> Result<Self, WireError> {
        if body.is_empty() {
            return Ok(PeerMessage::KeepAlive);
        }
        let id = body[0];
        let payload = &body[1..];

        match id {
            0 => expect_empty(id, payload, PeerMessage::Choke),
            1 => expect_empty(id, payload, PeerMessage::Unchoke),
            2 => expect_empty(id, payload, PeerMessage::Interested),
            3 => expect_empty(id, payload, PeerMessage::NotInterested),
            4 => {
                if payload.len() != 4 {
                    return Err(WireError::InvalidPayloadLength {
                        id,
                        expected: "4",
                        actual: payload.len(),
                    });
                }
                Ok(PeerMessage::Have {
                    piece_index: read_u32(payload, 0),
                })
            }
            5 => Ok(PeerMessage::Bitfield(payload.to_vec())),
            6 => {
                let (index, begin, length) = parse_request_like(id, payload)?;
                Ok(PeerMessage::Request {
                    index,
                    begin,
                    length,
                })
            }
            7 => {
                if payload.len() < 8 {
                    return Err(WireError::InvalidPayloadLength {
                        id,
                        expected: ">= 8",
                        actual: payload.len(),
                    });
                }
                Ok(PeerMessage::Piece {
                    index: read_u32(payload, 0),
                    begin: read_u32(payload, 4),
                    block: payload[8..].to_vec(),
                })
            }
            8 => {
                let (index, begin, length) = parse_request_like(id, payload)?;
                Ok(PeerMessage::Cancel {
                    index,
                    begin,
                    length,
                })
            }
            9 => {
                if payload.len() != 2 {
                    return Err(WireError::InvalidPayloadLength {
                        id,
                        expected: "2",
                        actual: payload.len(),
                    });
                }
                Ok(PeerMessage::Port(u16::from_be_bytes([
                    payload[0],
                    payload[1],
                ])))
            }
            13 => {
                if payload.len() != 4 {
                    return Err(WireError::InvalidPayloadLength {
                        id,
                        expected: "4",
                        actual: payload.len(),
                    });
                }
                Ok(PeerMessage::SuggestPiece(read_u32(payload, 0)))
            }
            14 => expect_empty(id, payload, PeerMessage::HaveAll),
            15 => expect_empty(id, payload, PeerMessage::HaveNone),
            16 => {
                let (index, begin, length) = parse_request_like(id, payload)?;
                Ok(PeerMessage::RejectRequest {
                    index,
                    begin,
                    length,
                })
            }
            17 => {
                if payload.len() != 4 {
                    return Err(WireError::InvalidPayloadLength {
                        id,
                        expected: "4",
                        actual: payload.len(),
                    });
                }
                Ok(PeerMessage::AllowedFast(read_u32(payload, 0)))
            }
            20 => {
                if payload.is_empty() {
                    return Err(WireError::InvalidPayloadLength {
                        id,
                        expected: ">= 1",
                        actual: 0,
                    });
                }
                Ok(PeerMessage::Extended {
                    ext_id: payload[0],
                    payload: payload[1..].to_vec(),
                })
            }
            other => Err(WireError::UnknownMessageId(other)),
        }
    }
}

/// Performs the bidirectional 68-byte BitTorrent handshake over any async stream
/// and rejects peers advertising a different `info_hash`.
pub async fn perform_handshake<S>(stream: &mut S, local: &Handshake) -> Result<Handshake, WireError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let outbound = local.encode();
    timeout(HANDSHAKE_TIMEOUT, async {
        stream.write_all(&outbound).await?;
        stream.flush().await?;
        let mut inbound = [0u8; HANDSHAKE_LEN];
        stream.read_exact(&mut inbound).await?;
        Ok::<[u8; HANDSHAKE_LEN], std::io::Error>(inbound)
    })
    .await
    .map_err(|_| WireError::Timeout("handshake"))?
    .map_err(|e| WireError::Io(e.to_string()))
    .and_then(|bytes| {
        let remote = Handshake::decode(&bytes)?;
        if remote.info_hash != local.info_hash {
            return Err(WireError::InfoHashMismatch);
        }
        Ok(remote)
    })
}

/// Reads one length-prefixed peer message from an async stream,
/// rejecting oversize lengths BEFORE allocating memory.
pub async fn read_message<R: AsyncRead + Unpin>(reader: &mut R) -> Result<PeerMessage, WireError> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .await
        .map_err(|e| WireError::Io(e.to_string()))?;

    let len = u32::from_be_bytes(len_buf);
    if len == 0 {
        return Ok(PeerMessage::KeepAlive);
    }
    if len > MAX_MESSAGE_LEN {
        return Err(WireError::MessageTooLarge(len));
    }

    let mut body = vec![0u8; len as usize];
    reader
        .read_exact(&mut body)
        .await
        .map_err(|e| WireError::Io(e.to_string()))?;
    PeerMessage::decode_body(&body)
}

/// Writes one length-prefixed peer message to an async stream.
pub async fn write_message<W: AsyncWrite + Unpin>(
    writer: &mut W,
    msg: &PeerMessage,
) -> Result<(), WireError> {
    let encoded = msg.encode()?;
    writer
        .write_all(&encoded)
        .await
        .map_err(|e| WireError::Io(e.to_string()))?;
    Ok(())
}

fn push_simple(out: &mut Vec<u8>, id: u8) {
    out.extend_from_slice(&1u32.to_be_bytes());
    out.push(id);
}

fn push_request_like(out: &mut Vec<u8>, id: u8, index: u32, begin: u32, length: u32) {
    out.extend_from_slice(&13u32.to_be_bytes());
    out.push(id);
    out.extend_from_slice(&index.to_be_bytes());
    out.extend_from_slice(&begin.to_be_bytes());
    out.extend_from_slice(&length.to_be_bytes());
}

fn expect_empty(id: u8, payload: &[u8], msg: PeerMessage) -> Result<PeerMessage, WireError> {
    if !payload.is_empty() {
        return Err(WireError::InvalidPayloadLength {
            id,
            expected: "0",
            actual: payload.len(),
        });
    }
    Ok(msg)
}

fn parse_request_like(id: u8, payload: &[u8]) -> Result<(u32, u32, u32), WireError> {
    if payload.len() != 12 {
        return Err(WireError::InvalidPayloadLength {
            id,
            expected: "12",
            actual: payload.len(),
        });
    }
    let index = read_u32(payload, 0);
    let begin = read_u32(payload, 4);
    let length = read_u32(payload, 8);
    if length == 0 || length > MAX_BLOCK_LEN {
        return Err(WireError::InvalidBlockLength(length));
    }
    Ok((index, begin, length))
}

fn read_u32(slice: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        slice[offset],
        slice[offset + 1],
        slice[offset + 2],
        slice[offset + 3],
    ])
}

/// Errors produced by handshake or peer wire message parsing/I/O.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WireError {
    Io(String),
    Timeout(&'static str),
    InvalidHandshake(String),
    InfoHashMismatch,
    MessageTooLarge(u32),
    InvalidBlockLength(u32),
    InvalidPayloadLength {
        id: u8,
        expected: &'static str,
        actual: usize,
    },
    UnknownMessageId(u8),
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::Io(e) => write!(f, "wire I/O error: {e}"),
            WireError::Timeout(step) => write!(f, "wire {step} timed out"),
            WireError::InvalidHandshake(msg) => write!(f, "invalid handshake: {msg}"),
            WireError::InfoHashMismatch => write!(f, "peer info_hash does not match torrent"),
            WireError::MessageTooLarge(n) => {
                write!(f, "peer message length {n} exceeds max ({MAX_MESSAGE_LEN})")
            }
            WireError::InvalidBlockLength(n) => {
                write!(f, "invalid block length {n} (allowed: 1..={MAX_BLOCK_LEN})")
            }
            WireError::InvalidPayloadLength {
                id,
                expected,
                actual,
            } => write!(
                f,
                "message id {id} payload length {actual} does not match expected {expected}"
            ),
            WireError::UnknownMessageId(id) => write!(f, "unknown peer message id {id}"),
        }
    }
}

impl std::error::Error for WireError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_roundtrip_and_validation() {
        let hs = Handshake::new(InfoHash([0x11; 20]), *b"-BT0001-123456789012");
        let encoded = hs.encode();
        assert_eq!(encoded.len(), 68);
        assert_eq!(Handshake::decode(&encoded).unwrap(), hs);

        let mut bad = encoded;
        bad[0] = 18;
        assert!(matches!(
            Handshake::decode(&bad),
            Err(WireError::InvalidHandshake(_))
        ));

        let mut bad_pstr = encoded;
        bad_pstr[1] = b'X';
        assert!(matches!(
            Handshake::decode(&bad_pstr),
            Err(WireError::InvalidHandshake(_))
        ));
    }

    #[tokio::test]
    async fn perform_handshake_checks_info_hash() {
        let (mut a, mut b) = tokio::io::duplex(256);
        let hs_a = Handshake::new(InfoHash([0xAA; 20]), *b"-BT0001-aaaaaaaaaaaa");
        let hs_b = Handshake::new(InfoHash([0xAA; 20]), *b"-BT0001-bbbbbbbbbbbb");

        let (res_a, res_b) = tokio::join!(
            perform_handshake(&mut a, &hs_a),
            perform_handshake(&mut b, &hs_b)
        );
        assert_eq!(res_a.unwrap().peer_id, hs_b.peer_id);
        assert_eq!(res_b.unwrap().peer_id, hs_a.peer_id);

        // Mismatched info_hash must be rejected.
        let (mut c, mut d) = tokio::io::duplex(256);
        let hs_c = Handshake::new(InfoHash([0xAA; 20]), *b"-BT0001-cccccccccccc");
        let hs_d = Handshake::new(InfoHash([0xBB; 20]), *b"-BT0001-dddddddddddd");
        let (res_c, res_d) = tokio::join!(
            perform_handshake(&mut c, &hs_c),
            perform_handshake(&mut d, &hs_d)
        );
        assert!(matches!(res_c, Err(WireError::InfoHashMismatch)));
        assert!(matches!(res_d, Err(WireError::InfoHashMismatch)));
    }

    #[tokio::test]
    async fn roundtrips_all_core_peer_messages() {
        let samples = vec![
            PeerMessage::KeepAlive,
            PeerMessage::Choke,
            PeerMessage::Unchoke,
            PeerMessage::Interested,
            PeerMessage::NotInterested,
            PeerMessage::Have { piece_index: 42 },
            PeerMessage::Bitfield(vec![0b1010_0101, 0b1111_0000]),
            PeerMessage::Request {
                index: 1,
                begin: 16_384,
                length: STANDARD_BLOCK_LEN,
            },
            PeerMessage::Piece {
                index: 1,
                begin: 0,
                block: vec![0xDE, 0xAD, 0xBE, 0xEF],
            },
            PeerMessage::Cancel {
                index: 1,
                begin: 16_384,
                length: STANDARD_BLOCK_LEN,
            },
            PeerMessage::Port(6881),
            PeerMessage::SuggestPiece(7),
            PeerMessage::HaveAll,
            PeerMessage::HaveNone,
            PeerMessage::RejectRequest {
                index: 1,
                begin: 16_384,
                length: STANDARD_BLOCK_LEN,
            },
            PeerMessage::AllowedFast(9),
            PeerMessage::Extended {
                ext_id: 0,
                payload: b"d1:mde".to_vec(),
            },
        ];

        let (mut tx, mut rx) = tokio::io::duplex(64 * 1024);
        for msg in &samples {
            write_message(&mut tx, msg).await.unwrap();
        }
        for expected in &samples {
            let got = read_message(&mut rx).await.unwrap();
            assert_eq!(&got, expected);
        }
    }

    #[test]
    fn handshake_extension_bits_roundtrip() {
        let hs = Handshake::with_extensions(InfoHash([0x22; 20]), *b"-BT0001-123456789012", true);
        assert!(hs.supports_extensions());
        assert!(hs.supports_dht());
        let decoded = Handshake::decode(&hs.encode()).unwrap();
        assert!(decoded.supports_extensions());
        assert!(decoded.supports_dht());
    }

    #[tokio::test]
    async fn rejects_oom_bomb_and_invalid_messages() {
        let (mut tx, mut rx) = tokio::io::duplex(64);
        tx.write_all(&u32::MAX.to_be_bytes()).await.unwrap();
        assert!(matches!(
            read_message(&mut rx).await,
            Err(WireError::MessageTooLarge(u32::MAX))
        ));

        assert!(matches!(
            PeerMessage::decode_body(&[0, 99]), // Choke with extra byte
            Err(WireError::InvalidPayloadLength { id: 0, .. })
        ));
        assert!(matches!(
            PeerMessage::decode_body(&[4, 0, 1]), // Truncated Have
            Err(WireError::InvalidPayloadLength { id: 4, .. })
        ));
        assert!(matches!(
            PeerMessage::decode_body(&[9, 0]), // Truncated Port
            Err(WireError::InvalidPayloadLength { id: 9, .. })
        ));
        assert!(matches!(
            PeerMessage::decode_body(&[20]), // Extended missing ext_id
            Err(WireError::InvalidPayloadLength { id: 20, .. })
        ));
        assert!(matches!(
            PeerMessage::decode_body(&[21, 0, 1]), // Unknown message ID
            Err(WireError::UnknownMessageId(21))
        ));
    }
}
