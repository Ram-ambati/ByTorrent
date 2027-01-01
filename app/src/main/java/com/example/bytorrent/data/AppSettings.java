package com.example.bytorrent.data;

import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.SharedPreferences;
import android.os.BatteryManager;

import com.example.bytorrent.engine.NativeEngine;

import java.io.File;

/**
 * Persistent user policies, streaming/protocol preferences, battery guards,
 * and cellular data-cost estimator (M10 complete).
 */
public class AppSettings {

    private static final String PREFS_NAME = "bytorrent_settings";

    // Appearance
    private static final String KEY_THEME_MODE = "theme_mode"; // 0=Obsidian Dark, 1=AMOLED, 2=System
    private static final String KEY_COLOR_BARS = "functional_color_bars";

    // Multi-Network
    private static final String KEY_MODE = "network_mode";
    private static final String KEY_QUOTA_BYTES = "cellular_quota_bytes";
    private static final String KEY_CELL_CAP_MBPS = "cellular_cap_mbps";
    private static final String KEY_AUTO_FAILOVER = "auto_failover";

    // Behavior & Battery
    private static final String KEY_KEEP_AWAKE = "keep_cpu_awake";
    private static final String KEY_SHUTDOWN_COMPLETE = "shutdown_on_complete";
    private static final String KEY_CHARGING_ONLY = "charging_only";
    private static final String KEY_BATTERY_CONTROL = "battery_control";
    private static final String KEY_BATTERY_THRESHOLD = "battery_threshold_pct";
    private static final String KEY_BATTERY_SAVER = "battery_saver_policy";
    private static final String KEY_AUTO_START = "auto_start_downloads";

    // Protocol & Seeding
    private static final String KEY_DHT = "enable_dht";
    private static final String KEY_PEX = "enable_pex";
    private static final String KEY_RANDOM_PORT = "random_port";
    private static final String KEY_LISTEN_PORT = "listen_port";
    private static final String KEY_ENCRYPTION = "encryption_mode"; // 0=Prefer,1=Require,2=Allow
    private static final String KEY_ALLOW_CELL_SEED = "allow_cell_seeding";

    // Storage
    private static final String KEY_DOWNLOAD_DIR = "custom_download_dir";
    private static final String KEY_PREALLOCATE = "preallocate_files";
    private static final String KEY_AUTO_EXPORT_MEDIA = "auto_export_media";

    // Streaming
    private static final String KEY_STREAMING_ENABLED = "streaming_enabled";
    private static final String KEY_STREAM_BUFFER_MB = "stream_buffer_mb";
    private static final String KEY_EXTERNAL_PLAYER = "external_player";

    // Limits & Scheduling
    private static final String KEY_MAX_DOWN_KBPS = "max_down_kbps";
    private static final String KEY_MAX_UP_KBPS = "max_up_kbps";
    private static final String KEY_MAX_ACTIVE = "max_active_downloads";
    private static final String KEY_SCHEDULE_NIGHT = "schedule_overnight";
    private static final String KEY_SCHEDULE_START_HR = "schedule_start_hr";
    private static final String KEY_SCHEDULE_END_HR = "schedule_end_hr";

    // Matches Rust NetworkMode mapping.
    public static final int MODE_WIFI_ONLY = 0;
    public static final int MODE_CELL_ONLY = 1;
    public static final int MODE_WIFI_PREFERRED = 2;
    public static final int MODE_COMBINED = 3;

    private final SharedPreferences prefs;

    public AppSettings(Context context) {
        this.prefs = context.getApplicationContext()
                .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE);
    }

    // --- Appearance ---
    public int getThemeMode() {
        return prefs.getInt(KEY_THEME_MODE, 0);
    }

    public void setThemeMode(int mode) {
        prefs.edit().putInt(KEY_THEME_MODE, mode).apply();
    }

    public boolean isFunctionalColorBars() {
        return prefs.getBoolean(KEY_COLOR_BARS, true);
    }

    public void setFunctionalColorBars(boolean enabled) {
        prefs.edit().putBoolean(KEY_COLOR_BARS, enabled).apply();
    }

    // --- Multi-Network ---
    public int getNetworkMode() {
        return prefs.getInt(KEY_MODE, MODE_COMBINED);
    }

    public void setNetworkMode(int mode) {
        prefs.edit().putInt(KEY_MODE, mode).apply();
        pushPolicyToEngine();
    }

    public String getNetworkModeLabel() {
        switch (getNetworkMode()) {
            case MODE_WIFI_ONLY: return "Wi-Fi Only";
            case MODE_CELL_ONLY: return "Cellular Only";
            case MODE_WIFI_PREFERRED: return "Wi-Fi Preferred";
            default: return "Combined";
        }
    }

    /** Returns <= 0 for unlimited, otherwise hard cellular cap in bytes. */
    public long getCellularQuotaBytes() {
        return prefs.getLong(KEY_QUOTA_BYTES, -1L);
    }

    public void setCellularQuotaBytes(long bytes) {
        prefs.edit().putLong(KEY_QUOTA_BYTES, bytes).apply();
        pushPolicyToEngine();
    }

    /** Returns 0 for unlimited, otherwise max Mbps target for cellular. */
    public int getCellularSpeedCapMbps() {
        return prefs.getInt(KEY_CELL_CAP_MBPS, 0);
    }

    public void setCellularSpeedCapMbps(int mbps) {
        prefs.edit().putInt(KEY_CELL_CAP_MBPS, Math.max(0, mbps)).apply();
        pushPolicyToEngine();
    }

    public boolean isAutoFailoverEnabled() {
        return prefs.getBoolean(KEY_AUTO_FAILOVER, true);
    }

    public void setAutoFailoverEnabled(boolean enabled) {
        prefs.edit().putBoolean(KEY_AUTO_FAILOVER, enabled).apply();
    }

    // --- Behavior & Battery ---
    public boolean isKeepCpuAwake() {
        return prefs.getBoolean(KEY_KEEP_AWAKE, true);
    }

    public void setKeepCpuAwake(boolean enabled) {
        prefs.edit().putBoolean(KEY_KEEP_AWAKE, enabled).apply();
    }

    public boolean isShutdownOnComplete() {
        return prefs.getBoolean(KEY_SHUTDOWN_COMPLETE, true);
    }

    public void setShutdownOnComplete(boolean enabled) {
        prefs.edit().putBoolean(KEY_SHUTDOWN_COMPLETE, enabled).apply();
    }

    public boolean isDownloadOnlyWhileCharging() {
        return prefs.getBoolean(KEY_CHARGING_ONLY, false);
    }

    public void setDownloadOnlyWhileCharging(boolean enabled) {
        prefs.edit().putBoolean(KEY_CHARGING_ONLY, enabled).apply();
    }

    public boolean isBatteryControlEnabled() {
        return prefs.getBoolean(KEY_BATTERY_CONTROL, true);
    }

    public void setBatteryControlEnabled(boolean enabled) {
        prefs.edit().putBoolean(KEY_BATTERY_CONTROL, enabled).apply();
    }

    public int getBatteryThresholdPct() {
        return prefs.getInt(KEY_BATTERY_THRESHOLD, 20);
    }

    public void setBatteryThresholdPct(int pct) {
        prefs.edit().putInt(KEY_BATTERY_THRESHOLD, Math.max(5, Math.min(80, pct))).apply();
    }

    public boolean isBatterySaverPolicyEnabled() {
        return prefs.getBoolean(KEY_BATTERY_SAVER, false);
    }

    public void setBatterySaverPolicyEnabled(boolean enabled) {
        prefs.edit().putBoolean(KEY_BATTERY_SAVER, enabled).apply();
        pushPolicyToEngine();
    }

    public boolean isAutoStartDownloads() {
        return prefs.getBoolean(KEY_AUTO_START, true);
    }

    public void setAutoStartDownloads(boolean enabled) {
        prefs.edit().putBoolean(KEY_AUTO_START, enabled).apply();
    }

    /** Returns null if battery/charging rules allow downloading now, else human reason. */
    public String checkBatteryPolicyBlockReason(Context context) {
        IntentFilter filter = new IntentFilter(Intent.ACTION_BATTERY_CHANGED);
        Intent status = context.registerReceiver(null, filter);
        if (status == null) return null;

        int plugged = status.getIntExtra(BatteryManager.EXTRA_PLUGGED, -1);
        boolean charging = plugged == BatteryManager.BATTERY_PLUGGED_AC
                || plugged == BatteryManager.BATTERY_PLUGGED_USB
                || plugged == BatteryManager.BATTERY_PLUGGED_WIRELESS;

        if (isDownloadOnlyWhileCharging() && !charging) {
            return "Waiting for charger (Charging-only policy enabled)";
        }
        int level = status.getIntExtra(BatteryManager.EXTRA_LEVEL, -1);
        int scale = status.getIntExtra(BatteryManager.EXTRA_SCALE, 100);
        if (isBatteryControlEnabled() && !charging && level >= 0 && scale > 0) {
            int pct = (level * 100) / scale;
            if (pct <= getBatteryThresholdPct()) {
                return "Battery low (" + pct + "% <= " + getBatteryThresholdPct() + "% threshold)";
            }
        }
        return null;
    }

    // --- Protocol & Seeding ---
    public boolean isDhtEnabled() {
        return prefs.getBoolean(KEY_DHT, true);
    }

    public void setDhtEnabled(boolean enabled) {
        prefs.edit().putBoolean(KEY_DHT, enabled).apply();
    }

    public boolean isPexEnabled() {
        return prefs.getBoolean(KEY_PEX, true);
    }

    public void setPexEnabled(boolean enabled) {
        prefs.edit().putBoolean(KEY_PEX, enabled).apply();
    }

    public boolean isRandomPortEnabled() {
        return prefs.getBoolean(KEY_RANDOM_PORT, true);
    }

    public void setRandomPortEnabled(boolean enabled) {
        prefs.edit().putBoolean(KEY_RANDOM_PORT, enabled).apply();
    }

    public int getListenPort() {
        return prefs.getInt(KEY_LISTEN_PORT, 6881);
    }

    public void setListenPort(int port) {
        prefs.edit().putInt(KEY_LISTEN_PORT, Math.max(1024, Math.min(65535, port))).apply();
    }

    public int getEncryptionMode() {
        return prefs.getInt(KEY_ENCRYPTION, 0);
    }

    public void setEncryptionMode(int mode) {
        prefs.edit().putInt(KEY_ENCRYPTION, mode).apply();
    }

    /** Strictly false by default so mobile data is never burned seeding silently. */
    public boolean isCellularSeedingAllowed() {
        return prefs.getBoolean(KEY_ALLOW_CELL_SEED, false);
    }

    public void setCellularSeedingAllowed(boolean allowed) {
        prefs.edit().putBoolean(KEY_ALLOW_CELL_SEED, allowed).apply();
    }

    // --- Storage ---
    public String getCustomDownloadDir() {
        return prefs.getString(KEY_DOWNLOAD_DIR, "");
    }

    public void setCustomDownloadDir(String path) {
        prefs.edit().putString(KEY_DOWNLOAD_DIR, path != null ? path.trim() : "").apply();
    }

    public File resolveDownloadsRoot(Context context) {
        String custom = getCustomDownloadDir();
        if (!custom.isEmpty()) {
            File f = new File(custom);
            if (f.exists() || f.mkdirs()) {
                return f;
            }
        }
        File ext = context.getExternalFilesDir("downloads");
        if (ext != null) {
            if (!ext.exists()) //noinspection ResultOfMethodCallIgnored
                ext.mkdirs();
            return ext;
        }
        File internal = new File(context.getFilesDir(), "downloads");
        if (!internal.exists()) //noinspection ResultOfMethodCallIgnored
            internal.mkdirs();
        return internal;
    }

    public boolean isPreallocateEnabled() {
        return prefs.getBoolean(KEY_PREALLOCATE, true);
    }

    public void setPreallocateEnabled(boolean enabled) {
        prefs.edit().putBoolean(KEY_PREALLOCATE, enabled).apply();
    }

    public boolean isAutoExportMedia() {
        return prefs.getBoolean(KEY_AUTO_EXPORT_MEDIA, false);
    }

    public void setAutoExportMedia(boolean enabled) {
        prefs.edit().putBoolean(KEY_AUTO_EXPORT_MEDIA, enabled).apply();
    }

    // --- Streaming ---
    public boolean isStreamingEnabled() {
        return prefs.getBoolean(KEY_STREAMING_ENABLED, true);
    }

    public void setStreamingEnabled(boolean enabled) {
        prefs.edit().putBoolean(KEY_STREAMING_ENABLED, enabled).apply();
    }

    public int getStreamBufferMb() {
        return prefs.getInt(KEY_STREAM_BUFFER_MB, 4);
    }

    public void setStreamBufferMb(int mb) {
        prefs.edit().putInt(KEY_STREAM_BUFFER_MB, Math.max(1, Math.min(32, mb))).apply();
    }

    public boolean isExternalPlayerPreferred() {
        return prefs.getBoolean(KEY_EXTERNAL_PLAYER, false);
    }

    public void setExternalPlayerPreferred(boolean enabled) {
        prefs.edit().putBoolean(KEY_EXTERNAL_PLAYER, enabled).apply();
    }

    // --- Limits & Scheduling ---
    public int getMaxDownloadKbps() {
        return prefs.getInt(KEY_MAX_DOWN_KBPS, 0);
    }

    public void setMaxDownloadKbps(int kbps) {
        prefs.edit().putInt(KEY_MAX_DOWN_KBPS, Math.max(0, kbps)).apply();
        pushPolicyToEngine();
    }

    public int getMaxUploadKbps() {
        return prefs.getInt(KEY_MAX_UP_KBPS, 0);
    }

    public void setMaxUploadKbps(int kbps) {
        prefs.edit().putInt(KEY_MAX_UP_KBPS, Math.max(0, kbps)).apply();
    }

    public int getMaxActiveDownloads() {
        return prefs.getInt(KEY_MAX_ACTIVE, 2);
    }

    public void setMaxActiveDownloads(int maxActive) {
        prefs.edit().putInt(KEY_MAX_ACTIVE, Math.max(1, Math.min(5, maxActive))).apply();
    }

    public boolean isOvernightScheduleEnabled() {
        return prefs.getBoolean(KEY_SCHEDULE_NIGHT, false);
    }

    public void setOvernightScheduleEnabled(boolean enabled) {
        prefs.edit().putBoolean(KEY_SCHEDULE_NIGHT, enabled).apply();
    }

    public int getScheduleStartHour() {
        return prefs.getInt(KEY_SCHEDULE_START_HR, 23);
    }

    public int getScheduleEndHour() {
        return prefs.getInt(KEY_SCHEDULE_END_HR, 6);
    }

    public void setScheduleHours(int startHr, int endHr) {
        prefs.edit()
                .putInt(KEY_SCHEDULE_START_HR, Math.max(0, Math.min(23, startHr)))
                .putInt(KEY_SCHEDULE_END_HR, Math.max(0, Math.min(23, endHr)))
                .apply();
    }

    public void pushPolicyToEngine() {
        try {
            NativeEngine.updatePolicy(
                    getNetworkMode(),
                    getCellularQuotaBytes(),
                    getCellularSpeedCapMbps() * 1000,
                    getMaxDownloadKbps(),
                    isBatterySaverPolicyEnabled()
            );
        } catch (Throwable ignored) {
        }
    }

    /**
     * Estimates cellular data usage (in bytes) for a torrent of {@code torrentBytes}
     * under the current mode and quota, including ~8% protocol/retry overhead.
     */
    public long estimateCellularBytes(long torrentBytes) {
        int mode = getNetworkMode();
        if (mode == MODE_WIFI_ONLY) {
            return 0L;
        }
        double overheadFactor = 1.08;
        long rawEstimate = (mode == MODE_CELL_ONLY)
                ? Math.round(torrentBytes * overheadFactor)
                : Math.round(torrentBytes * 0.42 * overheadFactor);
        long quota = getCellularQuotaBytes();
        if (quota > 0) {
            return Math.min(rawEstimate, quota);
        }
        return rawEstimate;
    }
}
