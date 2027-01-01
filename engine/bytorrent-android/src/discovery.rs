// Shared Android NDK-bound peer & metadata discovery (HTTP trackers, UDP BEP-15, DHT BEP-5,
// BEP-9 ut_metadata, BEP-11 ut_pex) used by both real downloads and live probes.

#![cfg(target_os = "android")]

use std::collections::{HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytorrent_core::network::transport::{NetworkId, NetworkTransport};
use bytorrent_core::torrent::discovery::dht::{
    KrpcMessage, KrpcQuery, KrpcResponse, NodeId, RoutingTable, DEFAULT_BOOTSTRAP_NODES,
};
use bytorrent_core::torrent::metadata::magnet::MagnetLink;
use bytorrent_core::torrent::metadata::metainfo::{InfoHash, TorrentMetadata};
use bytorrent_core::torrent::protocol::extended::{
    ExtendedHandshake, MetadataAssembler, MetadataMessage, PexMessage, EXT_HANDSHAKE_ID,
    LOCAL_UT_METADATA_ID, LOCAL_UT_PEX_ID,
};
use bytorrent_core::torrent::protocol::wire::{
    perform_handshake, read_message, write_message, Handshake, PeerMessage,
};
use bytorrent_core::torrent::trackers::http::{self, AnnounceRequest, AnnounceResponse, TrackerEvent};
use bytorrent_core::torrent::trackers::udp;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::android::{connect_udp_bound, resolve_udp, AndroidTransport};

/// Result of a bound BEP-5 DHT `get_peers` walk on a single Android network handle.
pub struct DhtSearchResult {
    pub peers: Vec<SocketAddr>,
    pub queried: usize,
    pub nodes: usize,
    pub values: usize,
    pub tokens: usize,
    pub elapsed_ms: u128,
    pub note: String,
}

/// Deduplicated tracker URLs extracted from validated `.torrent` metadata.
pub fn collect_meta_trackers(meta: &TorrentMetadata) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |url: &str| {
        let trimmed = url.trim();
        if !trimmed.is_empty() && !out.iter().any(|x| x == trimmed) {
            out.push(trimmed.to_string());
        }
    };
    if let Some(primary) = meta.announce.as_deref() {
        push_unique(primary);
    }
    for tier in &meta.announce_list {
        for url in tier {
            push_unique(url);
        }
    }
    out
}

/// BEP-15 UDP tracker announce explicitly bound to Android `net_handle`.
pub async fn udp_announce_bound(
    net_handle: u64,
    tracker_url: &str,
    req: &AnnounceRequest,
) -> Result<(SocketAddr, AnnounceResponse), String> {
    if net_handle == 0 {
        return Err("network offline".to_string());
    }
    let url = udp::parse_udp_url(tracker_url).map_err(|e| e.to_string())?;
    let mut addrs = timeout(
        Duration::from_secs(3),
        resolve_udp(net_handle, &url.host, url.port),
    )
    .await
    .map_err(|_| "DNS timeout".to_string())?
    .map_err(|e| e.to_string())?;
    addrs.sort_by_key(|a| a.is_ipv6());

    let mut last_err = "no DNS addresses".to_string();
    for addr in addrs {
        let sock = match connect_udp_bound(net_handle, addr).await {
            Ok(s) => s,
            Err(e) => {
                last_err = format!("bind/connect {addr}: {e}");
                continue;
            }
        };
        let mut buf = vec![0u8; 4096];
        let conn_tx = udp::next_transaction_id();
        let conn_pkt = udp::encode_connect_request(conn_tx);
        if sock.send(&conn_pkt).await.is_err() {
            last_err = format!("send connect {addr} failed");
            continue;
        }
        let n1 = match timeout(Duration::from_millis(1800), sock.recv(&mut buf)).await {
            Ok(Ok(n)) => n,
            Ok(Err(e)) => {
                last_err = format!("recv connect {addr}: {e}");
                continue;
            }
            Err(_) => {
                last_err = format!("recv connect {addr} timeout");
                continue;
            }
        };
        let conn_id = match udp::decode_connect_response(&buf[..n1], conn_tx) {
            Ok(id) => id,
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };
        let ann_tx = udp::next_transaction_id();
        let key = udp::next_transaction_id();
        let ann_pkt = udp::encode_announce_request(conn_id, ann_tx, req, key);
        if sock.send(&ann_pkt).await.is_err() {
            last_err = format!("send announce {addr} failed");
            continue;
        }
        let n2 = match timeout(Duration::from_millis(1800), sock.recv(&mut buf)).await {
            Ok(Ok(n)) => n,
            Ok(Err(e)) => {
                last_err = format!("recv announce {addr}: {e}");
                continue;
            }
            Err(_) => {
                last_err = format!("recv announce {addr} timeout");
                continue;
            }
        };
        match udp::decode_announce_response(&buf[..n2], ann_tx) {
            Ok(resp) => return Ok((addr, resp)),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(last_err)
}

/// Executes an iterative BEP-5 DHT `get_peers` walk over Android `net_handle`.
pub async fn dht_probe_bound(
    net_handle: u64,
    local_id: NodeId,
    info_hash: InfoHash,
    rounds: usize,
    cancel: Option<&AtomicBool>,
    peer_sink: Option<&mpsc::UnboundedSender<Vec<SocketAddr>>>,
) -> DhtSearchResult {
    let t0 = Instant::now();
    if net_handle == 0 {
        return DhtSearchResult {
            peers: Vec::new(),
            queried: 0,
            nodes: 0,
            values: 0,
            tokens: 0,
            elapsed_ms: 0,
            note: " offline".to_string(),
        };
    }

    let target_id = NodeId(*info_hash.as_bytes());
    let mut table = RoutingTable::new(local_id);
    let mut queried: HashSet<SocketAddr> = HashSet::new();
    let mut frontier: Vec<SocketAddr> = Vec::new();
    let mut discovered: Vec<SocketAddr> = Vec::new();
    let mut seen_peers: HashSet<SocketAddr> = HashSet::new();
    let mut values = 0usize;
    let mut tokens = 0usize;
    let mut last_err = String::new();

    for b in DEFAULT_BOOTSTRAP_NODES {
        if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
            break;
        }
        if let Some((host, port_s)) = b.rsplit_once(':') {
            if let Ok(port) = port_s.parse::<u16>() {
                if let Ok(Ok(addrs)) =
                    timeout(Duration::from_secs(3), resolve_udp(net_handle, host, port)).await
                {
                    if let Some(a) = addrs.into_iter().next() {
                        frontier.push(a);
                    }
                }
            }
        }
    }

    for r in 1..=rounds {
        if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
            break;
        }
        let batch: Vec<SocketAddr> = frontier
            .iter()
            .copied()
            .filter(|a| queried.insert(*a))
            .take(12)
            .collect();
        if batch.is_empty() {
            break;
        }
        let mut set = JoinSet::new();
        for (i, addr) in batch.into_iter().enumerate() {
            let tx = format!("a{r}{i:x}").into_bytes();
            set.spawn(async move {
                let res = dht_get_peers_bound(net_handle, addr, local_id, info_hash, &tx).await;
                (addr, res)
            });
        }
        let now = Instant::now();
        while let Some(j) = set.join_next().await {
            if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
                set.abort_all();
                break;
            }
            match j {
                Ok((_, Ok(resp))) => {
                    if resp.token.is_some() {
                        tokens += 1;
                    }
                    values += resp.values.len();
                    let mut batch_peers = Vec::new();
                    for p in resp.values {
                        if seen_peers.insert(p) {
                            discovered.push(p);
                            batch_peers.push(p);
                        }
                    }
                    if !batch_peers.is_empty() {
                        if let Some(tx) = peer_sink {
                            let _ = tx.send(batch_peers);
                        }
                    }
                    for n in resp.nodes {
                        table.upsert(n, now);
                    }
                }
                Ok((_, Err(e))) => last_err = e,
                Err(_) => {}
            }
        }
        if values >= 24 {
            break;
        }
        frontier = table
            .closest_nodes(&target_id, 24)
            .into_iter()
            .map(|n| n.addr)
            .filter(|a| !queried.contains(a))
            .collect();
    }

    let note = if table.is_empty() && values == 0 && !last_err.is_empty() {
        format!(" ({last_err})")
    } else {
        String::new()
    };

    DhtSearchResult {
        peers: discovered,
        queried: queried.len(),
        nodes: table.len(),
        values,
        tokens,
        elapsed_ms: t0.elapsed().as_millis(),
        note,
    }
}

async fn dht_get_peers_bound(
    net_handle: u64,
    addr: SocketAddr,
    local_id: NodeId,
    info_hash: InfoHash,
    tx_id: &[u8],
) -> Result<KrpcResponse, String> {
    let sock = connect_udp_bound(net_handle, addr)
        .await
        .map_err(|e| format!("{addr}: {e}"))?;
    let msg = KrpcMessage::Query {
        transaction_id: tx_id.to_vec(),
        query: KrpcQuery::GetPeers {
            id: local_id,
            info_hash,
        },
    };
    sock.send(&msg.encode()).await.map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 4096];
    let n = timeout(Duration::from_secs(2), sock.recv(&mut buf))
        .await
        .map_err(|_| format!("{addr}: timeout"))?
        .map_err(|e| format!("{addr}: {e}"))?;
    match KrpcMessage::decode(&buf[..n]).map_err(|e| e.to_string())? {
        KrpcMessage::Response { response, .. } => Ok(response),
        KrpcMessage::Error { code, message, .. } => Err(format!("DHT err {code}: {message}")),
        KrpcMessage::Query { .. } => Err("unexpected query".to_string()),
    }
}

/// Streams peer batches from up to 24 HTTP(S)/UDP trackers + optional BEP-5 DHT on `net_handle`
/// as soon as each tracker replies (so fast trackers start peer connects in ~250 ms without stalling
/// behind dead HTTP trackers).
pub async fn harvest_peers_streaming(
    net_handle: u64,
    trackers: &[String],
    req: &AnnounceRequest,
    enable_dht: bool,
    dht_rounds: usize,
    cancel: &AtomicBool,
    on_batch: impl Fn(Vec<SocketAddr>) + Send + Sync + 'static,
) -> usize {
    if net_handle == 0 || cancel.load(Ordering::SeqCst) {
        return 0;
    }

    let mut set: JoinSet<usize> = JoinSet::new();
    let transport = Arc::new(AndroidTransport);
    let cb = Arc::new(on_batch);

    for url in trackers.iter().take(24).cloned() {
        let req_clone = AnnounceRequest {
            info_hash: req.info_hash,
            peer_id: req.peer_id,
            port: req.port,
            uploaded: req.uploaded,
            downloaded: req.downloaded,
            left: req.left,
            compact: req.compact,
            event: req.event,
        };
        let cb_c = Arc::clone(&cb);
        if url.starts_with("udp://") {
            set.spawn(async move {
                if let Ok((_, resp)) = udp_announce_bound(net_handle, &url, &req_clone).await {
                    if !resp.peers.is_empty() {
                        cb_c(resp.peers);
                    }
                }
                0
            });
        } else if url.starts_with("http://") {
            let t = Arc::clone(&transport);
            set.spawn(async move {
                if let Ok(Ok(resp)) = timeout(
                    Duration::from_millis(3500),
                    http::announce(t.as_ref(), NetworkId(net_handle), &url, &req_clone),
                )
                .await
                {
                    if !resp.peers.is_empty() {
                        cb_c(resp.peers);
                    }
                }
                0
            });
        }
    }

    if enable_dht {
        let ih = req.info_hash;
        let local_id = NodeId(req.peer_id);
        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<SocketAddr>>();
        let cb_c = Arc::clone(&cb);
        tokio::spawn(async move {
            while let Some(peers) = rx.recv().await {
                if !peers.is_empty() {
                    cb_c(peers);
                }
            }
        });
        set.spawn(async move {
            let res = dht_probe_bound(net_handle, local_id, ih, dht_rounds, None, Some(&tx)).await;
            if !res.peers.is_empty() {
                let _ = tx.send(res.peers);
            }
            res.nodes
        });
    }

    let mut max_dht_nodes = 0usize;
    while let Some(joined) = set.join_next().await {
        if cancel.load(Ordering::SeqCst) {
            set.abort_all();
            break;
        }
        if let Ok(nodes) = joined {
            max_dht_nodes = max_dht_nodes.max(nodes);
        }
    }
    max_dht_nodes
}

/// Resolves validated `.torrent` metadata for ANY `magnet:?` link using HTTP + bound UDP trackers
/// + optional bound BEP-5 DHT + BEP-9 `ut_metadata` + optional BEP-11 PEX over active networks.
#[allow(clippy::too_many_arguments)]
pub async fn resolve_magnet_metadata(
    magnet: &MagnetLink,
    peer_id: [u8; 20],
    read_handles: impl Fn() -> Vec<u64> + Send + Sync + 'static,
    enable_dht: bool,
    enable_pex: bool,
    on_progress: impl Fn(String) + Send + Sync + 'static,
    cancel: Arc<AtomicBool>,
) -> Result<(Vec<u8>, TorrentMetadata, Vec<SocketAddr>, usize), String> {
    let mut seen_peers: HashSet<SocketAddr> = HashSet::new();
    let mut pending_peers: VecDeque<SocketAddr> = VecDeque::new();
    let mut discovered_all: Vec<SocketAddr> = Vec::new();
    let dht_nodes_shared = Arc::new(Mutex::new(0usize));

    // Seed any explicit `&x.pe=` hints from the magnet link immediately.
    let (peer_tx, mut peer_rx) = mpsc::unbounded_channel::<Vec<SocketAddr>>();
    let mut hints = Vec::new();
    for h in &magnet.peer_hints {
        if let Ok(addr) = h.parse::<SocketAddr>() {
            hints.push(addr);
        }
    }
    if !hints.is_empty() {
        let _ = peer_tx.send(hints);
    }

    let transport = Arc::new(AndroidTransport);
    let read_handles = Arc::new(read_handles);
    let on_progress = Arc::new(on_progress);

    for wave in 0..8 {
        if cancel.load(Ordering::SeqCst) {
            return Err("Cancelled by user".to_string());
        }

        let active_handles = read_handles();
        if active_handles.is_empty() {
            on_progress("Waiting for Wi-Fi or Cellular network...".to_string());
            tokio::time::sleep(Duration::from_millis(800)).await;
            continue;
        }

        // Spawn tracker + DHT peer discovery for this wave.
        let mut discovery_tasks = JoinSet::new();
        for &handle in &active_handles {
            for tr in magnet.trackers.iter().take(24).cloned() {
                let req = AnnounceRequest {
                    info_hash: magnet.info_hash,
                    peer_id,
                    port: 6881,
                    uploaded: 0,
                    downloaded: 0,
                    left: 1,
                    compact: true,
                    event: Some(TrackerEvent::Started),
                };
                let tx = peer_tx.clone();
                let t = Arc::clone(&transport);
                discovery_tasks.spawn(async move {
                    let peers = if tr.starts_with("udp://") {
                        udp_announce_bound(handle, &tr, &req)
                            .await
                            .map(|(_, r)| r.peers)
                            .unwrap_or_default()
                    } else if tr.starts_with("http://") || tr.starts_with("https://") {
                        timeout(
                            Duration::from_secs(5),
                            http::announce(t.as_ref(), NetworkId(handle), &tr, &req),
                        )
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .map(|r| r.peers)
                        .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    if !peers.is_empty() {
                        let _ = tx.send(peers);
                    }
                });
            }

            if enable_dht {
                let ih = magnet.info_hash;
                let tx = peer_tx.clone();
                let cancel_dht = Arc::clone(&cancel);
                let dht_peak = Arc::clone(&dht_nodes_shared);
                discovery_tasks.spawn(async move {
                    let local_id = NodeId(peer_id);
                    let res =
                        dht_probe_bound(handle, local_id, ih, 3, Some(&cancel_dht), Some(&tx)).await;
                    if let Ok(mut g) = dht_peak.lock() {
                        *g = (*g).max(res.nodes);
                    }
                });
            }
        }

        // Pull incoming peer batches and race BEP-9 ut_metadata handshakes immediately!
        let mut meta_tasks: JoinSet<Option<(SocketAddr, Vec<u8>, TorrentMetadata, Vec<SocketAddr>)>> =
            JoinSet::new();
        let mut handle_idx = 0usize;
        let wave_deadline = Instant::now() + Duration::from_secs(16);

        while Instant::now() < wave_deadline {
            if cancel.load(Ordering::SeqCst) {
                meta_tasks.abort_all();
                discovery_tasks.abort_all();
                return Err("Cancelled by user".to_string());
            }

            while let Ok(batch) = peer_rx.try_recv() {
                for peer_addr in batch {
                    if seen_peers.insert(peer_addr) {
                        discovered_all.push(peer_addr);
                        pending_peers.push_back(peer_addr);
                    }
                }
            }

            while meta_tasks.len() < 80 {
                let Some(peer_addr) = pending_peers.pop_front() else {
                    break;
                };
                let current_handles = read_handles();
                if current_handles.is_empty() {
                    pending_peers.push_front(peer_addr);
                    break;
                }
                let net_handle = current_handles[handle_idx % current_handles.len()];
                handle_idx = handle_idx.wrapping_add(1);

                let ih = magnet.info_hash;
                let trackers = magnet.trackers.clone();
                let t = Arc::clone(&transport);
                let pex_tx = peer_tx.clone();

                meta_tasks.spawn(async move {
                    fetch_metadata_from_peer(
                        t.as_ref(),
                        net_handle,
                        peer_addr,
                        ih,
                        peer_id,
                        &trackers,
                        enable_pex.then_some(&pex_tx),
                    )
                    .await
                });
            }

            if let Ok(Some(joined)) = timeout(Duration::from_millis(200), meta_tasks.join_next()).await
            {
                if let Ok(Some((winner, raw_torrent, meta, pex_bonus))) = joined {
                    meta_tasks.abort_all();
                    discovery_tasks.abort_all();
                    let dht_nodes_peak = dht_nodes_shared.lock().map(|g| *g).unwrap_or(0);
                    // Put the verified live metadata seeder + its PEX peers AT THE VERY FRONT!
                    let mut prioritized = Vec::with_capacity(discovered_all.len() + 1);
                    let mut seen_out = HashSet::new();
                    if seen_out.insert(winner) {
                        prioritized.push(winner);
                    }
                    for p in pex_bonus {
                        if seen_out.insert(p) {
                            prioritized.push(p);
                        }
                    }
                    for p in discovered_all {
                        if seen_out.insert(p) {
                            prioritized.push(p);
                        }
                    }
                    return Ok((raw_torrent, meta, prioritized, dht_nodes_peak));
                }
            }

            if wave > 0 {
                on_progress(format!(
                    "Resolving BEP-9 metadata (wave {}, {} peers tried)...",
                    wave + 1,
                    discovered_all.len()
                ));
            } else if !discovered_all.is_empty() {
                on_progress(format!(
                    "Querying {} peers for BEP-9 metadata...",
                    discovered_all.len()
                ));
            }

            if discovery_tasks.is_empty()
                && meta_tasks.is_empty()
                && pending_peers.is_empty()
                && peer_rx.is_empty()
            {
                break;
            }
        }

        meta_tasks.abort_all();
        discovery_tasks.abort_all();
        on_progress(format!(
            "Metadata not yet found ({} peers tried) — retrying...",
            discovered_all.len()
        ));
        tokio::time::sleep(Duration::from_millis(900)).await;
    }

    Err(format!(
        "Could not resolve magnet metadata after {} peers (check trackers/DHT)",
        discovered_all.len()
    ))
}

async fn fetch_metadata_from_peer(
    transport: &AndroidTransport,
    net_handle: u64,
    peer_addr: SocketAddr,
    info_hash: InfoHash,
    peer_id: [u8; 20],
    trackers: &[String],
    pex_sink: Option<&mpsc::UnboundedSender<Vec<SocketAddr>>>,
) -> Option<(SocketAddr, Vec<u8>, TorrentMetadata, Vec<SocketAddr>)> {
    let mut stream = timeout(
        Duration::from_millis(2500),
        transport.connect_tcp(NetworkId(net_handle), peer_addr),
    )
    .await
    .ok()?
    .ok()?;

    let local_hs = Handshake::with_extensions(info_hash, peer_id, true);
    let rhs = timeout(
        Duration::from_secs(3),
        perform_handshake(&mut stream, &local_hs),
    )
    .await
    .ok()?
    .ok()?;
    if !rhs.supports_extensions() {
        return None;
    }

    let ext = ExtendedHandshake::local(None, Some(6881));
    write_message(
        &mut stream,
        &PeerMessage::Extended {
            ext_id: EXT_HANDSHAKE_ID,
            payload: ext.encode(),
        },
    )
    .await
    .ok()?;

    let mut asm: Option<MetadataAssembler> = None;
    let mut local_pex = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(9);

    while Instant::now() < deadline {
        let msg = timeout(Duration::from_secs(3), read_message(&mut stream))
            .await
            .ok()?
            .ok()?;
        match msg {
            PeerMessage::Extended { ext_id: 0, payload } => {
                if let Ok(h) = ExtendedHandshake::decode(&payload) {
                    if let (Some(ut_id), Some(size)) = (h.ut_metadata_id(), h.metadata_size) {
                        if let Ok(a) = MetadataAssembler::new(info_hash, size) {
                            let missing = a.missing_pieces();
                            asm = Some(a);
                            for p in missing {
                                let _ = write_message(
                                    &mut stream,
                                    &PeerMessage::Extended {
                                        ext_id: ut_id,
                                        payload: MetadataMessage::Request { piece: p }.encode(),
                                    },
                                )
                                .await;
                            }
                        }
                    }
                }
            }
            PeerMessage::Extended { ext_id, payload } if ext_id == LOCAL_UT_METADATA_ID => {
                if let Ok(MetadataMessage::Data {
                    piece,
                    total_size,
                    data,
                }) = MetadataMessage::decode(&payload)
                {
                    if let Some(a) = asm.as_mut() {
                        if matches!(a.add_piece(piece, total_size, &data), Ok(true)) {
                            if let Ok(raw_bytes) = a.to_torrent_bytes(None, trackers) {
                                if let Ok(meta) = TorrentMetadata::from_bytes(&raw_bytes) {
                                    return Some((peer_addr, raw_bytes, meta, local_pex));
                                }
                            }
                            return None;
                        }
                    }
                }
            }
            PeerMessage::Extended { ext_id, payload } if ext_id == LOCAL_UT_PEX_ID => {
                if let Ok(pex) = PexMessage::decode(&payload) {
                    if !pex.added.is_empty() {
                        local_pex.extend(pex.added.iter().copied());
                        if let Some(sink) = pex_sink {
                            let _ = sink.send(pex.added);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    None
}
