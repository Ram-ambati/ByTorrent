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
     * Starts or resumes a full real torrent or magnet:? session on Tokio.
     *
     * @param key                  Session identifier (info-hash hex or magnet hash)
     * @param magnetUri            Full magnet:? URI (empty if providing torrentBytes)
     * @param torrentBytes         Raw .torrent bytes (null/empty if resolving magnet or using cached metadata.torrent)
     * @param outDir               Dedicated per-torrent directory holding metadata.torrent, session.resume, and data
     * @param mode                 0=WifiOnly, 1=CellularOnly, 2=WifiPreferred, 3=Combined
     * @param cellularQuotaBytes   <= 0 for unlimited
     * @param cellularSpeedCapKbps <= 0 for unlimited
     * @param maxDownKbps          <= 0 for unlimited global download cap
     * @param enableDht            Enable BEP-5 DHT peer discovery
     * @param enablePex            Enable BEP-11 Peer Exchange
     * @param enableStreaming      Enable M6 loopback 127.0.0.1 HTTP Range streaming
     * @param batterySaver         Skip cellular boost when Wi-Fi is available
     * @param pieceLimit           <= 0 downloads ALL pieces; > 0 caps pieces (e.g., 16 for 4 MB quick demo)
     * @return "OK" or "ERR: ..."
     */
    public static native String startRealSession(
            String key,
            String magnetUri,
            byte[] torrentBytes,
            String outDir,
            long wifiHandle,
            long cellHandle,
            int mode,
            long cellularQuotaBytes,
            int cellularSpeedCapKbps,
            int maxDownKbps,
            boolean enableDht,
            boolean enablePex,
            boolean enableStreaming,
            boolean batterySaver,
            int pieceLimit
    );

    /** Pauses one active session by key and saves atomic session.resume checkpoint. */
    public static native void pauseSession(String key);

    /** Stops and removes one session immediately without writing session.resume, deleting its dir. */
    public static native void removeSession(String key);

    /** Pauses all active Tokio sessions safely (used by Pause All and ForegroundService onTimeout). */
    public static native void stopAllSessions();

    /** Updates Mode, quotas, speed caps, and Battery Saver live across all active sessions. */
    public static native void updatePolicy(
            int mode,
            long cellularQuotaBytes,
            int cellularSpeedCapKbps,
            int maxDownKbps,
            boolean batterySaver
    );

    /** Starts/retargets the M6 127.0.0.1 HTTP Range stream on fileIndex at byteOffset and returns the URL. */
    public static native String seekStream(String key, int fileIndex, long byteOffset);

    /** Legacy M7/M9 wrapper delegating to startRealSession. */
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

    /** Legacy alias for stopAllSessions(). */
    public static native void stopMultiDownload();

    /** Pushes live NetworkHandle changes from ConnectivityManager into Rust (live failover!). */
    public static native void updateNetworks(long wifiHandle, long cellHandle);

    /** Returns compact JSON snapshot for the primary/latest session. */
    public static native String getDownloadSnapshot();

    /** Returns JSON wrapper {"sessions":[...]} containing all loaded sessions. */
    public static native String getAllSnapshotsJson();

    /** Runs M8 bound UDP/DHT/BEP-9/BEP-11 diagnostic probe. */
    public static native String probeM8(String magnetUri, long wifiHandle, long cellHandle);
}
