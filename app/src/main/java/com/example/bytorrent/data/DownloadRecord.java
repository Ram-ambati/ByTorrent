package com.example.bytorrent.data;

import androidx.annotation.NonNull;
import androidx.room.ColumnInfo;
import androidx.room.Entity;
import androidx.room.PrimaryKey;

/**
 * Persisted metadata & progress record for one torrent download in SQLite (Room v2).
 */
@Entity(tableName = "downloads")
public class DownloadRecord {

    public static final String STATUS_READY = "READY";
    public static final String STATUS_RESOLVING = "RESOLVING_METADATA";
    public static final String STATUS_DOWNLOADING = "DOWNLOADING";
    public static final String STATUS_PAUSED = "PAUSED";
    public static final String STATUS_STOPPED = "STOPPED";
    public static final String STATUS_INTERRUPTED = "INTERRUPTED";
    public static final String STATUS_COMPLETED = "COMPLETED";
    public static final String STATUS_ERROR = "ERROR";

    @PrimaryKey
    @NonNull
    @ColumnInfo(name = "info_hash")
    public String infoHash = "";

    @NonNull
    public String name = "";

    @NonNull
    @ColumnInfo(name = "source_uri")
    public String sourceUri = "";

    @NonNull
    @ColumnInfo(name = "tracker_url")
    public String trackerUrl = "";

    @NonNull
    @ColumnInfo(name = "out_dir")
    public String outDir = "";

    @NonNull
    @ColumnInfo(name = "resume_path")
    public String resumePath = "";

    @NonNull
    public String status = STATUS_READY;

    @ColumnInfo(name = "verified_pieces")
    public int verifiedPieces;

    @ColumnInfo(name = "target_pieces")
    public int targetPieces;

    @ColumnInfo(name = "bytes_downloaded")
    public long bytesDownloaded;

    @ColumnInfo(name = "target_bytes")
    public long targetBytes;

    @ColumnInfo(name = "wifi_bytes")
    public long wifiBytes;

    @ColumnInfo(name = "cell_bytes")
    public long cellBytes;

    @ColumnInfo(name = "speed_bps")
    public long speedBps;

    @ColumnInfo(name = "peers_count")
    public int peersCount;

    @ColumnInfo(name = "trackers_count")
    public int trackersCount;

    @ColumnInfo(name = "dht_nodes")
    public int dhtNodes;

    @NonNull
    @ColumnInfo(name = "stream_url")
    public String streamUrl = "";

    @NonNull
    @ColumnInfo(name = "piece_map")
    public String pieceMap = "";

    @NonNull
    @ColumnInfo(name = "files_json")
    public String filesJson = "[]";

    public int mode;

    @ColumnInfo(name = "cellular_quota_bytes")
    public long cellularQuotaBytes;

    @ColumnInfo(name = "updated_at_ms")
    public long updatedAtMs;

    @NonNull
    @ColumnInfo(name = "error_message")
    public String errorMessage = "";
}
