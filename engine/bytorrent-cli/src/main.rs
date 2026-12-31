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

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytorrent_core::network::policies::rules::NetworkPolicy;
use bytorrent_core::network::scheduler::adaptive::AdaptiveScheduler;
use bytorrent_core::network::transport::{
    probe_public_ip, BoxFuture, DefaultTransport, NetworkId, NetworkKind, NetworkTransport,
};
use bytorrent_core::torrent::metadata::metainfo::TorrentMetadata;
use bytorrent_core::torrent::pieces::tracker::Bitfield;
use bytorrent_core::torrent::protocol::wire::{
    perform_handshake, read_message, write_message, Handshake, PeerMessage,
};
use bytorrent_core::torrent::resume::checkpoint::ResumeCheckpoint;
use bytorrent_core::torrent::scheduler::policy::{PiecePriority, PieceScheduler};
use bytorrent_core::torrent::storage::disk::DiskStorage;
use bytorrent_core::torrent::trackers::http::{self, AnnounceRequest, TrackerEvent};
use bytorrent_core::torrent::verification::verify_piece;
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

    if args.first().map(String::as_str) == Some("fetch-sample") {
        let (Some(path), Some(tracker), Some(pieces_s), Some(out_dir)) =
            (args.get(1), args.get(2), args.get(3), args.get(4))
        else {
            eprintln!("Usage: bytorrent-cli fetch-sample <file.torrent> <http-tracker> <piece-count> <out-dir>");
            std::process::exit(1);
        };
        let piece_limit: usize = pieces_s.parse().unwrap_or_else(|e| {
            eprintln!("Invalid piece-count '{pieces_s}': {e}");
            std::process::exit(1);
        });
        fetch_sample(path, tracker, piece_limit, Path::new(out_dir)).await;
        return;
    }

    if args.first().map(String::as_str) == Some("fetch-multi") {
        let (Some(path), Some(tracker), Some(pieces_s), Some(out_dir)) =
            (args.get(1), args.get(2), args.get(3), args.get(4))
        else {
            eprintln!("Usage: bytorrent-cli fetch-multi <file.torrent> <http-tracker> <piece-count> <out-dir> <ip1> <ip2> [...]");
            std::process::exit(1);
        };
        let piece_limit: usize = pieces_s.parse().unwrap_or_else(|e| {
            eprintln!("Invalid piece-count '{pieces_s}': {e}");
            std::process::exit(1);
        });
        let local_ips: Vec<IpAddr> = args
            .iter()
            .skip(5)
            .map(|raw| {
                raw.parse::<IpAddr>().unwrap_or_else(|err| {
                    eprintln!("Invalid IP argument '{raw}': {err}");
                    std::process::exit(1);
                })
            })
            .collect();
        if local_ips.is_empty() {
            eprintln!("Provide at least one local interface IP address.");
            std::process::exit(1);
        }
        fetch_multi(path, tracker, piece_limit, Path::new(out_dir), local_ips).await;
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

/// M6 end-to-end proof: downloads `piece_limit` real pieces from the live swarm
/// using every M5+M6 module together (metadata -> tracker -> handshake ->
/// PieceScheduler -> 16 KiB pipelined requests -> SHA-1 verify -> DiskStorage -> ResumeCheckpoint).
async fn fetch_sample(path: &str, tracker_url: &str, piece_limit: usize, out_dir: &Path) {
    let raw = std::fs::read(path).expect("failed to read .torrent");
    let meta = TorrentMetadata::from_bytes(&raw).expect("failed to parse .torrent");
    let target_pieces = piece_limit.min(meta.piece_count());
    let peer_id = *b"-BT0001-000000000002";

    println!("\n=== M6 Live Sample Download ===");
    println!("  Torrent       : {} ({})", meta.name, meta.info_hash);
    println!("  Target pieces : {} (pieces 0..{})", target_pieces, target_pieces);
    println!("  Output dir    : {}", out_dir.display());

    // Mark ONLY the requested first `target_pieces` Urgent; skip everything else!
    let mut scheduler = PieceScheduler::new(meta.piece_count(), meta.piece_length, meta.total_length);
    for idx in 0..meta.piece_count() {
        let prio = if idx < target_pieces {
            PiecePriority::Urgent
        } else {
            PiecePriority::Skip
        };
        scheduler.set_piece_priority(idx, prio);
    }

    let mut disk = DiskStorage::open(out_dir, &meta).expect("failed to open DiskStorage");

    let transport = Arc::new(DefaultTransport);
    let net_id = NetworkId(0);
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

    let resp = http::announce(transport.as_ref(), net_id, tracker_url, &req)
        .await
        .expect("HTTP tracker announce failed");
    println!("  Tracker OK    : {} peers available", resp.peers.len());

    // Find the first live peer that accepts our handshake and sends a valid Bitfield.
    let mut peers = tokio::task::JoinSet::new();
    let info_hash = meta.info_hash;
    let piece_count = meta.piece_count();
    for addr in resp.peers.into_iter().take(50) {
        let t = Arc::clone(&transport);
        peers.spawn(async move {
            let mut stream = timeout(Duration::from_secs(4), t.connect_tcp(net_id, addr))
                .await
                .map_err(|_| ())?
                .map_err(|_| ())?;
            let hs = Handshake::new(info_hash, peer_id);
            let _remote = perform_handshake(&mut stream, &hs).await.map_err(|_| ())?;
            write_message(&mut stream, &PeerMessage::Interested)
                .await
                .map_err(|_| ())?;

            let mut bf = Bitfield::empty(piece_count);
            let mut unchoked = false;
            for _ in 0..6 {
                let msg = timeout(Duration::from_secs(4), read_message(&mut stream))
                    .await
                    .map_err(|_| ())?
                    .map_err(|_| ())?;
                match msg {
                    PeerMessage::Bitfield(bits) => {
                        bf = Bitfield::from_wire_bytes(&bits, piece_count).map_err(|_| ())?;
                    }
                    PeerMessage::Have { piece_index } => bf.set(piece_index as usize, true),
                    PeerMessage::Unchoke => {
                        unchoked = true;
                        break;
                    }
                    _ => {}
                }
            }
            if unchoked && (0..target_pieces).all(|i| bf.has(i)) {
                Ok::<_, ()>((addr, stream, bf))
            } else {
                Err(())
            }
        });
    }

    let mut chosen = None;
    while let Some(res) = peers.join_next().await {
        if let Ok(Ok(found)) = res {
            chosen = Some(found);
            peers.abort_all();
            break;
        }
    }

    let (peer_addr, mut stream, peer_bf) = chosen.expect("no live unchoking seeder found");
    println!("  Connected to  : {peer_addr} (unchoked, holds all target pieces)");
    scheduler.add_peer_bitfield(&peer_bf);

    let start = Instant::now();
    let pipeline_depth = 8usize;
    let mut in_flight = 0usize;
    let mut bytes_downloaded = 0u64;
    let mut verified_pieces = 0usize;

    while verified_pieces < target_pieces {
        // Fill request pipeline up to `pipeline_depth` concurrent 16 KiB blocks.
        while in_flight < pipeline_depth {
            let Some(block) = scheduler.pick_next_block(&peer_bf, Instant::now()) else {
                break;
            };
            write_message(
                &mut stream,
                &PeerMessage::Request {
                    index: block.piece_index as u32,
                    begin: block.begin,
                    length: block.length,
                },
            )
            .await
            .expect("failed to send Request");
            in_flight += 1;
        }

        let msg = timeout(Duration::from_secs(10), read_message(&mut stream))
            .await
            .expect("timed out waiting for peer message")
            .expect("wire read error");

        if let PeerMessage::Piece { index, begin, block } = msg {
            in_flight = in_flight.saturating_sub(1);
            bytes_downloaded += block.len() as u64;
            let piece_idx = index as usize;

            if let Some(full_piece) = scheduler
                .record_block(piece_idx, begin, &block)
                .expect("invalid block received")
            {
                let expected_hash = &meta.piece_hashes[piece_idx];
                if verify_piece(&full_piece, expected_hash) {
                    disk.write_piece(piece_idx, &full_piece)
                        .expect("disk write failed");
                    scheduler.mark_piece_verified(piece_idx);
                    verified_pieces += 1;
                    println!(
                        "  [SHA-1 OK] piece #{piece_idx} ({} bytes verified & written)",
                        full_piece.len()
                    );
                } else {
                    scheduler.mark_piece_failed(piece_idx);
                    println!("  [SHA-1 FAIL] piece #{piece_idx} — reset for retry!");
                }
            }
        }
    }

    disk.flush_all().expect("disk flush failed");
    let elapsed_ms = start.elapsed().as_millis().max(1);
    let kbps = (bytes_downloaded as f64 * 8.0) / (elapsed_ms as f64);
    println!(
        "  Downloaded    : {} bytes in {} ms ({:.2} Mbps)",
        bytes_downloaded,
        elapsed_ms,
        kbps / 1000.0
    );

    // Save & reload atomic ResumeCheckpoint to verify crash-safe persistence.
    let mut net_bytes = BTreeMap::new();
    net_bytes.insert(net_id.0, bytes_downloaded);
    let cp = ResumeCheckpoint {
        info_hash: meta.info_hash,
        completed: scheduler.completed().clone(),
        bytes_downloaded,
        bytes_uploaded: 0,
        bytes_by_network: net_bytes,
    };
    let resume_path = out_dir.join("session.resume");
    cp.save_atomic(&resume_path).expect("failed to save resume checkpoint");
    let reloaded = ResumeCheckpoint::load(&resume_path, &meta.info_hash, meta.piece_count())
        .expect("failed to reload resume checkpoint");
    assert_eq!(reloaded.completed.completed_count(), target_pieces);
    println!(
        "  Resume OK     : saved & reloaded {} ({}/{} pieces verified)",
        resume_path.display(),
        reloaded.completed.completed_count(),
        meta.piece_count()
    );

    // Show the first real file inside Big Buck Bunny (`Big Buck Bunny.en.srt` = 140 bytes at offset 0)!
    if meta.files[0].length <= 1024 {
        let content = disk
            .read_file_range(0, 0, meta.files[0].length)
            .expect("failed to read first file");
        println!("\n=== Verified File #0: {} ===", meta.files[0].path.join("/"));
        println!("{}", String::from_utf8_lossy(&content));
    }
}

struct MultiState {
    pieces: PieceScheduler,
    adaptive: AdaptiveScheduler,
    disk: DiskStorage,
    piece_hashes: Vec<[u8; 20]>,
    target_pieces: usize,
    verified_pieces: usize,
    /// Tracks how many blocks each network contributed to each piece.
    piece_contribs: HashMap<usize, BTreeMap<u64, usize>>,
}

/// M7 Grand Finale: downloads `piece_limit` real SHA-1 verified pieces cooperatively
/// across MULTIPLE real network interfaces simultaneously using `AdaptiveScheduler`.
async fn fetch_multi(
    path: &str,
    tracker_url: &str,
    piece_limit: usize,
    out_dir: &Path,
    local_ips: Vec<IpAddr>,
) {
    let raw = std::fs::read(path).expect("failed to read .torrent");
    let meta = Arc::new(TorrentMetadata::from_bytes(&raw).expect("failed to parse .torrent"));
    let target_pieces = piece_limit.min(meta.piece_count());
    let peer_id = *b"-BT0001-000000000007";

    println!("\n=== M7 Live Multi-Network Aggregation ===");
    println!("  Torrent       : {} ({})", meta.name, meta.info_hash);
    println!("  Target pieces : {} (~{:.2} MB)", target_pieces, (target_pieces as u64 * meta.piece_length) as f64 / (1024.0 * 1024.0));
    println!("  Networks      : {:?}", local_ips);

    let mut bindings = HashMap::new();
    let mut net_defs = Vec::new();
    let mut adaptive = AdaptiveScheduler::new(NetworkPolicy::default());
    for (idx, ip) in local_ips.into_iter().enumerate() {
        let id = NetworkId((idx + 1) as u64);
        let kind = if idx == 0 {
            NetworkKind::Wifi
        } else {
            NetworkKind::Ethernet
        };
        bindings.insert(id, ip);
        adaptive.register_network(id, kind, false);
        net_defs.push((id, ip, kind));
    }

    let mut pieces = PieceScheduler::new(meta.piece_count(), meta.piece_length, meta.total_length);
    for idx in 0..meta.piece_count() {
        let prio = if idx < target_pieces {
            PiecePriority::Urgent
        } else {
            PiecePriority::Skip
        };
        pieces.set_piece_priority(idx, prio);
    }

    let disk = DiskStorage::open(out_dir, &meta).expect("failed to open DiskStorage");
    let state = Arc::new(tokio::sync::Mutex::new(MultiState {
        pieces,
        adaptive,
        disk,
        piece_hashes: meta.piece_hashes.clone(),
        target_pieces,
        verified_pieces: 0,
        piece_contribs: HashMap::new(),
    }));

    let transport: Arc<dyn NetworkTransport> = Arc::new(LocalBindTransport { bindings });
    let start = Instant::now();
    let mut workers = tokio::task::JoinSet::new();

    for (net_id, ip, kind) in net_defs {
        let transport = Arc::clone(&transport);
        let state = Arc::clone(&state);
        let meta = Arc::clone(&meta);
        let tracker_url = tracker_url.to_string();

        workers.spawn(async move {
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
            let resp = match http::announce(transport.as_ref(), net_id, &tracker_url, &req).await {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("  [net#{} {ip}] tracker ERR: {e}", net_id.0);
                    let mut st = state.lock().await;
                    let MultiState { adaptive, pieces, .. } = &mut *st;
                    adaptive.on_network_lost(net_id, pieces);
                    return;
                }
            };

            // Connect to the first live unchoking seeder on THIS network.
            let mut candidates = tokio::task::JoinSet::new();
            let info_hash = meta.info_hash;
            let piece_count = meta.piece_count();
            for peer in resp.peers.into_iter().take(50) {
                let t = Arc::clone(&transport);
                candidates.spawn(async move {
                    let mut s = timeout(Duration::from_secs(4), t.connect_tcp(net_id, peer))
                        .await
                        .map_err(|_| ())?
                        .map_err(|_| ())?;
                    let hs = Handshake::new(info_hash, peer_id);
                    let _ = perform_handshake(&mut s, &hs).await.map_err(|_| ())?;
                    write_message(&mut s, &PeerMessage::Interested)
                        .await
                        .map_err(|_| ())?;
                    let mut bf = Bitfield::empty(piece_count);
                    let mut unchoked = false;
                    for _ in 0..6 {
                        let msg = timeout(Duration::from_secs(4), read_message(&mut s))
                            .await
                            .map_err(|_| ())?
                            .map_err(|_| ())?;
                        match msg {
                            PeerMessage::Bitfield(bits) => {
                                bf = Bitfield::from_wire_bytes(&bits, piece_count).map_err(|_| ())?;
                            }
                            PeerMessage::Have { piece_index } => bf.set(piece_index as usize, true),
                            PeerMessage::Unchoke => {
                                unchoked = true;
                                break;
                            }
                            _ => {}
                        }
                    }
                    if unchoked && (0..target_pieces).all(|i| bf.has(i)) {
                        Ok::<_, ()>((peer, s, bf))
                    } else {
                        Err(())
                    }
                });
            }

            let mut chosen = None;
            while let Some(res) = candidates.join_next().await {
                if let Ok(Ok(found)) = res {
                    chosen = Some(found);
                    candidates.abort_all();
                    break;
                }
            }

            let Some((peer_addr, mut stream, peer_bf)) = chosen else {
                eprintln!("  [net#{} {ip}] no unchoking seeder found", net_id.0);
                let mut st = state.lock().await;
                let MultiState { adaptive, pieces, .. } = &mut *st;
                adaptive.on_network_lost(net_id, pieces);
                return;
            };

            println!("  [net#{} {kind:?} {ip}] connected to {peer_addr}", net_id.0);
            {
                let mut st = state.lock().await;
                if let Some(m) = st.adaptive.metrics.get_mut(net_id) {
                    m.active_peers = 1;
                }
                st.pieces.add_peer_bitfield(&peer_bf);
            }

            loop {
                // Fill BDP-adaptive pipeline for THIS network from the SHARED scheduler.
                let mut requests_to_send = Vec::new();
                {
                    let mut st = state.lock().await;
                    if st.verified_pieces >= st.target_pieces {
                        break;
                    }
                    let now = Instant::now();
                    let MultiState { adaptive, pieces, .. } = &mut *st;
                    adaptive.reap_stalled_leases(now, Duration::from_secs(6), pieces);
                    while let Ok(Some(block)) =
                        adaptive.next_block_for_network(net_id, &peer_bf, pieces, now)
                    {
                        requests_to_send.push(block);
                    }
                }

                for block in requests_to_send {
                    if write_message(
                        &mut stream,
                        &PeerMessage::Request {
                            index: block.piece_index as u32,
                            begin: block.begin,
                            length: block.length,
                        },
                    )
                    .await
                    .is_err()
                    {
                        let mut st = state.lock().await;
                        let MultiState { adaptive, pieces, .. } = &mut *st;
                        adaptive.on_network_lost(net_id, pieces);
                        return;
                    }
                }

                // Wait for the next message (short timeout lets us notice completion or stalls).
                match timeout(Duration::from_secs(2), read_message(&mut stream)).await {
                    Ok(Ok(PeerMessage::Piece { index, begin, block })) => {
                        let piece_idx = index as usize;
                        let mut st = state.lock().await;
                        let now = Instant::now();
                        *st.piece_contribs
                            .entry(piece_idx)
                            .or_default()
                            .entry(net_id.0)
                            .or_insert(0) += 1;

                        let complete_piece = {
                            let MultiState { adaptive, pieces, .. } = &mut *st;
                            adaptive.on_block_received(net_id, piece_idx, begin, &block, pieces, now)
                        };

                        if let Ok(Some(full_piece)) = complete_piece {
                            let expected = st.piece_hashes[piece_idx];
                            if verify_piece(&full_piece, &expected) {
                                st.disk.write_piece(piece_idx, &full_piece).expect("disk write failed");
                                st.pieces.mark_piece_verified(piece_idx);
                                st.verified_pieces += 1;
                                let contribs = st
                                    .piece_contribs
                                    .get(&piece_idx)
                                    .map(|m| {
                                        m.iter()
                                            .map(|(nid, cnt)| format!("net#{nid}={cnt}blk"))
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    })
                                    .unwrap_or_default();
                                println!(
                                    "  [SHA-1 OK] piece #{piece_idx} ({} B) [{contribs}]",
                                    full_piece.len()
                                );
                            } else {
                                st.pieces.mark_piece_failed(piece_idx);
                                println!("  [SHA-1 FAIL] piece #{piece_idx} — retrying");
                            }
                        }
                    }
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => {
                        println!("  [net#{} {ip}] peer closed ({e}) — failing over!", net_id.0);
                        let mut st = state.lock().await;
                        let MultiState { adaptive, pieces, .. } = &mut *st;
                        let released = adaptive.on_network_lost(net_id, pieces);
                        println!("  [net#{} {ip}] released {released} in-flight blocks", net_id.0);
                        return;
                    }
                    Err(_) => {
                        let st = state.lock().await;
                        if st.verified_pieces >= st.target_pieces {
                            break;
                        }
                    }
                }
            }
        });
    }

    while workers.join_next().await.is_some() {}

    let elapsed_ms = start.elapsed().as_millis().max(1);
    let mut st = state.lock().await;
    st.disk.flush_all().expect("disk flush failed");

    let now = Instant::now();
    let total_bytes: u64 = st
        .adaptive
        .metrics
        .snapshots(now)
        .iter()
        .map(|s| s.total_bytes_down)
        .sum();
    let combined_mbps = (total_bytes as f64 * 8.0) / (elapsed_ms as f64) / 1000.0;

    println!("\n=== NETWORK MONITOR (Engine-Measured) ===");
    for row in st.adaptive.report(now) {
        let s = row.snapshot;
        let share = if total_bytes > 0 {
            (s.total_bytes_down as f64 / total_bytes as f64) * 100.0
        } else {
            0.0
        };
        let rtt = s
            .smoothed_rtt_ms
            .map(|v| format!("{v:.0} ms"))
            .unwrap_or_else(|| "n/a".to_string());
        println!(
            "  net#{} ({:?}): {} B ({:.1}%), avg_rtt={}, pipeline={}, decision={:?}",
            s.id.0, s.kind, s.total_bytes_down, share, rtt, row.target_pipeline, row.decision
        );
    }
    println!(
        "  Combined: {}/{} pieces verified, {} bytes in {} ms ({:.2} Mbps)",
        st.verified_pieces, st.target_pieces, total_bytes, elapsed_ms, combined_mbps
    );

    // Save atomic resume checkpoint with per-network byte counts!
    let mut net_bytes = BTreeMap::new();
    for s in st.adaptive.metrics.snapshots(now) {
        net_bytes.insert(s.id.0, s.total_bytes_down);
    }
    let cp = ResumeCheckpoint {
        info_hash: meta.info_hash,
        completed: st.pieces.completed().clone(),
        bytes_downloaded: total_bytes,
        bytes_uploaded: 0,
        bytes_by_network: net_bytes,
    };
    let resume_path = out_dir.join("session.resume");
    cp.save_atomic(&resume_path).expect("resume save failed");
    println!("  Resume saved: {}", resume_path.display());
}
