package com.example.bytorrent.service;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.net.Network;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.util.Log;

import androidx.annotation.Nullable;
import androidx.core.app.NotificationCompat;

import com.example.bytorrent.R;
import com.example.bytorrent.data.AppSettings;
import com.example.bytorrent.data.DownloadRecord;
import com.example.bytorrent.data.DownloadRepository;
import com.example.bytorrent.data.MagnetUtil;
import com.example.bytorrent.engine.NativeEngine;
import com.example.bytorrent.network.NetworkMonitor;
import com.example.bytorrent.storage.StorageHelper;
import com.example.bytorrent.ui.MainActivity;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Locale;
import java.util.Map;
import java.util.Set;

/**
 * Foreground Service owning all active Rust + Tokio multi-network torrent/magnet sessions (M9/M10).
 */
public class DownloadService extends Service {

    private static final String TAG = "DownloadService";

    public static final String CHANNEL_ID = "bytorrent_downloads";
    public static final int NOTIFICATION_ID = 9001;

    public static final String ACTION_START = "com.example.bytorrent.action.START";
    public static final String ACTION_START_MAGNET = "com.example.bytorrent.action.START_MAGNET";
    public static final String ACTION_START_TORRENT_FILE = "com.example.bytorrent.action.START_TORRENT_FILE";
    public static final String ACTION_PAUSE_ONE = "com.example.bytorrent.action.PAUSE_ONE";
    public static final String ACTION_DELETE_ONE = "com.example.bytorrent.action.DELETE_ONE";
    public static final String ACTION_STOP = "com.example.bytorrent.action.STOP";
    public static final String ACTION_STATE_CHANGED = "com.example.bytorrent.action.STATE_CHANGED";
    public static final String EXTRA_STATUS = "status";

    private static volatile boolean active = false;

    public static boolean isActive() {
        return active;
    }

    public static final String EXTRA_ASSET_NAME = "asset_name";
    public static final String EXTRA_TORRENT_PATH = "torrent_path";
    public static final String EXTRA_MAGNET_URI = "magnet_uri";
    public static final String EXTRA_NAME = "torrent_name";
    public static final String EXTRA_TRACKER_URL = "tracker_url";
    public static final String EXTRA_PIECE_COUNT = "piece_count";
    public static final String EXTRA_OUT_DIR = "out_dir";
    public static final String EXTRA_MODE = "mode";
    public static final String EXTRA_QUOTA_BYTES = "quota_bytes";
    public static final String EXTRA_INFO_HASH = "info_hash";

    private static final long TICK_MS = 1000L;

    private final Handler handler = new Handler(Looper.getMainLooper());
    private NetworkMonitor networkMonitor;
    private DownloadRepository repository;
    private AppSettings settings;
    private PowerManager.WakeLock wakeLock;
    private final Map<String, DownloadRecord> activeRecords = new HashMap<>();
    private final Set<String> deletedKeys = Collections.synchronizedSet(new HashSet<>());
    private boolean monitoring = false;

    private final Runnable progressTick = new Runnable() {
        @Override
        public void run() {
            String json = NativeEngine.getAllSnapshotsJson();
            handleAllSnapshotsTick(json);
            if (monitoring) {
                handler.postDelayed(this, TICK_MS);
            }
        }
    };

    public static Intent buildStartIntent(
            Context context,
            String assetName,
            String trackerUrl,
            int pieceCount,
            String outDir,
            int mode,
            long quotaBytes,
            String infoHash
    ) {
        Intent intent = new Intent(context, DownloadService.class);
        intent.setAction(ACTION_START);
        intent.putExtra(EXTRA_ASSET_NAME, assetName);
        intent.putExtra(EXTRA_TRACKER_URL, trackerUrl);
        intent.putExtra(EXTRA_PIECE_COUNT, pieceCount);
        intent.putExtra(EXTRA_OUT_DIR, outDir);
        intent.putExtra(EXTRA_MODE, mode);
        intent.putExtra(EXTRA_QUOTA_BYTES, quotaBytes);
        intent.putExtra(EXTRA_INFO_HASH, infoHash);
        return intent;
    }

    public static Intent buildMagnetStartIntent(
            Context context,
            String key,
            String magnetUri,
            String name,
            String outDir,
            int pieceLimit
    ) {
        Intent intent = new Intent(context, DownloadService.class);
        intent.setAction(ACTION_START_MAGNET);
        intent.putExtra(EXTRA_INFO_HASH, key);
        intent.putExtra(EXTRA_MAGNET_URI, magnetUri);
        intent.putExtra(EXTRA_NAME, name);
        intent.putExtra(EXTRA_OUT_DIR, outDir);
        intent.putExtra(EXTRA_PIECE_COUNT, pieceLimit);
        return intent;
    }

    public static Intent buildTorrentFileStartIntent(
            Context context,
            String key,
            String torrentFilePath,
            String name,
            String outDir,
            int pieceLimit
    ) {
        Intent intent = new Intent(context, DownloadService.class);
        intent.setAction(ACTION_START_TORRENT_FILE);
        intent.putExtra(EXTRA_INFO_HASH, key);
        intent.putExtra(EXTRA_TORRENT_PATH, torrentFilePath);
        intent.putExtra(EXTRA_NAME, name);
        intent.putExtra(EXTRA_OUT_DIR, outDir);
        intent.putExtra(EXTRA_PIECE_COUNT, pieceLimit);
        return intent;
    }

    public static Intent buildPauseOneIntent(Context context, String key) {
        Intent intent = new Intent(context, DownloadService.class);
        intent.setAction(ACTION_PAUSE_ONE);
        intent.putExtra(EXTRA_INFO_HASH, key);
        return intent;
    }

    public static Intent buildDeleteOneIntent(Context context, String key) {
        Intent intent = new Intent(context, DownloadService.class);
        intent.setAction(ACTION_DELETE_ONE);
        intent.putExtra(EXTRA_INFO_HASH, key);
        return intent;
    }

    /**
     * Stops active native work, clears Room DB + foreground service state, and deletes disk files.
     */
    public static void deleteTorrent(
            Context context,
            DownloadRepository repo,
            String infoHash,
            @Nullable String outDir
    ) {
        if (infoHash == null || infoHash.isEmpty()) {
            return;
        }
        NativeEngine.removeSession(infoHash);
        if (isActive()) {
            context.startService(buildDeleteOneIntent(context, infoHash));
        }
        repo.deleteAsync(infoHash);
        if (outDir != null && !outDir.isEmpty()) {
            final File dir = new File(outDir);
            new Thread(() -> StorageHelper.deleteRecursive(dir), "delete-torrent-files").start();
        }
    }

    public static Intent buildStopIntent(Context context) {
        Intent intent = new Intent(context, DownloadService.class);
        intent.setAction(ACTION_STOP);
        return intent;
    }

    @Override
    public void onCreate() {
        super.onCreate();
        settings = new AppSettings(this);
        repository = new DownloadRepository(this);
        ensureNotificationChannel(this);
        networkMonitor = new NetworkMonitor(this, (label, status) -> {
            long wifiHandle = handleOf(networkMonitor.getWifiNetwork());
            long cellHandle = handleOf(networkMonitor.getCellNetwork());
            NativeEngine.updateNetworks(wifiHandle, cellHandle);
        });
    }

    @Override
    public int onStartCommand(@Nullable Intent intent, int flags, int startId) {
        if (intent == null) {
            stopSelf(startId);
            return START_NOT_STICKY;
        }
        String action = intent.getAction();
        if (ACTION_STOP.equals(action)) {
            Log.i(TAG, "Pause All received");
            stopActiveDownload(DownloadRecord.STATUS_PAUSED);
            return START_NOT_STICKY;
        }
        if (ACTION_DELETE_ONE.equals(action)) {
            String key = intent.getStringExtra(EXTRA_INFO_HASH);
            if (key != null && !key.isEmpty()) {
                Log.i(TAG, "Delete torrent requested: " + key);
                deletedKeys.add(key);
                activeRecords.remove(key);
                NativeEngine.removeSession(key);
                repository.deleteAsync(key);
                if (active) {
                    handleAllSnapshotsTick(NativeEngine.getAllSnapshotsJson());
                } else {
                    broadcastState(DownloadRecord.STATUS_PAUSED);
                    stopIfNothingRunning();
                }
            }
            return START_NOT_STICKY;
        }
        if (ACTION_PAUSE_ONE.equals(action)) {
            String key = intent.getStringExtra(EXTRA_INFO_HASH);
            if (key != null && !key.isEmpty()) {
                NativeEngine.pauseSession(key);
                DownloadRecord rec = activeRecords.get(key);
                if (rec != null) {
                    rec.status = DownloadRecord.STATUS_PAUSED;
                    rec.speedBps = 0L;
                    repository.upsertAsync(rec);
                } else {
                    repository.updateStatusAsync(key, DownloadRecord.STATUS_PAUSED);
                }
            }
            return START_NOT_STICKY;
        }

        if (ACTION_START.equals(action)
                || ACTION_START_MAGNET.equals(action)
                || ACTION_START_TORRENT_FILE.equals(action)) {
            startForegroundCompat(buildNotification("Preparing multi-network engine...", 0, 100, true));
            acquireWakeLockIfEnabled();
            networkMonitor.start();
            handleStart(intent, action);
            return START_NOT_STICKY;
        }

        return START_NOT_STICKY;
    }

    private void handleStart(Intent intent, String action) {
        String blockReason = settings.checkBatteryPolicyBlockReason(this);
        String key = intent.getStringExtra(EXTRA_INFO_HASH);
        String outDirPath = intent.getStringExtra(EXTRA_OUT_DIR);
        if (key == null || outDirPath == null) {
            stopIfNothingRunning();
            return;
        }
        deletedKeys.remove(key);

        File outDir = new File(outDirPath);
        if (!outDir.exists() && !outDir.mkdirs()) {
            persistError(key, "Torrent", "", outDirPath, "Cannot create download folder");
            stopIfNothingRunning();
            return;
        }

        if (blockReason != null) {
            String title = intent.getStringExtra(EXTRA_NAME);
            persistError(key, title != null ? title : key, "", outDirPath, blockReason);
            updateNotification("Paused: " + blockReason, 0, 100, false);
            stopIfNothingRunning();
            return;
        }

        String magnetUri = "";
        byte[] torrentBytes = null;
        String displayName = intent.getStringExtra(EXTRA_NAME);
        String trackerUrl = intent.getStringExtra(EXTRA_TRACKER_URL);
        int pieceLimit = intent.getIntExtra(EXTRA_PIECE_COUNT, -1); // <= 0 means ALL pieces!

        if (ACTION_START_MAGNET.equals(action)) {
            magnetUri = intent.getStringExtra(EXTRA_MAGNET_URI);
            if (magnetUri == null) magnetUri = "";
            if (displayName == null || displayName.isEmpty()) {
                displayName = MagnetUtil.extractDisplayName(magnetUri);
            }
            if (!StorageHelper.hasEnoughSpace(outDir, 16L * 1024L * 1024L)) {
                long freeMb = StorageHelper.getAvailableBytes(outDir) / (1024L * 1024L);
                persistError(key, displayName, magnetUri, outDirPath, "Low storage (" + freeMb + " MB free)");
                stopIfNothingRunning();
                return;
            }
        } else if (ACTION_START_TORRENT_FILE.equals(action)) {
            String filePath = intent.getStringExtra(EXTRA_TORRENT_PATH);
            if (filePath != null && !filePath.isEmpty()) {
                try {
                    torrentBytes = readFileBytes(new File(filePath));
                } catch (IOException e) {
                    persistError(key, displayName != null ? displayName : key, "", outDirPath,
                            "Cannot read .torrent file: " + e.getMessage());
                    stopIfNothingRunning();
                    return;
                }
            }
        } else {
            // Asset sample or existing metadata.torrent
            String assetName = intent.getStringExtra(EXTRA_ASSET_NAME);
            File cachedMeta = new File(outDir, "metadata.torrent");
            try {
                if (cachedMeta.exists()) {
                    torrentBytes = readFileBytes(cachedMeta);
                } else if (assetName != null && !assetName.isEmpty()) {
                    torrentBytes = readAsset(assetName);
                    saveBytes(cachedMeta, torrentBytes);
                }
            } catch (IOException e) {
                persistError(key, displayName != null ? displayName : "Sample", "", outDirPath,
                        "Read failed: " + e.getMessage());
                stopIfNothingRunning();
                return;
            }
            if (displayName == null || displayName.isEmpty()) {
                displayName = "Big Buck Bunny";
            }
        }

        long wifiHandle = handleOf(networkMonitor.getWifiNetwork());
        long cellHandle = handleOf(networkMonitor.getCellNetwork());

        String res = NativeEngine.startRealSession(
                key,
                magnetUri,
                torrentBytes,
                outDirPath,
                wifiHandle,
                cellHandle,
                settings.getNetworkMode(),
                settings.getCellularQuotaBytes(),
                settings.getCellularSpeedCapMbps() * 1000,
                settings.getMaxDownloadKbps(),
                settings.isDhtEnabled(),
                settings.isPexEnabled(),
                settings.isStreamingEnabled(),
                settings.isBatterySaverPolicyEnabled(),
                pieceLimit
        );
        Log.i(TAG, "NativeEngine.startRealSession(" + key + ") -> " + res);
        if (!"OK".equals(res)) {
            persistError(key, displayName != null ? displayName : key,
                    magnetUri.isEmpty() ? (trackerUrl != null ? trackerUrl : "") : magnetUri,
                    outDirPath, res);
            stopIfNothingRunning();
            return;
        }

        DownloadRecord rec = new DownloadRecord();
        rec.infoHash = key;
        rec.name = displayName != null ? displayName : key;
        rec.sourceUri = !magnetUri.isEmpty() ? magnetUri : ("torrent:" + key);
        rec.trackerUrl = trackerUrl != null ? trackerUrl : "";
        rec.outDir = outDirPath;
        rec.resumePath = new File(outDir, "session.resume").getAbsolutePath();
        rec.status = DownloadRecord.STATUS_DOWNLOADING;
        rec.targetPieces = Math.max(0, pieceLimit);
        rec.mode = settings.getNetworkMode();
        rec.cellularQuotaBytes = settings.getCellularQuotaBytes();
        activeRecords.put(key, rec);
        repository.upsertAsync(rec);

        active = true;
        monitoring = true;
        handler.removeCallbacks(progressTick);
        handler.post(progressTick);
    }

    private void handleAllSnapshotsTick(String json) {
        try {
            JSONObject wrapper = new JSONObject(json);
            JSONArray sessions = wrapper.optJSONArray("sessions");
            if (sessions == null || sessions.length() == 0) {
                active = false;
                monitoring = false;
                releaseWakeLock();
                stopForeground(STOP_FOREGROUND_REMOVE);
                cancelNotification();
                broadcastState(DownloadRecord.STATUS_PAUSED);
                stopSelf();
                return;
            }

            int runningCount = 0;
            int totalVerified = 0;
            int totalTarget = 0;
            double aggregateMbps = 0.0;
            long totalWifiBytes = 0L;
            long totalCellBytes = 0L;
            String lastCompletedTitle = null;

            for (int i = 0; i < sessions.length(); i++) {
                JSONObject obj = sessions.optJSONObject(i);
                if (obj == null) continue;

                String id = obj.optString("id", "");
                if (id.isEmpty() || deletedKeys.contains(id)) continue;

                boolean running = obj.optBoolean("running", false);
                boolean done = obj.optBoolean("done", false);
                String statusStr = obj.optString("status", "");
                String error = obj.optString("error", "");
                int verified = obj.optInt("verified", 0);
                int target = Math.max(0, obj.optInt("target", 0));
                long totalBytes = obj.optLong("totalBytes", 0);
                long targetBytes = obj.optLong("targetBytes", 0);
                double mbps = obj.optDouble("combinedMbps", 0.0);
                long downBps = obj.optLong("downloadBps", 0);

                JSONObject wifi = obj.optJSONObject("wifi");
                JSONObject cell = obj.optJSONObject("cell");
                long wifiBytes = wifi != null ? wifi.optLong("bytes", 0) : 0;
                long cellBytes = cell != null ? cell.optLong("bytes", 0) : 0;

                if (running) {
                    runningCount++;
                    aggregateMbps += mbps;
                    totalVerified += verified;
                    totalTarget += Math.max(1, target);
                    totalWifiBytes += wifiBytes;
                    totalCellBytes += cellBytes;
                } else if (done) {
                    lastCompletedTitle = obj.optString("torrent", id);
                }

                DownloadRecord rec = activeRecords.get(id);
                if (rec != null) {
                    String title = obj.optString("torrent", "");
                    if (!title.isEmpty()) rec.name = title;
                    rec.verifiedPieces = verified;
                    rec.targetPieces = target;
                    rec.bytesDownloaded = totalBytes;
                    rec.targetBytes = targetBytes;
                    rec.wifiBytes = wifiBytes;
                    rec.cellBytes = cellBytes;
                    rec.speedBps = running ? downBps : 0L;
                    rec.peersCount = obj.optInt("peersCount", 0);
                    rec.trackersCount = obj.optInt("trackersCount", 0);
                    rec.dhtNodes = obj.optInt("dhtNodes", 0);
                    rec.streamUrl = obj.optString("streamUrl", "");
                    rec.pieceMap = obj.optString("pieceMap", "");
                    JSONArray filesArr = obj.optJSONArray("files");
                    if (filesArr != null && filesArr.length() > 0) {
                        rec.filesJson = filesArr.toString();
                    }
                    if (!error.isEmpty() && "ERROR".equals(statusStr)) {
                        rec.status = DownloadRecord.STATUS_ERROR;
                        rec.errorMessage = error;
                    } else if (done) {
                        rec.status = DownloadRecord.STATUS_COMPLETED;
                        rec.errorMessage = "";
                    } else if ("RESOLVING_METADATA".equals(statusStr)) {
                        rec.status = DownloadRecord.STATUS_RESOLVING;
                    } else if (running) {
                        rec.status = DownloadRecord.STATUS_DOWNLOADING;
                    } else {
                        rec.status = DownloadRecord.STATUS_PAUSED;
                    }
                    repository.upsertAsync(rec);
                }
            }

            if (runningCount > 0) {
                String text = String.format(
                        Locale.US,
                        "%d active · %d/%d pcs · %.2f Mbps · Wi-Fi %.1f MB · Cell %.1f MB",
                        runningCount, totalVerified, Math.max(1, totalTarget), aggregateMbps,
                        totalWifiBytes / (1024.0 * 1024.0),
                        totalCellBytes / (1024.0 * 1024.0)
                );
                updateNotification(text, totalVerified, Math.max(1, totalTarget), true);
            } else {
                active = false;
                monitoring = false;
                releaseWakeLock();
                if (lastCompletedTitle != null) {
                    updateNotification("Completed: " + lastCompletedTitle, 100, 100, false);
                    stopForeground(STOP_FOREGROUND_DETACH);
                    broadcastState(DownloadRecord.STATUS_COMPLETED);
                } else {
                    stopForeground(STOP_FOREGROUND_REMOVE);
                    cancelNotification();
                    broadcastState(DownloadRecord.STATUS_PAUSED);
                }
                if (settings.isShutdownOnComplete() || lastCompletedTitle == null) {
                    stopSelf();
                }
            }
        } catch (Exception e) {
            Log.e(TAG, "Failed to parse snapshots in DownloadService", e);
        }
    }

    private void stopIfNothingRunning() {
        if (!active) {
            releaseWakeLock();
            stopForeground(STOP_FOREGROUND_REMOVE);
            cancelNotification();
            stopSelf();
        }
    }

    private void stopActiveDownload(String finalStatus) {
        active = false;
        monitoring = false;
        handler.removeCallbacks(progressTick);
        releaseWakeLock();
        NativeEngine.stopAllSessions();
        for (DownloadRecord rec : activeRecords.values()) {
            if (DownloadRecord.STATUS_DOWNLOADING.equals(rec.status)
                    || DownloadRecord.STATUS_RESOLVING.equals(rec.status)) {
                rec.status = finalStatus;
                rec.speedBps = 0L;
                repository.upsertAsync(rec);
            }
        }
        stopForeground(STOP_FOREGROUND_REMOVE);
        cancelNotification();
        broadcastState(finalStatus);
        stopSelf();
    }

    private void acquireWakeLockIfEnabled() {
        if (!settings.isKeepCpuAwake()) return;
        try {
            if (wakeLock == null) {
                PowerManager pm = (PowerManager) getSystemService(Context.POWER_SERVICE);
                if (pm != null) {
                    wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "ByTorrent::DownloadWakeLock");
                }
            }
            if (wakeLock != null && !wakeLock.isHeld()) {
                wakeLock.acquire(4 * 60 * 60 * 1000L);
            }
        } catch (Throwable ignored) {
        }
    }

    private void releaseWakeLock() {
        try {
            if (wakeLock != null && wakeLock.isHeld()) {
                wakeLock.release();
            }
        } catch (Throwable ignored) {
        }
    }

    private void cancelNotification() {
        NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm != null) {
            nm.cancel(NOTIFICATION_ID);
        }
    }

    private void broadcastState(String status) {
        Intent i = new Intent(ACTION_STATE_CHANGED);
        i.setPackage(getPackageName());
        i.putExtra(EXTRA_STATUS, status);
        sendBroadcast(i);
    }

    @Override
    public void onTimeout(int startId, int fgsType) {
        Log.w(TAG, "FGS onTimeout triggered — checkpointing!");
        stopActiveDownload(DownloadRecord.STATUS_INTERRUPTED);
    }

    @Override
    public void onDestroy() {
        active = false;
        monitoring = false;
        handler.removeCallbacks(progressTick);
        releaseWakeLock();
        if (networkMonitor != null) {
            networkMonitor.stop();
        }
        super.onDestroy();
    }

    @Nullable
    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void persistError(String infoHash, String name, String sourceUri, String outDir, String msg) {
        DownloadRecord rec = new DownloadRecord();
        rec.infoHash = infoHash;
        rec.name = name;
        rec.sourceUri = sourceUri;
        rec.outDir = outDir;
        rec.resumePath = new File(outDir, "session.resume").getAbsolutePath();
        rec.status = DownloadRecord.STATUS_ERROR;
        rec.errorMessage = msg;
        repository.upsertAsync(rec);
    }

    private void startForegroundCompat(Notification notification) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
            );
        } else {
            startForeground(NOTIFICATION_ID, notification);
        }
    }

    private void updateNotification(String content, int verified, int target, boolean ongoing) {
        NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm != null) {
            nm.notify(NOTIFICATION_ID, buildNotification(content, verified, target, ongoing));
        }
    }

    private Notification buildNotification(String content, int verified, int target, boolean ongoing) {
        Intent openIntent = new Intent(this, MainActivity.class);
        PendingIntent contentPending = PendingIntent.getActivity(
                this, 0, openIntent, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT
        );

        NotificationCompat.Builder builder = new NotificationCompat.Builder(this, CHANNEL_ID)
                .setSmallIcon(R.mipmap.ic_launcher)
                .setContentTitle(getString(R.string.app_name))
                .setContentText(content)
                .setContentIntent(contentPending)
                .setOnlyAlertOnce(true)
                .setOngoing(ongoing);

        if (ongoing) {
            builder.setProgress(Math.max(1, target), verified, verified == 0);
            PendingIntent stopPending = PendingIntent.getService(
                    this, 1, buildStopIntent(this), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT
            );
            builder.addAction(android.R.drawable.ic_media_pause, getString(R.string.action_pause_all), stopPending);
        }

        return builder.build();
    }

    public static void ensureNotificationChannel(Context context) {
        NotificationManager nm = (NotificationManager) context.getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm == null) return;
        NotificationChannel channel = new NotificationChannel(
                CHANNEL_ID,
                context.getString(R.string.notif_channel_name),
                NotificationManager.IMPORTANCE_LOW
        );
        channel.setDescription(context.getString(R.string.notif_channel_desc));
        nm.createNotificationChannel(channel);
    }

    private long handleOf(@Nullable Network network) {
        return network != null ? network.getNetworkHandle() : 0L;
    }

    private byte[] readAsset(String name) throws IOException {
        try (InputStream in = getAssets().open(name);
             ByteArrayOutputStream out = new ByteArrayOutputStream()) {
            byte[] buf = new byte[8192];
            int n;
            while ((n = in.read(buf)) != -1) {
                out.write(buf, 0, n);
            }
            return out.toByteArray();
        }
    }

    private byte[] readFileBytes(File file) throws IOException {
        try (FileInputStream in = new FileInputStream(file);
             ByteArrayOutputStream out = new ByteArrayOutputStream()) {
            byte[] buf = new byte[8192];
            int n;
            while ((n = in.read(buf)) != -1) {
                out.write(buf, 0, n);
            }
            return out.toByteArray();
        }
    }

    private void saveBytes(File file, byte[] bytes) throws IOException {
        try (FileOutputStream out = new FileOutputStream(file)) {
            out.write(bytes);
        }
    }
}
