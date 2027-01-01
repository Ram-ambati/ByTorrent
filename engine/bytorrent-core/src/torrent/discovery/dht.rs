// BEP-5 Kademlia Distributed Hash Table (DHT) primitives & KRPC codec.
//
// Provides:
//   - 160-bit `NodeId` with XOR distance metric and k-bucket index calculation.
//   - Compact IPv4 node info codec (26 bytes: 20-byte NodeId + 4-byte IP + 2-byte port).
//   - Bounded `RoutingTable` (`k = 8` nodes per bucket, LRU eviction, closest lookup).
//   - Strict bencoded KRPC message codec (`ping`, `find_node`, `get_peers`, `announce_peer`).
//   - Async `query_get_peers(...)` helper over `tokio::net::UdpSocket`.
//
// Security notes:
//   - Reuses strict `bencode::decode` (max depth 64, sorted keys, bounds checks).
//   - Rejects compact `nodes` not divisible by 26 and compact `values` not divisible by 6/18.

use std::collections::BTreeMap;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};

use tokio::net::UdpSocket;
use tokio::time::timeout;

use crate::torrent::metadata::bencode::{self, BencodeError, BencodeValue};
use crate::torrent::metadata::metainfo::InfoHash;

/// Kademlia bucket capacity (BEP-5 standard `K = 8`).
pub const K_BUCKET_SIZE: usize = 8;

/// Byte length of one compact IPv4 node entry (20 ID + 4 IP + 2 port).
pub const COMPACT_NODE_V4_LEN: usize = 26;

/// Well-known public DHT bootstrap routers (DNS names resolved only at runtime).
pub const DEFAULT_BOOTSTRAP_NODES: &[&str] = &[
    "router.bittorrent.com:6881",
    "dht.transmissionbt.com:6881",
    "router.utorrent.com:6881",
];

/// 160-bit Kademlia node identifier.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct NodeId(pub [u8; 20]);

impl NodeId {
    pub fn as_bytes(&self) -> &[u8; 20] {
        &self.0
    }

    /// Computes XOR distance between two 160-bit IDs (big-endian byte array).
    pub fn xor_distance(&self, other: &NodeId) -> [u8; 20] {
        let mut out = [0u8; 20];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.0[i] ^ other.0[i];
        }
        out
    }

    /// Returns the bucket index `0..160` (distance bit position), or `None` if identical.
    pub fn bucket_index(&self, other: &NodeId) -> Option<usize> {
        let dist = self.xor_distance(other);
        for (i, &byte) in dist.iter().enumerate() {
            if byte != 0 {
                let leading_zeros = byte.leading_zeros() as usize;
                let shared_prefix = i * 8 + leading_zeros;
                return Some(159 - shared_prefix);
            }
        }
        None
    }
}

/// A single DHT routing entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NodeInfo {
    pub id: NodeId,
    pub addr: SocketAddr,
}

impl NodeInfo {
    /// Encodes an IPv4 node entry into 26 compact bytes (returns `None` for IPv6).
    pub fn encode_compact_v4(&self) -> Option<[u8; COMPACT_NODE_V4_LEN]> {
        let SocketAddr::V4(v4) = self.addr else {
            return None;
        };
        let mut out = [0u8; COMPACT_NODE_V4_LEN];
        out[0..20].copy_from_slice(self.id.as_bytes());
        out[20..24].copy_from_slice(&v4.ip().octets());
        out[24..26].copy_from_slice(&v4.port().to_be_bytes());
        Some(out)
    }
}

/// Encodes a slice of IPv4 nodes into BEP-5 compact binary form.
pub fn encode_compact_nodes_v4(nodes: &[NodeInfo]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nodes.len() * COMPACT_NODE_V4_LEN);
    for n in nodes {
        if let Some(bytes) = n.encode_compact_v4() {
            out.extend_from_slice(&bytes);
        }
    }
    out
}

/// Decodes BEP-5 compact IPv4 nodes (`26 * N` bytes).
pub fn decode_compact_nodes_v4(raw: &[u8]) -> Result<Vec<NodeInfo>, DhtError> {
    if raw.len() % COMPACT_NODE_V4_LEN != 0 {
        return Err(DhtError::InvalidField("compact nodes length"));
    }
    let mut out = Vec::with_capacity(raw.len() / COMPACT_NODE_V4_LEN);
    for chunk in raw.chunks_exact(COMPACT_NODE_V4_LEN) {
        let mut id = [0u8; 20];
        id.copy_from_slice(&chunk[0..20]);
        let ip = Ipv4Addr::new(chunk[20], chunk[21], chunk[22], chunk[23]);
        let port = u16::from_be_bytes([chunk[24], chunk[25]]);
        out.push(NodeInfo {
            id: NodeId(id),
            addr: SocketAddr::new(IpAddr::V4(ip), port),
        });
    }
    Ok(out)
}

#[derive(Clone, Debug)]
struct BucketEntry {
    info: NodeInfo,
    last_seen: Instant,
}

/// Bounded Kademlia routing table (`160` buckets × up to `K_BUCKET_SIZE` nodes).
pub struct RoutingTable {
    local_id: NodeId,
    buckets: Vec<Vec<BucketEntry>>,
}

impl RoutingTable {
    pub fn new(local_id: NodeId) -> Self {
        Self {
            local_id,
            buckets: vec![Vec::new(); 160],
        }
    }

    pub fn local_id(&self) -> NodeId {
        self.local_id
    }

    pub fn len(&self) -> usize {
        self.buckets.iter().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Inserts or refreshes a node (never inserts ourselves).
    pub fn upsert(&mut self, info: NodeInfo, now: Instant) -> bool {
        let Some(bucket_idx) = self.local_id.bucket_index(&info.id) else {
            return false;
        };
        let bucket = &mut self.buckets[bucket_idx];
        if let Some(pos) = bucket.iter().position(|e| e.info.id == info.id) {
            let mut entry = bucket.remove(pos);
            entry.info.addr = info.addr;
            entry.last_seen = now;
            bucket.push(entry); // move to most-recently-seen tail
            return true;
        }
        if bucket.len() < K_BUCKET_SIZE {
            bucket.push(BucketEntry {
                info,
                last_seen: now,
            });
            return true;
        }
        // Bucket full: keep existing live nodes rather than letting sybils flush the table.
        false
    }

    /// Returns up to `limit` known nodes sorted closest to `target` by XOR distance.
    pub fn closest_nodes(&self, target: &NodeId, limit: usize) -> Vec<NodeInfo> {
        let mut all: Vec<([u8; 20], NodeInfo)> = self
            .buckets
            .iter()
            .flat_map(|b| b.iter())
            .map(|e| (e.info.id.xor_distance(target), e.info.clone()))
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all.into_iter().take(limit).map(|(_, info)| info).collect()
    }
}

/// Errors produced by DHT KRPC decoding or network I/O.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DhtError {
    Bencode(BencodeError),
    InvalidField(&'static str),
    RemoteError { code: i64, message: String },
    Io(String),
    Timeout,
}

impl From<BencodeError> for DhtError {
    fn from(e: BencodeError) -> Self {
        DhtError::Bencode(e)
    }
}

impl fmt::Display for DhtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DhtError::Bencode(e) => write!(f, "DHT bencode error: {e}"),
            DhtError::InvalidField(k) => write!(f, "invalid DHT field '{k}'"),
            DhtError::RemoteError { code, message } => {
                write!(f, "DHT remote error {code}: {message}")
            }
            DhtError::Io(e) => write!(f, "DHT I/O error: {e}"),
            DhtError::Timeout => write!(f, "DHT query timed out"),
        }
    }
}

impl std::error::Error for DhtError {}

/// Decoded BEP-5 KRPC query types.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum KrpcQuery {
    Ping {
        id: NodeId,
    },
    FindNode {
        id: NodeId,
        target: NodeId,
    },
    GetPeers {
        id: NodeId,
        info_hash: InfoHash,
    },
    AnnouncePeer {
        id: NodeId,
        info_hash: InfoHash,
        port: u16,
        implied_port: bool,
        token: Vec<u8>,
    },
}

/// Decoded BEP-5 KRPC response fields.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct KrpcResponse {
    pub id: Option<NodeId>,
    pub token: Option<Vec<u8>>,
    pub nodes: Vec<NodeInfo>,
    pub values: Vec<SocketAddr>,
}

/// Top-level BEP-5 KRPC message envelope.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum KrpcMessage {
    Query {
        transaction_id: Vec<u8>,
        query: KrpcQuery,
    },
    Response {
        transaction_id: Vec<u8>,
        response: KrpcResponse,
    },
    Error {
        transaction_id: Vec<u8>,
        code: i64,
        message: String,
    },
}

impl KrpcMessage {
    pub fn encode(&self) -> Vec<u8> {
        let mut root = BTreeMap::new();
        match self {
            KrpcMessage::Query {
                transaction_id,
                query,
            } => {
                root.insert(b"t".to_vec(), BencodeValue::Bytes(transaction_id.clone()));
                root.insert(b"y".to_vec(), BencodeValue::Bytes(b"q".to_vec()));
                let mut a = BTreeMap::new();
                let q_name: &[u8] = match query {
                    KrpcQuery::Ping { id } => {
                        a.insert(b"id".to_vec(), BencodeValue::Bytes(id.0.to_vec()));
                        b"ping"
                    }
                    KrpcQuery::FindNode { id, target } => {
                        a.insert(b"id".to_vec(), BencodeValue::Bytes(id.0.to_vec()));
                        a.insert(b"target".to_vec(), BencodeValue::Bytes(target.0.to_vec()));
                        b"find_node"
                    }
                    KrpcQuery::GetPeers { id, info_hash } => {
                        a.insert(b"id".to_vec(), BencodeValue::Bytes(id.0.to_vec()));
                        a.insert(
                            b"info_hash".to_vec(),
                            BencodeValue::Bytes(info_hash.0.to_vec()),
                        );
                        b"get_peers"
                    }
                    KrpcQuery::AnnouncePeer {
                        id,
                        info_hash,
                        port,
                        implied_port,
                        token,
                    } => {
                        a.insert(b"id".to_vec(), BencodeValue::Bytes(id.0.to_vec()));
                        a.insert(
                            b"info_hash".to_vec(),
                            BencodeValue::Bytes(info_hash.0.to_vec()),
                        );
                        a.insert(b"port".to_vec(), BencodeValue::Int(*port as i64));
                        a.insert(
                            b"implied_port".to_vec(),
                            BencodeValue::Int(if *implied_port { 1 } else { 0 }),
                        );
                        a.insert(b"token".to_vec(), BencodeValue::Bytes(token.clone()));
                        b"announce_peer"
                    }
                };
                root.insert(b"q".to_vec(), BencodeValue::Bytes(q_name.to_vec()));
                root.insert(b"a".to_vec(), BencodeValue::Dict(a));
            }
            KrpcMessage::Response {
                transaction_id,
                response,
            } => {
                root.insert(b"t".to_vec(), BencodeValue::Bytes(transaction_id.clone()));
                root.insert(b"y".to_vec(), BencodeValue::Bytes(b"r".to_vec()));
                let mut r = BTreeMap::new();
                if let Some(id) = response.id {
                    r.insert(b"id".to_vec(), BencodeValue::Bytes(id.0.to_vec()));
                }
                if let Some(token) = &response.token {
                    r.insert(b"token".to_vec(), BencodeValue::Bytes(token.clone()));
                }
                if !response.nodes.is_empty() {
                    r.insert(
                        b"nodes".to_vec(),
                        BencodeValue::Bytes(encode_compact_nodes_v4(&response.nodes)),
                    );
                }
                if !response.values.is_empty() {
                    let list = response
                        .values
                        .iter()
                        .map(|addr| {
                            let mut bytes = Vec::with_capacity(18);
                            match addr {
                                SocketAddr::V4(v4) => {
                                    bytes.extend_from_slice(&v4.ip().octets());
                                    bytes.extend_from_slice(&v4.port().to_be_bytes());
                                }
                                SocketAddr::V6(v6) => {
                                    bytes.extend_from_slice(&v6.ip().octets());
                                    bytes.extend_from_slice(&v6.port().to_be_bytes());
                                }
                            }
                            BencodeValue::Bytes(bytes)
                        })
                        .collect();
                    r.insert(b"values".to_vec(), BencodeValue::List(list));
                }
                root.insert(b"r".to_vec(), BencodeValue::Dict(r));
            }
            KrpcMessage::Error {
                transaction_id,
                code,
                message,
            } => {
                root.insert(b"t".to_vec(), BencodeValue::Bytes(transaction_id.clone()));
                root.insert(b"y".to_vec(), BencodeValue::Bytes(b"e".to_vec()));
                root.insert(
                    b"e".to_vec(),
                    BencodeValue::List(vec![
                        BencodeValue::Int(*code),
                        BencodeValue::Bytes(message.as_bytes().to_vec()),
                    ]),
                );
            }
        }
        bencode::encode(&BencodeValue::Dict(root))
    }

    pub fn decode(raw: &[u8]) -> Result<Self, DhtError> {
        let val = bencode::decode(raw)?;
        let dict = val.as_dict().ok_or(DhtError::InvalidField("root"))?;
        let tx = dict
            .get(&b"t"[..])
            .and_then(BencodeValue::as_bytes)
            .ok_or(DhtError::InvalidField("t"))?
            .to_vec();
        let kind = dict
            .get(&b"y"[..])
            .and_then(BencodeValue::as_bytes)
            .ok_or(DhtError::InvalidField("y"))?;

        match kind {
            b"q" => {
                let q = dict
                    .get(&b"q"[..])
                    .and_then(BencodeValue::as_bytes)
                    .ok_or(DhtError::InvalidField("q"))?;
                let a = dict
                    .get(&b"a"[..])
                    .and_then(BencodeValue::as_dict)
                    .ok_or(DhtError::InvalidField("a"))?;
                let id = read_id20(a, b"id").map(NodeId)?;
                let query = match q {
                    b"ping" => KrpcQuery::Ping { id },
                    b"find_node" => KrpcQuery::FindNode {
                        id,
                        target: read_id20(a, b"target").map(NodeId)?,
                    },
                    b"get_peers" => KrpcQuery::GetPeers {
                        id,
                        info_hash: read_id20(a, b"info_hash").map(InfoHash)?,
                    },
                    b"announce_peer" => {
                        let info_hash = read_id20(a, b"info_hash").map(InfoHash)?;
                        let port_i64 = a
                            .get(&b"port"[..])
                            .and_then(BencodeValue::as_int)
                            .ok_or(DhtError::InvalidField("port"))?;
                        let port =
                            u16::try_from(port_i64).map_err(|_| DhtError::InvalidField("port"))?;
                        let implied_port = a
                            .get(&b"implied_port"[..])
                            .and_then(BencodeValue::as_int)
                            .is_some_and(|n| n != 0);
                        let token = a
                            .get(&b"token"[..])
                            .and_then(BencodeValue::as_bytes)
                            .ok_or(DhtError::InvalidField("token"))?
                            .to_vec();
                        KrpcQuery::AnnouncePeer {
                            id,
                            info_hash,
                            port,
                            implied_port,
                            token,
                        }
                    }
                    _ => return Err(DhtError::InvalidField("q")),
                };
                Ok(KrpcMessage::Query {
                    transaction_id: tx,
                    query,
                })
            }
            b"r" => {
                let r = dict
                    .get(&b"r"[..])
                    .and_then(BencodeValue::as_dict)
                    .ok_or(DhtError::InvalidField("r"))?;
                let id = if r.contains_key(&b"id"[..]) {
                    Some(NodeId(read_id20(r, b"id")?))
                } else {
                    None
                };
                let token = r
                    .get(&b"token"[..])
                    .and_then(BencodeValue::as_bytes)
                    .map(|b| b.to_vec());
                let nodes = match r.get(&b"nodes"[..]).and_then(BencodeValue::as_bytes) {
                    Some(raw_nodes) => decode_compact_nodes_v4(raw_nodes)?,
                    None => Vec::new(),
                };
                let mut values = Vec::new();
                if let Some(list) = r.get(&b"values"[..]).and_then(BencodeValue::as_list) {
                    for entry in list {
                        let bytes = entry
                            .as_bytes()
                            .ok_or(DhtError::InvalidField("values entry"))?;
                        match bytes.len() {
                            6 => {
                                let ip = Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]);
                                let port = u16::from_be_bytes([bytes[4], bytes[5]]);
                                values.push(SocketAddr::new(IpAddr::V4(ip), port));
                            }
                            18 => {
                                let mut octets = [0u8; 16];
                                octets.copy_from_slice(&bytes[..16]);
                                let port = u16::from_be_bytes([bytes[16], bytes[17]]);
                                values.push(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), port));
                            }
                            _ => return Err(DhtError::InvalidField("values entry length")),
                        }
                    }
                }
                Ok(KrpcMessage::Response {
                    transaction_id: tx,
                    response: KrpcResponse {
                        id,
                        token,
                        nodes,
                        values,
                    },
                })
            }
            b"e" => {
                let err_list = dict
                    .get(&b"e"[..])
                    .and_then(BencodeValue::as_list)
                    .ok_or(DhtError::InvalidField("e"))?;
                if err_list.len() < 2 {
                    return Err(DhtError::InvalidField("e length"));
                }
                let code = err_list[0]
                    .as_int()
                    .ok_or(DhtError::InvalidField("e code"))?;
                let message = err_list[1]
                    .as_str()
                    .ok_or(DhtError::InvalidField("e message"))?
                    .to_string();
                Ok(KrpcMessage::Error {
                    transaction_id: tx,
                    code,
                    message,
                })
            }
            _ => Err(DhtError::InvalidField("y")),
        }
    }
}

/// Sends a single KRPC `get_peers` query over UDP and decodes the peer/node reply.
pub async fn query_get_peers(
    target_node: SocketAddr,
    local_id: NodeId,
    info_hash: InfoHash,
    tx_id: &[u8],
    wait: Duration,
) -> Result<KrpcResponse, DhtError> {
    let bind_addr: SocketAddr = match target_node {
        SocketAddr::V4(_) => "0.0.0.0:0".parse().unwrap(),
        SocketAddr::V6(_) => "[::]:0".parse().unwrap(),
    };
    let sock = UdpSocket::bind(bind_addr)
        .await
        .map_err(|e| DhtError::Io(e.to_string()))?;
    sock.connect(target_node)
        .await
        .map_err(|e| DhtError::Io(e.to_string()))?;

    let msg = KrpcMessage::Query {
        transaction_id: tx_id.to_vec(),
        query: KrpcQuery::GetPeers {
            id: local_id,
            info_hash,
        },
    };
    sock.send(&msg.encode())
        .await
        .map_err(|e| DhtError::Io(e.to_string()))?;

    let mut buf = vec![0u8; 4096];
    let n = timeout(wait, sock.recv(&mut buf))
        .await
        .map_err(|_| DhtError::Timeout)?
        .map_err(|e| DhtError::Io(e.to_string()))?;

    match KrpcMessage::decode(&buf[..n])? {
        KrpcMessage::Response {
            transaction_id,
            response,
        } if transaction_id == tx_id => Ok(response),
        KrpcMessage::Response { .. } => Err(DhtError::InvalidField("transaction_id mismatch")),
        KrpcMessage::Error { code, message, .. } => Err(DhtError::RemoteError { code, message }),
        KrpcMessage::Query { .. } => Err(DhtError::InvalidField("unexpected query frame")),
    }
}

fn read_id20(dict: &BTreeMap<Vec<u8>, BencodeValue>, key: &[u8]) -> Result<[u8; 20], DhtError> {
    let bytes = dict
        .get(key)
        .and_then(BencodeValue::as_bytes)
        .ok_or(DhtError::InvalidField("missing 20-byte id"))?;
    if bytes.len() != 20 {
        return Err(DhtError::InvalidField("id length != 20"));
    }
    let mut out = [0u8; 20];
    out.copy_from_slice(bytes);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xor_distance_and_routing_table_sort_closest() {
        let me = NodeId([0u8; 20]);
        let mut table = RoutingTable::new(me);
        let now = Instant::now();

        let far = NodeInfo {
            id: NodeId([0x80; 20]),
            addr: "203.0.113.2:6881".parse().unwrap(),
        };
        let near = NodeInfo {
            id: NodeId([0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03]),
            addr: "203.0.113.1:6881".parse().unwrap(),
        };
        assert_eq!(me.bucket_index(&far.id), Some(159));
        assert_eq!(me.bucket_index(&near.id), Some(1));
        assert_eq!(me.bucket_index(&me), None);

        assert!(table.upsert(far.clone(), now));
        assert!(table.upsert(near.clone(), now));
        assert_eq!(table.len(), 2);

        let closest = table.closest_nodes(&me, 2);
        assert_eq!(closest[0], near);
        assert_eq!(closest[1], far);
    }

    #[test]
    fn krpc_codec_and_compact_nodes_roundtrip() {
        let node = NodeInfo {
            id: NodeId([0x42; 20]),
            addr: "198.51.100.10:6881".parse().unwrap(),
        };
        let decoded_nodes = decode_compact_nodes_v4(&encode_compact_nodes_v4(&[node.clone()])).unwrap();
        assert_eq!(decoded_nodes, vec![node.clone()]);
        assert!(decode_compact_nodes_v4(&[0u8; 25]).is_err());

        let resp = KrpcMessage::Response {
            transaction_id: b"aa".to_vec(),
            response: KrpcResponse {
                id: Some(NodeId([0x11; 20])),
                token: Some(b"tok".to_vec()),
                nodes: vec![node],
                values: vec![
                    "203.0.113.5:51413".parse().unwrap(),
                    "[2001:db8::9]:6881".parse().unwrap(),
                ],
            },
        };
        assert_eq!(KrpcMessage::decode(&resp.encode()).unwrap(), resp);
    }

    #[tokio::test]
    async fn loopback_get_peers_query_roundtrip() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();

        let task = tokio::spawn(async move {
            let mut buf = [0u8; 512];
            let (n, peer) = server.recv_from(&mut buf).await.unwrap();
            let req = KrpcMessage::decode(&buf[..n]).unwrap();
            let KrpcMessage::Query { transaction_id, query } = req else {
                panic!("expected query");
            };
            assert!(matches!(query, KrpcQuery::GetPeers { .. }));

            let reply = KrpcMessage::Response {
                transaction_id,
                response: KrpcResponse {
                    id: Some(NodeId([0x77; 20])),
                    token: Some(b"t1".to_vec()),
                    nodes: vec![],
                    values: vec!["203.0.113.8:6881".parse().unwrap()],
                },
            };
            server.send_to(&reply.encode(), peer).await.unwrap();
        });

        let got = query_get_peers(
            addr,
            NodeId([0x01; 20]),
            InfoHash([0xDD; 20]),
            b"q1",
            Duration::from_millis(500),
        )
        .await
        .unwrap();
        task.await.unwrap();

        assert_eq!(got.token.as_deref(), Some(&b"t1"[..]));
        assert_eq!(
            got.values,
            vec!["203.0.113.8:6881".parse::<SocketAddr>().unwrap()]
        );
    }
}
