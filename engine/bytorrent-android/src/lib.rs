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
    // `format!` builds a Rust String (like String.format in Java).
    let message = format!(
        "Hello from Rust!\nWi-Fi handle={}\nCellular handle={}",
        wifi_handle, cell_handle
    );

    // Convert the Rust String into a Java String and hand ownership back to Android.
    // We use `match` instead of panicking because panicking across JNI can crash the app.
    match env.new_string(message) {
        Ok(java_string) => java_string.into_raw(),
        Err(_) => std::ptr::null_mut(), // Returns Java `null` if string creation fails.
    }
}
