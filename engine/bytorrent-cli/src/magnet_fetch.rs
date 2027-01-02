//! Desktop CLI downloader for any `magnet:?` URI or local `.torrent` file.
//!
//! Includes the real-world swarm hardening proven on Android:
//!   - Streaming parallel HTTP + UDP tracker announces + BEP-5 DHT `get_peers`
//!   - 80 concurrent BEP-9 `ut_metadata` probes (winner + `ut_pex` peers prioritized first)
//!   - Multiple concurrent TCP worker slots per network route (default OS or `--ip` bindings)
//!   - BEP-6 Fast Extension (`HaveAll`/`RejectRequest`) + BEP-11 `ut_pex` peer gossip
//!   - Per-peer in-flight lease cleanup + 10s idle watchdog across non-`Piece` frames
//!   - Atomic `metadata.torrent` caching and `session.resume` save on exit / `Ctrl+C`

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytorrent_core::network::policies::rules::NetworkPolicy;
use bytorrent_core::network::scheduler::adaptive::AdaptiveScheduler;
use bytorrent_core::network::transport::{
    NetworkId, NetworkKind, NetworkTransport,
};
use bytorrent_core::torrent::discovery::dht::{
    query_get_peers, NodeId, RoutingTable, DEFAULT_BOOTSTRAP_NODES,
};
use bytorrent_core::torrent::metadata::magnet::MagnetLink;
use bytorrent_core::torrent::metadata::metainfo::TorrentMetadata;
use bytorrent_core::torrent::pieces::tracker::{Bitfield, BlockSpec};
use bytorrent_core::torrent::protocol::extended::{
    ExtendedHandshake, MetadataAssembler, MetadataMessage, PexMessage, EXT_HANDSHAKE_ID,
    LOCAL_UT_METADATA_ID, LOCAL_UT_PEX_ID,
};
use bytorrent_core::torrent::protocol::wire::{
    perform_handshake, read_message, write_message, Handshake, PeerMessage,
};
use bytorrent_core::torrent::resume::checkpoint::ResumeCheckpoint;
use bytorrent_core::torrent::scheduler::policy::{PiecePriority, PieceScheduler};
use bytorrent_core::torrent::storage::disk::DiskStorage;
use bytorrent_core::torrent::trackers::http::{self, AnnounceRequest, TrackerEvent};
use bytorrent_core::torrent::trackers::udp;
use bytorrent_core::torrent::verification::verify_piece;
use tokio::net::lookup_host;
use tokio::sync::{mpsc, Mutex as AsyncMutex};
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::LocalBindTransport;

const PEER_ID: [u8; 20] = *b"-BT0010-cli000000001";
const MAX_CONNECT_BATCH: usize = 80;

struct DownloadState {
    pieces: PieceScheduler,
    adaptive: AdaptiveScheduler,
    disk: DiskStorage,
    verified_pieces: usize,
    verified_bytes: u64,
    target_pieces: usize,
    target_bytes: u64,
    dht_nodes: usize,
    piece_contribs: BTreeMap<usize, BTreeMap<u64, u32>>,
}

fn save_bytes_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

fn fmt_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn collect_trackers(meta: &TorrentMetadata, magnet: Option<&MagnetLink>) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |s: &str| {
        let t = s.trim();
        if (t.starts_with("udp://") || t.starts_with("http://")) && !out.iter().any(|x: &String| x == t)
        {
            out.push(t.to_string());
        }
    };
    if let Some(a) = &meta.announce {
        push(a);
    }
    for tier in &meta.announce_list {
        for tr in tier {
            push(tr);
        }
    }
    if let Some(m) = magnet {
        for tr in &m.trackers {
            push(tr);
        }
    }
    out
}

async fn harvest_peers_streaming(
    transport: Arc<LocalBindTransport>,
    net_id: NetworkId,
    info_hash: bytorrent_core::torrent::metadata::metainfo::InfoHash,
    trackers: Vec<String>,
    dht_rounds: usize,
    tx: mpsc::UnboundedSender<Vec<SocketAddr>>,
    cancel: Arc<AtomicBool>,
) -> usize {
    let req = AnnounceRequest {
        info_hash,
        peer_id: PEER_ID,
        port: 6881,
        uploaded: 0,
        downloaded: 0,
        left: 0,
        compact: true,
        event: Some(TrackerEvent::Started),
    };

    let mut set = JoinSet::new();
    for tr in trackers.into_iter().take(24) {
        let t = Arc::clone(&transport);
        let r = req.clone();
        let tx_c = tx.clone();
        set.spawn(async move {
            let res = if tr.starts_with("udp://") {
                timeout(Duration::from_millis(2500), udp::announce(&*t, net_id, &tr, &r))
                    .await
                    .ok()
                    .and_then(Result::ok)
            } else if tr.starts_with("http://") {
                timeout(Duration::from_millis(3000), http::announce(&*t, net_id, &tr, &r))
                    .await
                    .ok()
                    .and_then(Result::ok)
            } else {
                None
            };
            if let Some(resp) = res {
                if !resp.peers.is_empty() {
                    let _ = tx_c.send(resp.peers);
                }
            }
            0usize
        });
    }

    if dht_rounds > 0 {
        let tx_c = tx.clone();
        let cancel_c = Arc::clone(&cancel);
        set.spawn(async move {
            dht_walk(info_hash, dht_rounds, tx_c, cancel_c).await
        });
    }

    let mut max_nodes = 0usize;
    while let Some(j) = set.join_next().await {
        if cancel.load(Ordering::SeqCst) {
            set.abort_all();
            break;
        }
        if let Ok(n) = j {
            max_nodes = max_nodes.max(n);
        }
    }
    max_nodes
}

async fn dht_walk(
    info_hash: bytorrent_core::torrent::metadata::metainfo::InfoHash,
    rounds: usize,
    tx: mpsc::UnboundedSender<Vec<SocketAddr>>,
    cancel: Arc<AtomicBool>,
) -> usize {
    let local_id = NodeId(PEER_ID);
    let target_id = NodeId(*info_hash.as_bytes());
    let mut table = RoutingTable::new(local_id);
    let mut queried = HashSet::new();
    let mut frontier = Vec::new();

    for node in DEFAULT_BOOTSTRAP_NODES {
        if let Ok(mut addrs) = lookup_host(*node).await {
            if let Some(addr) = addrs.find(|a| a.is_ipv4()) {
                frontier.push(addr);
            }
        }
    }

    for round in 1..=rounds {
        if cancel.load(Ordering::SeqCst) {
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
            let tx_id = format!("c{round}{i:x}").into_bytes();
            set.spawn(async move {
                query_get_peers(addr, local_id, info_hash, &tx_id, Duration::from_secs(2)).await
            });
        }
        let now = Instant::now();
        while let Some(j) = set.join_next().await {
            if cancel.load(Ordering::SeqCst) {
                set.abort_all();
                break;
            }
            if let Ok(Ok(resp)) = j {
                for n in resp.nodes {
                    table.upsert(n, now);
                }
                if !resp.values.is_empty() {
                    let _ = tx.send(resp.values);
                }
            }
        }
        frontier = table
            .closest_nodes(&target_id, 24)
            .into_iter()
            .map(|n| n.addr)
            .filter(|a| !queried.contains(a))
            .collect();
    }
    table.len()
}

async fn resolve_metadata_bep9(
    magnet: &MagnetLink,
    transport: Arc<LocalBindTransport>,
    net_ids: &[NetworkId],
    cancel: Arc<AtomicBool>,
) -> Result<(Vec<u8>, TorrentMetadata, Vec<SocketAddr>, usize), String> {
    println!(
        "Resolving BEP-9 metadata for {} ({} trackers) ...",
        magnet.display_name.as_deref().unwrap_or(&magnet.info_hash.to_hex()),
        magnet.trackers.len()
    );

    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<SocketAddr>>();
    let mut harvesters = JoinSet::new();
    for &nid in net_ids {
        let t = Arc::clone(&transport);
        let trs = magnet.trackers.clone();
        let tx_c = tx.clone();
        let c = Arc::clone(&cancel);
        let ih = magnet.info_hash;
        harvesters.spawn(async move {
            harvest_peers_streaming(t, nid, ih, trs, 3, tx_c, c).await
        });
    }
    drop(tx);

    let mut seen: HashSet<SocketAddr> = HashSet::new();
    let mut queue: Vec<SocketAddr> = Vec::new();
    for hint in &magnet.peer_hints {
        if let Ok(p) = hint.parse::<SocketAddr>() {
            if seen.insert(p) {
                queue.push(p);
            }
        }
    }

    let mut probed = 0usize;
    let mut dht_nodes = 0usize;
    let mut winner: Option<(Vec<u8>, TorrentMetadata, SocketAddr, Vec<SocketAddr>)> = None;
    let mut next_idx = 0usize;
    let mut probes = JoinSet::new();
    let mut harvester_done = false;
    let ih = magnet.info_hash;
    let trackers = magnet.trackers.clone();

    while winner.is_none() && !cancel.load(Ordering::SeqCst) {
        while let Ok(batch) = rx.try_recv() {
            for p in batch {
                if seen.insert(p) {
                    queue.push(p);
                }
            }
        }

        while probes.len() < MAX_CONNECT_BATCH && next_idx < queue.len() {
            let addr = queue[next_idx];
            next_idx += 1;
            probed += 1;
            let t = Arc::clone(&transport);
            let nid = net_ids[probed % net_ids.len()];
            let trs = trackers.clone();
            probes.spawn(async move {
                probe_one_bep9(t, nid, addr, ih, &trs).await
            });
        }

        if probes.is_empty() {
            if harvester_done {
                break;
            }
            tokio::select! {
                Some(batch) = rx.recv() => {
                    for p in batch {
                        if seen.insert(p) {
                            queue.push(p);
                        }
                    }
                }
                joined = harvesters.join_next() => {
                    match joined {
                        Some(Ok(n)) => dht_nodes = dht_nodes.max(n),
                        Some(Err(_)) => {}
                        None => harvester_done = true,
                    }
                }
            }
            continue;
        }

        tokio::select! {
            Some(batch) = rx.recv() => {
                for p in batch {
                    if seen.insert(p) {
                        queue.push(p);
                    }
                }
            }
            joined = probes.join_next() => {
                if let Some(Ok(Some((raw, meta, addr, pex)))) = joined {
                    println!(
                        "  [BEP-9 OK] {addr} -> '{}' ({}, {} pcs, +{} PEX)",
                        meta.name,
                        fmt_size(meta.total_length),
                        meta.piece_count(),
                        pex.len()
                    );
                    winner = Some((raw, meta, addr, pex));
                }
            }
            joined = harvesters.join_next(), if !harvester_done => {
                match joined {
                    Some(Ok(n)) => dht_nodes = dht_nodes.max(n),
                    Some(Err(_)) => {}
                    None => harvester_done = true,
                }
            }
        }
    }

    probes.abort_all();
    harvesters.abort_all();

    if let Some((raw, meta, win_addr, pex)) = winner {
        let mut prioritized = Vec::with_capacity(queue.len() + pex.len() + 1);
        prioritized.push(win_addr);
        for p in pex {
            if !prioritized.contains(&p) {
                prioritized.push(p);
            }
        }
        for p in queue {
            if !prioritized.contains(&p) {
                prioritized.push(p);
            }
        }
        Ok((raw, meta, prioritized, dht_nodes))
    } else if cancel.load(Ordering::SeqCst) {
        Err("Cancelled during metadata lookup".to_string())
    } else {
        Err(format!(
            "Could not resolve magnet metadata after {probed} peers ({} discovered)",
            queue.len()
        ))
    }
}

async fn probe_one_bep9(
    transport: Arc<LocalBindTransport>,
    net_id: NetworkId,
    addr: SocketAddr,
    ih: bytorrent_core::torrent::metadata::metainfo::InfoHash,
    trackers: &[String],
) -> Option<(Vec<u8>, TorrentMetadata, SocketAddr, Vec<SocketAddr>)> {
    let mut stream = timeout(Duration::from_millis(2500), transport.connect_tcp(net_id, addr))
        .await
        .ok()?
        .ok()?;
    let hs = Handshake::with_extensions(ih, PEER_ID, true);
    let rhs = timeout(Duration::from_secs(3), perform_handshake(&mut stream, &hs))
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

    let mut assembler: Option<MetadataAssembler> = None;
    let mut result: Option<(Vec<u8>, TorrentMetadata)> = None;
    let mut pex_bonus = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(12);

    while Instant::now() < deadline {
        let msg = match timeout(Duration::from_secs(3), read_message(&mut stream)).await {
            Ok(Ok(m)) => m,
            _ => break,
        };
        match msg {
            PeerMessage::Extended { ext_id: 0, payload } => {
                if let Ok(ext_hs) = ExtendedHandshake::decode(&payload) {
                    if let (Some(ut_id), Some(size)) =
                        (ext_hs.ut_metadata_id(), ext_hs.metadata_size)
                    {
                        if let Ok(asm) = MetadataAssembler::new(ih, size) {
                            let missing = asm.missing_pieces();
                            assembler = Some(asm);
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
                    } else {
                        break;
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
                    if let Some(asm) = assembler.as_mut() {
                        if matches!(asm.add_piece(piece, total_size, &data), Ok(true)) {
                            if let Ok(raw) = asm.to_torrent_bytes(None, trackers) {
                                if let Ok(meta) = TorrentMetadata::from_bytes(&raw) {
                                    result = Some((raw, meta));
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            PeerMessage::Extended { ext_id, payload } if ext_id == LOCAL_UT_PEX_ID => {
                if let Ok(pex) = PexMessage::decode(&payload) {
                    pex_bonus.extend(pex.added);
                }
            }
            _ => {}
        }
    }

    result.map(|(raw, meta)| (raw, meta, addr, pex_bonus))
}

#[allow(clippy::too_many_arguments)]
async fn run_worker(
    net_id: NetworkId,
    label: String,
    transport: Arc<LocalBindTransport>,
    state: Arc<AsyncMutex<DownloadState>>,
    meta: Arc<TorrentMetadata>,
    shared_peers: Arc<Mutex<Vec<SocketAddr>>>,
    tried: Arc<Mutex<HashSet<SocketAddr>>>,
    cancel: Arc<AtomicBool>,
) {
    while !cancel.load(Ordering::SeqCst) {
        {
            let st = state.lock().await;
            if st.verified_pieces >= st.target_pieces {
                return;
            }
        }

        let batch: Vec<SocketAddr> = {
            let pool = shared_peers.lock().map(|g| g.clone()).unwrap_or_default();
            let mut seen = tried.lock().unwrap();
            let mut b = Vec::with_capacity(100);
            for p in pool {
                if seen.insert(p) {
                    b.push(p);
                    if b.len() >= 100 {
                        break;
                    }
                }
            }
            if b.is_empty() {
                seen.clear();
            }
            b
        };

        if batch.is_empty() {
            tokio::time::sleep(Duration::from_millis(500)).await;
            continue;
        }

        let mut connect_set = JoinSet::new();
        for addr in batch {
            let t = Arc::clone(&transport);
            let ih = meta.info_hash;
            let pc = meta.piece_count();
            connect_set.spawn(async move {
                let mut stream =
                    timeout(Duration::from_millis(2500), t.connect_tcp(net_id, addr))
                        .await
                        .ok()?
                        .ok()?;
                let hs = Handshake::with_extensions(ih, PEER_ID, true);
                let rhs = timeout(Duration::from_secs(3), perform_handshake(&mut stream, &hs))
                    .await
                    .ok()?
                    .ok()?;
                if rhs.supports_extensions() {
                    let ext = ExtendedHandshake::local(None, Some(6881));
                    let _ = write_message(
                        &mut stream,
                        &PeerMessage::Extended {
                            ext_id: EXT_HANDSHAKE_ID,
                            payload: ext.encode(),
                        },
                    )
                    .await;
                }
                let _ = write_message(&mut stream, &PeerMessage::Interested).await;

                let mut peer_bf = Bitfield::empty(pc);
                let mut unchoked = false;
                let deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < deadline {
                    match timeout(Duration::from_millis(1200), read_message(&mut stream)).await {
                        Ok(Ok(PeerMessage::Bitfield(raw))) => {
                            if let Ok(bf) = Bitfield::from_wire_bytes(&raw, pc) {
                                peer_bf = bf;
                            }
                        }
                        Ok(Ok(PeerMessage::HaveAll)) => {
                            for i in 0..pc {
                                peer_bf.set(i, true);
                            }
                        }
                        Ok(Ok(PeerMessage::Have { piece_index })) => {
                            peer_bf.set(piece_index as usize, true);
                        }
                        Ok(Ok(PeerMessage::Unchoke)) => {
                            unchoked = true;
                            break;
                        }
                        Ok(Ok(PeerMessage::Choke)) => return None,
                        Ok(Ok(_)) => {}
                        _ => break,
                    }
                }
                if unchoked {
                    Some((addr, stream, peer_bf))
                } else {
                    None
                }
            });
        }

        let mut picked = None;
        while let Some(j) = connect_set.join_next().await {
            if cancel.load(Ordering::SeqCst) {
                connect_set.abort_all();
                return;
            }
            if let Ok(Some(conn)) = j {
                picked = Some(conn);
                connect_set.abort_all();
                break;
            }
        }

        let Some((peer_addr, mut stream, mut peer_bf)) = picked else {
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        };

        {
            let mut st = state.lock().await;
            if let Some(m) = st.adaptive.metrics.get_mut(net_id) {
                m.active_peers = m.active_peers.saturating_add(1);
            }
            st.pieces.add_peer_bitfield(&peer_bf);
            println!("  [{label}] connected {peer_addr}");
        }

        let mut peer_inflight: Vec<BlockSpec> = Vec::new();
        let mut last_piece_at = Instant::now();
        let mut stop_worker = false;

        loop {
            if cancel.load(Ordering::SeqCst) {
                stop_worker = true;
                break;
            }

            let mut requests = Vec::new();
            {
                let mut st = state.lock().await;
                if st.verified_pieces >= st.target_pieces {
                    stop_worker = true;
                    break;
                }
                let now = Instant::now();
                let DownloadState {
                    adaptive, pieces, ..
                } = &mut *st;
                adaptive.reap_stalled_leases(now, Duration::from_secs(6), pieces);
                while let Ok(Some(block)) =
                    adaptive.next_block_for_network(net_id, &peer_bf, pieces, now)
                {
                    requests.push(block);
                }
            }

            let mut write_err = false;
            for b in requests {
                if write_message(
                    &mut stream,
                    &PeerMessage::Request {
                        index: b.piece_index as u32,
                        begin: b.begin,
                        length: b.length,
                    },
                )
                .await
                .is_err()
                {
                    write_err = true;
                    break;
                }
                peer_inflight.push(b);
            }
            if write_err {
                break;
            }

            match timeout(Duration::from_millis(1200), read_message(&mut stream)).await {
                Ok(Ok(PeerMessage::Piece { index, begin, block })) => {
                    last_piece_at = Instant::now();
                    let piece_idx = index as usize;
                    peer_inflight.retain(|b| !(b.piece_index == piece_idx && b.begin == begin));
                    let mut st = state.lock().await;
                    let now = Instant::now();
                    *st.piece_contribs
                        .entry(piece_idx)
                        .or_default()
                        .entry(net_id.0)
                        .or_insert(0) += 1;

                    let done_piece = {
                        let DownloadState {
                            adaptive, pieces, ..
                        } = &mut *st;
                        adaptive.on_block_received(net_id, piece_idx, begin, &block, pieces, now)
                    };

                    if let Ok(Some(full)) = done_piece {
                        if verify_piece(&full, &meta.piece_hashes[piece_idx]) {
                            if let Err(e) = st.disk.write_piece(piece_idx, &full) {
                                eprintln!("  [DISK ERR] piece #{piece_idx}: {e}");
                            }
                            st.pieces.mark_piece_verified(piece_idx);
                            st.verified_pieces += 1;
                            st.verified_bytes = st
                                .verified_bytes
                                .saturating_add(meta.piece_size(piece_idx).unwrap_or(0));
                        } else {
                            let DownloadState {
                                adaptive, pieces, ..
                            } = &mut *st;
                            adaptive.on_piece_failed(piece_idx, pieces);
                            st.piece_contribs.remove(&piece_idx);
                            println!("  [{label}] SHA-1 FAIL #{piece_idx} — rotating {peer_addr}");
                            break;
                        }
                    }
                }
                Ok(Ok(PeerMessage::Have { piece_index })) => {
                    peer_bf.set(piece_index as usize, true);
                    let mut st = state.lock().await;
                    st.pieces.record_peer_have(piece_index as usize);
                }
                Ok(Ok(PeerMessage::HaveAll)) => {
                    for i in 0..meta.piece_count() {
                        peer_bf.set(i, true);
                    }
                }
                Ok(Ok(PeerMessage::RejectRequest {
                    index,
                    begin,
                    length,
                })) => {
                    let spec = BlockSpec {
                        piece_index: index as usize,
                        begin,
                        length,
                    };
                    peer_inflight.retain(|b| b != &spec);
                    let mut st = state.lock().await;
                    let DownloadState {
                        adaptive, pieces, ..
                    } = &mut *st;
                    adaptive.release_blocks(&[spec], pieces);
                }
                Ok(Ok(PeerMessage::Choke)) => break,
                Ok(Ok(PeerMessage::Extended { ext_id, payload }))
                    if ext_id == LOCAL_UT_PEX_ID =>
                {
                    if let Ok(pex) = PexMessage::decode(&payload) {
                        if let Ok(mut pool) = shared_peers.lock() {
                            for p in pex.added {
                                if !pool.contains(&p) {
                                    pool.push(p);
                                }
                            }
                        }
                    }
                }
                Ok(Ok(_)) => {
                    if last_piece_at.elapsed() >= Duration::from_secs(10) {
                        break;
                    }
                }
                Ok(Err(_)) => break,
                Err(_) => {
                    let st = state.lock().await;
                    if st.verified_pieces >= st.target_pieces {
                        stop_worker = true;
                        break;
                    }
                    if last_piece_at.elapsed() >= Duration::from_secs(10) {
                        break;
                    }
                }
            }
        }

        {
            let mut st = state.lock().await;
            st.pieces.remove_peer_bitfield(&peer_bf);
            if let Some(m) = st.adaptive.metrics.get_mut(net_id) {
                m.active_peers = m.active_peers.saturating_sub(1);
            }
            let DownloadState {
                adaptive, pieces, ..
            } = &mut *st;
            adaptive.release_blocks(&peer_inflight, pieces);
        }

        if stop_worker {
            return;
        }
    }
}

pub async fn fetch_magnet(
    target: &str,
    out_dir: &Path,
    piece_limit: Option<usize>,
    local_ips: Vec<IpAddr>,
) {
    std::fs::create_dir_all(out_dir).expect("cannot create output dir");

    let mut bindings = HashMap::new();
    let mut nets: Vec<(NetworkId, String)> = Vec::new();
    if local_ips.is_empty() {
        nets.push((NetworkId(0), "default".to_string()));
    } else {
        for (i, ip) in local_ips.into_iter().enumerate() {
            let id = NetworkId((i + 1) as u64);
            bindings.insert(id, ip);
            nets.push((id, ip.to_string()));
        }
    }
    let net_ids: Vec<NetworkId> = nets.iter().map(|(id, _)| *id).collect();
    let transport = Arc::new(LocalBindTransport::new(bindings));

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_sig = Arc::clone(&cancel);
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        println!("\nCtrl+C received — flushing disk and saving session.resume ...");
        cancel_sig.store(true, Ordering::SeqCst);
    });

    let cached_meta_path = out_dir.join("metadata.torrent");
    let magnet_opt = if target.starts_with("magnet:") {
        Some(MagnetLink::parse(target).unwrap_or_else(|e| {
            eprintln!("Invalid magnet URI: {e}");
            std::process::exit(1);
        }))
    } else {
        None
    };

    let (meta, seed_peers, dht_nodes) = if let Some(magnet) = magnet_opt.as_ref() {
        if cached_meta_path.exists() {
            let raw = std::fs::read(&cached_meta_path).expect("cannot read cached metadata.torrent");
            let m = TorrentMetadata::from_bytes(&raw).expect("bad cached metadata.torrent");
            println!("Loaded cached metadata.torrent: '{}'", m.name);
            let hints: Vec<SocketAddr> = magnet
                .peer_hints
                .iter()
                .filter_map(|h| h.parse::<SocketAddr>().ok())
                .collect();
            (m, hints, 0usize)
        } else {
            match resolve_metadata_bep9(magnet, Arc::clone(&transport), &net_ids, Arc::clone(&cancel)).await {
                Ok((raw, m, peers, nodes)) => {
                    let _ = save_bytes_atomic(&cached_meta_path, &raw);
                    (m, peers, nodes)
                }
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            }
        }
    } else {
        let raw = std::fs::read(target).unwrap_or_else(|e| {
            eprintln!("Cannot read torrent file '{target}': {e}");
            std::process::exit(1);
        });
        let m = TorrentMetadata::from_bytes(&raw).unwrap_or_else(|e| {
            eprintln!("Invalid .torrent file: {e}");
            std::process::exit(1);
        });
        let _ = save_bytes_atomic(&cached_meta_path, &raw);
        (m, Vec::new(), 0usize)
    };

    let target_pieces = piece_limit
        .map(|l| l.min(meta.piece_count()).max(1))
        .unwrap_or_else(|| meta.piece_count().max(1));
    let target_bytes: u64 = (0..target_pieces)
        .filter_map(|i| meta.piece_size(i))
        .sum();
    let trackers = collect_trackers(&meta, magnet_opt.as_ref());

    println!("\n=== ByTorrent CLI Download ===");
    println!("  Name          : {}", meta.name);
    println!("  InfoHash      : {}", meta.info_hash);
    println!(
        "  Size          : {} ({target_pieces}/{} pcs)",
        fmt_size(target_bytes),
        meta.piece_count()
    );
    println!("  Trackers      : {}", trackers.len());
    println!(
        "  Networks      : {}",
        nets.iter()
            .map(|(_, l)| l.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!("  Output Dir    : {}\n", out_dir.display());

    let disk = DiskStorage::open(out_dir, &meta).unwrap_or_else(|e| {
        eprintln!("Disk storage error: {e}");
        std::process::exit(1);
    });

    let mut pieces =
        PieceScheduler::new(meta.piece_count(), meta.piece_length, meta.total_length);
    for idx in 0..meta.piece_count() {
        pieces.set_piece_priority(
            idx,
            if idx < target_pieces {
                PiecePriority::Normal
            } else {
                PiecePriority::Skip
            },
        );
    }

    let mut adaptive = AdaptiveScheduler::new(NetworkPolicy::default());
    for (nid, _) in &nets {
        adaptive.register_network(*nid, NetworkKind::Wifi, false);
    }

    let mut initial_verified = 0usize;
    let mut initial_bytes = 0u64;
    let resume_path = out_dir.join("session.resume");
    if let Ok(cp) = ResumeCheckpoint::load(&resume_path, &meta.info_hash, meta.piece_count()) {
        for idx in 0..target_pieces {
            if cp.completed.has(idx) {
                pieces.mark_piece_verified(idx);
                initial_verified += 1;
                initial_bytes = initial_bytes.saturating_add(meta.piece_size(idx).unwrap_or(0));
            }
        }
        for (nid, _) in &nets {
            if let Some(&b) = cp.bytes_by_network.get(&nid.0) {
                if let Some(m) = adaptive.metrics.get_mut(*nid) {
                    m.total_bytes_down = b;
                }
            }
        }
        if initial_verified > 0 {
            println!("Resumed {initial_verified}/{target_pieces} verified pieces.");
        }
    }

    if initial_verified >= target_pieces {
        println!("Already complete!");
        return;
    }

    let meta_arc = Arc::new(meta);
    let state = Arc::new(AsyncMutex::new(DownloadState {
        pieces,
        adaptive,
        disk,
        verified_pieces: initial_verified,
        verified_bytes: initial_bytes,
        target_pieces,
        target_bytes,
        dht_nodes,
        piece_contribs: BTreeMap::new(),
    }));

    let shared_peers = Arc::new(Mutex::new(seed_peers));

    // Background streaming peer harvester.
    let h_state = Arc::clone(&state);
    let h_meta = Arc::clone(&meta_arc);
    let h_transport = Arc::clone(&transport);
    let h_nets = net_ids.clone();
    let h_peers = Arc::clone(&shared_peers);
    let h_cancel = Arc::clone(&cancel);
    let harvester = tokio::spawn(async move {
        let mut round = 0usize;
        while !h_cancel.load(Ordering::SeqCst) {
            let (tx, mut rx) = mpsc::unbounded_channel::<Vec<SocketAddr>>();
            let peers_sink = Arc::clone(&h_peers);
            let collector = tokio::spawn(async move {
                while let Some(batch) = rx.recv().await {
                    if let Ok(mut pool) = peers_sink.lock() {
                        for p in batch {
                            if !pool.contains(&p) {
                                pool.push(p);
                            }
                        }
                    }
                }
            });

            let mut set = JoinSet::new();
            let dht_r = if round == 0 { 2 } else { 1 };
            for &nid in &h_nets {
                let t = Arc::clone(&h_transport);
                let trs = trackers.clone();
                let tx_c = tx.clone();
                let c = Arc::clone(&h_cancel);
                let ih = h_meta.info_hash;
                set.spawn(async move {
                    harvest_peers_streaming(t, nid, ih, trs, dht_r, tx_c, c).await
                });
            }
            drop(tx);
            let mut max_n = 0usize;
            while let Some(j) = set.join_next().await {
                if let Ok(n) = j {
                    max_n = max_n.max(n);
                }
            }
            let _ = collector.await;
            if max_n > 0 {
                let mut st = h_state.lock().await;
                st.dht_nodes = st.dht_nodes.max(max_n);
            }
            round += 1;
            for _ in 0..20 {
                if h_cancel.load(Ordering::SeqCst) {
                    return;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    });

    // Spawn concurrent download worker slots per network route.
    let mut workers = JoinSet::new();
    let slots_per_net = if nets.len() == 1 { 4usize } else { 3usize };
    for (nid, label) in &nets {
        let tried = Arc::new(Mutex::new(HashSet::<SocketAddr>::new()));
        for _ in 0..slots_per_net {
            let t = Arc::clone(&transport);
            let st = Arc::clone(&state);
            let m = Arc::clone(&meta_arc);
            let p = Arc::clone(&shared_peers);
            let tr = Arc::clone(&tried);
            let c = Arc::clone(&cancel);
            let lbl = label.clone();
            let id = *nid;
            workers.spawn(async move {
                run_worker(id, lbl, t, st, m, p, tr, c).await;
            });
        }
    }

    // Live console telemetry ticker.
    let p_state = Arc::clone(&state);
    let p_peers = Arc::clone(&shared_peers);
    let p_cancel = Arc::clone(&cancel);
    let p_nets = nets.clone();
    let reporter = tokio::spawn(async move {
        while !p_cancel.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let pool_len = p_peers.lock().map(|g| g.len()).unwrap_or(0);
            let mut st = p_state.lock().await;
            let now = Instant::now();
            let snaps = st.adaptive.metrics.snapshots(now);
            let total_bps: u64 = snaps.iter().map(|s| s.download_bps).sum();
            let active_peers: u32 = snaps.iter().map(|s| s.active_peers).sum();
            let pct = (st.verified_pieces as f64 * 100.0) / st.target_pieces.max(1) as f64;
            let per_net = p_nets
                .iter()
                .map(|(id, lbl)| {
                    let b = snaps
                        .iter()
                        .find(|s| s.id == *id)
                        .map(|s| s.total_bytes_down)
                        .unwrap_or(0);
                    format!("{lbl}:{}", fmt_size(b))
                })
                .collect::<Vec<_>>()
                .join(" ");
            println!(
                "  [{pct:5.1}%] {} / {} | {}/{} pcs | {:.2} Mbps | peers={active_peers} pool={pool_len} dht={} | {per_net}",
                fmt_size(st.verified_bytes),
                fmt_size(st.target_bytes),
                st.verified_pieces,
                st.target_pieces,
                (total_bps as f64 * 8.0) / 1_000_000.0,
                st.dht_nodes
            );
            if st.verified_pieces >= st.target_pieces {
                break;
            }
        }
    });

    while workers.join_next().await.is_some() {}
    cancel.store(true, Ordering::SeqCst);
    harvester.abort();
    let _ = reporter.await;

    let mut st = state.lock().await;
    let _ = st.disk.flush_all();
    let now = Instant::now();
    let mut by_net = BTreeMap::new();
    let mut total_wire = 0u64;
    for s in st.adaptive.metrics.snapshots(now) {
        by_net.insert(s.id.0, s.total_bytes_down);
        total_wire = total_wire.saturating_add(s.total_bytes_down);
    }
    let cp = ResumeCheckpoint {
        info_hash: meta_arc.info_hash,
        completed: st.pieces.completed().clone(),
        bytes_downloaded: total_wire,
        bytes_uploaded: 0,
        bytes_by_network: by_net,
    };
    let _ = cp.save_atomic(&resume_path);

    if st.verified_pieces >= st.target_pieces {
        println!(
            "\nDone! Verified {}/{} pieces ({}).",
            st.verified_pieces,
            st.target_pieces,
            fmt_size(st.verified_bytes)
        );
    } else {
        println!(
            "\nSaved checkpoint: {}/{} pieces verified. Re-run the exact command to resume!",
            st.verified_pieces, st.target_pieces
        );
    }
}
