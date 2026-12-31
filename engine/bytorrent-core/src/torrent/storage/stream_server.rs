// Loopback HTTP Range streaming server (M6 foundation for "play while downloading").
//
// Security rules (strictly enforced):
//   - Binds ONLY to `127.0.0.1:0` (never `0.0.0.0`!), ephemeral OS port.
//   - Requires an exact secret URL path token (`/stream/<token>`), checked in
//     constant time so other apps/devices cannot probe or read active downloads.
//   - Caps request headers at 16 KiB and only allows `GET` / `HEAD`.
//
// Supports HTTP `206 Partial Content` (`Accept-Ranges: bytes`), including:
//   - open-ended ranges  (`bytes=1000-`)
//   - bounded ranges     (`bytes=1000-1999`)
//   - suffix ranges      (`bytes=-500`, used by players reading MP4 `moov` atoms at EOF!)
//   - out-of-bounds      (`416 Range Not Satisfiable`)

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::network::transport::BoxFuture;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const STREAM_CHUNK_SIZE: u64 = 64 * 1024; // 64 KiB streaming chunks (low RAM on Android)
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(5);

/// Data source backing the local HTTP Range server.
/// In production, this checks `PieceScheduler::is_range_verified`, marks missing
/// pieces `Urgent` on seek, waits for SHA-1 verification, and reads from `DiskStorage`.
pub trait StreamSource: Send + Sync + 'static {
    fn file_size(&self) -> u64;
    fn content_type(&self) -> &str;
    fn read_chunk<'a>(&'a self, offset: u64, length: u64) -> BoxFuture<'a, io::Result<Vec<u8>>>;
}

/// Running loopback stream server handle.
pub struct StreamServer {
    addr: SocketAddr,
    url: String,
    task: JoinHandle<()>,
}

impl StreamServer {
    /// Starts listening strictly on `127.0.0.1:0` with a required URL `token`.
    pub async fn start(source: Arc<dyn StreamSource>, token: String) -> io::Result<Self> {
        if token.is_empty() || !token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "stream token must be non-empty URL-safe ASCII",
            ));
        }

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let url = format!("http://{addr}/stream/{token}");
        let expected_path = format!("/stream/{token}");

        let task = tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, _peer)) => {
                        let source = Arc::clone(&source);
                        let expected_path = expected_path.clone();
                        tokio::spawn(async move {
                            let _ = handle_client(stream, source, &expected_path).await;
                        });
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self { addr, url, task })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn shutdown(self) {
        self.task.abort();
    }
}

impl Drop for StreamServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Parsed inclusive byte range `[start, end]`.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum RangeSpec {
    Full,
    Partial { start: u64, end: u64 },
    Unsatisfiable,
}

/// Parses an HTTP `Range: bytes=...` header value against `file_size`.
pub fn parse_range_header(header_value: &str, file_size: u64) -> RangeSpec {
    let trimmed = header_value.trim();
    let Some(spec) = trimmed.strip_prefix("bytes=") else {
        return RangeSpec::Full;
    };
    // Only single-range requests are needed for video playback/seeking.
    if spec.contains(',') {
        return RangeSpec::Unsatisfiable;
    }
    if file_size == 0 {
        return RangeSpec::Unsatisfiable;
    }

    let Some((start_s, end_s)) = spec.split_once('-') else {
        return RangeSpec::Unsatisfiable;
    };

    if start_s.is_empty() {
        // Suffix range: `bytes=-500` (last 500 bytes of the file).
        let Ok(suffix) = end_s.trim().parse::<u64>() else {
            return RangeSpec::Unsatisfiable;
        };
        if suffix == 0 {
            return RangeSpec::Unsatisfiable;
        }
        let take = suffix.min(file_size);
        RangeSpec::Partial {
            start: file_size - take,
            end: file_size - 1,
        }
    } else {
        let Ok(start) = start_s.trim().parse::<u64>() else {
            return RangeSpec::Unsatisfiable;
        };
        if start >= file_size {
            return RangeSpec::Unsatisfiable;
        }
        let end = if end_s.trim().is_empty() {
            file_size - 1
        } else {
            let Ok(parsed_end) = end_s.trim().parse::<u64>() else {
                return RangeSpec::Unsatisfiable;
            };
            if parsed_end < start {
                return RangeSpec::Unsatisfiable;
            }
            parsed_end.min(file_size - 1)
        };
        RangeSpec::Partial { start, end }
    }
}

async fn handle_client(
    mut stream: TcpStream,
    source: Arc<dyn StreamSource>,
    expected_path: &str,
) -> io::Result<()> {
    let mut header_buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];

    // Read headers until `\r\n\r\n`, capped at MAX_HEADER_BYTES.
    let header_end = loop {
        let n = timeout(HEADER_READ_TIMEOUT, stream.read(&mut chunk))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "header read timeout"))??;
        if n == 0 {
            return Ok(());
        }
        if header_buf.len() + n > MAX_HEADER_BYTES {
            write_simple_error(&mut stream, 431, "Request Header Fields Too Large", "").await?;
            return Ok(());
        }
        header_buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = header_buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
    };

    let text = std::str::from_utf8(&header_buf[..header_end])
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "non-UTF-8 request"))?;
    let mut lines = text.lines();
    let Some(req_line) = lines.next() else {
        write_simple_error(&mut stream, 400, "Bad Request", "").await?;
        return Ok(());
    };

    let mut parts = req_line.split_whitespace();
    let (Some(method), Some(path)) = (parts.next(), parts.next()) else {
        write_simple_error(&mut stream, 400, "Bad Request", "").await?;
        return Ok(());
    };

    // Strip any harmless query string before constant-time token path check.
    let clean_path = path.split('?').next().unwrap_or(path);
    if !constant_time_eq(clean_path.as_bytes(), expected_path.as_bytes()) {
        write_simple_error(&mut stream, 403, "Forbidden", "").await?;
        return Ok(());
    }

    let is_head = match method {
        "GET" => false,
        "HEAD" => true,
        _ => {
            write_simple_error(
                &mut stream,
                405,
                "Method Not Allowed",
                "Allow: GET, HEAD\r\n",
            )
            .await?;
            return Ok(());
        }
    };

    let range_header = lines.find_map(|line| {
        let (k, v) = line.split_once(':')?;
        if k.trim().eq_ignore_ascii_case("range") {
            Some(v)
        } else {
            None
        }
    });

    let file_size = source.file_size();
    let range = match range_header {
        Some(v) => parse_range_header(v, file_size),
        None => RangeSpec::Full,
    };

    let (status_line, start, length, content_range_hdr) = match range {
        RangeSpec::Full => ("HTTP/1.1 200 OK", 0, file_size, String::new()),
        RangeSpec::Partial { start, end } => (
            "HTTP/1.1 206 Partial Content",
            start,
            end - start + 1,
            format!("Content-Range: bytes {start}-{end}/{file_size}\r\n"),
        ),
        RangeSpec::Unsatisfiable => {
            let extra = format!("Content-Range: bytes */{file_size}\r\n");
            write_simple_error(&mut stream, 416, "Range Not Satisfiable", &extra).await?;
            return Ok(());
        }
    };

    let headers = format!(
        "{status_line}\r\n\
         Content-Type: {}\r\n\
         Accept-Ranges: bytes\r\n\
         Content-Length: {length}\r\n\
         {content_range_hdr}\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\r\n",
        source.content_type()
    );
    stream.write_all(headers.as_bytes()).await?;

    if is_head {
        stream.flush().await?;
        return Ok(());
    }

    // Stream payload in 64 KiB chunks so memory usage stays tiny even for huge videos.
    let mut offset = start;
    let mut remaining = length;
    while remaining > 0 {
        let to_read = remaining.min(STREAM_CHUNK_SIZE);
        let data = source.read_chunk(offset, to_read).await?;
        if data.is_empty() {
            break;
        }
        stream.write_all(&data).await?;
        let written = data.len() as u64;
        offset = offset.saturating_add(written);
        remaining = remaining.saturating_sub(written);
    }
    stream.flush().await?;
    Ok(())
}

async fn write_simple_error(
    stream: &mut TcpStream,
    code: u16,
    reason: &str,
    extra_headers: &str,
) -> io::Result<()> {
    let resp = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Length: 0\r\n{extra_headers}Connection: close\r\n\r\n"
    );
    stream.write_all(resp.as_bytes()).await?;
    stream.flush().await
}

/// Constant-time byte slice comparison to avoid timing leaks on the secret token.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MemSource(Vec<u8>);

    impl StreamSource for MemSource {
        fn file_size(&self) -> u64 {
            self.0.len() as u64
        }

        fn content_type(&self) -> &str {
            "video/mp4"
        }

        fn read_chunk<'a>(&'a self, offset: u64, length: u64) -> BoxFuture<'a, io::Result<Vec<u8>>> {
            let start = offset as usize;
            let end = (offset + length) as usize;
            let slice = self.0.get(start..end).map(|s| s.to_vec());
            Box::pin(async move {
                slice.ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "out of bounds"))
            })
        }
    }

    async fn send_raw(addr: SocketAddr, req: &str) -> (String, Vec<u8>) {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(req.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        let sep = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let headers = String::from_utf8(raw[..sep].to_vec()).unwrap();
        (headers, raw[sep + 4..].to_vec())
    }

    #[test]
    fn parses_http_range_variants() {
        assert_eq!(parse_range_header("bytes=10-29", 100), RangeSpec::Partial { start: 10, end: 29 });
        assert_eq!(parse_range_header("bytes=50-", 100), RangeSpec::Partial { start: 50, end: 99 });
        assert_eq!(parse_range_header("bytes=-10", 100), RangeSpec::Partial { start: 90, end: 99 });
        assert_eq!(parse_range_header("bytes=500-600", 100), RangeSpec::Unsatisfiable);
        assert_eq!(parse_range_header("bytes=20-10", 100), RangeSpec::Unsatisfiable);
    }

    #[tokio::test]
    async fn serves_ranges_and_enforces_loopback_token() {
        let data: Vec<u8> = (0..100u8).collect();
        let server = StreamServer::start(Arc::new(MemSource(data.clone())), "secret_123".into())
            .await
            .unwrap();
        let addr = server.local_addr();
        assert!(addr.ip().is_loopback());

        // Wrong token -> 403 Forbidden
        let (h, b) = send_raw(addr, "GET /stream/wrong HTTP/1.1\r\nHost: x\r\n\r\n").await;
        assert!(h.starts_with("HTTP/1.1 403 Forbidden"));
        assert!(b.is_empty());

        // Full GET -> 200 OK
        let (h, b) = send_raw(addr, "GET /stream/secret_123 HTTP/1.1\r\nHost: x\r\n\r\n").await;
        assert!(h.starts_with("HTTP/1.1 200 OK"));
        assert!(h.contains("Accept-Ranges: bytes"));
        assert_eq!(b, data);

        // Partial Range -> 206 Partial Content
        let (h, b) = send_raw(
            addr,
            "GET /stream/secret_123 HTTP/1.1\r\nHost: x\r\nRange: bytes=10-29\r\n\r\n",
        )
        .await;
        assert!(h.starts_with("HTTP/1.1 206 Partial Content"));
        assert!(h.contains("Content-Range: bytes 10-29/100"));
        assert_eq!(b, &data[10..30]);

        // Suffix Range (MP4 moov probe!) -> last 10 bytes
        let (h, b) = send_raw(
            addr,
            "GET /stream/secret_123 HTTP/1.1\r\nHost: x\r\nRange: bytes=-10\r\n\r\n",
        )
        .await;
        assert!(h.starts_with("HTTP/1.1 206 Partial Content"));
        assert_eq!(b, &data[90..100]);

        // Out-of-bounds -> 416 Range Not Satisfiable
        let (h, _) = send_raw(
            addr,
            "GET /stream/secret_123 HTTP/1.1\r\nHost: x\r\nRange: bytes=500-600\r\n\r\n",
        )
        .await;
        assert!(h.starts_with("HTTP/1.1 416 Range Not Satisfiable"));

        // HEAD -> headers only, empty body
        let (h, b) = send_raw(addr, "HEAD /stream/secret_123 HTTP/1.1\r\nHost: x\r\n\r\n").await;
        assert!(h.starts_with("HTTP/1.1 200 OK"));
        assert!(h.contains("Content-Length: 100"));
        assert!(b.is_empty());

        server.shutdown();
    }
}
