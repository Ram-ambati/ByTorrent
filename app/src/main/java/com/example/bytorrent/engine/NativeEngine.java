package com.example.bytorrent.engine;

/**
 * Thin Java bridge to ByTorrent's compiled Rust + Tokio engine (libbytorrent_android.so).
 */
public class NativeEngine {

    static {
        System.loadLibrary("bytorrent_android");
    }

    // Legacy M3/M4 checks (kept for reference).
    public static native String describeNetworks(long wifiHandle, long cellHandle);
    public static native String probeNetworks(long wifiHandle, long cellHandle);

    /**
     * Starts a live SHA-1 verified multi-network download over Wi-Fi and Cellular.
     *
     * @param mode               0=WifiOnly, 1=CellularOnly, 2=WifiPreferred, 3=Combined
     * @param cellularQuotaBytes <= 0 for unlimited, or hard stop byte limit
     * @return "OK" on launch or "ERR: ..." on failure
     */
    public static native String startMultiDownload(
            byte[] torrentBytes,
            String trackerUrl,
            int pieceCount,
            String outDir,
            long wifiHandle,
            long cellHandle,
            int mode,
            long cellularQuotaBytes
    );

    /** Signals the active Rust Tokio session to stop and flush its checkpoint. */
    public static native void stopMultiDownload();

    /** Pushes live NetworkHandle changes from ConnectivityManager into Rust (live failover!). */
    public static native void updateNetworks(long wifiHandle, long cellHandle);

    /** Returns a compact JSON snapshot of engine-measured speeds, shares, RTT, and piece events. */
    public static native String getDownloadSnapshot();

    /**
     * Runs a live on-device M8 probe over bound Wi-Fi & Cellular handles:
     * Magnet parsing, BEP-15 UDP tracker, BEP-5 multi-hop DHT, BEP-10/9 metadata SHA-1, and BEP-11 PEX.
     */
    public static native String probeM8(String magnetUri, long wifiHandle, long cellHandle);
}
