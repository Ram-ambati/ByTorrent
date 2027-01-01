// BEP-15 UDP BitTorrent Tracker Client.
//
// Wire protocol overview (big-endian binary frames):
//   1. Connect Request  (16 B): protocol_id (0x41727101980) | action=0 | tx_id
//   2. Connect Response (16 B): action=0 | tx_id | connection_id
//   3. Announce Request (98 B): connection_id | action=1 | tx_id | info_hash | peer_id
//                               | downloaded | left | uploaded | event | ip | key | num_want | port
//   4. Announce Response (20+6N): action=1 | tx_id | interval | leechers | seeders | peers...
//
// Security notes:
//   - Verifies exact action ID, matching `transaction_id`, and minimum frame size.
//   - Rejects truncated compact IPv4 peer tails (`(len - 20) % 6 != 0`).
//   - Caps UDP receive buffers at 64 KiB and enforces per-attempt timeout with backoff.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::net::UdpSocket;
use tokio::time::timeout;

use crate::network::transport::{NetworkId, NetworkTransport};
use crate::torrent::trackers::http::{AnnounceRequest, AnnounceResponse, TrackerError, TrackerEvent};

/// Magic BEP-15 protocol constant sent in every connect request.
pub const UDP_PROTOCOL_ID: u64 = 0x417_2710_1980;

pub const ACTION_CONNECT: u32 = 0;
pub const ACTION_ANNOUNCE: u32 = 1;
pub const ACTION_ERROR: u32 = 3;

const CONNECT_REQ_LEN: usize = 16;
const CONNECT_RESP_LEN: usize = 16;
const ANNOUNCE_REQ_LEN: usize = 98;
const ANNOUNCE_RESP_HEADER_LEN: usize = 20;
const MAX_UDP_PACKET: usize = 65_535;
const DEFAULT_NUM_WANT: i32 = -1; // -1 asks the tracker to use its default count

static TX_COUNTER: AtomicU32 = AtomicU32::new(1);

/// Generates a non-repeating 32-bit transaction ID without pulling in a `rand` crate.
pub fn next_transaction_id() -> u32 {
    let seq = TX_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    // Mix with golden-ratio constant to avoid trivial sequential IDs.
    (seq.wrapping_mul(0x9E37_79B9)) ^ nanos
}

/// Parsed components of a `udp://host:port[/path]` tracker URL.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedUdpUrl {
    pub host: String,
    pub port: u16,
}

/// Parses and validates a `udp://` tracker URL.
pub fn parse_udp_url(url: &str) -> Result<ParsedUdpUrl, TrackerError> {
    let rest = url
        .trim()
        .strip_prefix("udp://")
        .ok_or_else(|| TrackerError::UnsupportedScheme(url.to_string()))?;
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() {
        return Err(TrackerError::InvalidUrl(url.to_string()));
    }

    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let (ipv6, tail) = after_open
            .split_once(']')
            .ok_or_else(|| TrackerError::InvalidUrl(url.to_string()))?;
        let port_str = tail
            .strip_prefix(':')
            .ok_or_else(|| TrackerError::InvalidUrl(url.to_string()))?;
        let p = port_str
            .parse::<u16>()
            .map_err(|_| TrackerError::InvalidUrl(url.to_string()))?;
        (ipv6.to_string(), p)
    } else if let Some((h, port_str)) = authority.rsplit_once(':') {
        let p = port_str
            .parse::<u16>()
            .map_err(|_| TrackerError::InvalidUrl(url.to_string()))?;
        (h.to_string(), p)
    } else {
        return Err(TrackerError::InvalidUrl(
            "udp:// tracker URL must include an explicit :port".to_string(),
        ));
    };

    if host.is_empty() || port == 0 {
        return Err(TrackerError::InvalidUrl(url.to_string()));
    }
    Ok(ParsedUdpUrl { host, port })
}

/// Encodes a 16-byte BEP-15 connect request.
pub fn encode_connect_request(transaction_id: u32) -> [u8; CONNECT_REQ_LEN] {
    let mut buf = [0u8; CONNECT_REQ_LEN];
    buf[0..8].copy_from_slice(&UDP_PROTOCOL_ID.to_be_bytes());
    buf[8..12].copy_from_slice(&ACTION_CONNECT.to_be_bytes());
    buf[12..16].copy_from_slice(&transaction_id.to_be_bytes());
    buf
}

/// Decodes a BEP-15 connect response, returning `connection_id`.
pub fn decode_connect_response(buf: &[u8], expected_tx_id: u32) -> Result<u64, TrackerError> {
    if buf.len() >= 8 && read_u32(buf, 0) == ACTION_ERROR {
        return Err(parse_udp_error_frame(buf, expected_tx_id));
    }
    if buf.len() < CONNECT_RESP_LEN {
        return Err(TrackerError::InvalidField("udp connect response length"));
    }
    let action = read_u32(buf, 0);
    let tx_id = read_u32(buf, 4);
    if action != ACTION_CONNECT {
        return Err(TrackerError::InvalidField("udp connect response action"));
    }
    if tx_id != expected_tx_id {
        return Err(TrackerError::InvalidField("udp connect transaction_id"));
    }
    Ok(read_u64(buf, 8))
}

/// Encodes a 98-byte BEP-15 IPv4 announce request.
pub fn encode_announce_request(
    connection_id: u64,
    transaction_id: u32,
    req: &AnnounceRequest,
    key: u32,
) -> [u8; ANNOUNCE_REQ_LEN] {
    let event_code: u32 = match req.event {
        None => 0,
        Some(TrackerEvent::Completed) => 1,
        Some(TrackerEvent::Started) => 2,
        Some(TrackerEvent::Stopped) => 3,
    };

    let mut buf = [0u8; ANNOUNCE_REQ_LEN];
    buf[0..8].copy_from_slice(&connection_id.to_be_bytes());
    buf[8..12].copy_from_slice(&ACTION_ANNOUNCE.to_be_bytes());
    buf[12..16].copy_from_slice(&transaction_id.to_be_bytes());
    buf[16..36].copy_from_slice(req.info_hash.as_bytes());
    buf[36..56].copy_from_slice(&req.peer_id);
    buf[56..64].copy_from_slice(&req.downloaded.to_be_bytes());
    buf[64..72].copy_from_slice(&req.left.to_be_bytes());
    buf[72..80].copy_from_slice(&req.uploaded.to_be_bytes());
    buf[80..84].copy_from_slice(&event_code.to_be_bytes());
    buf[84..88].copy_from_slice(&0u32.to_be_bytes()); // IP = default (0)
    buf[88..92].copy_from_slice(&key.to_be_bytes());
    buf[92..96].copy_from_slice(&DEFAULT_NUM_WANT.to_be_bytes());
    buf[96..98].copy_from_slice(&req.port.to_be_bytes());
    buf
}

/// Decodes a BEP-15 announce response into [`AnnounceResponse`].
pub fn decode_announce_response(
    buf: &[u8],
    expected_tx_id: u32,
) -> Result<AnnounceResponse, TrackerError> {
    if buf.len() >= 8 && read_u32(buf, 0) == ACTION_ERROR {
        return Err(parse_udp_error_frame(buf, expected_tx_id));
    }
    if buf.len() < ANNOUNCE_RESP_HEADER_LEN {
        return Err(TrackerError::InvalidField("udp announce response length"));
    }
    let action = read_u32(buf, 0);
    let tx_id = read_u32(buf, 4);
    if action != ACTION_ANNOUNCE {
        return Err(TrackerError::InvalidField("udp announce response action"));
    }
    if tx_id != expected_tx_id {
        return Err(TrackerError::InvalidField("udp announce transaction_id"));
    }

    let interval = read_u32(buf, 8) as u64;
    let leechers = read_u32(buf, 12) as u64;
    let seeders = read_u32(buf, 16) as u64;
    let peer_bytes = &buf[ANNOUNCE_RESP_HEADER_LEN..];

    if peer_bytes.len() % 6 != 0 {
        return Err(TrackerError::InvalidField("udp announce compact peers"));
    }
    let peers = peer_bytes
        .chunks_exact(6)
        .map(|c| {
            let ip = Ipv4Addr::new(c[0], c[1], c[2], c[3]);
            let port = u16::from_be_bytes([c[4], c[5]]);
            SocketAddr::new(IpAddr::V4(ip), port)
        })
        .collect();

    Ok(AnnounceResponse {
        interval,
        complete: Some(seeders),
        incomplete: Some(leechers),
        peers,
    })
}

/// Announces to a `udp://` tracker using `transport` for per-network DNS resolution.
///
/// NOTE: On Android, binding UDP sockets per network will route through
/// `NetworkTransport::bind_udp` once wired in the platform adapter; here we resolve
/// per-network via `transport.resolve(...)` and run the full BEP-15 handshake + announce
/// with bounded exponential backoff.
pub async fn announce(
    transport: &dyn NetworkTransport,
    network: NetworkId,
    tracker_url: &str,
    req: &AnnounceRequest,
) -> Result<AnnounceResponse, TrackerError> {
    let url = parse_udp_url(tracker_url)?;
    let addrs = timeout(
        Duration::from_secs(5),
        transport.resolve(network, &url.host, url.port),
    )
    .await
    .map_err(|_| TrackerError::Timeout("DNS lookup"))?
    .map_err(|e| TrackerError::Io(e.to_string()))?;

    let mut last_err = None;
    for addr in addrs {
        match announce_socket_addr(addr, req, Duration::from_secs(3), 2).await {
            Ok(resp) => return Ok(resp),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| TrackerError::Io("no reachable UDP tracker address".to_string())))
}

/// Performs BEP-15 connect + announce directly against `addr` with exponential backoff retries.
pub async fn announce_socket_addr(
    addr: SocketAddr,
    req: &AnnounceRequest,
    base_timeout: Duration,
    max_retries: u32,
) -> Result<AnnounceResponse, TrackerError> {
    let bind_addr: SocketAddr = match addr {
        SocketAddr::V4(_) => "0.0.0.0:0".parse().unwrap(),
        SocketAddr::V6(_) => "[::]:0".parse().unwrap(),
    };
    let sock = UdpSocket::bind(bind_addr)
        .await
        .map_err(|e| TrackerError::Io(e.to_string()))?;
    sock.connect(addr)
        .await
        .map_err(|e| TrackerError::Io(e.to_string()))?;

    let mut recv_buf = vec![0u8; MAX_UDP_PACKET];

    // Step 1: Connect transaction -> connection_id.
    let conn_tx = next_transaction_id();
    let conn_pkt = encode_connect_request(conn_tx);
    let conn_resp_len = send_and_recv_with_backoff(&sock, &conn_pkt, &mut recv_buf, base_timeout, max_retries).await?;
    let connection_id = decode_connect_response(&recv_buf[..conn_resp_len], conn_tx)?;

    // Step 2: Announce transaction -> peer list.
    let ann_tx = next_transaction_id();
    let key = next_transaction_id();
    let ann_pkt = encode_announce_request(connection_id, ann_tx, req, key);
    let ann_resp_len = send_and_recv_with_backoff(&sock, &ann_pkt, &mut recv_buf, base_timeout, max_retries).await?;
    decode_announce_response(&recv_buf[..ann_resp_len], ann_tx)
}

async fn send_and_recv_with_backoff(
    sock: &UdpSocket,
    packet: &[u8],
    recv_buf: &mut [u8],
    base_timeout: Duration,
    max_retries: u32,
) -> Result<usize, TrackerError> {
    for attempt in 0..=max_retries {
        sock.send(packet)
            .await
            .map_err(|e| TrackerError::Io(e.to_string()))?;
        let wait = base_timeout.saturating_mul(1u32 << attempt.min(4));
        match timeout(wait, sock.recv(recv_buf)).await {
            Ok(Ok(n)) => return Ok(n),
            Ok(Err(e)) => return Err(TrackerError::Io(e.to_string())),
            Err(_) if attempt < max_retries => continue,
            Err(_) => return Err(TrackerError::Timeout("UDP recv")),
        }
    }
    Err(TrackerError::Timeout("UDP recv"))
}

fn parse_udp_error_frame(buf: &[u8], expected_tx_id: u32) -> TrackerError {
    let tx_id = read_u32(buf, 4);
    if tx_id != expected_tx_id {
        return TrackerError::InvalidField("udp error transaction_id");
    }
    let msg = String::from_utf8_lossy(&buf[8..]).trim().to_string();
    TrackerError::TrackerFailure(msg)
}

fn read_u32(buf: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        buf[offset],
        buf[offset + 1],
        buf[offset + 2],
        buf[offset + 3],
    ])
}

fn read_u64(buf: &[u8], offset: usize) -> u64 {
    u64::from_be_bytes([
        buf[offset],
        buf[offset + 1],
        buf[offset + 2],
        buf[offset + 3],
        buf[offset + 4],
        buf[offset + 5],
        buf[offset + 6],
        buf[offset + 7],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::torrent::metadata::metainfo::InfoHash;

    fn sample_req() -> AnnounceRequest {
        AnnounceRequest {
            info_hash: InfoHash([0xAB; 20]),
            peer_id: *b"-BT0001-123456789012",
            port: 6881,
            uploaded: 100,
            downloaded: 200,
            left: 300,
            compact: true,
            event: Some(TrackerEvent::Started),
        }
    }

    #[test]
    fn parses_udp_urls() {
        let u = parse_udp_url("udp://tracker.opentrackr.org:1337/announce").unwrap();
        assert_eq!(u.host, "tracker.opentrackr.org");
        assert_eq!(u.port, 1337);

        let v6 = parse_udp_url("udp://[2001:db8::1]:6969/announce").unwrap();
        assert_eq!(v6.host, "2001:db8::1");
        assert_eq!(v6.port, 6969);

        assert!(parse_udp_url("http://tracker.example/announce").is_err());
        assert!(parse_udp_url("udp://tracker.example/announce").is_err());
    }

    #[test]
    fn codecs_roundtrip_and_validate_tx_id() {
        let conn = encode_connect_request(0x1122_3344);
        assert_eq!(read_u64(&conn, 0), UDP_PROTOCOL_ID);
        assert_eq!(read_u32(&conn, 8), ACTION_CONNECT);
        assert_eq!(read_u32(&conn, 12), 0x1122_3344);

        let mut conn_resp = [0u8; 16];
        conn_resp[0..4].copy_from_slice(&ACTION_CONNECT.to_be_bytes());
        conn_resp[4..8].copy_from_slice(&0x1122_3344u32.to_be_bytes());
        conn_resp[8..16].copy_from_slice(&0xCAFE_BABE_DEAD_BEEFu64.to_be_bytes());
        assert_eq!(
            decode_connect_response(&conn_resp, 0x1122_3344).unwrap(),
            0xCAFE_BABE_DEAD_BEEF
        );
        assert!(decode_connect_response(&conn_resp, 0x9999_9999).is_err());

        let ann = encode_announce_request(0xCAFE_BABE_DEAD_BEEF, 7, &sample_req(), 42);
        assert_eq!(ann.len(), 98);
        assert_eq!(read_u32(&ann, 80), 2); // Started
        assert_eq!(u16::from_be_bytes([ann[96], ann[97]]), 6881);
    }

    #[tokio::test]
    async fn live_loopback_udp_tracker_roundtrip() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let server_addr = server.local_addr().unwrap();

        let task = tokio::spawn(async move {
            let mut buf = [0u8; 256];
            // Receive Connect Request
            let (n, peer) = server.recv_from(&mut buf).await.unwrap();
            assert_eq!(n, 16);
            assert_eq!(read_u64(&buf, 0), UDP_PROTOCOL_ID);
            let tx1 = read_u32(&buf, 12);

            let mut resp1 = [0u8; 16];
            resp1[0..4].copy_from_slice(&ACTION_CONNECT.to_be_bytes());
            resp1[4..8].copy_from_slice(&tx1.to_be_bytes());
            resp1[8..16].copy_from_slice(&0x0102_0304_0506_0708u64.to_be_bytes());
            server.send_to(&resp1, peer).await.unwrap();

            // Receive Announce Request
            let (n2, peer2) = server.recv_from(&mut buf).await.unwrap();
            assert_eq!(n2, 98);
            assert_eq!(read_u64(&buf, 0), 0x0102_0304_0506_0708);
            let tx2 = read_u32(&buf, 12);

            let mut resp2 = Vec::with_capacity(32);
            resp2.extend_from_slice(&ACTION_ANNOUNCE.to_be_bytes());
            resp2.extend_from_slice(&tx2.to_be_bytes());
            resp2.extend_from_slice(&1800u32.to_be_bytes()); // interval
            resp2.extend_from_slice(&12u32.to_be_bytes()); // leechers
            resp2.extend_from_slice(&99u32.to_be_bytes()); // seeders
            // Two compact peers: 203.0.113.1:6881 and 198.51.100.7:51413
            resp2.extend_from_slice(&[203, 0, 113, 1, 0x1A, 0xE1]);
            resp2.extend_from_slice(&[198, 51, 100, 7, 0xC8, 0xD5]);
            server.send_to(&resp2, peer2).await.unwrap();
        });

        let resp = announce_socket_addr(
            server_addr,
            &sample_req(),
            Duration::from_millis(500),
            1,
        )
        .await
        .unwrap();
        task.await.unwrap();

        assert_eq!(resp.interval, 1800);
        assert_eq!(resp.complete, Some(99));
        assert_eq!(resp.incomplete, Some(12));
        assert_eq!(
            resp.peers,
            vec![
                "203.0.113.1:6881".parse::<SocketAddr>().unwrap(),
                "198.51.100.7:51413".parse::<SocketAddr>().unwrap(),
            ]
        );
    }
}
