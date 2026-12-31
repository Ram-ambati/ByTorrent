package com.example.bytorrent.engine;

/**
 * Thin Java bridge to our compiled Rust library (libbytorrent_android.so).
 */
public class NativeEngine {

    // Using this instead of a manual libLoader() method guarantees we can never forget
    // to load the .so file and crash with UnsatisfiedLinkError.
    static {
        System.loadLibrary("bytorrent_android");
    }

    // Must match the exact Rust function name in engine/bytorrent-android/src/lib.rs:
    public static native String describeNetworks(long wifiHandle, long cellHandle);
}
