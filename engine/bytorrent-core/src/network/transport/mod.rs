// Portable networking contract for ByTorrent (ZERO Android/Windows imports!).
//
// Why this file matters:
//   `bytorrent-core` never creates raw OS sockets directly. Instead, it asks
//   whatever `NetworkTransport` adapter the current platform plugged in:
//     - Android (`bytorrent-android`): binds sockets via NDK android_setsocknetwork
//     - Windows (`bytorrent-windows`, future): binds via Windows interface APIs
//     - Desktop CLI / tests (`bytorrent-cli`): DefaultTransport or fake links

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{lookup_host, TcpSocket, TcpStream};
use tokio::time::timeout;

/// A logical network ID chosen by the platform adapter.
/// On Android, this holds `Network.getNetworkHandle()` (e.g. 2709235093517).
/// On desktop/simulator tests, it can be any number (e.g. 1 = fake Wi-Fi, 2 = fake Cell).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct NetworkId(pub u64);

/// High-level type of a network interface.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum NetworkKind {
    Wifi,
    Cellular,
    Ethernet,
    Unknown,
}

/// Type alias for a heap-allocated async return value ("future").
/// Using `BoxFuture` lets us store any platform adapter behind `Arc<dyn NetworkTransport>`
/// without needing an extra crate like `async-trait`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The contract EVERY platform adapter must implement.
/// `Send + Sync` means the transport can be safely shared across Tokio tasks/threads.
pub trait NetworkTransport: Send + Sync {
    /// Resolve `host:port` specifically on `network`.
    /// Crucial on IPv6-only NAT64 cellular carriers (proven in M2!).
    fn resolve<'a>(
        &'a self,
        network: NetworkId,
        host: &'a str,
        port: u16,
    ) -> BoxFuture<'a, io::Result<Vec<SocketAddr>>>;

    /// Open an async TCP connection to `addr` bound to `network`.
    fn connect_tcp<'a>(
        &'a self,
        network: NetworkId,
        addr: SocketAddr,
    ) -> BoxFuture<'a, io::Result<TcpStream>>;
}

/// Standard OS transport for desktop (`bytorrent-cli`) using the default system network.
pub struct DefaultTransport;

impl NetworkTransport for DefaultTransport {
    fn resolve<'a>(
        &'a self,
        _network: NetworkId,
        host: &'a str,
        port: u16,
    ) -> BoxFuture<'a, io::Result<Vec<SocketAddr>>> {
        Box::pin(async move {
            let addrs = lookup_host((host, port)).await?.collect();
            Ok(addrs)
        })
    }

    fn connect_tcp<'a>(
        &'a self,
        _network: NetworkId,
        addr: SocketAddr,
    ) -> BoxFuture<'a, io::Result<TcpStream>> {
        Box::pin(async move {
            // Create a TcpSocket matching IPv4 or IPv6 BEFORE connecting.
            // (On Android, this is the exact spot where we call android_setsocknetwork!)
            let socket = match addr {
                SocketAddr::V4(_) => TcpSocket::new_v4()?,
                SocketAddr::V6(_) => TcpSocket::new_v6()?,
            };
            socket.connect(addr).await
        })
    }
}

/// Result of probing an IP echo server (like `api.ipify.org:80`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProbeResult {
    pub public_ip: String,
    pub dns_addr: SocketAddr,
    pub elapsed_ms: u128,
}

/// Default timeout for connect + read during a probe.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Reusable async TCP probe (Rust's version of Java's `TcpProbe.fetchPublicIp`!).
/// Works with ANY `NetworkTransport` — desktop today, Android NDK in Step 3!
pub async fn probe_public_ip(
    transport: &dyn NetworkTransport,
    network: NetworkId,
    host: &str,
    port: u16,
) -> io::Result<ProbeResult> {
    let start = Instant::now();

    // 1. Resolve hostname on THIS specific network.
    let addrs = timeout(PROBE_TIMEOUT, transport.resolve(network, host, port))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "DNS lookup timed out"))??;

    let addr = *addrs
        .first()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "No DNS addresses returned"))?;

    // 2. Open TCP connection bound to THIS specific network.
    let mut stream = timeout(PROBE_TIMEOUT, transport.connect_tcp(network, addr))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "TCP connect timed out"))??;

    // 3. Send minimal raw HTTP/1.1 GET request.
    let request = format!(
        "GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    );
    timeout(PROBE_TIMEOUT, stream.write_all(request.as_bytes()))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "HTTP write timed out"))??;

    // 4. Read full response (server closes after replying thanks to `Connection: close`).
    // Cap buffer at 16 KiB so a weird server can't make us allocate unbounded memory.
    let mut raw = Vec::new();
    timeout(PROBE_TIMEOUT, stream.take(16 * 1024).read_to_end(&mut raw))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "HTTP read timed out"))??;

    let text = String::from_utf8(raw)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Response was not valid UTF-8"))?;

    let public_ip = parse_last_non_empty_line(&text)
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "Empty HTTP response"))?;

    Ok(ProbeResult {
        public_ip: public_ip.to_string(),
        dns_addr: addr,
        elapsed_ms: start.elapsed().as_millis(),
    })
}

/// Extracts the last non-empty line from an HTTP response (the body IP for `api.ipify.org`).
fn parse_last_non_empty_line(response: &str) -> Option<&str> {
    response
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
}

// Unit tests run right on your PC with `cargo test --workspace`!
#[cfg(test)]
mod tests {
    use super::parse_last_non_empty_line;

    #[test]
    fn extracts_ip_from_http_response() {
        let sample = "HTTP/1.1 200 OK\r\nContent-Length: 13\r\n\r\n49.204.25.120\r\n";
        assert_eq!(parse_last_non_empty_line(sample), Some("49.204.25.120"));
    }

    #[test]
    fn returns_none_for_blank_response() {
        assert_eq!(parse_last_non_empty_line("   \r\n\n  "), None);
    }
}
