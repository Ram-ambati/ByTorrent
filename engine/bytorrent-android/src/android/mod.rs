// Android NDK multinetwork adapter implementing `bytorrent-core`'s `NetworkTransport`.
//
// Calls Android's built-in `libandroid.so` functions from `<android/multinetwork.h>`:
//   1. `android_getaddrinfofornetwork` — resolves DNS strictly over one network handle.
//   2. `android_setsocknetwork`        — binds a socket fd to one network handle BEFORE connect().
//
// Notice: `bytorrent-core` still has ZERO Android imports. All unsafe C calls live right here.

use std::ffi::{CStr, CString};
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::os::unix::io::AsRawFd;
use std::ptr;

use bytorrent_core::network::transport::{BoxFuture, NetworkId, NetworkTransport};
use libc::{addrinfo, c_char, c_int, freeaddrinfo, gai_strerror, sockaddr_in, sockaddr_in6};
use tokio::net::{TcpSocket, TcpStream};

// Link against Android's system `libandroid.so` (available since API 23; our minSdk is 29).
#[link(name = "android")]
extern "C" {
    /// Binds an open socket file descriptor to a specific Android `NetworkHandle`.
    /// Returns 0 on success, or -1 on error (with `errno` set).
    fn android_setsocknetwork(network: u64, fd: c_int) -> c_int;

    /// Resolves `node` (hostname or IP literal) and `service` (port string) strictly
    /// through the given Android `NetworkHandle`.
    /// Returns 0 on success, or a `getaddrinfo` error code on failure.
    fn android_getaddrinfofornetwork(
        network: u64,
        node: *const c_char,
        service: *const c_char,
        hints: *const addrinfo,
        res: *mut *mut addrinfo,
    ) -> c_int;
}

/// RAII safety wrapper around the linked list returned by `android_getaddrinfofornetwork`.
/// Guarantees `freeaddrinfo` is ALWAYS called when this guard goes out of scope (even on error),
/// so we never leak C memory.
struct AddrInfoGuard(*mut addrinfo);

impl Drop for AddrInfoGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // Safety: `self.0` was allocated by `android_getaddrinfofornetwork`.
            unsafe { freeaddrinfo(self.0) };
        }
    }
}

/// Android implementation of `NetworkTransport` backed by NDK multinetwork APIs.
pub struct AndroidTransport;

impl NetworkTransport for AndroidTransport {
    fn resolve<'a>(
        &'a self,
        network: NetworkId,
        host: &'a str,
        port: u16,
    ) -> BoxFuture<'a, io::Result<Vec<SocketAddr>>> {
        let host = host.to_owned();
        Box::pin(async move {
            if network.0 == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "Network handle is 0 (network unavailable)",
                ));
            }

            // `android_getaddrinfofornetwork` is a blocking C call.
            // Run it on Tokio's blocking pool so async network I/O tasks never stall.
            tokio::task::spawn_blocking(move || resolve_blocking(network.0, &host, port))
                .await
                .map_err(|err| io::Error::new(io::ErrorKind::Other, format!("DNS task failed: {err}")))?
        })
    }

    fn connect_tcp<'a>(
        &'a self,
        network: NetworkId,
        addr: SocketAddr,
    ) -> BoxFuture<'a, io::Result<TcpStream>> {
        Box::pin(async move {
            if network.0 == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "Network handle is 0 (network unavailable)",
                ));
            }

            // 1. Create a non-blocking Tokio socket matching IPv4 or IPv6.
            let socket = match addr {
                SocketAddr::V4(_) => TcpSocket::new_v4()?,
                SocketAddr::V6(_) => TcpSocket::new_v6()?,
            };

            // 2. Bind the raw fd to the exact Android network BEFORE calling connect().
            let fd = socket.as_raw_fd();
            // Safety: `fd` is owned and open for the lifetime of `socket`.
            let rc = unsafe { android_setsocknetwork(network.0, fd) };
            if rc != 0 {
                // On failure, NDK sets errno; `last_os_error()` reads it safely.
                return Err(io::Error::last_os_error());
            }

            // 3. Connect asynchronously using Tokio (fully non-blocking!).
            socket.connect(addr).await
        })
    }
}

/// Resolves `host:port` for UDP (`SOCK_DGRAM`) strictly through `net_handle`.
pub async fn resolve_udp(net_handle: u64, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    if net_handle == 0 {
        return Err(io::Error::new(
            io::ErrorKind::NotConnected,
            "Network handle is 0 (network unavailable)",
        ));
    }
    let host = host.to_owned();
    tokio::task::spawn_blocking(move || resolve_blocking_with_type(net_handle, &host, port, libc::SOCK_DGRAM))
        .await
        .map_err(|err| io::Error::new(io::ErrorKind::Other, format!("UDP DNS task failed: {err}")))?
}

/// Opens a connected Tokio `UdpSocket` bound strictly to `net_handle` via `android_setsocknetwork`.
pub async fn connect_udp_bound(net_handle: u64, target: SocketAddr) -> io::Result<tokio::net::UdpSocket> {
    if net_handle == 0 {
        return Err(io::Error::new(
            io::ErrorKind::NotConnected,
            "Network handle is 0 (network unavailable)",
        ));
    }
    let bind_addr: SocketAddr = match target {
        SocketAddr::V4(_) => "0.0.0.0:0".parse().unwrap(),
        SocketAddr::V6(_) => "[::]:0".parse().unwrap(),
    };
    let sock = tokio::net::UdpSocket::bind(bind_addr).await?;
    let fd = sock.as_raw_fd();
    // Safety: `fd` is owned and open for the lifetime of `sock`.
    let rc = unsafe { android_setsocknetwork(net_handle, fd) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    sock.connect(target).await?;
    Ok(sock)
}

/// Synchronous wrapper around `android_getaddrinfofornetwork` (TCP default).
fn resolve_blocking(net_handle: u64, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    resolve_blocking_with_type(net_handle, host, port, libc::SOCK_STREAM)
}

/// Synchronous wrapper around `android_getaddrinfofornetwork` with explicit socket type.
fn resolve_blocking_with_type(
    net_handle: u64,
    host: &str,
    port: u16,
    socktype: c_int,
) -> io::Result<Vec<SocketAddr>> {
    let c_host = CString::new(host)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Host contains NUL byte"))?;
    let c_port = CString::new(port.to_string())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Port contains NUL byte"))?;

    // Zero-initialize hints:
    // - `AF_UNSPEC` allows IPv4 OR IPv6 (essential for IPv6-only NAT64 cellular!).
    // - No `AI_NUMERICHOST` flag so NAT64 synthesis works when needed.
    let mut hints: addrinfo = unsafe { std::mem::zeroed() };
    hints.ai_family = libc::AF_UNSPEC;
    hints.ai_socktype = socktype;

    let mut raw_res: *mut addrinfo = ptr::null_mut();
    let rc = unsafe {
        android_getaddrinfofornetwork(
            net_handle,
            c_host.as_ptr(),
            c_port.as_ptr(),
            &hints,
            &mut raw_res,
        )
    };

    if rc != 0 {
        let msg = unsafe {
            let err_ptr = gai_strerror(rc);
            if err_ptr.is_null() {
                format!("getaddrinfo error code {rc}")
            } else {
                CStr::from_ptr(err_ptr).to_string_lossy().into_owned()
            }
        };
        return Err(io::Error::new(
            io::ErrorKind::Other,
            format!("android_getaddrinfofornetwork failed: {msg}"),
        ));
    }

    // Wrap result so `freeaddrinfo` runs automatically when returning.
    let _guard = AddrInfoGuard(raw_res);

    let mut addrs = Vec::new();
    let mut current = raw_res;

    while !current.is_null() {
        // Safety: `current` points to a valid `addrinfo` node owned by `_guard`.
        let info = unsafe { &*current };
        if !info.ai_addr.is_null() {
            match info.ai_family {
                libc::AF_INET
                    if (info.ai_addrlen as usize) >= std::mem::size_of::<sockaddr_in>() =>
                {
                    let sin = unsafe { &*(info.ai_addr as *const sockaddr_in) };
                    // Network byte order (big-endian) -> Rust IPv4/port.
                    let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                    let p = u16::from_be(sin.sin_port);
                    addrs.push(SocketAddr::V4(SocketAddrV4::new(ip, p)));
                }
                libc::AF_INET6
                    if (info.ai_addrlen as usize) >= std::mem::size_of::<sockaddr_in6>() =>
                {
                    let sin6 = unsafe { &*(info.ai_addr as *const sockaddr_in6) };
                    let ip = Ipv6Addr::from(sin6.sin6_addr.s6_addr);
                    let p = u16::from_be(sin6.sin6_port);
                    addrs.push(SocketAddr::V6(SocketAddrV6::new(
                        ip,
                        p,
                        sin6.sin6_flowinfo,
                        sin6.sin6_scope_id,
                    )));
                }
                _ => {}
            }
        }
        current = info.ai_next;
    }

    Ok(addrs)
}
