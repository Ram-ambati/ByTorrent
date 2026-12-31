// Android NDK multinetwork adapter (only compiled when targeting Android).
#[cfg(target_os = "android")]
pub mod android;

// Pull in helper types from the `jni` crate (listed in Cargo.toml).
// - JNIEnv: toolbox for creating Java objects (like Strings) from Rust.
// - JClass: represents the Java class calling us (NativeEngine.class).
// - jlong / jstring: Rust types that match Java's `long` and `String` exactly.
use jni::objects::JClass;
use jni::sys::{jlong, jstring};
use jni::JNIEnv;

// `#[no_mangle]` tells the Rust compiler: "Keep this EXACT function name!"
// Normally Rust scrambles function names during compilation, which would stop
// Android from finding it.
//
// `pub extern "system"` makes this function visible outside Rust using the
// calling convention Java JNI expects.
//
// Exact naming rule:
//   Java_<package_with_underscores>_<ClassName>_<methodName>
// Matches Java class: com.example.bytorrent.engine.NativeEngine
// Matches Java method: public static native String describeNetworks(long, long)
#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_describeNetworks(
    env: JNIEnv,
    _class: JClass,      // Leading `_` tells Rust: "Yes, we intentionally don't use this."
    wifi_handle: jlong,  // 64-bit network ID from Android's Network.getNetworkHandle()
    cell_handle: jlong,
) -> jstring {           // `-> jstring` means this function returns a Java String.
    let message = format!(
        "Hello from Rust!\nWi-Fi handle={}\nCellular handle={}",
        wifi_handle, cell_handle
    );

    to_java_string(&env, message)
}

/// M4 Steps 4 & 5: Runs simultaneous Wi-Fi + Cellular TCP probes inside Rust (Tokio)
/// using Android NDK `android_getaddrinfofornetwork` + `android_setsocknetwork`,
/// PLUS checks whether a raw IPv4 literal (like a BitTorrent peer from a tracker)
/// can connect over Cellular on IPv6-only NAT64 carriers!
///
/// IMPORTANT: Java MUST call this from a background thread because `block_on`
/// waits for the network probes to finish.
#[no_mangle]
pub extern "system" fn Java_com_example_bytorrent_engine_NativeEngine_probeNetworks(
    env: JNIEnv,
    _class: JClass,
    wifi_handle: jlong,
    cell_handle: jlong,
) -> jstring {
    #[cfg(target_os = "android")]
    let message = run_android_probes(wifi_handle, cell_handle);

    #[cfg(not(target_os = "android"))]
    let message = format!(
        "probeNetworks only runs on Android (wifi={}, cell={})",
        wifi_handle, cell_handle
    );

    to_java_string(&env, message)
}

/// Helper to convert a Rust `String` into a Java `jstring` safely without panicking across FFI.
fn to_java_string(env: &JNIEnv, message: String) -> jstring {
    match env.new_string(message) {
        Ok(java_string) => java_string.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[cfg(target_os = "android")]
fn run_android_probes(wifi_handle: jlong, cell_handle: jlong) -> String {
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    use bytorrent_core::network::transport::{probe_public_ip, NetworkId, NetworkTransport};
    use tokio::runtime::{Builder, Runtime};
    use tokio::time::timeout;

    use crate::android::AndroidTransport;

    // Reuse ONE Tokio runtime across calls instead of creating/destroying worker threads
    // every time the user taps the button.
    static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();
    let rt = match RUNTIME.get_or_init(|| {
        Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
    }) {
        Ok(rt) => rt,
        Err(err) => return format!("Rust Tokio runtime error: {err}"),
    };

    let wifi_net = NetworkId(wifi_handle.max(0) as u64);
    let cell_net = NetworkId(cell_handle.max(0) as u64);
    let transport = AndroidTransport;

    // Run all 3 checks CONCURRENTLY inside Tokio using `tokio::join!`:
    //   1. Wi-Fi hostname probe (api.ipify.org:80)
    //   2. Cellular hostname probe (api.ipify.org:80)
    //   3. Cellular RAW IPv4 literal check (104.26.13.205:80) for NAT64!
    let (wifi_res, cell_res, nat64_line) = rt.block_on(async {
        let wifi_fut = probe_public_ip(&transport, wifi_net, "api.ipify.org", 80);
        let cell_fut = probe_public_ip(&transport, cell_net, "api.ipify.org", 80);
        let nat64_fut = async {
            let start = Instant::now();
            let raw_ipv4 = "104.26.13.205";
            let addrs = match timeout(Duration::from_secs(5), transport.resolve(cell_net, raw_ipv4, 80)).await {
                Ok(Ok(list)) => list,
                Ok(Err(e)) => return format!("resolve ERR: {e}"),
                Err(_) => return "resolve TIMEOUT".to_string(),
            };
            let Some(&addr) = addrs.first() else {
                return "resolve returned 0 addresses".to_string();
            };
            match timeout(Duration::from_secs(5), transport.connect_tcp(cell_net, addr)).await {
                Ok(Ok(_stream)) => format!("addr={addr}, tcp=OK ({} ms)", start.elapsed().as_millis()),
                Ok(Err(e)) => format!("addr={addr}, tcp=ERR ({e})"),
                Err(_) => format!("addr={addr}, tcp=TIMEOUT"),
            }
        };

        tokio::join!(wifi_fut, cell_fut, nat64_fut)
    });

    let wifi_line = match wifi_res {
        Ok(r) => format!("{} ({} ms, dns={})", r.public_ip, r.elapsed_ms, r.dns_addr),
        Err(e) => format!("ERR: {e}"),
    };
    let cell_line = match cell_res {
        Ok(r) => format!("{} ({} ms, dns={})", r.public_ip, r.elapsed_ms, r.dns_addr),
        Err(e) => format!("ERR: {e}"),
    };

    format!(
        "Rust (Tokio + NDK)\nWi-Fi: {wifi_line}\nCellular: {cell_line}\nCell raw IPv4 (NAT64): {nat64_line}"
    )
}
