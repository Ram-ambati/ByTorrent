// Android JNI bridge for ByTorrent's Rust + Tokio multi-network engine.
//
// Exports:
//   - startMultiDownload(...)  : Starts a real multi-network download session on Tokio
//   - stopMultiDownload()      : Signals active session to stop cleanly
//   - updateNetworks(w, c)     : Pushes live Wi-Fi / Cellular NetworkHandle changes (failover!)
//   - getDownloadSnapshot()    : Returns a compact JSON snapshot for the Android UI
//   - describeNetworks / probeNetworks : Legacy M3/M4 checks kept for reference

#[cfg(target_os = "android")]
pub mod android;

use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jint, jlong, jstring};
use jni::JNIEnv;

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_describeNetworks(
    env: JNIEnv,
    _class: JClass,
    wifi_handle: jlong,
    cell_handle: jlong,
) -> jstring {
    to_java_string(
        &env,
        format!("Hello from Rust!\nWi-Fi handle={wifi_handle}\nCellular handle={cell_handle}"),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_probeNetworks(
    env: JNIEnv,
    _class: JClass,
    wifi_handle: jlong,
    cell_handle: jlong,
) -> jstring {
    #[cfg(target_os = "android")]
    let msg = format!("probeNetworks legacy endpoint (wifi={wifi_handle}, cell={cell_handle})");
    #[cfg(not(target_os = "android"))]
    let msg = format!("probeNetworks only runs on Android (wifi={wifi_handle}, cell={cell_handle})");
    to_java_string(&env, msg)
}

/// Starts a live SHA-1 verified multi-network download over Wi-Fi and Cellular simultaneously.
///
/// `mode`: 0 = WifiOnly, 1 = CellularOnly, 2 = WifiPreferred, 3 = Combined
/// `cellular_quota_bytes`: <= 0 means unlimited.
#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_startMultiDownload(
    mut env: JNIEnv,
    _class: JClass,
    torrent_bytes: JByteArray,
    tracker_url: JString,
    piece_count: jint,
    out_dir: JString,
    wifi_handle: jlong,
    cell_handle: jlong,
    mode: jint,
    cellular_quota_bytes: jlong,
) -> jstring {
    #[cfg(target_os = "android")]
    {
        let raw_bytes = match env.convert_byte_array(torrent_bytes) {
            Ok(b) => b,
            Err(e) => return to_java_string(&env, format!("ERR: bad torrent bytes: {e}")),
        };
        let tracker: String = match env.get_string(&tracker_url) {
            Ok(s) => s.into(),
            Err(e) => return to_java_string(&env, format!("ERR: bad tracker URL: {e}")),
        };
        let dir: String = match env.get_string(&out_dir) {
            Ok(s) => s.into(),
            Err(e) => return to_java_string(&env, format!("ERR: bad output dir: {e}")),
        };

        let result = session::start(
            raw_bytes,
            tracker,
            piece_count.max(1) as usize,
            dir,
            wifi_handle.max(0) as u64,
            cell_handle.max(0) as u64,
            mode,
            cellular_quota_bytes,
        );
        match result {
            Ok(()) => to_java_string(&env, "OK".to_string()),
            Err(err) => to_java_string(&env, format!("ERR: {err}")),
        }
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = (
            &mut env,
            torrent_bytes,
            tracker_url,
            piece_count,
            out_dir,
            wifi_handle,
            cell_handle,
            mode,
            cellular_quota_bytes,
        );
        to_java_string(&env, "ERR: Android only".to_string())
    }
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_stopMultiDownload(
    _env: JNIEnv,
    _class: JClass,
) {
    #[cfg(target_os = "android")]
    session::stop();
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_updateNetworks(
    _env: JNIEnv,
    _class: JClass,
    wifi_handle: jlong,
    cell_handle: jlong,
) {
    #[cfg(target_os = "android")]
    session::update_networks(wifi_handle.max(0) as u64, cell_handle.max(0) as u64);
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_getDownloadSnapshot(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    #[cfg(target_os = "android")]
    let json = session::snapshot_json();
    #[cfg(not(target_os = "android"))]
    let json = r#"{"running":false,"done":false,"status":"Idle"}"#.to_string();
    to_java_string(&env, json)
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_probeM8(
    mut env: JNIEnv,
    _class: JClass,
    magnet_uri: JString,
    wifi_handle: jlong,
    cell_handle: jlong,
) -> jstring {
    #[cfg(target_os = "android")]
    {
        let uri: String = match env.get_string(&magnet_uri) {
            Ok(s) => s.into(),
            Err(e) => return to_java_string(&env, format!("ERR: bad magnet URI: {e}")),
        };
        let report = m8_probe::run_probe(
            uri,
            wifi_handle.max(0) as u64,
            cell_handle.max(0) as u64,
        );
        to_java_string(&env, report)
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = (&mut env, magnet_uri, wifi_handle, cell_handle);
        to_java_string(&env, "ERR: Android only".to_string())
    }
}

fn to_java_string(env: &JNIEnv, message: String) -> jstring {
    match env.new_string(message) {
        Ok(java_string) => java_string.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[cfg(target_os = "android")]
mod session {
    use std::collections::{BTreeMap, HashMap, VecDeque};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use bytorrent_core::network::policies::rules::{NetworkMode, NetworkPolicy, PolicyDecision};
    use bytorrent_core::network::scheduler::adaptive::AdaptiveScheduler;
    use bytorrent_core::network::transport::{NetworkId, NetworkKind, NetworkTransport};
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
    use tokio::runtime::{Builder, Runtime};
    use tokio::time::timeout;

    use crate::android::AndroidTransport;

    const WIFI_ID: NetworkId = NetworkId(1);
    const CELL_ID: NetworkId = NetworkId(2);
    const MAX_EVENTS: usize = 6;

    /// Dynamic map of logical network slot (1=Wi-Fi, 2=Cellular) -> current Android handle.
    #[derive(Default)]
    struct HandleMap {
        wifi: u64,
        cell: u64,
    }

    impl HandleMap {
        fn get(&self, id: NetworkId) -> u64 {
            match id {
                WIFI_ID => self.wifi,
                CELL_ID => self.cell,
                _ => 0,
            }
        }
    }

    /// Adapter forwarding `NetworkId(1/2)` to the latest live Android `NetworkHandle`.
    struct DynamicAndroidTransport {
        handles: Arc<Mutex<HandleMap>>,
        inner: AndroidTransport,
    }

    impl DynamicAndroidTransport {
        fn resolve_handle(&self, id: NetworkId) -> NetworkId {
            let h = self.handles.lock().map(|g| g.get(id)).unwrap_or(0);
            NetworkId(h)
        }
    }

    impl NetworkTransport for DynamicAndroidTransport {
        fn resolve<'a>(
            &'a self,
            network: NetworkId,
            host: &'a str,
            port: u16,
        ) -> bytorrent_core::network::transport::BoxFuture<
            'a,
            std::io::Result<Vec<std::net::SocketAddr>>,
        > {
            let real = self.resolve_handle(network);
            self.inner.resolve(real, host, port)
        }

        fn connect_tcp<'a>(
            &'a self,
            network: NetworkId,
            addr: std::net::SocketAddr,
        ) -> bytorrent_core::network::transport::BoxFuture<
            'a,
            std::io::Result<tokio::net::TcpStream>,
        > {
            let real = self.resolve_handle(network);
            self.inner.connect_tcp(real, addr)
        }
    }

    struct LiveState {
        running: bool,
        done: bool,
        status: String,
        error: String,
        torrent_name: String,
        target_pieces: usize,
        verified_pieces: usize,
        total_target_bytes: u64,
        started_at: Option<Instant>,
        finished_elapsed_ms: Option<u128>,
        pieces: PieceScheduler,
        adaptive: AdaptiveScheduler,
        disk: Option<DiskStorage>,
        piece_hashes: Vec<[u8; 20]>,
        peer_labels: HashMap<u64, String>,
        piece_contribs: HashMap<usize, BTreeMap<u64, usize>>,
        recent_events: VecDeque<String>,
        handles: Arc<Mutex<HandleMap>>,
        cancel: Arc<AtomicBool>,
        last_snapshot_json: String,
    }

    impl LiveState {
        fn push_event(&mut self, msg: String) {
            if self.recent_events.len() >= MAX_EVENTS {
                self.recent_events.pop_front();
            }
            self.recent_events.push_back(msg);
        }
    }

    static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();
    static SESSION: OnceLock<Mutex<Option<Arc<tokio::sync::Mutex<LiveState>>>>> = OnceLock::new();
    static LAST_JSON: OnceLock<Mutex<String>> = OnceLock::new();

    fn last_json_store() -> &'static Mutex<String> {
        LAST_JSON.get_or_init(|| {
            Mutex::new(
                r#"{"running":false,"done":false,"status":"READY","error":"","torrent":"Big Buck Bunny","verified":0,"target":16,"totalBytes":0,"targetBytes":4194304,"combinedMbps":0.0,"elapsedMs":0,"wifi":{"available":false,"bytes":0,"sharePct":0.0,"speedMbps":0.0,"rttMs":0,"pipeline":0,"decision":"Waiting","peer":""},"cell":{"available":false,"bytes":0,"sharePct":0.0,"speedMbps":0.0,"rttMs":0,"pipeline":0,"decision":"Waiting","peer":""},"recent":[]}"#
                    .to_string(),
            )
        })
    }

    fn session_store() -> &'static Mutex<Option<Arc<tokio::sync::Mutex<LiveState>>>> {
        SESSION.get_or_init(|| Mutex::new(None))
    }

    fn get_runtime() -> Result<&'static Runtime, String> {
        match RUNTIME.get_or_init(|| {
            Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|e| e.to_string())
        }) {
            Ok(rt) => Ok(rt),
            Err(e) => Err(e.clone()),
        }
    }

    pub fn stop() {
        if let Ok(guard) = session_store().lock() {
            if let Some(arc) = guard.as_ref() {
                if let Ok(st) = arc.try_lock() {
                    st.cancel.store(true, Ordering::SeqCst);
                }
            }
        }
    }

    pub fn update_networks(wifi_handle: u64, cell_handle: u64) {
        let maybe_arc = session_store().lock().ok().and_then(|g| g.clone());
        let Some(arc) = maybe_arc else {
            return;
        };
        let Ok(rt) = get_runtime() else {
            return;
        };
        rt.spawn(async move {
            let mut st = arc.lock().await;
            let (old_wifi, old_cell) = {
                let mut hm = st.handles.lock().unwrap();
                let prev = (hm.wifi, hm.cell);
                hm.wifi = wifi_handle;
                hm.cell = cell_handle;
                prev
            };

            let rel_wifi = if wifi_handle == 0 && old_wifi != 0 {
                let LiveState { adaptive, pieces, .. } = &mut *st;
                Some(adaptive.on_network_lost(WIFI_ID, pieces))
            } else {
                None
            };
            if let Some(rel) = rel_wifi {
                st.peer_labels.remove(&WIFI_ID.0);
                st.push_event(format!("Wi-Fi lost — released {rel} blocks"));
            } else if wifi_handle != 0 && wifi_handle != old_wifi {
                st.adaptive.register_network(WIFI_ID, NetworkKind::Wifi, false);
                st.push_event("Wi-Fi active".to_string());
            }

            let rel_cell = if cell_handle == 0 && old_cell != 0 {
                let LiveState { adaptive, pieces, .. } = &mut *st;
                Some(adaptive.on_network_lost(CELL_ID, pieces))
            } else {
                None
            };
            if let Some(rel) = rel_cell {
                st.peer_labels.remove(&CELL_ID.0);
                st.push_event(format!("Cellular lost — released {rel} blocks"));
            } else if cell_handle != 0 && cell_handle != old_cell {
                st.adaptive.register_network(CELL_ID, NetworkKind::Cellular, true);
                st.push_event("Cellular active".to_string());
            }
            drop(st);
            refresh_json(&arc).await;
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start(
        raw_bytes: Vec<u8>,
        tracker_url: String,
        piece_limit: usize,
        out_dir: String,
        wifi_handle: u64,
        cell_handle: u64,
        mode_int: i32,
        cellular_quota_bytes: i64,
    ) -> Result<(), String> {
        // Stop any previous session cleanly.
        stop();

        let meta = Arc::new(
            TorrentMetadata::from_bytes(&raw_bytes).map_err(|e| format!("parse failed: {e}"))?,
        );
        let target_pieces = piece_limit.min(meta.piece_count()).max(1);
        let total_target_bytes: u64 = (0..target_pieces)
            .filter_map(|i| meta.piece_size(i))
            .sum();

        let mode = match mode_int {
            0 => NetworkMode::WifiOnly,
            1 => NetworkMode::CellularOnly,
            2 => NetworkMode::WifiPreferred,
            _ => NetworkMode::Combined,
        };
        let policy = NetworkPolicy {
            mode,
            cellular_quota_bytes: if cellular_quota_bytes > 0 {
                Some(cellular_quota_bytes as u64)
            } else {
                None
            },
            ..Default::default()
        };

        let mut adaptive = AdaptiveScheduler::new(policy);
        adaptive.register_network(WIFI_ID, NetworkKind::Wifi, false);
        adaptive.register_network(CELL_ID, NetworkKind::Cellular, true);
        if wifi_handle == 0 {
            adaptive.metrics.mark_lost(WIFI_ID);
        }
        if cell_handle == 0 {
            adaptive.metrics.mark_lost(CELL_ID);
        }

        let mut pieces = PieceScheduler::new(meta.piece_count(), meta.piece_length, meta.total_length);
        for idx in 0..meta.piece_count() {
            pieces.set_piece_priority(
                idx,
                if idx < target_pieces {
                    PiecePriority::Urgent
                } else {
                    PiecePriority::Skip
                },
            );
        }

        let out_path = PathBuf::from(&out_dir);
        let disk = DiskStorage::open(&out_path, &meta)
            .map_err(|e| format!("storage open failed: {e}"))?;

        let handles = Arc::new(Mutex::new(HandleMap {
            wifi: wifi_handle,
            cell: cell_handle,
        }));
        let cancel = Arc::new(AtomicBool::new(false));

        let mut events = VecDeque::new();
        events.push_back(format!(
            "Starting {} ({target_pieces} pieces, {:.2} MB)",
            meta.name,
            total_target_bytes as f64 / (1024.0 * 1024.0)
        ));

        let live = Arc::new(tokio::sync::Mutex::new(LiveState {
            running: true,
            done: false,
            status: "CONNECTING".to_string(),
            error: String::new(),
            torrent_name: meta.name.clone(),
            target_pieces,
            verified_pieces: 0,
            total_target_bytes,
            started_at: Some(Instant::now()),
            finished_elapsed_ms: None,
            pieces,
            adaptive,
            disk: Some(disk),
            piece_hashes: meta.piece_hashes.clone(),
            peer_labels: HashMap::new(),
            piece_contribs: HashMap::new(),
            recent_events: events,
            handles: Arc::clone(&handles),
            cancel: Arc::clone(&cancel),
            last_snapshot_json: String::new(),
        }));

        if let Ok(mut slot) = session_store().lock() {
            *slot = Some(Arc::clone(&live));
        }

        let rt = get_runtime()?;
        let transport: Arc<dyn NetworkTransport> = Arc::new(DynamicAndroidTransport {
            handles,
            inner: AndroidTransport,
        });

        rt.spawn(async move {
            refresh_json(&live).await;
            let mut workers = tokio::task::JoinSet::new();

            for (net_id, label) in [(WIFI_ID, "Wi-Fi"), (CELL_ID, "Cellular")] {
                let transport = Arc::clone(&transport);
                let live = Arc::clone(&live);
                let meta = Arc::clone(&meta);
                let tracker_url = tracker_url.clone();
                let cancel = Arc::clone(&cancel);

                workers.spawn(async move {
                    run_network_worker(
                        net_id,
                        label,
                        transport,
                        live,
                        meta,
                        tracker_url,
                        target_pieces,
                        cancel,
                    )
                    .await;
                });
            }

            // Periodically refresh the cached JSON snapshot so Java UI reads are instant & lock-free.
            let updater_live = Arc::clone(&live);
            let updater_cancel = Arc::clone(&cancel);
            let updater = tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    refresh_json(&updater_live).await;
                    if updater_cancel.load(Ordering::SeqCst) {
                        break;
                    }
                    let done = {
                        let st = updater_live.lock().await;
                        !st.running || st.done
                    };
                    if done {
                        break;
                    }
                }
            });

            while workers.join_next().await.is_some() {}
            cancel.store(true, Ordering::SeqCst);
            let _ = updater.await;

            // Final flush & atomic resume checkpoint save.
            {
                let mut st = live.lock().await;
                if let Some(disk) = st.disk.as_mut() {
                    let _ = disk.flush_all();
                }
                let elapsed = st.started_at.map(|s| s.elapsed().as_millis()).unwrap_or(0);
                st.finished_elapsed_ms = Some(elapsed);
                st.running = false;
                st.done = st.verified_pieces >= st.target_pieces;
                st.status = if st.done {
                    "COMPLETE".to_string()
                } else {
                    "STOPPED".to_string()
                };

                let now = Instant::now();
                let mut net_bytes = BTreeMap::new();
                let mut total_down = 0u64;
                for snap in st.adaptive.metrics.snapshots(now) {
                    net_bytes.insert(snap.id.0, snap.total_bytes_down);
                    total_down = total_down.saturating_add(snap.total_bytes_down);
                }
                let cp = ResumeCheckpoint {
                    info_hash: meta.info_hash,
                    completed: st.pieces.completed().clone(),
                    bytes_downloaded: total_down,
                    bytes_uploaded: 0,
                    bytes_by_network: net_bytes,
                };
                let _ = cp.save_atomic(&out_path.join("session.resume"));

                if st.done {
                    let msg = format!(
                        "Done! {}/{} pieces verified in {:.1}s",
                        st.verified_pieces,
                        st.target_pieces,
                        elapsed as f64 / 1000.0
                    );
                    st.push_event(msg);
                }
            }
            refresh_json(&live).await;
        });

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_network_worker(
        net_id: NetworkId,
        label: &'static str,
        transport: Arc<dyn NetworkTransport>,
        live: Arc<tokio::sync::Mutex<LiveState>>,
        meta: Arc<TorrentMetadata>,
        tracker_url: String,
        target_pieces: usize,
        cancel: Arc<AtomicBool>,
    ) {
        let peer_id = if net_id == WIFI_ID {
            *b"-BT0001-wifi00000001"
        } else {
            *b"-BT0001-cell00000002"
        };
        let kind = if net_id == WIFI_ID {
            NetworkKind::Wifi
        } else {
            NetworkKind::Cellular
        };
        let metered = net_id == CELL_ID;

        let mut cached_peers: Vec<std::net::SocketAddr> = Vec::new();
        let mut tried_peers: std::collections::HashSet<std::net::SocketAddr> =
            std::collections::HashSet::new();

        // Persistent, self-healing worker loop:
        // NEVER exits permanently on peer drop, `os error 103`, tracker timeout, or Wi-Fi toggle!
        // Only exits when the user cancels OR all target pieces are SHA-1 verified.
        loop {
            if cancel.load(Ordering::SeqCst) {
                return;
            }

            // 1. Check completion, live Android handle, and policy/quota.
            let (handle, allowed, finished) = {
                let st = live.lock().await;
                if st.verified_pieces >= st.target_pieces {
                    return;
                }
                let h = st.handles.lock().map(|hm| hm.get(net_id)).unwrap_or(0);
                let has_unmetered = st.adaptive.metrics.has_available_unmetered();
                let used = st.adaptive.metrics.total_metered_bytes();
                let avail = h != 0;
                let decision =
                    st.adaptive
                        .policy
                        .evaluate_download(kind, avail, metered, has_unmetered, used);
                (h, decision.is_allowed(), st.verified_pieces >= st.target_pieces)
            };
            if finished {
                return;
            }
            if handle == 0 || !allowed {
                // Network temporarily off or paused by policy -> wait peacefully until it comes back!
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            }

            // 2. Ensure we have untried peers (re-announce to tracker whenever empty/exhausted).
            if cached_peers.iter().all(|p| tried_peers.contains(p)) {
                tried_peers.clear();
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
                match http::announce(transport.as_ref(), net_id, &tracker_url, &req).await {
                    Ok(r) if !r.peers.is_empty() => {
                        cached_peers = r.peers;
                    }
                    Ok(_) => {
                        let mut st = live.lock().await;
                        st.push_event(format!("{label}: tracker returned 0 peers, retrying"));
                        drop(st);
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        continue;
                    }
                    Err(e) => {
                        let mut st = live.lock().await;
                        st.push_event(format!("{label} tracker retry: {e}"));
                        drop(st);
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        continue;
                    }
                }
            }

            // 3. Race up to 40 untried peers concurrently on THIS network.
            let mut candidates = tokio::task::JoinSet::new();
            let info_hash = meta.info_hash;
            let piece_count = meta.piece_count();
            let mut spawned = 0usize;
            for &peer in &cached_peers {
                if tried_peers.contains(&peer) {
                    continue;
                }
                tried_peers.insert(peer);
                spawned += 1;
                if spawned > 40 {
                    break;
                }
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
                if cancel.load(Ordering::SeqCst) {
                    candidates.abort_all();
                    return;
                }
                if let Ok(Ok(found)) = res {
                    chosen = Some(found);
                    candidates.abort_all();
                    break;
                }
            }

            let Some((peer_addr, mut stream, peer_bf)) = chosen else {
                // No peer from this batch answered — pause briefly, then re-try next batch / re-announce!
                tokio::time::sleep(Duration::from_millis(800)).await;
                continue;
            };

            {
                let mut st = live.lock().await;
                st.status = "DOWNLOADING".to_string();
                st.peer_labels.insert(net_id.0, peer_addr.to_string());
                st.adaptive.register_network(net_id, kind, metered);
                if let Some(m) = st.adaptive.metrics.get_mut(net_id) {
                    m.active_peers = 1;
                }
                st.pieces.add_peer_bitfield(&peer_bf);
                st.push_event(format!("{label} connected -> {peer_addr}"));
            }
            refresh_json(&live).await;

            let mut last_piece_at = Instant::now();
            let mut stop_worker = false;

            // 4. Inner download loop for the connected peer.
            loop {
                if cancel.load(Ordering::SeqCst) {
                    stop_worker = true;
                    break;
                }

                let mut requests = Vec::new();
                let mut denied_reason: Option<&'static str> = None;
                {
                    let mut st = live.lock().await;
                    if st.verified_pieces >= st.target_pieces {
                        stop_worker = true;
                        break;
                    }
                    let now = Instant::now();
                    let LiveState { adaptive, pieces, .. } = &mut *st;
                    adaptive.reap_stalled_leases(now, Duration::from_secs(6), pieces);
                    loop {
                        match adaptive.next_block_for_network(net_id, &peer_bf, pieces, now) {
                            Ok(Some(block)) => requests.push(block),
                            Ok(None) => break,
                            Err(reason) => {
                                denied_reason = Some(reason);
                                break;
                            }
                        }
                    }
                }

                if let Some(reason) = denied_reason {
                    let mut st = live.lock().await;
                    st.push_event(format!("{label} paused: {reason}"));
                    break; // Go back to outer loop (wait peacefully if Wi-Fi off / quota hit).
                }

                let mut write_failed = false;
                for block in requests {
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
                        let mut st = live.lock().await;
                        st.push_event(format!("{label} peer write err — rotating"));
                        write_failed = true;
                        break;
                    }
                }
                if write_failed {
                    break;
                }

                match timeout(Duration::from_millis(1200), read_message(&mut stream)).await {
                    Ok(Ok(PeerMessage::Piece { index, begin, block })) => {
                        last_piece_at = Instant::now();
                        let piece_idx = index as usize;
                        let mut st = live.lock().await;
                        let now = Instant::now();
                        *st.piece_contribs
                            .entry(piece_idx)
                            .or_default()
                            .entry(net_id.0)
                            .or_insert(0) += 1;

                        let done_piece = {
                            let LiveState { adaptive, pieces, .. } = &mut *st;
                            adaptive.on_block_received(net_id, piece_idx, begin, &block, pieces, now)
                        };

                        if let Ok(Some(full)) = done_piece {
                            let expected = st.piece_hashes[piece_idx];
                            if verify_piece(&full, &expected) {
                                if let Some(disk) = st.disk.as_mut() {
                                    let _ = disk.write_piece(piece_idx, &full);
                                }
                                st.pieces.mark_piece_verified(piece_idx);
                                st.verified_pieces += 1;
                                let wifi_blk = st
                                    .piece_contribs
                                    .get(&piece_idx)
                                    .and_then(|m| m.get(&WIFI_ID.0))
                                    .copied()
                                    .unwrap_or(0);
                                let cell_blk = st
                                    .piece_contribs
                                    .get(&piece_idx)
                                    .and_then(|m| m.get(&CELL_ID.0))
                                    .copied()
                                    .unwrap_or(0);
                                st.push_event(format!(
                                    "SHA-1 OK #{piece_idx} (Wi-Fi {wifi_blk} + Cell {cell_blk})"
                                ));
                            } else {
                                let cleared = {
                                    let LiveState { adaptive, pieces, .. } = &mut *st;
                                    adaptive.on_piece_failed(piece_idx, pieces)
                                };
                                st.piece_contribs.remove(&piece_idx);
                                st.push_event(format!(
                                    "SHA-1 FAIL #{piece_idx} (cleared {cleared}) — rotating"
                                ));
                                break;
                            }
                        }
                    }
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => {
                        let mut st = live.lock().await;
                        st.push_event(format!("{label} conn closed ({e}) — reconnecting"));
                        break;
                    }
                    Err(_) => {
                        let st = live.lock().await;
                        if st.verified_pieces >= st.target_pieces {
                            stop_worker = true;
                            break;
                        }
                        if last_piece_at.elapsed() >= Duration::from_secs(10) {
                            drop(st);
                            let mut st = live.lock().await;
                            st.push_event(format!("{label} peer silent >10s — rotating"));
                            break;
                        }
                    }
                }
            }

            // Release ONLY this peer's unfinished blocks; keep network available if handle != 0!
            {
                let mut st = live.lock().await;
                let still_up = st
                    .handles
                    .lock()
                    .map(|hm| hm.get(net_id) != 0)
                    .unwrap_or(false);
                st.pieces.remove_peer_bitfield(&peer_bf);
                st.peer_labels.remove(&net_id.0);
                let LiveState { adaptive, pieces, .. } = &mut *st;
                let released = adaptive.on_network_lost(net_id, pieces);
                if still_up && !stop_worker {
                    adaptive.register_network(net_id, kind, metered);
                }
                if released > 0 {
                    st.push_event(format!("{label} freed {released} in-flight blocks"));
                }
            }

            if stop_worker {
                return;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }

    async fn refresh_json(live: &Arc<tokio::sync::Mutex<LiveState>>) {
        let mut st = live.lock().await;
        let now = Instant::now();
        let elapsed_ms = st
            .finished_elapsed_ms
            .unwrap_or_else(|| st.started_at.map(|s| s.elapsed().as_millis()).unwrap_or(0));

        let reports = st.adaptive.report(now);
        let total_bytes: u64 = reports.iter().map(|r| r.snapshot.total_bytes_down).sum();
        let combined_mbps = if elapsed_ms > 0 {
            (total_bytes as f64 * 8.0) / (elapsed_ms as f64) / 1000.0
        } else {
            0.0
        };

        let format_net = |target: NetworkId| -> String {
            let peer = st
                .peer_labels
                .get(&target.0)
                .cloned()
                .unwrap_or_default();
            if let Some(r) = reports.iter().find(|r| r.snapshot.id == target) {
                let s = &r.snapshot;
                let share = if total_bytes > 0 {
                    (s.total_bytes_down as f64 / total_bytes as f64) * 100.0
                } else {
                    0.0
                };
                let speed_mbps = (s.download_bps as f64 * 8.0) / 1_000_000.0;
                let rtt_ms = s.smoothed_rtt_ms.unwrap_or(0.0).round() as u64;
                let dec = match r.decision {
                    PolicyDecision::Allow { .. } => "Active",
                    PolicyDecision::Deny(reason) => reason,
                };
                format!(
                    r#"{{"available":{},"bytes":{},"sharePct":{:.1},"speedMbps":{:.2},"rttMs":{},"pipeline":{},"decision":"{}","peer":"{}"}}"#,
                    s.available,
                    s.total_bytes_down,
                    share,
                    speed_mbps,
                    rtt_ms,
                    r.target_pipeline,
                    json_escape(dec),
                    json_escape(&peer)
                )
            } else {
                r#"{"available":false,"bytes":0,"sharePct":0.0,"speedMbps":0.0,"rttMs":0,"pipeline":0,"decision":"Unavailable","peer":""}"#
                    .to_string()
            }
        };

        let recent_json = st
            .recent_events
            .iter()
            .rev()
            .map(|e| format!("\"{}\"", json_escape(e)))
            .collect::<Vec<_>>()
            .join(",");

        let json = format!(
            r#"{{"running":{},"done":{},"status":"{}","error":"{}","torrent":"{}","verified":{},"target":{},"totalBytes":{},"targetBytes":{},"combinedMbps":{:.2},"elapsedMs":{},"wifi":{},"cell":{},"recent":[{}]}}"#,
            st.running,
            st.done,
            json_escape(&st.status),
            json_escape(&st.error),
            json_escape(&st.torrent_name),
            st.verified_pieces,
            st.target_pieces,
            total_bytes,
            st.total_target_bytes,
            combined_mbps,
            elapsed_ms,
            format_net(WIFI_ID),
            format_net(CELL_ID),
            recent_json
        );

        st.last_snapshot_json = json.clone();
        if let Ok(mut out) = last_json_store().lock() {
            *out = json;
        }
    }

    pub fn snapshot_json() -> String {
        last_json_store()
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| r#"{"running":false,"done":false,"status":"ERROR"}"#.to_string())
    }

    fn json_escape(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => {}
                c => out.push(c),
            }
        }
        out
    }
}

#[cfg(target_os = "android")]
mod m8_probe {
    use std::collections::HashSet;
    use std::net::SocketAddr;
    use std::time::{Duration, Instant};

    use bytorrent_core::network::transport::{NetworkId, NetworkTransport};
    use bytorrent_core::torrent::discovery::dht::{
        KrpcMessage, KrpcQuery, KrpcResponse, NodeId, RoutingTable, DEFAULT_BOOTSTRAP_NODES,
    };
    use bytorrent_core::torrent::metadata::magnet::MagnetLink;
    use bytorrent_core::torrent::metadata::metainfo::InfoHash;
    use bytorrent_core::torrent::protocol::extended::{
        ExtendedHandshake, MetadataAssembler, MetadataMessage, PexMessage, EXT_HANDSHAKE_ID,
        LOCAL_UT_METADATA_ID, LOCAL_UT_PEX_ID,
    };
    use bytorrent_core::torrent::protocol::wire::{
        perform_handshake, read_message, write_message, Handshake, PeerMessage,
    };
    use bytorrent_core::torrent::trackers::http::{AnnounceRequest, TrackerEvent};
    use bytorrent_core::torrent::trackers::udp;
    use tokio::time::timeout;

    use crate::android::{connect_udp_bound, resolve_udp, AndroidTransport};

    pub fn run_probe(magnet_uri: String, wifi_handle: u64, cell_handle: u64) -> String {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(r) => r,
            Err(e) => return format!("ERR: Tokio runtime failed: {e}"),
        };

        rt.block_on(async move {
            let mut lines = Vec::new();
            let magnet = match MagnetLink::parse(&magnet_uri) {
                Ok(m) => m,
                Err(e) => return format!("ERR: Magnet parse failed: {e}"),
            };
            let peer_id = *b"-BT0001-00000000008A";
            lines.push(format!("M8 Mobile Probe · {}", magnet.info_hash));
            lines.push(format!("Wi-Fi handle={wifi_handle} · Cell handle={cell_handle}"));

            let req = AnnounceRequest {
                info_hash: magnet.info_hash,
                peer_id,
                port: 6881,
                uploaded: 0,
                downloaded: 0,
                left: 0,
                compact: true,
                event: Some(TrackerEvent::Started),
            };

            let mut peers: Vec<(u64, SocketAddr)> = Vec::new();

            // 1. BEP-15 UDP tracker bound to Wi-Fi and Cellular separately!
            if let Some(udp_url) = magnet.trackers.iter().find(|t| t.starts_with("udp://")) {
                for (label, handle) in [("Wi-Fi", wifi_handle), ("Cell", cell_handle)] {
                    if handle == 0 {
                        lines.push(format!("[UDP {label}] offline"));
                        continue;
                    }
                    let t0 = Instant::now();
                    match udp_announce_bound(handle, udp_url, &req).await {
                        Ok((bound_addr, resp)) => {
                            lines.push(format!(
                                "[UDP {label} OK] {} ms · addr={bound_addr} · seed={:?} peers={}",
                                t0.elapsed().as_millis(),
                                resp.complete,
                                resp.peers.len()
                            ));
                            for p in resp.peers {
                                if !peers.iter().any(|(_, ep)| *ep == p) {
                                    peers.push((handle, p));
                                }
                            }
                        }
                        Err(e) => lines.push(format!("[UDP {label} ERR] {e}")),
                    }
                }
            }

            // 2. BEP-5 DHT bound to Wi-Fi (2 rounds) and Cellular (bootstrap).
            let local_id = NodeId(*b"ByTorrentAndrDHT0001");
            for (label, handle, rounds) in [("Wi-Fi", wifi_handle, 3), ("Cell", cell_handle, 1)] {
                if handle == 0 {
                    lines.push(format!("[DHT {label}] offline"));
                    continue;
                }
                let (queried, nodes, values, tokens, elapsed_ms, note) =
                    dht_probe_bound(handle, local_id, magnet.info_hash, rounds).await;
                lines.push(format!(
                    "[DHT {label}] {elapsed_ms} ms · q={queried} nodes={nodes} val={values} tok={tokens}{note}"
                ));
            }

            // 3. BEP-10 + BEP-9 ut_metadata + BEP-11 ut_pex over bound TCP.
            let transport = std::sync::Arc::new(AndroidTransport);
            let mut hs_ok = 0usize;
            let mut conn_ok = 0usize;
            let mut ext_ok = 0usize;
            let mut pex_msgs = 0usize;
            let mut pex_added = 0usize;
            let mut bep9_line: Option<String> = None;
            let mut last_tcp_err = String::new();

            let mut set = tokio::task::JoinSet::new();
            for (idx, (default_handle, peer_addr)) in peers.into_iter().take(80).enumerate() {
                let handle = if wifi_handle != 0 && cell_handle != 0 {
                    if idx % 2 == 0 { wifi_handle } else { cell_handle }
                } else {
                    default_handle
                };
                let ih = magnet.info_hash;
                let trackers = magnet.trackers.clone();
                let transport = std::sync::Arc::clone(&transport);
                set.spawn(async move {
                    let net = NetworkId(handle);
                    let mut stream = match timeout(Duration::from_secs(3), transport.connect_tcp(net, peer_addr)).await {
                        Ok(Ok(s)) => s,
                        Ok(Err(e)) => return Err(format!("{peer_addr}: {e}")),
                        Err(_) => return Err(format!("{peer_addr}: tcp timeout")),
                    };
                    let local_hs = Handshake::with_extensions(ih, peer_id, true);
                    let rhs = match perform_handshake(&mut stream, &local_hs).await {
                        Ok(h) => h,
                        Err(e) => return Ok((true, false, false, 0usize, 0usize, None::<String>, Some(format!("hs:{e}")))),
                    };
                    if !rhs.supports_extensions() {
                        return Ok((true, true, false, 0usize, 0usize, None::<String>, None));
                    }
                    let ext = ExtendedHandshake::local(None, Some(6881));
                    if write_message(
                        &mut stream,
                        &PeerMessage::Extended {
                            ext_id: EXT_HANDSHAKE_ID,
                            payload: ext.encode(),
                        },
                    )
                    .await
                    .is_err()
                    {
                        return Ok((true, true, true, 0usize, 0usize, None::<String>, None));
                    }

                    let mut asm: Option<MetadataAssembler> = None;
                    let mut p_msgs = 0usize;
                    let mut p_add = 0usize;
                    let mut got_meta: Option<String> = None;
                    let mut has_pex = false;
                    let deadline = Instant::now() + Duration::from_secs(9);

                    while Instant::now() < deadline {
                        let msg = match timeout(Duration::from_secs(3), read_message(&mut stream)).await {
                            Ok(Ok(m)) => m,
                            _ => break,
                        };
                        match msg {
                            PeerMessage::Extended { ext_id: 0, payload } => {
                                if let Ok(h) = ExtendedHandshake::decode(&payload) {
                                    has_pex = h.ut_pex_id().is_some();
                                    if let (Some(ut_id), Some(size)) = (h.ut_metadata_id(), h.metadata_size) {
                                        if let Ok(a) = MetadataAssembler::new(ih, size) {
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
                                if let Ok(MetadataMessage::Data { piece, total_size, data }) =
                                    MetadataMessage::decode(&payload)
                                {
                                    if let Some(a) = asm.as_mut() {
                                        if matches!(a.add_piece(piece, total_size, &data), Ok(true)) {
                                            if let Ok(meta) = a.finalize(None, &trackers) {
                                                got_meta = Some(format!(
                                                    "[BEP-9 OK] {peer_addr} -> '{}' ({} B, {} pcs)",
                                                    meta.name,
                                                    meta.total_length,
                                                    meta.piece_count()
                                                ));
                                                if !has_pex {
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            PeerMessage::Extended { ext_id, payload } if ext_id == LOCAL_UT_PEX_ID => {
                                if let Ok(pex) = PexMessage::decode(&payload) {
                                    p_msgs += 1;
                                    p_add += pex.added.len();
                                    if got_meta.is_some() {
                                        break;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    Ok::<_, String>((true, true, true, p_msgs, p_add, got_meta, None))
                });
            }

            while let Some(res) = set.join_next().await {
                match res {
                    Ok(Ok((dc, dh, de, pm, pa, meta, note))) => {
                        if dc {
                            conn_ok += 1;
                        }
                        if dh {
                            hs_ok += 1;
                        }
                        if de {
                            ext_ok += 1;
                        }
                        pex_msgs += pm;
                        pex_added += pa;
                        if bep9_line.is_none() {
                            bep9_line = meta;
                        }
                        if let Some(n) = note {
                            last_tcp_err = n;
                        }
                    }
                    Ok(Err(e)) => last_tcp_err = e,
                    Err(_) => {}
                }
            }

            if let Some(m) = bep9_line {
                lines.push(m);
            } else {
                lines.push(format!(
                    "[BEP-9] no metadata (tcp={conn_ok} hs={hs_ok} ext={ext_ok} err={last_tcp_err})"
                ));
            }
            lines.push(format!("[BEP-11 PEX] msgs={pex_msgs} added={pex_added} (tcp={conn_ok} hs={hs_ok})"));
            lines.join("\n")
        })
    }

    async fn udp_announce_bound(
        net_handle: u64,
        tracker_url: &str,
        req: &AnnounceRequest,
    ) -> Result<(SocketAddr, bytorrent_core::torrent::trackers::http::AnnounceResponse), String> {
        let url = udp::parse_udp_url(tracker_url).map_err(|e| e.to_string())?;
        let addrs = timeout(Duration::from_secs(4), resolve_udp(net_handle, &url.host, url.port))
            .await
            .map_err(|_| "DNS timeout".to_string())?
            .map_err(|e| e.to_string())?;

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
            let n1 = match timeout(Duration::from_secs(3), sock.recv(&mut buf)).await {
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
            let n2 = match timeout(Duration::from_secs(3), sock.recv(&mut buf)).await {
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

    async fn dht_probe_bound(
        net_handle: u64,
        local_id: NodeId,
        info_hash: InfoHash,
        rounds: usize,
    ) -> (usize, usize, usize, usize, u128, String) {
        let t0 = Instant::now();
        let target_id = NodeId(*info_hash.as_bytes());
        let mut table = RoutingTable::new(local_id);
        let mut queried: HashSet<SocketAddr> = HashSet::new();
        let mut frontier: Vec<SocketAddr> = Vec::new();
        let mut values = 0usize;
        let mut tokens = 0usize;
        let mut last_err = String::new();

        for b in DEFAULT_BOOTSTRAP_NODES {
            if let Some((host, port_s)) = b.rsplit_once(':') {
                if let Ok(port) = port_s.parse::<u16>() {
                    if let Ok(Ok(addrs)) = timeout(Duration::from_secs(3), resolve_udp(net_handle, host, port)).await {
                        if let Some(a) = addrs.into_iter().next() {
                            frontier.push(a);
                        }
                    }
                }
            }
        }

        for r in 1..=rounds {
            let batch: Vec<SocketAddr> = frontier
                .iter()
                .copied()
                .filter(|a| queried.insert(*a))
                .take(10)
                .collect();
            if batch.is_empty() {
                break;
            }
            let mut set = tokio::task::JoinSet::new();
            for (i, addr) in batch.into_iter().enumerate() {
                let tx = format!("a{r}{i:x}").into_bytes();
                set.spawn(async move {
                    let res = dht_get_peers_bound(net_handle, addr, local_id, info_hash, &tx).await;
                    (addr, res)
                });
            }
            let now = Instant::now();
            while let Some(j) = set.join_next().await {
                match j {
                    Ok((_, Ok(resp))) => {
                        if resp.token.is_some() {
                            tokens += 1;
                        }
                        values += resp.values.len();
                        for n in resp.nodes {
                            table.upsert(n, now);
                        }
                    }
                    Ok((_, Err(e))) => last_err = e,
                    Err(_) => {}
                }
            }
            if values > 0 {
                break;
            }
            frontier = table
                .closest_nodes(&target_id, 20)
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
        (queried.len(), table.len(), values, tokens, t0.elapsed().as_millis(), note)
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
}
