// Desktop CLI runner and future multi-link simulator (M4–M7).
//
// Modes:
//   - No args: `cargo run -p bytorrent-cli`
//       Runs a single Tokio TCP probe on the default OS network.
//   - Local IPs: `cargo run -p bytorrent-cli -- 192.168.0.9 10.73.125.45`
//       Runs simultaneous Tokio TCP probes bound to each interface IP.
//   - Inspect: `cargo run -p bytorrent-cli -- inspect path\to\file.torrent`
//       Parses a real .torrent file, announces to its HTTP tracker, completes a
//       real 68-byte BitTorrent handshake with live peers, and prints their messages.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use bytorrent_core::network::transport::{
    probe_public_ip, BoxFuture, DefaultTransport, NetworkId, NetworkTransport,
};
use bytorrent_core::torrent::metadata::metainfo::TorrentMetadata;
use bytorrent_core::torrent::protocol::wire::{
    perform_handshake, read_message, write_message, Handshake, PeerMessage,
};
use bytorrent_core::torrent::trackers::http::{self, AnnounceRequest, TrackerEvent};
use tokio::net::{lookup_host, TcpSocket, TcpStream};
use tokio::time::timeout;

/// Simple cross-platform desktop adapter that binds outgoing sockets to a specific
/// local interface IP (e.g., Wi-Fi `192.168.0.9` vs. Ethernet `10.73.125.45`).
struct LocalBindTransport {
    bindings: HashMap<NetworkId, IpAddr>,
}

impl NetworkTransport for LocalBindTransport {
    fn resolve<'a>(
        &'a self,
        network: NetworkId,
        host: &'a str,
        port: u16,
    ) -> BoxFuture<'a, io::Result<Vec<SocketAddr>>> {
        let local_ip = self.bindings.get(&network).copied();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = lookup_host((host, port)).await?.collect();
            if let Some(ip) = local_ip {
                let matching: Vec<SocketAddr> = addrs
                    .into_iter()
                    .filter(|addr| addr.is_ipv4() == ip.is_ipv4())
                    .collect();
                Ok(matching)
            } else {
                Ok(addrs)
            }
        })
    }

    fn connect_tcp<'a>(
        &'a self,
        network: NetworkId,
        addr: SocketAddr,
    ) -> BoxFuture<'a, io::Result<TcpStream>> {
        let local_ip = self.bindings.get(&network).copied();
        Box::pin(async move {
            let socket = match addr {
                SocketAddr::V4(_) => TcpSocket::new_v4()?,
                SocketAddr::V6(_) => TcpSocket::new_v6()?,
            };
            if let Some(ip) = local_ip {
                socket.bind(SocketAddr::new(ip, 0))?;
            }
            socket.connect(addr).await
        })
    }
}

#[tokio::main]
async fn main() {
    println!("ByTorrent CLI starting — {}", bytorrent_core::engine_version());

    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.first().map(String::as_str) == Some("inspect") {
        let Some(path) = args.get(1) else {
            eprintln!(
                "Usage: bytorrent-cli inspect <path-to-.torrent> [http-tracker-override] [local-ip ...]"
            );
            std::process::exit(1);
        };
        let extra_tracker = args.get(2).map(String::as_str);
        let local_ips: Vec<IpAddr> = args
            .iter()
            .skip(3)
            .map(|raw| {
                raw.parse::<IpAddr>().unwrap_or_else(|err| {
                    eprintln!("Invalid IP argument '{raw}': {err}");
                    std::process::exit(1);
                })
            })
            .collect();
        inspect_torrent(path, extra_tracker, local_ips).await;
        return;
    }

    if args.is_empty() {
        let transport = DefaultTransport;
        println!("Running single Tokio TCP probe (default OS route) ...");
        match probe_public_ip(&transport, NetworkId(0), "api.ipify.org", 80).await {
            Ok(res) => println!(
                "  default  -> {} ({} ms, dns={})",
                res.public_ip, res.elapsed_ms, res.dns_addr
            ),
            Err(err) => eprintln!("  default  -> ERR: {err}"),
        }
        return;
    }

    let mut bindings = HashMap::new();
    let mut targets = Vec::new();
    for (idx, raw) in args.iter().enumerate() {
        match raw.parse::<IpAddr>() {
            Ok(ip) => {
                let id = NetworkId((idx + 1) as u64);
                bindings.insert(id, ip);
                targets.push((id, ip));
            }
            Err(err) => {
                eprintln!("Invalid IP argument '{raw}': {err}");
                std::process::exit(1);
            }
        }
    }

    let transport: Arc<dyn NetworkTransport> = Arc::new(LocalBindTransport { bindings });
    println!(
        "Running {} simultaneous Tokio TCP probes against api.ipify.org:80 ...",
        targets.len()
    );

    let mut handles = Vec::new();
    for (id, ip) in targets {
        let transport = Arc::clone(&transport);
        handles.push(tokio::spawn(async move {
            let res = probe_public_ip(transport.as_ref(), id, "api.ipify.org", 80).await;
            (id, ip, res)
        }));
    }

    for handle in handles {
        match handle.await {
            Ok((id, ip, Ok(res))) => println!(
                "  net#{} ({:<15}) -> {} ({} ms, dns={})",
                id.0, ip, res.public_ip, res.elapsed_ms, res.dns_addr
            ),
            Ok((id, ip, Err(err))) => println!("  net#{} ({:<15}) -> ERR: {err}", id.0, ip),
            Err(join_err) => eprintln!("  task panicked: {join_err}"),
        }
    }
}

async fn inspect_torrent(path: &str, extra_tracker: Option<&str>, local_ips: Vec<IpAddr>) {
    let raw = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) => {
            eprintln!("Failed to read '{path}': {err}");
            std::process::exit(1);
        }
    };

    let meta = match TorrentMetadata::from_bytes(&raw) {
        Ok(m) => m,
        Err(err) => {
            eprintln!("Failed to parse torrent: {err}");
            std::process::exit(1);
        }
    };

    println!("\n=== Parsed .torrent Metadata ===");
    println!("  Name         : {}", meta.name);
    println!("  Info Hash    : {}", meta.info_hash);
    println!(
        "  Total Size   : {} bytes ({:.2} MB)",
        meta.total_length,
        meta.total_length as f64 / (1024.0 * 1024.0)
    );
    println!("  Piece Length : {} bytes", meta.piece_length);
    println!("  Piece Count  : {}", meta.piece_count());
    println!("  Private      : {}", meta.private);
    println!("  Files ({}):", meta.files.len());
    for file in meta.files.iter().take(10) {
        println!(
            "    - {} ({} bytes, offset={})",
            file.path.join("/"),
            file.length,
            file.offset
        );
    }

    // Collect unique tracker URLs across optional override, `announce`, and `announce-list`.
    let mut trackers = Vec::new();
    if let Some(url) = extra_tracker {
        trackers.push(url.to_string());
    }
    if let Some(url) = &meta.announce {
        if !trackers.contains(&url.clone()) {
            trackers.push(url.clone());
        }
    }
    for tier in &meta.announce_list {
        for url in tier {
            if !trackers.contains(url) {
                trackers.push(url.clone());
            }
        }
    }

    println!("  Trackers ({}):", trackers.len());
    for t in &trackers {
        println!("    - {t}");
    }

    // Choose DefaultTransport (no IPs) OR LocalBindTransport (multi-network!)
    let (transport, networks): (Arc<dyn NetworkTransport>, Vec<(NetworkId, String)>) =
        if local_ips.is_empty() {
            (Arc::new(DefaultTransport), vec![(NetworkId(0), "default".to_string())])
        } else {
            let mut bindings = HashMap::new();
            let mut nets = Vec::new();
            for (idx, ip) in local_ips.into_iter().enumerate() {
                let id = NetworkId((idx + 1) as u64);
                bindings.insert(id, ip);
                nets.push((id, ip.to_string()));
            }
            (Arc::new(LocalBindTransport { bindings }), nets)
        };

    let peer_id = *b"-BT0001-000000000001";
    let req = AnnounceRequest {
        info_hash: meta.info_hash,
        peer_id,
        port: 6881,
        uploaded: 0,
        downloaded: 0,
        left: meta.total_length,
        compact: true,
        event: Some(TrackerEvent::Started),
    };

    // Run HTTP announce + live peer handshakes concurrently on EVERY selected network!
    let info_hash = meta.info_hash;
    let trackers = Arc::new(trackers);
    let mut net_tasks = tokio::task::JoinSet::new();

    for (net_id, label) in networks {
        let transport = Arc::clone(&transport);
        let trackers = Arc::clone(&trackers);
        let req = req.clone();
        net_tasks.spawn(async move {
            let mut out = format!("\n=== Network #{} ({label}) ===", net_id.0);
            let mut live_peers = Vec::new();
            for url in trackers.iter() {
                if !url.to_ascii_lowercase().starts_with("http://") {
                    continue;
                }
                match http::announce(transport.as_ref(), net_id, url, &req).await {
                    Ok(resp) => {
                        out.push_str(&format!(
                            "\n  [tracker OK] {url} -> seeders={:?}, leechers={:?}, peers={}",
                            resp.complete,
                            resp.incomplete,
                            resp.peers.len()
                        ));
                        live_peers = resp.peers;
                        break;
                    }
                    Err(err) => {
                        out.push_str(&format!("\n  [tracker ERR] {url} -> {err}"));
                    }
                }
            }

            if live_peers.is_empty() {
                out.push_str("\n  No peers returned from http:// trackers.");
                return out;
            }

            let mut tasks = tokio::task::JoinSet::new();
            for peer in live_peers.into_iter().take(50) {
                let transport = Arc::clone(&transport);
                tasks.spawn(async move {
                    let mut stream = timeout(
                        Duration::from_secs(4),
                        transport.connect_tcp(net_id, peer),
                    )
                    .await
                    .map_err(|_| "connect timeout".to_string())?
                    .map_err(|e| format!("connect err: {e}"))?;

                    let hs = Handshake::new(info_hash, peer_id);
                    let remote = perform_handshake(&mut stream, &hs)
                        .await
                        .map_err(|e| format!("handshake err: {e}"))?;

                    let peer_id_display = String::from_utf8_lossy(&remote.peer_id).into_owned();
                    let mut msgs = Vec::new();
                    let _ = write_message(&mut stream, &PeerMessage::Interested).await;
                    for _ in 0..3 {
                        match timeout(Duration::from_secs(3), read_message(&mut stream)).await {
                            Ok(Ok(PeerMessage::Bitfield(bits))) => {
                                msgs.push(format!("Bitfield ({} bytes)", bits.len()));
                            }
                            Ok(Ok(msg)) => msgs.push(format!("{msg:?}")),
                            Ok(Err(e)) => {
                                msgs.push(format!("read ended: {e}"));
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                    Ok::<_, String>((peer, peer_id_display, remote.reserved, msgs))
                });
            }

            let mut successes = 0;
            let mut failures = 0;
            while let Some(res) = tasks.join_next().await {
                match res {
                    Ok(Ok((peer, peer_id_display, reserved, msgs))) => {
                        successes += 1;
                        out.push_str(&format!(
                            "\n  [peer OK] {peer} -> peer_id={peer_id_display:?} reserved={reserved:02x?}"
                        ));
                        for m in msgs {
                            out.push_str(&format!("\n            <- {m}"));
                        }
                        if successes >= 2 {
                            tasks.abort_all();
                            break;
                        }
                    }
                    Ok(Err(_)) => failures += 1,
                    Err(_) => failures += 1,
                }
            }
            out.push_str(&format!(
                "\n  Summary: {successes} live handshakes OK, {failures} failed/unreachable."
            ));
            out
        });
    }

    while let Some(res) = net_tasks.join_next().await {
        match res {
            Ok(report) => println!("{report}"),
            Err(e) => eprintln!("Network task panicked: {e}"),
        }
    }
}
