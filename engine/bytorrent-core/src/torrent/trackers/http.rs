// HTTP BitTorrent tracker client (BEP-3 + BEP-23 compact IPv4 + BEP-7 compact IPv6).
//
// Runs strictly through our own `NetworkTransport` trait — meaning every tracker
// announce automatically binds to the chosen network (Wi-Fi, Cellular, Ethernet)
// with zero external HTTP crate bloat.
//
// Security notes:
//   - Never converts the HTTP response body to UTF-8 (compact peer lists are raw binary!).
//   - Caps response size at 1 MiB to block abusive tracker responses.
//   - Validates compact peer byte lengths (multiple of 6 for IPv4, 18 for IPv6).

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;

use crate::network::transport::{NetworkId, NetworkTransport};
use crate::torrent::metadata::bencode::{self, BencodeError, BencodeValue};
use crate::torrent::metadata::metainfo::InfoHash;

const TRACKER_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 1024 * 1024; // 1 MiB cap

/// Optional announce lifecycle event sent to trackers.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum TrackerEvent {
    Started,
    Stopped,
    Completed,
}

impl TrackerEvent {
    fn as_str(self) -> &'static str {
        match self {
            TrackerEvent::Started => "started",
            TrackerEvent::Stopped => "stopped",
            TrackerEvent::Completed => "completed",
        }
    }
}

/// Parameters for one HTTP tracker announce request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnnounceRequest {
    pub info_hash: InfoHash,
    pub peer_id: [u8; 20],
    pub port: u16,
    pub uploaded: u64,
    pub downloaded: u64,
    pub left: u64,
    pub compact: bool,
    pub event: Option<TrackerEvent>,
}

/// Parsed response from an HTTP BitTorrent tracker.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnnounceResponse {
    pub interval: u64,
    pub complete: Option<u64>,
    pub incomplete: Option<u64>,
    pub peers: Vec<SocketAddr>,
}

/// Errors produced during HTTP tracker announces.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TrackerError {
    InvalidUrl(String),
    UnsupportedScheme(String),
    Io(String),
    Timeout(&'static str),
    InvalidHttpResponse(String),
    HttpStatus(u16),
    ResponseTooLarge,
    Bencode(BencodeError),
    TrackerFailure(String),
    InvalidField(&'static str),
}

impl From<BencodeError> for TrackerError {
    fn from(err: BencodeError) -> Self {
        TrackerError::Bencode(err)
    }
}

impl fmt::Display for TrackerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TrackerError::InvalidUrl(u) => write!(f, "invalid tracker URL: {u}"),
            TrackerError::UnsupportedScheme(s) => {
                write!(f, "unsupported tracker scheme '{s}' (M5 supports http:// only)")
            }
            TrackerError::Io(e) => write!(f, "tracker I/O error: {e}"),
            TrackerError::Timeout(step) => write!(f, "tracker {step} timed out"),
            TrackerError::InvalidHttpResponse(msg) => write!(f, "invalid HTTP response: {msg}"),
            TrackerError::HttpStatus(code) => write!(f, "tracker returned HTTP status {code}"),
            TrackerError::ResponseTooLarge => write!(f, "tracker response exceeded 1 MiB limit"),
            TrackerError::Bencode(e) => write!(f, "tracker bencode error: {e}"),
            TrackerError::TrackerFailure(msg) => write!(f, "tracker reported failure: {msg}"),
            TrackerError::InvalidField(field) => write!(f, "invalid tracker field '{field}'"),
        }
    }
}

impl std::error::Error for TrackerError {}

/// Parsed components of an `http://host[:port]/path[?query]` tracker URL.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedUrl {
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
}

/// Sends an HTTP tracker `announce` request over `transport` bound to `network`.
pub async fn announce(
    transport: &dyn NetworkTransport,
    network: NetworkId,
    tracker_url: &str,
    req: &AnnounceRequest,
) -> Result<AnnounceResponse, TrackerError> {
    let url = parse_http_url(tracker_url)?;
    let query = build_announce_query(req);
    let separator = if url.path_and_query.contains('?') { "&" } else { "?" };
    let target = format!("{}{}{}", url.path_and_query, separator, query);

    let host_header = if url.host.contains(':') {
        format!("[{}]:{}", url.host, url.port)
    } else if url.port == 80 {
        url.host.clone()
    } else {
        format!("{}:{}", url.host, url.port)
    };

    // 1. Per-network DNS lookup.
    let addrs = timeout(
        TRACKER_TIMEOUT,
        transport.resolve(network, &url.host, url.port),
    )
    .await
    .map_err(|_| TrackerError::Timeout("DNS lookup"))?
    .map_err(|e| TrackerError::Io(e.to_string()))?;

    if addrs.is_empty() {
        return Err(TrackerError::Io("no DNS addresses returned".to_string()));
    }

    // 2. Try every resolved address in order (critical on dual-stack IPv6/IPv4 networks
    //    where the first address may be unreachable while the second succeeds!).
    let mut last_err = None;
    let mut connected_stream = None;
    for addr in addrs {
        match timeout(TRACKER_TIMEOUT, transport.connect_tcp(network, addr)).await {
            Ok(Ok(s)) => {
                connected_stream = Some(s);
                break;
            }
            Ok(Err(e)) => last_err = Some(TrackerError::Io(e.to_string())),
            Err(_) => last_err = Some(TrackerError::Timeout("connect")),
        }
    }
    let mut stream = connected_stream.ok_or_else(|| {
        last_err.unwrap_or_else(|| TrackerError::Io("failed to connect to tracker".to_string()))
    })?;

    // 3. Send HTTP/1.1 GET request.
    let http_req = format!(
        "GET {target} HTTP/1.1\r\nHost: {host_header}\r\nUser-Agent: ByTorrent/0.1\r\nConnection: close\r\n\r\n"
    );
    timeout(TRACKER_TIMEOUT, stream.write_all(http_req.as_bytes()))
        .await
        .map_err(|_| TrackerError::Timeout("write"))?
        .map_err(|e| TrackerError::Io(e.to_string()))?;

    // 4. Read raw binary response up to MAX_RESPONSE_BYTES + 1 to detect oversize payloads.
    let mut raw = Vec::new();
    timeout(
        TRACKER_TIMEOUT,
        stream.take((MAX_RESPONSE_BYTES + 1) as u64).read_to_end(&mut raw),
    )
    .await
    .map_err(|_| TrackerError::Timeout("read"))?
    .map_err(|e| TrackerError::Io(e.to_string()))?;

    if raw.len() > MAX_RESPONSE_BYTES {
        return Err(TrackerError::ResponseTooLarge);
    }

    let (status, body) = extract_http_body(&raw)?;
    if status != 200 {
        return Err(TrackerError::HttpStatus(status));
    }

    parse_announce_response(&body)
}

/// Percent-encodes arbitrary raw bytes (used for binary 20-byte `info_hash` and `peer_id`).
pub fn percent_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

fn build_announce_query(req: &AnnounceRequest) -> String {
    let mut q = format!(
        "info_hash={}&peer_id={}&port={}&uploaded={}&downloaded={}&left={}&compact={}",
        percent_encode(req.info_hash.as_bytes()),
        percent_encode(&req.peer_id),
        req.port,
        req.uploaded,
        req.downloaded,
        req.left,
        if req.compact { 1 } else { 0 },
    );
    if let Some(event) = req.event {
        q.push_str("&event=");
        q.push_str(event.as_str());
    }
    q
}

/// Parses an `http://` URL (including optional port, query string, and bracketed IPv6 hosts).
pub fn parse_http_url(url: &str) -> Result<ParsedUrl, TrackerError> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| TrackerError::InvalidUrl(url.to_string()))?;
    if !scheme.eq_ignore_ascii_case("http") {
        return Err(TrackerError::UnsupportedScheme(scheme.to_lowercase()));
    }

    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };
    if authority.is_empty() {
        return Err(TrackerError::InvalidUrl(url.to_string()));
    }

    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        // Bracketed IPv6 literal, e.g. `[2001:db8::1]:8080`
        let (ipv6, tail) = after_open
            .split_once(']')
            .ok_or_else(|| TrackerError::InvalidUrl(url.to_string()))?;
        if tail.is_empty() {
            (ipv6.to_string(), 80u16)
        } else if let Some(port_str) = tail.strip_prefix(':') {
            let p = port_str
                .parse::<u16>()
                .map_err(|_| TrackerError::InvalidUrl(url.to_string()))?;
            (ipv6.to_string(), p)
        } else {
            return Err(TrackerError::InvalidUrl(url.to_string()));
        }
    } else if let Some((h, port_str)) = authority.rsplit_once(':') {
        let p = port_str
            .parse::<u16>()
            .map_err(|_| TrackerError::InvalidUrl(url.to_string()))?;
        (h.to_string(), p)
    } else {
        (authority.to_string(), 80u16)
    };

    if host.is_empty() {
        return Err(TrackerError::InvalidUrl(url.to_string()));
    }

    Ok(ParsedUrl {
        host,
        port,
        path_and_query,
    })
}

/// Splits raw HTTP response bytes into `(status_code, decoded_body_bytes)`.
/// Preserves raw binary data and handles `Transfer-Encoding: chunked`.
pub fn extract_http_body(raw: &[u8]) -> Result<(u16, Vec<u8>), TrackerError> {
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| TrackerError::InvalidHttpResponse("missing header terminator".to_string()))?;

    let header_text = std::str::from_utf8(&raw[..sep])
        .map_err(|_| TrackerError::InvalidHttpResponse("non-UTF-8 HTTP headers".to_string()))?;
    let body_raw = &raw[sep + 4..];

    let mut lines = header_text.lines();
    let status_line = lines
        .next()
        .ok_or_else(|| TrackerError::InvalidHttpResponse("missing status line".to_string()))?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| TrackerError::InvalidHttpResponse(format!("bad status line: {status_line}")))?;

    let is_chunked = lines.any(|line| {
        line.split_once(':').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
        })
    });

    let body = if is_chunked {
        decode_chunked(body_raw)?
    } else {
        body_raw.to_vec()
    };

    Ok((status, body))
}

fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>, TrackerError> {
    let mut out = Vec::new();
    loop {
        let crlf = data
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| TrackerError::InvalidHttpResponse("bad chunk header".to_string()))?;
        let size_line = std::str::from_utf8(&data[..crlf])
            .map_err(|_| TrackerError::InvalidHttpResponse("non-UTF-8 chunk size".to_string()))?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| TrackerError::InvalidHttpResponse(format!("invalid chunk size '{size_hex}'")))?;
        data = &data[crlf + 2..];

        if size == 0 {
            return Ok(out);
        }
        if out.len().saturating_add(size) > MAX_RESPONSE_BYTES {
            return Err(TrackerError::ResponseTooLarge);
        }
        if data.len() < size + 2 || &data[size..size + 2] != b"\r\n" {
            return Err(TrackerError::InvalidHttpResponse("truncated chunk body".to_string()));
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
}

/// Parses a bencoded HTTP tracker announce response (compact IPv4, compact IPv6, or dict list).
pub fn parse_announce_response(body: &[u8]) -> Result<AnnounceResponse, TrackerError> {
    let val = bencode::decode(body)?;
    let dict = val
        .as_dict()
        .ok_or(TrackerError::InvalidField("response root"))?;

    if let Some(reason) = dict.get(&b"failure reason"[..]).and_then(BencodeValue::as_str) {
        return Err(TrackerError::TrackerFailure(reason.to_string()));
    }

    let interval_i64 = dict
        .get(&b"interval"[..])
        .and_then(BencodeValue::as_int)
        .ok_or(TrackerError::InvalidField("interval"))?;
    if interval_i64 < 0 {
        return Err(TrackerError::InvalidField("interval"));
    }

    let complete = dict
        .get(&b"complete"[..])
        .and_then(BencodeValue::as_int)
        .and_then(|n| u64::try_from(n).ok());
    let incomplete = dict
        .get(&b"incomplete"[..])
        .and_then(BencodeValue::as_int)
        .and_then(|n| u64::try_from(n).ok());

    let mut peers = Vec::new();
    if let Some(peers_val) = dict.get(&b"peers"[..]) {
        match peers_val {
            // BEP-23 compact IPv4 peers: 6 bytes each (4-byte IPv4 + 2-byte big-endian port).
            BencodeValue::Bytes(raw) => {
                if raw.len() % 6 != 0 {
                    return Err(TrackerError::InvalidField("peers (compact IPv4 length)"));
                }
                for chunk in raw.chunks_exact(6) {
                    let ip = Ipv4Addr::new(chunk[0], chunk[1], chunk[2], chunk[3]);
                    let port = u16::from_be_bytes([chunk[4], chunk[5]]);
                    peers.push(SocketAddr::new(IpAddr::V4(ip), port));
                }
            }
            // Classic BEP-3 dictionary list fallback.
            BencodeValue::List(items) => {
                for item in items {
                    let pdict = item.as_dict().ok_or(TrackerError::InvalidField("peers[]"))?;
                    let ip_str = pdict
                        .get(&b"ip"[..])
                        .and_then(BencodeValue::as_str)
                        .ok_or(TrackerError::InvalidField("peers[].ip"))?;
                    let ip: IpAddr = ip_str
                        .parse()
                        .map_err(|_| TrackerError::InvalidField("peers[].ip"))?;
                    let port_i64 = pdict
                        .get(&b"port"[..])
                        .and_then(BencodeValue::as_int)
                        .ok_or(TrackerError::InvalidField("peers[].port"))?;
                    let port = u16::try_from(port_i64)
                        .map_err(|_| TrackerError::InvalidField("peers[].port"))?;
                    peers.push(SocketAddr::new(ip, port));
                }
            }
            _ => return Err(TrackerError::InvalidField("peers")),
        }
    }

    // BEP-7 compact IPv6 peers: 18 bytes each (16-byte IPv6 + 2-byte big-endian port).
    if let Some(peers6_val) = dict.get(&b"peers6"[..]) {
        let raw = peers6_val
            .as_bytes()
            .ok_or(TrackerError::InvalidField("peers6"))?;
        if raw.len() % 18 != 0 {
            return Err(TrackerError::InvalidField("peers6 (compact IPv6 length)"));
        }
        for chunk in raw.chunks_exact(18) {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&chunk[..16]);
            let ip = Ipv6Addr::from(octets);
            let port = u16::from_be_bytes([chunk[16], chunk[17]]);
            peers.push(SocketAddr::new(IpAddr::V6(ip), port));
        }
    }

    Ok(AnnounceResponse {
        interval: interval_i64 as u64,
        complete,
        incomplete,
        peers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encodes_binary_info_hash() {
        let raw = [0x12, 0x34, 0xAB, b'A', b'-', 0x00, 0xFF];
        assert_eq!(percent_encode(&raw), "%124%ABA-%00%FF");
    }

    #[test]
    fn parses_http_urls_and_rejects_other_schemes() {
        let u1 = parse_http_url("http://tracker.example/announce?passkey=abc").unwrap();
        assert_eq!(u1.host, "tracker.example");
        assert_eq!(u1.port, 80);
        assert_eq!(u1.path_and_query, "/announce?passkey=abc");

        let u2 = parse_http_url("http://[2001:db8::1]:6969/ann").unwrap();
        assert_eq!(u2.host, "2001:db8::1");
        assert_eq!(u2.port, 6969);
        assert_eq!(u2.path_and_query, "/ann");

        assert!(matches!(
            parse_http_url("udp://tracker.example:6969/announce"),
            Err(TrackerError::UnsupportedScheme(s)) if s == "udp"
        ));
        assert!(matches!(
            parse_http_url("https://tracker.example/announce"),
            Err(TrackerError::UnsupportedScheme(s)) if s == "https"
        ));
    }

    #[test]
    fn parses_compact_ipv4_and_ipv6_peers() {
        let mut raw_v4 = Vec::new();
        raw_v4.extend_from_slice(&[192, 0, 2, 10]);
        raw_v4.extend_from_slice(&6881u16.to_be_bytes());
        raw_v4.extend_from_slice(&[198, 51, 100, 20]);
        raw_v4.extend_from_slice(&51413u16.to_be_bytes());

        let mut raw_v6 = Vec::new();
        let ipv6 = Ipv6Addr::new(0x2001, 0x0db8, 0, 0, 0, 0, 0, 1);
        raw_v6.extend_from_slice(&ipv6.octets());
        raw_v6.extend_from_slice(&6882u16.to_be_bytes());

        let mut body = Vec::new();
        body.extend_from_slice(b"d8:completei5e10:incompletei2e8:intervali1800e5:peers12:");
        body.extend_from_slice(&raw_v4);
        body.extend_from_slice(b"6:peers618:");
        body.extend_from_slice(&raw_v6);
        body.push(b'e');

        let res = parse_announce_response(&body).unwrap();
        assert_eq!(res.interval, 1800);
        assert_eq!(res.complete, Some(5));
        assert_eq!(res.incomplete, Some(2));
        assert_eq!(res.peers.len(), 3);
        assert_eq!(res.peers[0], "192.0.2.10:6881".parse().unwrap());
        assert_eq!(res.peers[1], "198.51.100.20:51413".parse().unwrap());
        assert_eq!(res.peers[2], "[2001:db8::1]:6882".parse().unwrap());
    }

    #[test]
    fn handles_tracker_failure_and_bad_compact_length() {
        let fail = b"d14:failure reason12:invalid infoe";
        assert!(matches!(
            parse_announce_response(fail),
            Err(TrackerError::TrackerFailure(msg)) if msg == "invalid info"
        ));

        let bad_len = b"d8:intervali600e5:peers5:abcdee";
        assert!(matches!(
            parse_announce_response(bad_len),
            Err(TrackerError::InvalidField(_))
        ));
    }

    #[test]
    fn extracts_binary_and_chunked_http_bodies() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\n\xFF\x00\xFE";
        let (status, body) = extract_http_body(raw).unwrap();
        assert_eq!(status, 200);
        assert_eq!(body, vec![0xFF, 0x00, 0xFE]);

        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
        let (status2, body2) = extract_http_body(chunked).unwrap();
        assert_eq!(status2, 200);
        assert_eq!(body2, b"abcde");
    }
}
