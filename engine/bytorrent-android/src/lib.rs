// Android JNI bridge for ByTorrent's Rust + Tokio multi-network engine.
//
// Exports:
//   - startRealSession(...)       : Starts/resumes ANY real `magnet:?` URI or `.torrent` file (full or limited pieces)
//   - pauseSession(key)           : Pauses a specific torrent session (saving `session.resume`)
//   - removeSession(key)          : Stops/removes a torrent session without writing `session.resume` and removes its dir
//   - stopAllSessions()           : Cleanly pauses all active sessions (safe for Android 15+ `onTimeout`)
//   - updateNetworks(w, c)        : Pushes live Wi-Fi / Cellular NetworkHandle changes across all sessions
//   - updatePolicy(...)           : Applies Mode, quotas, speed caps, Battery Saver live to running sessions
//   - seekStream(key, idx, off)   : Starts/retargets M6 `127.0.0.1` loopback HTTP Range stream & prioritizes pieces
//   - getAllSnapshotsJson()       : Returns aggregate + per-session JSON telemetry
//   - getDownloadSnapshot()       : Returns primary/latest session JSON (backwards-compatible)
//   - startMultiDownload(...)     : Legacy `.torrent` wrapper delegating to `startRealSession`
//   - stopMultiDownload()         : Legacy alias for `stopAllSessions`
//   - probeM8(...)                : M8 multi-network bound UDP/DHT/BEP-9/BEP-11 probe

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "android")]
mod discovery;

use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jint, jlong, jstring};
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
    to_java_string(
        &env,
        format!("probeNetworks legacy endpoint (wifi={wifi_handle}, cell={cell_handle})"),
    )
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_startRealSession(
    mut env: JNIEnv,
    _class: JClass,
    key: JString,
    magnet_uri: JString,
    torrent_bytes: JByteArray,
    out_dir: JString,
    wifi_handle: jlong,
    cell_handle: jlong,
    mode: jint,
    cellular_quota_bytes: jlong,
    cellular_speed_cap_kbps: jint,
    max_down_kbps: jint,
    enable_dht: jboolean,
    enable_pex: jboolean,
    enable_streaming: jboolean,
    battery_saver: jboolean,
    piece_limit: jint,
) -> jstring {
    #[cfg(target_os = "android")]
    {
        let key_s: String = match read_bounded_string(&mut env, &key, MAX_KEY_OR_PATH_LEN) {
            Ok(s) if !s.trim().is_empty() => s,
            Ok(_) => return to_java_string(&env, "ERR: empty session key".to_string()),
            Err(e) => return to_java_string(&env, format!("ERR: bad session key: {e}")),
        };
        let magnet_s: String = if magnet_uri.is_null() {
            String::new()
        } else {
            read_bounded_string(&mut env, &magnet_uri, MAX_MAGNET_LEN).unwrap_or_default()
        };
        let raw_bytes: Vec<u8> = if torrent_bytes.is_null() {
            Vec::new()
        } else {
            match read_bounded_bytes(&mut env, &torrent_bytes, MAX_TORRENT_BYTES) {
                Ok(b) => b,
                Err(e) => return to_java_string(&env, format!("ERR: {e}")),
            }
        };
        let dir_s: String = match read_bounded_string(&mut env, &out_dir, MAX_KEY_OR_PATH_LEN) {
            Ok(s) if !s.trim().is_empty() => s,
            Ok(_) => return to_java_string(&env, "ERR: empty output dir".to_string()),
            Err(e) => return to_java_string(&env, format!("ERR: bad output dir: {e}")),
        };

        let opts = session::SessionOptions {
            key: key_s,
            magnet_uri: magnet_s,
            torrent_bytes: raw_bytes,
            out_dir: dir_s,
            wifi_handle: wifi_handle.max(0) as u64,
            cell_handle: cell_handle.max(0) as u64,
            mode,
            cellular_quota_bytes,
            cellular_speed_cap_kbps: cellular_speed_cap_kbps.max(0) as u64,
            max_down_kbps: max_down_kbps.max(0) as u64,
            enable_dht: enable_dht != 0,
            enable_pex: enable_pex != 0,
            enable_streaming: enable_streaming != 0,
            battery_saver: battery_saver != 0,
            piece_limit: if piece_limit <= 0 {
                None
            } else {
                Some(piece_limit as usize)
            },
        };

        match session::start(opts) {
            Ok(()) => to_java_string(&env, "OK".to_string()),
            Err(err) => to_java_string(&env, format!("ERR: {err}")),
        }
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = (
            &mut env,
            key,
            magnet_uri,
            torrent_bytes,
            out_dir,
            wifi_handle,
            cell_handle,
            mode,
            cellular_quota_bytes,
            cellular_speed_cap_kbps,
            max_down_kbps,
            enable_dht,
            enable_pex,
            enable_streaming,
            battery_saver,
            piece_limit,
        );
        to_java_string(&env, "ERR: Android only".to_string())
    }
}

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
        let raw_bytes = match read_bounded_bytes(&mut env, &torrent_bytes, MAX_TORRENT_BYTES) {
            Ok(b) => b,
            Err(e) => return to_java_string(&env, format!("ERR: bad torrent bytes: {e}")),
        };
        let _tracker: String = if tracker_url.is_null() {
            String::new()
        } else {
            read_bounded_string(&mut env, &tracker_url, MAX_KEY_OR_PATH_LEN).unwrap_or_default()
        };
        let dir: String = match read_bounded_string(&mut env, &out_dir, MAX_KEY_OR_PATH_LEN) {
            Ok(s) if !s.trim().is_empty() => s,
            Ok(_) => return to_java_string(&env, "ERR: empty output dir".to_string()),
            Err(e) => return to_java_string(&env, format!("ERR: bad output dir: {e}")),
        };

        let key = bytorrent_core::torrent::metadata::metainfo::TorrentMetadata::from_bytes(&raw_bytes)
            .map(|m| m.info_hash.to_hex())
            .unwrap_or_else(|_| "primary".to_string());

        let opts = session::SessionOptions {
            key,
            magnet_uri: String::new(),
            torrent_bytes: raw_bytes,
            out_dir: dir,
            wifi_handle: wifi_handle.max(0) as u64,
            cell_handle: cell_handle.max(0) as u64,
            mode,
            cellular_quota_bytes,
            cellular_speed_cap_kbps: 0,
            max_down_kbps: 0,
            enable_dht: true,
            enable_pex: true,
            enable_streaming: true,
            battery_saver: false,
            piece_limit: if piece_count <= 0 {
                None
            } else {
                Some(piece_count as usize)
            },
        };
        match session::start(opts) {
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
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_pauseSession(
    mut env: JNIEnv,
    _class: JClass,
    key: JString,
) {
    #[cfg(target_os = "android")]
    if let Ok(s) = env.get_string(&key) {
        let k: String = s.into();
        session::pause(&k);
    }
    #[cfg(not(target_os = "android"))]
    let _ = (&mut env, key);
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_removeSession(
    mut env: JNIEnv,
    _class: JClass,
    key: JString,
) {
    #[cfg(target_os = "android")]
    if let Ok(s) = env.get_string(&key) {
        let k: String = s.into();
        session::remove(&k);
    }
    #[cfg(not(target_os = "android"))]
    let _ = (&mut env, key);
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_stopMultiDownload(
    _env: JNIEnv,
    _class: JClass,
) {
    #[cfg(target_os = "android")]
    session::stop_all();
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_stopAllSessions(
    _env: JNIEnv,
    _class: JClass,
) {
    #[cfg(target_os = "android")]
    session::stop_all();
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
    #[cfg(not(target_os = "android"))]
    let _ = (wifi_handle, cell_handle);
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_updatePolicy(
    _env: JNIEnv,
    _class: JClass,
    mode: jint,
    cellular_quota_bytes: jlong,
    cellular_speed_cap_kbps: jint,
    max_down_kbps: jint,
    battery_saver: jboolean,
) {
    #[cfg(target_os = "android")]
    session::update_policy(
        mode,
        cellular_quota_bytes,
        cellular_speed_cap_kbps.max(0) as u64,
        max_down_kbps.max(0) as u64,
        battery_saver != 0,
    );
    #[cfg(not(target_os = "android"))]
    let _ = (
        mode,
        cellular_quota_bytes,
        cellular_speed_cap_kbps,
        max_down_kbps,
        battery_saver,
    );
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_seekStream(
    mut env: JNIEnv,
    _class: JClass,
    key: JString,
    file_index: jint,
    byte_offset: jlong,
) -> jstring {
    #[cfg(target_os = "android")]
    {
        let key_s: String = match env.get_string(&key) {
            Ok(s) => s.into(),
            Err(_) => return to_java_string(&env, String::new()),
        };
        let url = session::seek_stream(&key_s, file_index.max(0) as usize, byte_offset.max(0) as u64);
        to_java_string(&env, url)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (&mut env, key, file_index, byte_offset);
        to_java_string(&env, String::new())
    }
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_getDownloadSnapshot(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    #[cfg(target_os = "android")]
    let json = session::primary_snapshot_json();
    #[cfg(not(target_os = "android"))]
    let json = r#"{"running":false,"done":false,"status":"Idle"}"#.to_string();
    to_java_string(&env, json)
}

#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_getAllSnapshotsJson(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    #[cfg(target_os = "android")]
    let json = session::all_snapshots_json();
    #[cfg(not(target_os = "android"))]
    let json = r#"{"combinedMbps":0.0,"sessions":[]}"#.to_string();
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

#[cfg(target_os = "android")]
const MAX_TORRENT_BYTES: usize = 24 * 1024 * 1024;
#[cfg(target_os = "android")]
const MAX_MAGNET_LEN: usize = 64 * 1024;
#[cfg(target_os = "android")]
const MAX_KEY_OR_PATH_LEN: usize = 4 * 1024;

#[cfg(target_os = "android")]
fn read_bounded_bytes(env: &mut JNIEnv, arr: &JByteArray, max_len: usize) -> Result<Vec<u8>, String> {
    if arr.is_null() {
        return Err("null byte array".to_string());
    }
    let len = env
        .get_array_length(arr)
        .map_err(|e| {
            let _ = env.exception_clear();
            format!("failed reading array length: {e}")
        })?;
    if len < 0 || (len as usize) > max_len {
        return Err(format!("byte array length {len} exceeds limit {max_len}"));
    }
    if len == 0 {
        return Ok(Vec::new());
    }
    env.convert_byte_array(arr).map_err(|e| {
        let _ = env.exception_clear();
        format!("failed copying byte array: {e}")
    })
}

#[cfg(target_os = "android")]
fn read_bounded_string(env: &mut JNIEnv, s: &JString, max_len: usize) -> Result<String, String> {
    if s.is_null() {
        return Err("null string".to_string());
    }
    let out: String = env
        .get_string(s)
        .map_err(|e| {
            let _ = env.exception_clear();
            format!("invalid string: {e}")
        })?
        .into();
    if out.len() > max_len {
        return Err(format!("string length {} exceeds limit {max_len}", out.len()));
    }
    Ok(out)
}

fn to_java_string(env: &JNIEnv, message: String) -> jstring {
    match env.new_string(message) {
        Ok(java_string) => java_string.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[cfg(target_os = "android")]
mod session {
    use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
    use std::ffi::CString;
    use std::io;
    use std::net::SocketAddr;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use bytorrent_core::network::policies::rules::{NetworkMode, NetworkPolicy, PolicyDecision};
    use bytorrent_core::network::scheduler::adaptive::AdaptiveScheduler;
    use bytorrent_core::network::transport::{BoxFuture, NetworkId, NetworkKind, NetworkTransport};
    use bytorrent_core::torrent::metadata::magnet::MagnetLink;
    use bytorrent_core::torrent::metadata::metainfo::TorrentMetadata;
    use bytorrent_core::torrent::pieces::tracker::{Bitfield, BlockSpec};
    use bytorrent_core::torrent::protocol::extended::{
        ExtendedHandshake, PexMessage, EXT_HANDSHAKE_ID, LOCAL_UT_PEX_ID,
    };
    use bytorrent_core::torrent::protocol::wire::{
        perform_handshake, read_message, write_message, Handshake, PeerMessage,
    };
    use bytorrent_core::torrent::resume::checkpoint::ResumeCheckpoint;
    use bytorrent_core::torrent::scheduler::policy::{PiecePriority, PieceScheduler};
    use bytorrent_core::torrent::storage::disk::DiskStorage;
    use bytorrent_core::torrent::storage::stream_server::{StreamServer, StreamSource};
    use bytorrent_core::torrent::trackers::http::{AnnounceRequest, TrackerEvent};
    use bytorrent_core::torrent::verification::verify_piece;
    use tokio::runtime::{Builder, Runtime};
    use tokio::time::timeout;

    use crate::android::AndroidTransport;
    use crate::discovery;

    const WIFI_ID: NetworkId = NetworkId(1);
    const CELL_ID: NetworkId = NetworkId(2);
    const MAX_EVENTS: usize = 10;

    static STREAM_SEQ: AtomicU64 = AtomicU64::new(1);

    pub struct SessionOptions {
        pub key: String,
        pub magnet_uri: String,
        pub torrent_bytes: Vec<u8>,
        pub out_dir: String,
        pub wifi_handle: u64,
        pub cell_handle: u64,
        pub mode: i32,
        pub cellular_quota_bytes: i64,
        pub cellular_speed_cap_kbps: u64,
        pub max_down_kbps: u64,
        pub enable_dht: bool,
        pub enable_pex: bool,
        pub enable_streaming: bool,
        pub battery_saver: bool,
        pub piece_limit: Option<usize>,
    }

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

        fn active_vec(&self) -> Vec<u64> {
            let mut v = Vec::new();
            if self.wifi != 0 {
                v.push(self.wifi);
            }
            if self.cell != 0 {
                v.push(self.cell);
            }
            v
        }
    }

    struct DynamicAndroidTransport {
        handles: Arc<Mutex<HandleMap>>,
        inner: AndroidTransport,
    }

    impl DynamicAndroidTransport {
        fn resolve_handle(&self, id: NetworkId) -> NetworkId {
            NetworkId(self.handles.lock().map(|g| g.get(id)).unwrap_or(0))
        }
    }

    impl NetworkTransport for DynamicAndroidTransport {
        fn resolve<'a>(
            &'a self,
            network: NetworkId,
            host: &'a str,
            port: u16,
        ) -> BoxFuture<'a, io::Result<Vec<SocketAddr>>> {
            self.inner.resolve(self.resolve_handle(network), host, port)
        }

        fn connect_tcp<'a>(
            &'a self,
            network: NetworkId,
            addr: SocketAddr,
        ) -> BoxFuture<'a, io::Result<tokio::net::TcpStream>> {
            self.inner.connect_tcp(self.resolve_handle(network), addr)
        }
    }

    struct AndroidStreamSource {
        live: Arc<tokio::sync::Mutex<LiveState>>,
        file_index: usize,
        file_offset: u64,
        file_length: u64,
        content_type: String,
        cancel: Arc<AtomicBool>,
    }

    impl StreamSource for AndroidStreamSource {
        fn file_size(&self) -> u64 {
            self.file_length
        }

        fn content_type(&self) -> &str {
            &self.content_type
        }

        fn read_chunk<'a>(&'a self, offset: u64, length: u64) -> BoxFuture<'a, io::Result<Vec<u8>>> {
            Box::pin(async move {
                if offset >= self.file_length {
                    return Ok(Vec::new());
                }
                let req_len = length.min(self.file_length - offset);
                if req_len == 0 {
                    return Ok(Vec::new());
                }
                let torrent_start = self.file_offset.saturating_add(offset);
                let mut boosted = false;

                for _ in 0..240 {
                    if self.cancel.load(Ordering::SeqCst) {
                        return Err(io::Error::new(io::ErrorKind::BrokenPipe, "session paused"));
                    }
                    {
                        let mut st = self.live.lock().await;
                        if st.pieces.is_range_verified(torrent_start, req_len) {
                            if let Some(disk) = st.disk.as_mut() {
                                return disk.read_file_range(self.file_index, offset, req_len);
                            }
                            return Err(io::Error::new(
                                io::ErrorKind::BrokenPipe,
                                "disk storage unavailable",
                            ));
                        }
                        if !st.running && !st.done {
                            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "session paused"));
                        }
                        if !boosted {
                            st.pieces.seek_to_byte(
                                self.file_offset,
                                self.file_length,
                                offset,
                                10,
                            );
                            boosted = true;
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(120)).await;
                }
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "timed out waiting for piece SHA-1 verification",
                ))
            })
        }
    }

    struct LiveState {
        key: String,
        running: bool,
        done: bool,
        status: String,
        error: String,
        torrent_name: String,
        info_hash: String,
        target_pieces: usize,
        verified_pieces: usize,
        verified_bytes: u64,
        total_target_bytes: u64,
        max_down_bps: u64,
        enable_dht: bool,
        enable_pex: bool,
        dht_nodes: usize,
        trackers_count: usize,
        started_at: Option<Instant>,
        finished_elapsed_ms: Option<u128>,
        meta: Option<Arc<TorrentMetadata>>,
        pieces: PieceScheduler,
        adaptive: AdaptiveScheduler,
        disk: Option<DiskStorage>,
        stream_server: Option<StreamServer>,
        stream_url: String,
        stream_file_index: Option<usize>,
        peer_labels: HashMap<u64, String>,
        piece_contribs: HashMap<usize, BTreeMap<u64, usize>>,
        recent_events: VecDeque<String>,
        handles: Arc<Mutex<HandleMap>>,
        last_snapshot_json: String,
    }

    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(
            prio: libc::c_int,
            tag: *const libc::c_char,
            text: *const libc::c_char,
        ) -> libc::c_int;
    }

    fn android_log(msg: &str) {
        if let (Ok(tag), Ok(text)) = (CString::new("ByTorrentRust"), CString::new(msg)) {
            unsafe {
                __android_log_write(4, tag.as_ptr(), text.as_ptr());
            }
        }
    }

    impl LiveState {
        fn push_event(&mut self, msg: String) {
            let short = &self.key[..self.key.len().min(8)];
            android_log(&format!("[{short}] {msg}"));
            if self.recent_events.len() >= MAX_EVENTS {
                self.recent_events.pop_front();
            }
            self.recent_events.push_back(msg);
        }
    }

    struct SessionEntry {
        live: Arc<tokio::sync::Mutex<LiveState>>,
        cancel: Arc<AtomicBool>,
        deleted: Arc<AtomicBool>,
        last_json: Arc<Mutex<String>>,
    }

    fn remove_out_dir_if_unregistered(key: &str, out_path: &PathBuf) {
        let registered = sessions_store()
            .lock()
            .map(|g| g.contains_key(key))
            .unwrap_or(false);
        if !registered {
            let _ = std::fs::remove_dir_all(out_path);
        }
    }

    static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();
    static SESSIONS: OnceLock<Mutex<HashMap<String, SessionEntry>>> = OnceLock::new();
    static PRIMARY_KEY: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    static GLOBAL_HANDLES: OnceLock<Mutex<HandleMap>> = OnceLock::new();

    fn sessions_store() -> &'static Mutex<HashMap<String, SessionEntry>> {
        SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn primary_key_store() -> &'static Mutex<Option<String>> {
        PRIMARY_KEY.get_or_init(|| Mutex::new(None))
    }

    fn global_handles_store() -> &'static Mutex<HandleMap> {
        GLOBAL_HANDLES.get_or_init(|| Mutex::new(HandleMap::default()))
    }

    fn get_runtime() -> Result<&'static Runtime, String> {
        match RUNTIME.get_or_init(|| {
            Builder::new_multi_thread()
                .worker_threads(4)
                .enable_all()
                .build()
                .map_err(|e| e.to_string())
        }) {
            Ok(rt) => Ok(rt),
            Err(e) => Err(e.clone()),
        }
    }

    fn build_policy(
        mode_int: i32,
        cellular_quota_bytes: i64,
        cellular_speed_cap_kbps: u64,
        battery_saver: bool,
    ) -> NetworkPolicy {
        let mode = match mode_int {
            0 => NetworkMode::WifiOnly,
            1 => NetworkMode::CellularOnly,
            2 => NetworkMode::WifiPreferred,
            _ => NetworkMode::Combined,
        };
        NetworkPolicy {
            mode,
            cellular_quota_bytes: (cellular_quota_bytes > 0).then_some(cellular_quota_bytes as u64),
            cellular_speed_cap_bps: (cellular_speed_cap_kbps > 0)
                .then_some(cellular_speed_cap_kbps.saturating_mul(125)), // kbps -> B/s
            battery_saver,
            ..Default::default()
        }
    }

    pub fn pause(key: &str) {
        if let Ok(guard) = sessions_store().lock() {
            if let Some(entry) = guard.get(key) {
                entry.cancel.store(true, Ordering::SeqCst);
                if let Ok(mut out) = entry.last_json.lock() {
                    if out.contains("\"running\":true") {
                        *out = out
                            .replace("\"status\":\"RESOLVING_METADATA\"", "\"status\":\"PAUSING\"")
                            .replace("\"status\":\"DOWNLOADING\"", "\"status\":\"PAUSING\"")
                            .replace("\"status\":\"CONNECTING\"", "\"status\":\"PAUSING\"")
                            .replace("\"running\":true", "\"running\":false");
                    }
                }
            }
        }
    }

    pub fn remove(key: &str) {
        if let Ok(mut guard) = sessions_store().lock() {
            if let Some(entry) = guard.remove(key) {
                entry.cancel.store(true, Ordering::SeqCst);
                entry.deleted.store(true, Ordering::SeqCst);
            }
        }
        if let Ok(mut pk) = primary_key_store().lock() {
            if pk.as_deref() == Some(key) {
                *pk = None;
            }
        }
    }

    pub fn stop_all() {
        if let Ok(guard) = sessions_store().lock() {
            for entry in guard.values() {
                entry.cancel.store(true, Ordering::SeqCst);
                if let Ok(mut out) = entry.last_json.lock() {
                    if out.contains("\"running\":true") {
                        *out = out
                            .replace("\"status\":\"RESOLVING_METADATA\"", "\"status\":\"PAUSING\"")
                            .replace("\"status\":\"DOWNLOADING\"", "\"status\":\"PAUSING\"")
                            .replace("\"status\":\"CONNECTING\"", "\"status\":\"PAUSING\"")
                            .replace("\"running\":true", "\"running\":false");
                    }
                }
            }
        }
    }

    pub fn update_networks(wifi_handle: u64, cell_handle: u64) {
        if let Ok(mut g) = global_handles_store().lock() {
            g.wifi = wifi_handle;
            g.cell = cell_handle;
        }
        let entries: Vec<Arc<tokio::sync::Mutex<LiveState>>> = sessions_store()
            .lock()
            .map(|g| g.values().map(|e| Arc::clone(&e.live)).collect())
            .unwrap_or_default();
        let Ok(rt) = get_runtime() else {
            return;
        };
        for arc in entries {
            let last_json = sessions_store()
                .lock()
                .ok()
                .and_then(|g| g.values().find(|e| Arc::ptr_eq(&e.live, &arc)).map(|e| Arc::clone(&e.last_json)));
            rt.spawn(async move {
                {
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
                }
                if let Some(lj) = last_json {
                    refresh_json(&arc, &lj).await;
                }
            });
        }
    }

    pub fn update_policy(
        mode_int: i32,
        cellular_quota_bytes: i64,
        cellular_speed_cap_kbps: u64,
        max_down_kbps: u64,
        battery_saver: bool,
    ) {
        let new_policy = build_policy(
            mode_int,
            cellular_quota_bytes,
            cellular_speed_cap_kbps,
            battery_saver,
        );
        let items: Vec<(Arc<tokio::sync::Mutex<LiveState>>, Arc<Mutex<String>>)> = sessions_store()
            .lock()
            .map(|g| {
                g.values()
                    .map(|e| (Arc::clone(&e.live), Arc::clone(&e.last_json)))
                    .collect()
            })
            .unwrap_or_default();
        let Ok(rt) = get_runtime() else {
            return;
        };
        for (arc, lj) in items {
            let pol = new_policy.clone();
            rt.spawn(async move {
                {
                    let mut st = arc.lock().await;
                    st.adaptive.policy = pol;
                    st.max_down_bps = max_down_kbps.saturating_mul(125);
                    st.push_event("Policy updated live".to_string());
                }
                refresh_json(&arc, &lj).await;
            });
        }
    }

    pub fn seek_stream(key: &str, file_index: usize, byte_offset: u64) -> String {
        let entry = sessions_store()
            .lock()
            .ok()
            .and_then(|g| g.get(key).map(|e| (Arc::clone(&e.live), Arc::clone(&e.cancel), Arc::clone(&e.last_json))));
        let Some((live, cancel, last_json)) = entry else {
            return String::new();
        };
        let Ok(rt) = get_runtime() else {
            return String::new();
        };
        rt.block_on(async move {
            let url = ensure_stream_server(&live, &cancel, file_index, byte_offset)
                .await
                .unwrap_or_default();
            refresh_json(&live, &last_json).await;
            url
        })
    }

    pub fn start(opts: SessionOptions) -> Result<(), String> {
        pause(&opts.key);
        if let Ok(mut g) = global_handles_store().lock() {
            g.wifi = opts.wifi_handle;
            g.cell = opts.cell_handle;
        }
        if let Ok(mut pk) = primary_key_store().lock() {
            *pk = Some(opts.key.clone());
        }

        let magnet_opt = if !opts.magnet_uri.trim().is_empty() {
            Some(
                MagnetLink::parse(opts.magnet_uri.trim())
                    .map_err(|e| format!("invalid magnet URI: {e}"))?,
            )
        } else {
            None
        };

        let out_path = PathBuf::from(&opts.out_dir);
        let cached_torrent_path = out_path.join("metadata.torrent");

        let preloaded_raw: Option<Vec<u8>> = if !opts.torrent_bytes.is_empty() {
            Some(opts.torrent_bytes.clone())
        } else if cached_torrent_path.exists() {
            std::fs::read(&cached_torrent_path).ok()
        } else {
            None
        };

        let preloaded_meta: Option<TorrentMetadata> = match preloaded_raw.as_deref() {
            Some(bytes) => Some(TorrentMetadata::from_bytes(bytes).map_err(|e| format!("bad torrent metadata: {e}"))?),
            None => {
                if magnet_opt.is_none() {
                    return Err("Provide either torrentBytes or a magnet:? URI".to_string());
                }
                None
            }
        };

        let initial_name = preloaded_meta
            .as_ref()
            .map(|m| m.name.clone())
            .or_else(|| magnet_opt.as_ref().and_then(|m| m.display_name.clone()))
            .unwrap_or_else(|| opts.key.clone());
        let initial_hash = preloaded_meta
            .as_ref()
            .map(|m| m.info_hash.to_hex())
            .or_else(|| magnet_opt.as_ref().map(|m| m.info_hash.to_hex()))
            .unwrap_or_else(|| opts.key.clone());

        let policy = build_policy(
            opts.mode,
            opts.cellular_quota_bytes,
            opts.cellular_speed_cap_kbps,
            opts.battery_saver,
        );
        let mut adaptive = AdaptiveScheduler::new(policy);
        adaptive.register_network(WIFI_ID, NetworkKind::Wifi, false);
        adaptive.register_network(CELL_ID, NetworkKind::Cellular, true);
        if opts.wifi_handle == 0 {
            adaptive.metrics.mark_lost(WIFI_ID);
        }
        if opts.cell_handle == 0 {
            adaptive.metrics.mark_lost(CELL_ID);
        }

        let handles = Arc::new(Mutex::new(HandleMap {
            wifi: opts.wifi_handle,
            cell: opts.cell_handle,
        }));
        let cancel = Arc::new(AtomicBool::new(false));
        let deleted = Arc::new(AtomicBool::new(false));
        let last_json = Arc::new(Mutex::new(String::new()));

        let mut events = VecDeque::new();
        events.push_back(if preloaded_meta.is_some() {
            format!("Initializing {initial_name}...")
        } else {
            format!("Resolving magnet metadata for {initial_name}...")
        });

        let live = Arc::new(tokio::sync::Mutex::new(LiveState {
            key: opts.key.clone(),
            running: true,
            done: false,
            status: if preloaded_meta.is_some() {
                "CONNECTING".to_string()
            } else {
                "RESOLVING_METADATA".to_string()
            },
            error: String::new(),
            torrent_name: initial_name,
            info_hash: initial_hash,
            target_pieces: 0,
            verified_pieces: 0,
            verified_bytes: 0,
            total_target_bytes: 0,
            max_down_bps: opts.max_down_kbps.saturating_mul(125),
            enable_dht: opts.enable_dht,
            enable_pex: opts.enable_pex,
            dht_nodes: 0,
            trackers_count: magnet_opt.as_ref().map(|m| m.trackers.len()).unwrap_or(0),
            started_at: Some(Instant::now()),
            finished_elapsed_ms: None,
            meta: None,
            pieces: PieceScheduler::new(1, 16384, 16384),
            adaptive,
            disk: None,
            stream_server: None,
            stream_url: String::new(),
            stream_file_index: None,
            peer_labels: HashMap::new(),
            piece_contribs: HashMap::new(),
            recent_events: events,
            handles: Arc::clone(&handles),
            last_snapshot_json: String::new(),
        }));

        if let Ok(mut guard) = sessions_store().lock() {
            guard.insert(
                opts.key.clone(),
                SessionEntry {
                    live: Arc::clone(&live),
                    cancel: Arc::clone(&cancel),
                    deleted: Arc::clone(&deleted),
                    last_json: Arc::clone(&last_json),
                },
            );
        }

        let rt = get_runtime()?;
        let last_json_bg = Arc::clone(&last_json);
        let session_key_bg = opts.key.clone();
        let deleted_bg = Arc::clone(&deleted);

        rt.spawn(async move {
            refresh_json(&live, &last_json_bg).await;

            // Step A: Resolve metadata if starting from a raw magnet URI.
            let mut seed_peers: Vec<SocketAddr> = Vec::new();
            let meta = match preloaded_meta {
                Some(m) => {
                    if deleted_bg.load(Ordering::SeqCst) {
                        remove_out_dir_if_unregistered(&session_key_bg, &out_path);
                        return;
                    }
                    if !cached_torrent_path.exists() {
                        if let Some(raw) = preloaded_raw.as_deref() {
                            let _ = std::fs::create_dir_all(&out_path);
                            save_bytes_atomic(&cached_torrent_path, raw);
                        }
                    }
                    Arc::new(m)
                }
                None => {
                    let magnet = magnet_opt.as_ref().expect("checked above");
                    let handles_read = Arc::clone(&handles);
                    let live_cb = Arc::clone(&live);
                    let rt_cb = tokio::runtime::Handle::current();

                    let res = discovery::resolve_magnet_metadata(
                        magnet,
                        *b"-BT0010-android00001",
                        move || handles_read.lock().map(|g| g.active_vec()).unwrap_or_default(),
                        opts.enable_dht,
                        opts.enable_pex,
                        move |msg| {
                            let l = Arc::clone(&live_cb);
                            rt_cb.spawn(async move {
                                let mut st = l.lock().await;
                                st.push_event(msg);
                            });
                        },
                        Arc::clone(&cancel),
                    )
                    .await;

                    match res {
                        Ok((raw_torrent, m, peers, dht_n)) => {
                            if deleted_bg.load(Ordering::SeqCst) {
                                remove_out_dir_if_unregistered(&session_key_bg, &out_path);
                                return;
                            }
                            let _ = std::fs::create_dir_all(&out_path);
                            save_bytes_atomic(&out_path.join("metadata.torrent"), &raw_torrent);
                            seed_peers = peers;
                            let mut st = live.lock().await;
                            st.dht_nodes = dht_n;
                            st.torrent_name = m.name.clone();
                            st.push_event(format!(
                                "Metadata verified: {} ({} files, {} pcs)",
                                m.name,
                                m.files.len(),
                                m.piece_count()
                            ));
                            Arc::new(m)
                        }
                        Err(e) => {
                            if deleted_bg.load(Ordering::SeqCst) {
                                remove_out_dir_if_unregistered(&session_key_bg, &out_path);
                                return;
                            }
                            let mut st = live.lock().await;
                            st.running = false;
                            if cancel.load(Ordering::SeqCst) {
                                st.status = "PAUSED".to_string();
                                st.push_event("Paused during metadata lookup".to_string());
                            } else {
                                st.status = "ERROR".to_string();
                                st.error = e.clone();
                                st.push_event(format!("Metadata failed: {e}"));
                            }
                            drop(st);
                            refresh_json(&live, &last_json_bg).await;
                            return;
                        }
                    }
                }
            };

            if deleted_bg.load(Ordering::SeqCst) {
                remove_out_dir_if_unregistered(&session_key_bg, &out_path);
                return;
            }

            // Step B: Open disk storage, load session.resume, and configure scheduler.
            let target_pieces = opts
                .piece_limit
                .map(|l| l.min(meta.piece_count()).max(1))
                .unwrap_or_else(|| meta.piece_count().max(1));
            let total_target_bytes: u64 = (0..target_pieces)
                .filter_map(|i| meta.piece_size(i))
                .sum();

            let disk = match DiskStorage::open(&out_path, &meta) {
                Ok(d) => d,
                Err(e) => {
                    let msg = format!("storage open failed: {e}");
                    let mut st = live.lock().await;
                    st.running = false;
                    st.status = "ERROR".to_string();
                    st.error = msg.clone();
                    st.push_event(msg);
                    drop(st);
                    refresh_json(&live, &last_json_bg).await;
                    return;
                }
            };

            let mut trackers = discovery::collect_meta_trackers(&meta);
            if let Some(m) = &magnet_opt {
                for tr in &m.trackers {
                    if !trackers.iter().any(|x| x == tr) {
                        trackers.push(tr.clone());
                    }
                }
            }

            let mut initial_verified = 0usize;
            let mut initial_verified_bytes = 0u64;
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

            let resume_file = out_path.join("session.resume");
            if let Ok(cp) = ResumeCheckpoint::load(&resume_file, &meta.info_hash, meta.piece_count()) {
                for i in 0..target_pieces {
                    if cp.completed.has(i) {
                        pieces.mark_piece_verified(i);
                        initial_verified += 1;
                        initial_verified_bytes =
                            initial_verified_bytes.saturating_add(meta.piece_size(i).unwrap_or(0));
                    }
                }
            }

            // Pick auto-streamable file if enabled and media exists.
            let stream_candidate = if opts.enable_streaming {
                meta.files
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| {
                        f.path
                            .last()
                            .is_some_and(|name| is_playable_media_name(name))
                    })
                    .max_by_key(|(_, f)| f.length)
                    .map(|(i, _)| i)
            } else {
                None
            };

            {
                let mut st = live.lock().await;
                st.torrent_name = meta.name.clone();
                st.info_hash = meta.info_hash.to_hex();
                st.target_pieces = target_pieces;
                st.verified_pieces = initial_verified;
                st.verified_bytes = initial_verified_bytes;
                st.total_target_bytes = total_target_bytes;
                st.trackers_count = trackers.len();
                st.meta = Some(Arc::clone(&meta));
                st.pieces = pieces;
                st.disk = Some(disk);

                if let Ok(cp) =
                    ResumeCheckpoint::load(&resume_file, &meta.info_hash, meta.piece_count())
                {
                    if let Some(&wb) = cp.bytes_by_network.get(&WIFI_ID.0) {
                        if let Some(m) = st.adaptive.metrics.get_mut(WIFI_ID) {
                            m.total_bytes_down = wb;
                        }
                    }
                    if let Some(&cb) = cp.bytes_by_network.get(&CELL_ID.0) {
                        if let Some(m) = st.adaptive.metrics.get_mut(CELL_ID) {
                            m.total_bytes_down = cb;
                        }
                    }
                    if initial_verified > 0 {
                        st.push_event(format!(
                            "Resumed {initial_verified}/{target_pieces} verified pieces"
                        ));
                    }
                }

                if initial_verified >= target_pieces {
                    st.running = false;
                    st.done = true;
                    st.status = "COMPLETE".to_string();
                    st.finished_elapsed_ms = Some(0);
                    st.push_event(format!("Already complete ({target_pieces}/{target_pieces})"));
                } else {
                    st.status = "DOWNLOADING".to_string();
                }
            }

            if let Some(file_idx) = stream_candidate {
                let _ = ensure_stream_server(&live, &cancel, file_idx, 0).await;
            }
            refresh_json(&live, &last_json_bg).await;

            if initial_verified >= target_pieces {
                return;
            }

            // Shared peer queue seeded from magnet resolution + streamed live by trackers/DHT/PEX.
            let shared_peers = Arc::new(Mutex::new(seed_peers));
            let transport: Arc<dyn NetworkTransport> = Arc::new(DynamicAndroidTransport {
                handles: Arc::clone(&handles),
                inner: AndroidTransport,
            });
            let trackers_arc = Arc::new(trackers);

            // Background non-blocking tracker + DHT harvester (streams peers every ~20s without blocking workers).
            let harvester_live = Arc::clone(&live);
            let harvester_meta = Arc::clone(&meta);
            let harvester_trackers = Arc::clone(&trackers_arc);
            let harvester_peers = Arc::clone(&shared_peers);
            let harvester_cancel = Arc::clone(&cancel);
            let harvester = tokio::spawn(async move {
                run_peer_harvester(
                    harvester_live,
                    harvester_meta,
                    harvester_trackers,
                    harvester_peers,
                    harvester_cancel,
                )
                .await;
            });

            // Concurrent peer download slots per network (scans up to 360 peers / ~2.5s on Wi-Fi, 240 on Cellular!).
            let mut workers = tokio::task::JoinSet::new();
            for (net_id, label, slots) in [(WIFI_ID, "Wi-Fi", 3usize), (CELL_ID, "Cellular", 2usize)]
            {
                let tried = Arc::new(Mutex::new(HashSet::<SocketAddr>::new()));
                for _slot in 0..slots {
                    let transport = Arc::clone(&transport);
                    let live = Arc::clone(&live);
                    let meta = Arc::clone(&meta);
                    let peers_c = Arc::clone(&shared_peers);
                    let tried_c = Arc::clone(&tried);
                    let cancel = Arc::clone(&cancel);

                    workers.spawn(async move {
                        run_network_worker(
                            net_id,
                            label,
                            transport,
                            live,
                            meta,
                            peers_c,
                            tried_c,
                            target_pieces,
                            cancel,
                        )
                        .await;
                    });
                }
            }

            let updater_live = Arc::clone(&live);
            let updater_json = Arc::clone(&last_json_bg);
            let updater_cancel = Arc::clone(&cancel);
            let updater = tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    refresh_json(&updater_live, &updater_json).await;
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
            harvester.abort();
            let _ = updater.await;

            // Final disk flush & atomic `session.resume` save (or full cleanup if deleted!).
            if deleted_bg.load(Ordering::SeqCst) {
                {
                    let mut st = live.lock().await;
                    st.running = false;
                    st.stream_server = None;
                    st.stream_url.clear();
                    st.disk = None;
                }
                remove_out_dir_if_unregistered(&session_key_bg, &out_path);
                let short = &session_key_bg[..session_key_bg.len().min(8)];
                android_log(&format!("[{short}] Session removed & files deleted"));
                return;
            }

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
                    "PAUSED".to_string()
                };

                let now = Instant::now();
                let mut net_bytes = BTreeMap::new();
                let mut total_wire = 0u64;
                for snap in st.adaptive.metrics.snapshots(now) {
                    net_bytes.insert(snap.id.0, snap.total_bytes_down);
                    total_wire = total_wire.saturating_add(snap.total_bytes_down);
                }
                let cp = ResumeCheckpoint {
                    info_hash: meta.info_hash,
                    completed: st.pieces.completed().clone(),
                    bytes_downloaded: total_wire,
                    bytes_uploaded: 0,
                    bytes_by_network: net_bytes,
                };
                let _ = cp.save_atomic(&out_path.join("session.resume"));

                if st.done {
                    let msg = format!(
                        "Completed {}/{} pieces in {:.1}s",
                        st.verified_pieces,
                        st.target_pieces,
                        elapsed as f64 / 1000.0
                    );
                    st.push_event(msg);
                } else {
                    let msg = format!(
                        "Paused ({}/{} pieces saved)",
                        st.verified_pieces, st.target_pieces
                    );
                    st.push_event(msg);
                }
            }
            refresh_json(&live, &last_json_bg).await;
        });

        Ok(())
    }

    async fn ensure_stream_server(
        live: &Arc<tokio::sync::Mutex<LiveState>>,
        cancel: &Arc<AtomicBool>,
        file_index: usize,
        byte_offset: u64,
    ) -> Result<String, String> {
        let mut st = live.lock().await;
        let meta = st.meta.clone().ok_or("metadata not ready yet")?;
        let file = meta
            .files
            .get(file_index)
            .ok_or("file index out of range")?
            .clone();

        st.pieces
            .enable_stream_mode(file.offset, file.length, byte_offset, 10);

        if st.stream_file_index == Some(file_index) && !st.stream_url.is_empty() {
            return Ok(st.stream_url.clone());
        }

        let name = file.path.last().map(String::as_str).unwrap_or("media");
        let content_type = mime_for_filename(name).to_string();
        let src = Arc::new(AndroidStreamSource {
            live: Arc::clone(live),
            file_index,
            file_offset: file.offset,
            file_length: file.length,
            content_type,
            cancel: Arc::clone(cancel),
        });
        drop(st);

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = STREAM_SEQ.fetch_add(1, Ordering::Relaxed);
        let token = format!("bt_{nanos:x}_{seq}");
        let server = StreamServer::start(src, token)
            .await
            .map_err(|e| format!("stream server start failed: {e}"))?;
        let url = server.url().to_string();

        let mut st = live.lock().await;
        st.stream_server = Some(server);
        st.stream_url = url.clone();
        st.stream_file_index = Some(file_index);
        st.push_event(format!("Stream ready: {name}"));
        Ok(url)
    }

    async fn run_peer_harvester(
        live: Arc<tokio::sync::Mutex<LiveState>>,
        meta: Arc<TorrentMetadata>,
        trackers: Arc<Vec<String>>,
        shared_peers: Arc<Mutex<Vec<SocketAddr>>>,
        cancel: Arc<AtomicBool>,
    ) {
        let mut round = 0usize;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return;
            }
            let (wifi_h, cell_h, enable_dht, done, want_wifi, want_cell) = {
                let st = live.lock().await;
                let done = st.verified_pieces >= st.target_pieces;
                let (wh, ch) = st
                    .handles
                    .lock()
                    .map(|g| (g.wifi, g.cell))
                    .unwrap_or((0, 0));
                let has_unmetered = st.adaptive.metrics.has_available_unmetered();
                let used = st.adaptive.metrics.total_metered_bytes();
                let w_ok = st
                    .adaptive
                    .policy
                    .evaluate_download(NetworkKind::Wifi, wh != 0, false, has_unmetered, used)
                    .is_allowed();
                let c_ok = st
                    .adaptive
                    .policy
                    .evaluate_download(NetworkKind::Cellular, ch != 0, true, has_unmetered, used)
                    .is_allowed();
                (wh, ch, st.enable_dht, done, w_ok, c_ok)
            };
            if done {
                return;
            }

            let mut set = tokio::task::JoinSet::new();
            for (handle, pid, allowed) in [
                (wifi_h, *b"-BT0010-wifi00000001", want_wifi),
                (cell_h, *b"-BT0010-cell00000002", want_cell),
            ] {
                if handle == 0 || !allowed {
                    continue;
                }
                let tr = Arc::clone(&trackers);
                let sp = Arc::clone(&shared_peers);
                let lv = Arc::clone(&live);
                let c_flag = Arc::clone(&cancel);
                let ih = meta.info_hash;
                let total_len = meta.total_length;
                let dht_rounds = if round == 0 { 2 } else { 1 };
                set.spawn(async move {
                    let req = AnnounceRequest {
                        info_hash: ih,
                        peer_id: pid,
                        port: 6881,
                        uploaded: 0,
                        downloaded: 0,
                        left: total_len,
                        compact: true,
                        event: Some(TrackerEvent::Started),
                    };
                    let sp_cb = Arc::clone(&sp);
                    let dht_n = discovery::harvest_peers_streaming(
                        handle,
                        &tr,
                        &req,
                        enable_dht,
                        dht_rounds,
                        &c_flag,
                        move |batch| {
                            if let Ok(mut pool) = sp_cb.lock() {
                                for p in batch {
                                    if !pool.contains(&p) {
                                        pool.push(p);
                                    }
                                }
                            }
                        },
                    )
                    .await;
                    if dht_n > 0 {
                        let mut st = lv.lock().await;
                        st.dht_nodes = st.dht_nodes.max(dht_n);
                    }
                });
            }

            while set.join_next().await.is_some() {
                if cancel.load(Ordering::SeqCst) {
                    set.abort_all();
                    return;
                }
            }
            {
                let count = shared_peers.lock().map(|g| g.len()).unwrap_or(0);
                let mut st = live.lock().await;
                if round == 0 || count > 0 {
                    st.push_event(format!("Tracker/DHT pool: {count} peers"));
                }
            }
            round += 1;
            for _ in 0..40 {
                if cancel.load(Ordering::SeqCst) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_network_worker(
        net_id: NetworkId,
        label: &'static str,
        transport: Arc<dyn NetworkTransport>,
        live: Arc<tokio::sync::Mutex<LiveState>>,
        meta: Arc<TorrentMetadata>,
        shared_peers: Arc<Mutex<Vec<SocketAddr>>>,
        tried_peers: Arc<Mutex<HashSet<SocketAddr>>>,
        target_pieces: usize,
        cancel: Arc<AtomicBool>,
    ) {
        let peer_id = if net_id == WIFI_ID {
            *b"-BT0010-wifi00000001"
        } else {
            *b"-BT0010-cell00000002"
        };
        let kind = if net_id == WIFI_ID {
            NetworkKind::Wifi
        } else {
            NetworkKind::Cellular
        };
        let metered = net_id == CELL_ID;

        loop {
            if cancel.load(Ordering::SeqCst) {
                return;
            }

            let (handle, allowed, finished, enable_pex) = {
                let st = live.lock().await;
                if st.verified_pieces >= st.target_pieces {
                    return;
                }
                let h = st.handles.lock().map(|hm| hm.get(net_id)).unwrap_or(0);
                let has_unmetered = st.adaptive.metrics.has_available_unmetered();
                let used = st.adaptive.metrics.total_metered_bytes();
                let decision =
                    st.adaptive
                        .policy
                        .evaluate_download(kind, h != 0, metered, has_unmetered, used);
                (
                    h,
                    decision.is_allowed(),
                    st.verified_pieces >= st.target_pieces,
                    st.enable_pex,
                )
            };

            if finished {
                return;
            }
            if handle == 0 || !allowed {
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            }

            // Atomically claim up to 120 untried peers so sibling slots race disjoint chunks concurrently!
            let (batch, remaining_untried) = {
                let pool = shared_peers.lock().map(|g| g.clone()).unwrap_or_default();
                let mut tried = tried_peers.lock().unwrap();
                let mut picked = Vec::with_capacity(120);
                let mut rem = 0usize;
                for p in &pool {
                    if !tried.contains(p) {
                        if picked.len() < 120 {
                            tried.insert(*p);
                            picked.push(*p);
                        } else {
                            rem += 1;
                        }
                    }
                }
                if picked.is_empty() && !pool.is_empty() && tried.len() >= pool.len() {
                    tried.clear();
                }
                (picked, rem)
            };

            if batch.is_empty() {
                tokio::time::sleep(Duration::from_millis(450)).await;
                continue;
            }

            let completed_snap = {
                let st = live.lock().await;
                st.pieces.completed().clone()
            };

            let mut candidates = tokio::task::JoinSet::new();
            let info_hash = meta.info_hash;
            let piece_count = meta.piece_count();

            for peer in batch {
                let t = Arc::clone(&transport);
                let comp = completed_snap.clone();
                let peers_ref = Arc::clone(&shared_peers);
                candidates.spawn(async move {
                    let mut s = timeout(Duration::from_millis(2500), t.connect_tcp(net_id, peer))
                        .await
                        .ok()?
                        .ok()?;
                    let hs = Handshake::with_extensions(info_hash, peer_id, true);
                    let rhs = timeout(Duration::from_secs(3), perform_handshake(&mut s, &hs))
                        .await
                        .ok()?
                        .ok()?;
                    if enable_pex && rhs.supports_extensions() {
                        let ext = ExtendedHandshake::local(None, None);
                        let _ = write_message(
                            &mut s,
                            &PeerMessage::Extended {
                                ext_id: EXT_HANDSHAKE_ID,
                                payload: ext.encode(),
                            },
                        )
                        .await;
                    }
                    write_message(&mut s, &PeerMessage::Interested).await.ok()?;

                    let mut bf = Bitfield::empty(piece_count);
                    let mut unchoked = false;
                    let hs_deadline = Instant::now() + Duration::from_secs(5);
                    while Instant::now() < hs_deadline {
                        let msg = timeout(Duration::from_secs(3), read_message(&mut s))
                            .await
                            .ok()?
                            .ok()?;
                        match msg {
                            PeerMessage::Bitfield(bits) => {
                                if let Ok(parsed) = Bitfield::from_wire_bytes(&bits, piece_count) {
                                    bf = parsed;
                                }
                            }
                            PeerMessage::Have { piece_index } => bf.set(piece_index as usize, true),
                            PeerMessage::HaveAll => {
                                for i in 0..piece_count {
                                    bf.set(i, true);
                                }
                            }
                            PeerMessage::HaveNone => bf = Bitfield::empty(piece_count),
                            PeerMessage::Extended { ext_id, payload }
                                if enable_pex && ext_id == LOCAL_UT_PEX_ID =>
                            {
                                if let Ok(pex) = PexMessage::decode(&payload) {
                                    if let Ok(mut pool) = peers_ref.lock() {
                                        for p in pex.added {
                                            if !pool.contains(&p) {
                                                pool.push(p);
                                            }
                                        }
                                    }
                                }
                            }
                            PeerMessage::Unchoke => {
                                unchoked = true;
                                break;
                            }
                            _ => {}
                        }
                    }

                    let has_needed = (0..target_pieces).any(|i| !comp.has(i) && bf.has(i));
                    if unchoked && has_needed {
                        Some((peer, s, bf))
                    } else {
                        None
                    }
                });
            }

            let mut chosen = None;
            while let Some(res) = candidates.join_next().await {
                if cancel.load(Ordering::SeqCst) {
                    candidates.abort_all();
                    return;
                }
                if let Ok(Some(found)) = res {
                    chosen = Some(found);
                    candidates.abort_all();
                    break;
                }
            }

            let Some((peer_addr, mut stream, mut peer_bf)) = chosen else {
                if remaining_untried == 0 {
                    tokio::time::sleep(Duration::from_millis(600)).await;
                }
                continue;
            };

            {
                let mut st = live.lock().await;
                st.status = "DOWNLOADING".to_string();
                st.adaptive.register_network(net_id, kind, metered);
                let count = if let Some(m) = st.adaptive.metrics.get_mut(net_id) {
                    m.active_peers = m.active_peers.saturating_add(1);
                    m.active_peers
                } else {
                    1
                };
                st.peer_labels.insert(
                    net_id.0,
                    if count > 1 {
                        format!("{peer_addr} (+{})", count - 1)
                    } else {
                        peer_addr.to_string()
                    },
                );
                st.pieces.add_peer_bitfield(&peer_bf);
                st.push_event(format!("{label} peer -> {peer_addr} (active={count})"));
            }

            let mut last_piece_at = Instant::now();
            let mut stop_worker = false;
            let mut peer_inflight: Vec<BlockSpec> = Vec::new();

            loop {
                if cancel.load(Ordering::SeqCst) {
                    stop_worker = true;
                    break;
                }

                // Enforce optional global download speed cap smoothly.
                let over_global_cap = {
                    let mut st = live.lock().await;
                    if st.max_down_bps > 0 {
                        let now = Instant::now();
                        let total_bps: u64 = st
                            .adaptive
                            .metrics
                            .snapshots(now)
                            .iter()
                            .map(|s| s.download_bps)
                            .sum();
                        total_bps >= st.max_down_bps
                    } else {
                        false
                    }
                };
                if over_global_cap {
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    continue;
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
                    break;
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
                        write_failed = true;
                        break;
                    }
                    peer_inflight.push(block);
                }
                if write_failed {
                    let mut st = live.lock().await;
                    st.push_event(format!("{label} peer write err — rotating"));
                    break;
                }

                match timeout(Duration::from_millis(1200), read_message(&mut stream)).await {
                    Ok(Ok(PeerMessage::Piece { index, begin, block })) => {
                        last_piece_at = Instant::now();
                        let piece_idx = index as usize;
                        peer_inflight.retain(|b| !(b.piece_index == piece_idx && b.begin == begin));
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
                            if verify_piece(&full, &meta.piece_hashes[piece_idx]) {
                                if let Some(disk) = st.disk.as_mut() {
                                    let _ = disk.write_piece(piece_idx, &full);
                                }
                                st.pieces.mark_piece_verified(piece_idx);
                                st.verified_pieces += 1;
                                st.verified_bytes = st
                                    .verified_bytes
                                    .saturating_add(meta.piece_size(piece_idx).unwrap_or(0));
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
                                if st.target_pieces <= 32 || st.verified_pieces % 8 == 1 {
                                    st.push_event(format!(
                                        "SHA-1 OK #{piece_idx} (W:{wifi_blk} + C:{cell_blk})"
                                    ));
                                }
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
                    Ok(Ok(PeerMessage::Have { piece_index })) => {
                        let idx = piece_index as usize;
                        peer_bf.set(idx, true);
                        let mut st = live.lock().await;
                        st.pieces.record_peer_have(idx);
                    }
                    Ok(Ok(PeerMessage::HaveAll)) => {
                        for idx in 0..meta.piece_count() {
                            peer_bf.set(idx, true);
                        }
                    }
                    Ok(Ok(PeerMessage::RejectRequest { index, begin, length })) => {
                        let spec = BlockSpec {
                            piece_index: index as usize,
                            begin,
                            length,
                        };
                        peer_inflight.retain(|b| b != &spec);
                        let mut st = live.lock().await;
                        let LiveState { adaptive, pieces, .. } = &mut *st;
                        adaptive.release_blocks(&[spec], pieces);
                    }
                    Ok(Ok(PeerMessage::Choke)) => {
                        let mut st = live.lock().await;
                        st.push_event(format!("{label} choked by {peer_addr} — rotating"));
                        break;
                    }
                    Ok(Ok(PeerMessage::Extended { ext_id, payload }))
                        if enable_pex && ext_id == LOCAL_UT_PEX_ID =>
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
                            let mut st = live.lock().await;
                            st.push_event(format!("{label} peer idle >10s — rotating"));
                            break;
                        }
                    }
                    Ok(Err(e)) => {
                        let mut st = live.lock().await;
                        st.push_event(format!("{label} conn closed ({e})"));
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

            {
                let mut st = live.lock().await;
                let still_up = st.handles.lock().map(|hm| hm.get(net_id) != 0).unwrap_or(false);
                st.pieces.remove_peer_bitfield(&peer_bf);
                let remaining_peers = if let Some(m) = st.adaptive.metrics.get_mut(net_id) {
                    m.active_peers = m.active_peers.saturating_sub(1);
                    m.active_peers
                } else {
                    0
                };
                if remaining_peers == 0 {
                    st.peer_labels.remove(&net_id.0);
                }
                let released = {
                    let LiveState { adaptive, pieces, .. } = &mut *st;
                    if !still_up {
                        adaptive.on_network_lost(net_id, pieces)
                    } else {
                        adaptive.release_blocks(&peer_inflight, pieces)
                    }
                };
                if released > 0 {
                    st.push_event(format!("{label} freed {released} in-flight blocks"));
                }
            }

            if stop_worker {
                return;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    async fn refresh_json(
        live: &Arc<tokio::sync::Mutex<LiveState>>,
        last_json: &Arc<Mutex<String>>,
    ) {
        let mut st = live.lock().await;
        let now = Instant::now();
        let elapsed_ms = st
            .finished_elapsed_ms
            .unwrap_or_else(|| st.started_at.map(|s| s.elapsed().as_millis()).unwrap_or(0));

        let reports = st.adaptive.report(now);
        let wire_bytes: u64 = reports.iter().map(|r| r.snapshot.total_bytes_down).sum();
        let live_down_bps: u64 = reports.iter().map(|r| r.snapshot.download_bps).sum();
        let combined_mbps = (live_down_bps as f64 * 8.0) / 1_000_000.0;

        let format_net = |target: NetworkId| -> String {
            let peer = st.peer_labels.get(&target.0).cloned().unwrap_or_default();
            if let Some(r) = reports.iter().find(|r| r.snapshot.id == target) {
                let s = &r.snapshot;
                let share = if wire_bytes > 0 {
                    (s.total_bytes_down as f64 / wire_bytes as f64) * 100.0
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
                    r#"{{"available":{},"bytes":{},"sharePct":{:.1},"speedMbps":{:.2},"rttMs":{},"pipeline":{},"stability":{:.2},"decision":"{}","peer":"{}"}}"#,
                    s.available,
                    s.total_bytes_down,
                    share,
                    speed_mbps,
                    rtt_ms,
                    r.target_pipeline,
                    s.stability,
                    json_escape(dec),
                    json_escape(&peer)
                )
            } else {
                r#"{"available":false,"bytes":0,"sharePct":0.0,"speedMbps":0.0,"rttMs":0,"pipeline":0,"stability":0.0,"decision":"Unavailable","peer":""}"#
                    .to_string()
            }
        };

        let piece_map = build_piece_map(&st.pieces, st.target_pieces);
        let files_json = build_files_json(&st.meta, &st.pieces, &st.torrent_name);
        let peers_count: u32 = reports.iter().map(|r| r.snapshot.active_peers).sum();
        let recent_json = st
            .recent_events
            .iter()
            .rev()
            .map(|e| format!("\"{}\"", json_escape(e)))
            .collect::<Vec<_>>()
            .join(",");

        let json = format!(
            r#"{{"id":"{}","infoHash":"{}","running":{},"done":{},"status":"{}","error":"{}","torrent":"{}","verified":{},"target":{},"totalBytes":{},"targetBytes":{},"wireBytes":{},"combinedMbps":{:.2},"downloadBps":{},"elapsedMs":{},"streamUrl":"{}","streamFileIndex":{},"pieceMap":"{}","peersCount":{},"trackersCount":{},"dhtNodes":{},"files":[{}],"wifi":{},"cell":{},"recent":[{}]}}"#,
            json_escape(&st.key),
            json_escape(&st.info_hash),
            st.running,
            st.done,
            json_escape(&st.status),
            json_escape(&st.error),
            json_escape(&st.torrent_name),
            st.verified_pieces,
            st.target_pieces,
            st.verified_bytes,
            st.total_target_bytes,
            wire_bytes,
            combined_mbps,
            live_down_bps,
            elapsed_ms,
            json_escape(&st.stream_url),
            st.stream_file_index.map(|i| i as i64).unwrap_or(-1),
            piece_map,
            peers_count,
            st.trackers_count,
            st.dht_nodes,
            files_json,
            format_net(WIFI_ID),
            format_net(CELL_ID),
            recent_json
        );

        st.last_snapshot_json = json.clone();
        if let Ok(mut out) = last_json.lock() {
            *out = json;
        }
    }

    fn build_piece_map(pieces: &PieceScheduler, target_pieces: usize) -> String {
        if target_pieces == 0 {
            return String::new();
        }
        let buckets = target_pieces.min(120);
        let mut out = String::with_capacity(buckets);
        for b in 0..buckets {
            let start = (b * target_pieces) / buckets;
            let end = (((b + 1) * target_pieces) / buckets).max(start + 1).min(target_pieces);
            let mut all_done = true;
            let mut any_active = false;
            for idx in start..end {
                let done = pieces.completed().has(idx);
                if !done {
                    all_done = false;
                    if pieces.is_in_progress(idx) {
                        any_active = true;
                    }
                } else {
                    any_active = true;
                }
            }
            out.push(if all_done {
                '2'
            } else if any_active {
                '1'
            } else {
                '0'
            });
        }
        out
    }

    fn build_files_json(
        meta_opt: &Option<Arc<TorrentMetadata>>,
        pieces: &PieceScheduler,
        _torrent_name: &str,
    ) -> String {
        let Some(meta) = meta_opt else {
            return String::new();
        };
        let is_single = meta.files.len() == 1
            && meta.files[0].path.len() == 1
            && meta.files[0].path[0] == meta.name;

        meta.files
            .iter()
            .enumerate()
            .take(64)
            .map(|(idx, f)| {
                let name = f.path.last().map(String::as_str).unwrap_or("file");
                let rel_path = if is_single {
                    name.to_string()
                } else {
                    format!("{}/{}", meta.name, f.path.join("/"))
                };
                let (pct, verified_bytes) = file_progress(meta, pieces, f.offset, f.length);
                let streamable = is_playable_media_name(name);
                format!(
                    r#"{{"index":{},"name":"{}","relPath":"{}","size":{},"verifiedBytes":{},"progressPct":{:.1},"streamable":{}}}"#,
                    idx,
                    json_escape(name),
                    json_escape(&rel_path),
                    f.length,
                    verified_bytes,
                    pct,
                    streamable
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    fn file_progress(
        meta: &TorrentMetadata,
        pieces: &PieceScheduler,
        file_offset: u64,
        file_length: u64,
    ) -> (f64, u64) {
        if file_length == 0 || meta.piece_length == 0 {
            return (100.0, 0);
        }
        let first = (file_offset / meta.piece_length) as usize;
        let last = ((file_offset.saturating_add(file_length) - 1) / meta.piece_length) as usize;
        let total_pcs = (last - first + 1).max(1);
        let done_pcs = (first..=last).filter(|&i| pieces.completed().has(i)).count();
        let pct = (done_pcs as f64 / total_pcs as f64) * 100.0;
        let v_bytes = ((file_length as f64) * (pct / 100.0)).round() as u64;
        (pct, v_bytes.min(file_length))
    }

    fn is_playable_media_name(name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        [
            ".mp4", ".m4v", ".mkv", ".webm", ".mov", ".avi", ".ts",
            ".mp3", ".m4a", ".aac", ".flac", ".ogg", ".opus", ".wav",
        ]
        .iter()
        .any(|ext| lower.ends_with(ext))
    }

    fn mime_for_filename(name: &str) -> &'static str {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".mkv") {
            "video/x-matroska"
        } else if lower.ends_with(".webm") {
            "video/webm"
        } else if lower.ends_with(".mp3") {
            "audio/mpeg"
        } else if lower.ends_with(".flac") {
            "audio/flac"
        } else if lower.ends_with(".ogg") || lower.ends_with(".opus") {
            "audio/ogg"
        } else {
            "video/mp4"
        }
    }

    fn save_bytes_atomic(path: &Path, data: &[u8]) {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, data).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }

    pub fn primary_snapshot_json() -> String {
        let pk = primary_key_store().lock().ok().and_then(|g| g.clone());
        if let Some(key) = pk {
            if let Ok(guard) = sessions_store().lock() {
                if let Some(entry) = guard.get(&key) {
                    if let Ok(j) = entry.last_json.lock() {
                        if !j.is_empty() {
                            return j.clone();
                        }
                    }
                }
            }
        }
        r#"{"running":false,"done":false,"status":"READY","error":"","torrent":"","verified":0,"target":0,"totalBytes":0,"targetBytes":0,"combinedMbps":0.0,"elapsedMs":0,"streamUrl":"","pieceMap":"","files":[],"wifi":{"available":false,"bytes":0,"sharePct":0.0,"speedMbps":0.0,"rttMs":0,"pipeline":0,"stability":0.0,"decision":"Waiting","peer":""},"cell":{"available":false,"bytes":0,"sharePct":0.0,"speedMbps":0.0,"rttMs":0,"pipeline":0,"stability":0.0,"decision":"Waiting","peer":""},"recent":[]}"#.to_string()
    }

    pub fn all_snapshots_json() -> String {
        let items: Vec<String> = sessions_store()
            .lock()
            .map(|guard| {
                guard
                    .values()
                    .filter_map(|e| e.last_json.lock().ok().map(|s| s.clone()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        format!(r#"{{"sessions":[{}]}}"#, items.join(","))
    }

    fn json_escape(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for ch in s.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                '\r' => {}
                '\t' => out.push_str("\\t"),
                c if c.is_control() => {}
                c => out.push(c),
            }
        }
        out
    }
}

#[cfg(target_os = "android")]
mod m8_probe {
    use std::net::SocketAddr;
    use std::time::{Duration, Instant};

    use bytorrent_core::network::transport::{NetworkId, NetworkTransport};
    use bytorrent_core::torrent::discovery::dht::NodeId;
    use bytorrent_core::torrent::metadata::magnet::MagnetLink;
    use bytorrent_core::torrent::protocol::extended::{
        ExtendedHandshake, MetadataAssembler, MetadataMessage, PexMessage, EXT_HANDSHAKE_ID,
        LOCAL_UT_METADATA_ID, LOCAL_UT_PEX_ID,
    };
    use bytorrent_core::torrent::protocol::wire::{
        perform_handshake, read_message, write_message, Handshake, PeerMessage,
    };
    use bytorrent_core::torrent::trackers::http::{AnnounceRequest, TrackerEvent};
    use tokio::runtime::Builder;
    use tokio::time::timeout;

    use crate::android::AndroidTransport;
    use crate::discovery;

    pub fn run_probe(magnet_uri: String, wifi_handle: u64, cell_handle: u64) -> String {
        let magnet = match MagnetLink::parse(&magnet_uri) {
            Ok(m) => m,
            Err(e) => return format!("Magnet parse ERR: {e}"),
        };

        let rt = match Builder::new_multi_thread().worker_threads(2).enable_all().build() {
            Ok(r) => r,
            Err(e) => return format!("Tokio init ERR: {e}"),
        };

        rt.block_on(async move {
            let mut lines = Vec::new();
            lines.push(format!("InfoHash: {}", magnet.info_hash));
            lines.push(format!(
                "Handles: wifi={wifi_handle} · cell={cell_handle}"
            ));

            let peer_id = *b"-BT0008-android00001";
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

            let mut peers: Vec<(u64, SocketAddr)> = Vec::new();
            let udp_trackers: Vec<&str> = magnet
                .trackers
                .iter()
                .map(String::as_str)
                .filter(|u| u.starts_with("udp://"))
                .take(4)
                .collect();

            for udp_url in udp_trackers {
                for (label, handle) in [("Wi-Fi", wifi_handle), ("Cell", cell_handle)] {
                    if handle == 0 {
                        continue;
                    }
                    let t0 = Instant::now();
                    match discovery::udp_announce_bound(handle, udp_url, &req).await {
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

            let local_id = NodeId(*b"ByTorrentAndrDHT0001");
            for (label, handle, rounds) in [("Wi-Fi", wifi_handle, 3), ("Cell", cell_handle, 1)] {
                let res =
                    discovery::dht_probe_bound(handle, local_id, magnet.info_hash, rounds, None, None)
                        .await;
                lines.push(format!(
                    "[DHT {label}] {} ms · q={} nodes={} val={} tok={}{}",
                    res.elapsed_ms, res.queried, res.nodes, res.values, res.tokens, res.note
                ));
            }

            let transport = std::sync::Arc::new(AndroidTransport);
            let mut hs_ok = 0usize;
            let mut conn_ok = 0usize;
            let mut ext_ok = 0usize;
            let mut pex_msgs = 0usize;
            let mut pex_added = 0usize;
            let mut bep9_line: Option<String> = None;
            let mut last_tcp_err = String::new();

            let mut set = tokio::task::JoinSet::new();
            for (idx, (default_handle, peer_addr)) in peers.into_iter().take(60).enumerate() {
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
                        if dc { conn_ok += 1; }
                        if dh { hs_ok += 1; }
                        if de { ext_ok += 1; }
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
}
