package com.example.bytorrent.ui;

import android.annotation.SuppressLint;
import android.net.Network;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.View;
import android.widget.TextView;

import androidx.annotation.Nullable;
import androidx.appcompat.app.AppCompatActivity;
import androidx.core.content.ContextCompat;
import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;

import com.example.bytorrent.R;
import com.example.bytorrent.engine.NativeEngine;
import com.example.bytorrent.network.NetworkMonitor;
import com.google.android.material.button.MaterialButton;
import com.google.android.material.button.MaterialButtonToggleGroup;
import com.google.android.material.progressindicator.LinearProgressIndicator;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.util.Locale;

/**
 * Clean, live ByTorrent Network Monitor UI driving the Rust + Tokio engine directly
 * across Wi-Fi and Cellular with real-time failover, adaptive scheduling, and quotas.
 */
public class MainActivity extends AppCompatActivity {

    private static final String TAG = "ByTorrentUI";
    private static final String TRACKER_URL = "http://tracker.opentrackr.org:1337/announce";
    private static final String SAMPLE_ASSET = "big-buck-bunny.torrent";
    private static final String SAMPLE_MAGNET =
            "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c"
                    + "&dn=Big+Buck+Bunny"
                    + "&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce"
                    + "&tr=http%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce";
    private static final int SAMPLE_PIECES = 16; // ~4.00 MB verified download
    private static final long POLL_INTERVAL_MS = 250L;

    // Matches Rust `NetworkMode` mapping: 0=WifiOnly, 1=CellularOnly, 2=WifiPreferred, 3=Combined.
    private static final int MODE_WIFI_ONLY = 0;
    private static final int MODE_CELL_ONLY = 1;
    private static final int MODE_COMBINED = 3;

    private NetworkMonitor networkMonitor;
    private final Handler uiHandler = new Handler(Looper.getMainLooper());
    private boolean isRunning = false;

    private TextView statusBadge;
    private TextView combinedSpeedValue;
    private LinearProgressIndicator overallProgress;
    private TextView overallStats;

    private TextView wifiState;
    private TextView wifiShare;
    private LinearProgressIndicator wifiProgress;
    private TextView wifiMetrics;
    private TextView wifiPeer;

    private TextView cellState;
    private TextView cellShare;
    private LinearProgressIndicator cellProgress;
    private TextView cellMetrics;
    private TextView cellPeer;

    private MaterialButtonToggleGroup modeToggle;
    private MaterialButtonToggleGroup quotaToggle;
    private MaterialButton actionButton;
    private MaterialButton probeM8Button;
    private TextView activityLog;

    private final Runnable pollTask = new Runnable() {
        @Override
        public void run() {
            String json = NativeEngine.getDownloadSnapshot();
            renderSnapshot(json);
            if (isRunning) {
                uiHandler.postDelayed(this, POLL_INTERVAL_MS);
            }
        }
    };

    @Override
    protected void onCreate(@Nullable Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_main);
        applyEdgeToEdgePadding();
        bindViews();

        networkMonitor = new NetworkMonitor(this, (label, status) -> runOnUiThread(() -> {
            // Push live handle changes straight into Rust for mid-download failover!
            long wifiHandle = currentHandle(networkMonitor.getWifiNetwork());
            long cellHandle = currentHandle(networkMonitor.getCellNetwork());
            if (isRunning) {
                NativeEngine.updateNetworks(wifiHandle, cellHandle);
            } else {
                refreshIdleNetworkBadges(wifiHandle, cellHandle);
            }
        }));

        actionButton.setOnClickListener(v -> {
            if (isRunning) {
                stopSession();
            } else {
                startSession();
            }
        });

        probeM8Button.setOnClickListener(v -> runM8Probe());
    }

    private void applyEdgeToEdgePadding() {
        View root = findViewById(R.id.root_container);
        final int baseLeft = root.getPaddingLeft();
        final int baseTop = root.getPaddingTop();
        final int baseRight = root.getPaddingRight();
        final int baseBottom = root.getPaddingBottom();
        ViewCompat.setOnApplyWindowInsetsListener(root, (v, insets) -> {
            Insets bars = insets.getInsets(WindowInsetsCompat.Type.systemBars());
            v.setPadding(
                    baseLeft + bars.left,
                    baseTop + bars.top,
                    baseRight + bars.right,
                    baseBottom + bars.bottom
            );
            return insets;
        });
    }

    private void bindViews() {
        statusBadge = findViewById(R.id.status_badge);
        combinedSpeedValue = findViewById(R.id.combined_speed_value);
        overallProgress = findViewById(R.id.overall_progress);
        overallStats = findViewById(R.id.overall_stats);

        wifiState = findViewById(R.id.wifi_state);
        wifiShare = findViewById(R.id.wifi_share);
        wifiProgress = findViewById(R.id.wifi_progress);
        wifiMetrics = findViewById(R.id.wifi_metrics);
        wifiPeer = findViewById(R.id.wifi_peer);

        cellState = findViewById(R.id.cell_state);
        cellShare = findViewById(R.id.cell_share);
        cellProgress = findViewById(R.id.cell_progress);
        cellMetrics = findViewById(R.id.cell_metrics);
        cellPeer = findViewById(R.id.cell_peer);

        modeToggle = findViewById(R.id.mode_toggle);
        quotaToggle = findViewById(R.id.quota_toggle);
        actionButton = findViewById(R.id.btn_action);
        probeM8Button = findViewById(R.id.btn_probe_m8);
        activityLog = findViewById(R.id.activity_log);
    }

    private void startSession() {
        byte[] torrentBytes;
        try {
            torrentBytes = readAsset(SAMPLE_ASSET);
        } catch (IOException e) {
            activityLog.setText("Error reading torrent asset: " + e.getMessage());
            return;
        }

        File outDir = new File(getExternalFilesDir("downloads"), "m7_live");
        if (!outDir.exists() && !outDir.mkdirs()) {
            activityLog.setText("Error creating download folder: " + outDir.getAbsolutePath());
            return;
        }

        int mode = selectedMode();
        long quotaBytes = selectedQuotaBytes();
        long wifiHandle = currentHandle(networkMonitor.getWifiNetwork());
        long cellHandle = currentHandle(networkMonitor.getCellNetwork());

        String res = NativeEngine.startMultiDownload(
                torrentBytes,
                TRACKER_URL,
                SAMPLE_PIECES,
                outDir.getAbsolutePath(),
                wifiHandle,
                cellHandle,
                mode,
                quotaBytes
        );

        Log.d(TAG, "startMultiDownload -> " + res);
        if (!"OK".equals(res)) {
            activityLog.setText(res);
            return;
        }

        isRunning = true;
        setControlsEnabled(false);
        actionButton.setText(R.string.action_stop_download);
        actionButton.setBackgroundTintList(
                ContextCompat.getColorStateList(this, R.color.bt_error)
        );
        uiHandler.removeCallbacks(pollTask);
        uiHandler.post(pollTask);
    }

    private void stopSession() {
        NativeEngine.stopMultiDownload();
        actionButton.setEnabled(false);
        statusBadge.setText("STOPPING");
    }

    private void runM8Probe() {
        long wifiHandle = currentHandle(networkMonitor.getWifiNetwork());
        long cellHandle = currentHandle(networkMonitor.getCellNetwork());
        probeM8Button.setEnabled(false);
        actionButton.setEnabled(false);
        statusBadge.setText("M8 PROBE");
        statusBadge.setTextColor(ContextCompat.getColor(this, R.color.bt_cell));
        activityLog.setText("Running live M8 probe on device...\n"
                + "Wi-Fi handle=" + wifiHandle + " · Cell handle=" + cellHandle);

        new Thread(() -> {
            String report = NativeEngine.probeM8(SAMPLE_MAGNET, wifiHandle, cellHandle);
            Log.i("ByTorrentM8", report);
            runOnUiThread(() -> {
                activityLog.setText(report);
                statusBadge.setText("M8 DONE");
                statusBadge.setTextColor(ContextCompat.getColor(this, R.color.bt_wifi));
                probeM8Button.setEnabled(true);
                actionButton.setEnabled(true);
            });
        }, "m8-probe-thread").start();
    }

    private void setControlsEnabled(boolean enabled) {
        modeToggle.setEnabled(enabled);
        for (int i = 0; i < modeToggle.getChildCount(); i++) {
            modeToggle.getChildAt(i).setEnabled(enabled);
        }
        quotaToggle.setEnabled(enabled);
        for (int i = 0; i < quotaToggle.getChildCount(); i++) {
            quotaToggle.getChildAt(i).setEnabled(enabled);
        }
    }

    private int selectedMode() {
        int checked = modeToggle.getCheckedButtonId();
        if (checked == R.id.btn_mode_wifi) {
            return MODE_WIFI_ONLY;
        } else if (checked == R.id.btn_mode_cell) {
            return MODE_CELL_ONLY;
        }
        return MODE_COMBINED;
    }

    private long selectedQuotaBytes() {
        int checked = quotaToggle.getCheckedButtonId();
        if (checked == R.id.btn_quota_1mb) {
            return 1024L * 1024L;
        } else if (checked == R.id.btn_quota_2mb) {
            return 2L * 1024L * 1024L;
        }
        return -1L; // Unlimited
    }

    @SuppressLint("SetTextI18n")
    private void refreshIdleNetworkBadges(long wifiHandle, long cellHandle) {
        wifiState.setText(wifiHandle != 0 ? "Ready" : "Offline");
        wifiState.setTextColor(ContextCompat.getColor(
                this, wifiHandle != 0 ? R.color.bt_wifi : R.color.bt_text_muted));
        cellState.setText(cellHandle != 0 ? "Ready" : "Offline");
        cellState.setTextColor(ContextCompat.getColor(
                this, cellHandle != 0 ? R.color.bt_cell : R.color.bt_text_muted));
    }

    @SuppressLint("SetTextI18n")
    private void renderSnapshot(String json) {
        try {
            JSONObject obj = new JSONObject(json);
            boolean running = obj.optBoolean("running", false);
            boolean done = obj.optBoolean("done", false);
            String status = obj.optString("status", "READY");
            int verified = obj.optInt("verified", 0);
            int target = obj.optInt("target", SAMPLE_PIECES);
            long totalBytes = obj.optLong("totalBytes", 0);
            long targetBytes = Math.max(1, obj.optLong("targetBytes", 1));
            double combinedMbps = obj.optDouble("combinedMbps", 0.0);
            long elapsedMs = obj.optLong("elapsedMs", 0);

            statusBadge.setText(status);
            int badgeColor = done ? R.color.bt_wifi
                    : running ? R.color.bt_accent
                    : R.color.bt_text_secondary;
            statusBadge.setTextColor(ContextCompat.getColor(this, badgeColor));

            combinedSpeedValue.setText(String.format(Locale.US, "%.2f", combinedMbps));
            int pct = (int) Math.min(1000, (verified * 1000L) / Math.max(1, target));
            overallProgress.setProgress(pct);
            overallStats.setText(String.format(
                    Locale.US,
                    "%d / %d pieces  ·  %.2f / %.2f MB  ·  %.1f s",
                    verified,
                    target,
                    totalBytes / (1024.0 * 1024.0),
                    targetBytes / (1024.0 * 1024.0),
                    elapsedMs / 1000.0
            ));

            JSONObject wifi = obj.optJSONObject("wifi");
            if (wifi != null) {
                renderNetCard(wifi, wifiState, wifiShare, wifiProgress, wifiMetrics, wifiPeer, R.color.bt_wifi);
            }
            JSONObject cell = obj.optJSONObject("cell");
            if (cell != null) {
                renderNetCard(cell, cellState, cellShare, cellProgress, cellMetrics, cellPeer, R.color.bt_cell);
            }

            JSONArray recent = obj.optJSONArray("recent");
            if (recent != null && recent.length() > 0) {
                StringBuilder sb = new StringBuilder();
                for (int i = 0; i < recent.length(); i++) {
                    if (i > 0) sb.append('\n');
                    sb.append(recent.optString(i));
                }
                activityLog.setText(sb.toString());
            }

            if (!running && isRunning) {
                isRunning = false;
                actionButton.setEnabled(true);
                actionButton.setText(R.string.action_start_download);
                actionButton.setBackgroundTintList(
                        ContextCompat.getColorStateList(this, R.color.bt_accent)
                );
                setControlsEnabled(true);
                uiHandler.removeCallbacks(pollTask);
            }
        } catch (Exception e) {
            Log.e(TAG, "Failed to parse snapshot JSON", e);
        }
    }

    @SuppressLint("SetTextI18n")
    private void renderNetCard(
            JSONObject net,
            TextView stateView,
            TextView shareView,
            LinearProgressIndicator bar,
            TextView metricsView,
            TextView peerView,
            int activeColorRes
    ) {
        boolean available = net.optBoolean("available", false);
        long bytes = net.optLong("bytes", 0);
        double sharePct = net.optDouble("sharePct", 0.0);
        long rttMs = net.optLong("rttMs", 0);
        int pipeline = net.optInt("pipeline", 0);
        String decision = net.optString("decision", "Waiting");
        String peer = net.optString("peer", "");

        stateView.setText(decision);
        int color = "Active".equals(decision) && available ? activeColorRes
                : decision.contains("quota") ? R.color.bt_warn
                : R.color.bt_text_muted;
        stateView.setTextColor(ContextCompat.getColor(this, color));

        shareView.setText(String.format(Locale.US, "%.1f%%", sharePct));
        bar.setProgress((int) Math.round(sharePct * 10.0));

        String rttStr = rttMs > 0 ? (rttMs + " ms") : "—";
        metricsView.setText(String.format(
                Locale.US,
                "%.2f MB  ·  RTT %s  ·  Pipe %d",
                bytes / (1024.0 * 1024.0),
                rttStr,
                pipeline
        ));
        peerView.setText(peer.isEmpty() ? "Peer: idle" : "Peer: " + peer);
    }

    private long currentHandle(@Nullable Network network) {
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

    @Override
    protected void onStart() {
        super.onStart();
        networkMonitor.start();
        refreshIdleNetworkBadges(
                currentHandle(networkMonitor.getWifiNetwork()),
                currentHandle(networkMonitor.getCellNetwork())
        );
    }

    @Override
    protected void onStop() {
        super.onStop();
        uiHandler.removeCallbacks(pollTask);
        networkMonitor.stop();
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        if (isRunning) {
            NativeEngine.stopMultiDownload();
        }
    }
}
