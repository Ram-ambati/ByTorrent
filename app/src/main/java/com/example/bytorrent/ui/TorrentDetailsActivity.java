package com.example.bytorrent.ui;

import android.annotation.SuppressLint;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.LayoutInflater;
import android.view.View;
import android.widget.ImageButton;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import androidx.annotation.Nullable;
import androidx.appcompat.app.AppCompatActivity;
import androidx.core.content.ContextCompat;
import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;

import com.example.bytorrent.R;
import com.example.bytorrent.data.AppSettings;
import com.example.bytorrent.data.DownloadRecord;
import com.example.bytorrent.data.DownloadRepository;
import com.example.bytorrent.data.MagnetUtil;
import com.example.bytorrent.engine.NativeEngine;
import com.example.bytorrent.service.DownloadService;
import com.example.bytorrent.storage.StorageHelper;
import com.google.android.material.button.MaterialButton;
import com.google.android.material.dialog.MaterialAlertDialogBuilder;
import com.google.android.material.progressindicator.LinearProgressIndicator;
import com.google.android.material.tabs.TabLayout;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.File;
import java.util.Locale;

/**
 * Tabbed Torrent Details screen:
 * Status · Network · Files (dynamic clickable list launching Media3 stream/local preview or export) ·
 * Pieces (real sampled PieceMapView) · Peers & Scheduler Events.
 */
public class TorrentDetailsActivity extends AppCompatActivity {

    public static final String EXTRA_INFO_HASH = "info_hash";

    private final Handler handler = new Handler(Looper.getMainLooper());
    private DownloadRepository repository;
    private AppSettings settings;
    private String infoHash;
    private DownloadRecord record;

    private TextView toolbarTitle;
    private ImageButton playPauseBtn;
    private View[] tabPanels;
    private int selectedTab = 0;

    private TextView statusPill;
    private TextView bigPct;
    private LinearProgressIndicator progressBar;
    private TextView speedSummary;
    private TextView gridDown;
    private TextView gridRemain;
    private TextView gridWifi;
    private TextView gridCell;
    private TextView infoHashView;

    private TextView netSummary;
    private TextView filesEmpty;
    private LinearLayout filesContainer;
    private TextView piecesHeader;
    private PieceMapView pieceMap;
    private TextView peersText;

    private String lastRenderedFilesSignature = "";

    private final Runnable tick = new Runnable() {
        @Override
        public void run() {
            render();
            if (DownloadService.isActive()) {
                handler.postDelayed(this, 300L);
            }
        }
    };

    @Override
    protected void onCreate(@Nullable Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_torrent_details);
        View root = findViewById(R.id.det_root);
        ViewCompat.setOnApplyWindowInsetsListener(root, (v, insets) -> {
            Insets bars = insets.getInsets(WindowInsetsCompat.Type.systemBars());
            v.setPadding(bars.left, bars.top, bars.right, bars.bottom);
            return insets;
        });

        repository = new DownloadRepository(this);
        settings = new AppSettings(this);
        infoHash = getIntent().getStringExtra(EXTRA_INFO_HASH);

        toolbarTitle = findViewById(R.id.det_toolbar_title);
        playPauseBtn = findViewById(R.id.det_btn_play_pause);
        findViewById(R.id.det_btn_back).setOnClickListener(v -> finish());
        findViewById(R.id.det_btn_delete).setOnClickListener(v -> confirmDelete());

        playPauseBtn.setOnClickListener(v -> toggleCurrentTorrent());

        tabPanels = new View[]{
                findViewById(R.id.tab_status_view),
                findViewById(R.id.tab_network_view),
                findViewById(R.id.tab_files_view),
                findViewById(R.id.tab_pieces_view),
                findViewById(R.id.tab_peers_view)
        };

        TabLayout tabs = findViewById(R.id.det_tabs);
        tabs.addOnTabSelectedListener(new TabLayout.OnTabSelectedListener() {
            @Override
            public void onTabSelected(TabLayout.Tab tab) {
                selectedTab = tab.getPosition();
                for (int i = 0; i < tabPanels.length; i++) {
                    tabPanels[i].setVisibility(i == selectedTab ? View.VISIBLE : View.GONE);
                }
            }

            @Override
            public void onTabUnselected(TabLayout.Tab tab) {}

            @Override
            public void onTabReselected(TabLayout.Tab tab) {}
        });

        statusPill = findViewById(R.id.det_status_pill);
        bigPct = findViewById(R.id.det_big_pct);
        progressBar = findViewById(R.id.det_progress_bar);
        speedSummary = findViewById(R.id.det_speed_summary);
        gridDown = findViewById(R.id.det_grid_downloaded);
        gridRemain = findViewById(R.id.det_grid_remaining);
        gridWifi = findViewById(R.id.det_grid_wifi);
        gridCell = findViewById(R.id.det_grid_cell);
        infoHashView = findViewById(R.id.det_info_hash);

        netSummary = findViewById(R.id.det_net_summary);
        filesEmpty = findViewById(R.id.det_files_empty);
        filesContainer = findViewById(R.id.det_files_container);
        piecesHeader = findViewById(R.id.det_pieces_header);
        pieceMap = findViewById(R.id.det_piece_map);
        peersText = findViewById(R.id.det_peers_text);
    }

    @Override
    protected void onStart() {
        super.onStart();
        repository.getByHashAsync(infoHash, rec -> {
            record = rec;
            runOnUiThread(() -> {
                render();
                if (DownloadService.isActive()) {
                    handler.removeCallbacks(tick);
                    handler.post(tick);
                }
            });
        });
    }

    @Override
    protected void onStop() {
        super.onStop();
        handler.removeCallbacks(tick);
    }

    private void toggleCurrentTorrent() {
        JSONObject snap = findSessionSnapshot();
        boolean running = snap != null ? snap.optBoolean("running", false)
                : (record != null && DownloadRecord.STATUS_DOWNLOADING.equals(record.status));

        if (running && infoHash != null) {
            startService(DownloadService.buildPauseOneIntent(this, infoHash));
            handler.postDelayed(this::reloadAndRender, 300L);
            return;
        }
        if (record == null) return;

        if (MagnetUtil.isMagnetUri(record.sourceUri)) {
            File out = !record.outDir.isEmpty() ? new File(record.outDir)
                    : new File(settings.resolveDownloadsRoot(this), record.infoHash);
            ContextCompat.startForegroundService(this, DownloadService.buildMagnetStartIntent(
                    this, record.infoHash, record.sourceUri, record.name, out.getAbsolutePath(), -1
            ));
        } else if (!record.outDir.isEmpty() && new File(record.outDir, "source.torrent").exists()) {
            ContextCompat.startForegroundService(this, DownloadService.buildTorrentFileStartIntent(
                    this, record.infoHash, new File(record.outDir, "source.torrent").getAbsolutePath(),
                    record.name, record.outDir, -1
            ));
        } else if (!record.outDir.isEmpty() && new File(record.outDir, "metadata.torrent").exists()) {
            int limit = "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c".equals(record.infoHash) ? 16 : -1;
            ContextCompat.startForegroundService(this, DownloadService.buildTorrentFileStartIntent(
                    this, record.infoHash, new File(record.outDir, "metadata.torrent").getAbsolutePath(),
                    record.name, record.outDir, limit
            ));
        } else {
            ContextCompat.startForegroundService(this, DownloadService.buildStartIntent(
                    this, "big-buck-bunny.torrent", record.trackerUrl,
                    Math.max(1, record.targetPieces), record.outDir,
                    settings.getNetworkMode(), settings.getCellularQuotaBytes(), record.infoHash
            ));
        }
        handler.removeCallbacks(tick);
        handler.postDelayed(tick, 300L);
    }

    private void reloadAndRender() {
        repository.getByHashAsync(infoHash, rec -> {
            record = rec;
            runOnUiThread(this::render);
        });
    }

    private void confirmDelete() {
        new MaterialAlertDialogBuilder(this)
                .setTitle("Remove torrent?")
                .setMessage("Stop download and delete checkpoint & downloaded files from disk?")
                .setPositiveButton("Delete", (d, w) -> {
                    handler.removeCallbacks(tick);
                    if (infoHash != null) {
                        String dir = record != null ? record.outDir : null;
                        DownloadService.deleteTorrent(this, repository, infoHash, dir);
                    }
                    Toast.makeText(this, "Torrent removed", Toast.LENGTH_SHORT).show();
                    finish();
                })
                .setNegativeButton("Cancel", null)
                .show();
    }

    @Nullable
    private JSONObject findSessionSnapshot() {
        try {
            JSONObject wrapper = new JSONObject(NativeEngine.getAllSnapshotsJson());
            JSONArray arr = wrapper.optJSONArray("sessions");
            if (arr != null && infoHash != null) {
                for (int i = 0; i < arr.length(); i++) {
                    JSONObject o = arr.optJSONObject(i);
                    if (o != null && infoHash.equals(o.optString("id"))) {
                        return o;
                    }
                }
            }
        } catch (Exception ignored) {
        }
        return null;
    }

    @SuppressLint("SetTextI18n")
    private void render() {
        JSONObject snap = findSessionSnapshot();
        boolean running = snap != null && snap.optBoolean("running", false);

        String name = record != null ? record.name : "Torrent";
        String hash = record != null ? record.infoHash : (infoHash != null ? infoHash : "—");
        int verified = record != null ? record.verifiedPieces : 0;
        int target = record != null ? record.targetPieces : 0;
        long bytes = record != null ? record.bytesDownloaded : 0;
        long targetBytes = record != null ? record.targetBytes : 0;
        long wb = record != null ? record.wifiBytes : 0;
        long cb = record != null ? record.cellBytes : 0;
        double mbps = 0.0;
        String status = record != null ? record.status : "READY";
        String pMap = record != null ? record.pieceMap : "";
        String filesJsonStr = record != null ? record.filesJson : "[]";

        if (snap != null) {
            String sName = snap.optString("torrent", "");
            if (!sName.isEmpty()) name = sName;
            String ih = snap.optString("infoHash", "");
            if (!ih.isEmpty()) hash = ih;
            verified = snap.optInt("verified", verified);
            target = snap.optInt("target", target);
            bytes = snap.optLong("totalBytes", bytes);
            targetBytes = snap.optLong("targetBytes", targetBytes);
            mbps = snap.optDouble("combinedMbps", 0.0);
            status = snap.optString("status", status);
            String sm = snap.optString("pieceMap", "");
            if (!sm.isEmpty()) pMap = sm;
            JSONArray fa = snap.optJSONArray("files");
            if (fa != null && fa.length() > 0) filesJsonStr = fa.toString();
            JSONObject w = snap.optJSONObject("wifi");
            JSONObject c = snap.optJSONObject("cell");
            if (w != null) wb = w.optLong("bytes", wb);
            if (c != null) cb = c.optLong("bytes", cb);
        }

        double pct = target > 0 ? Math.min(100.0, (verified * 100.0) / target) : 0.0;
        toolbarTitle.setText(name);
        playPauseBtn.setImageResource(running ? R.drawable.ic_pause : R.drawable.ic_play);
        statusPill.setText(status);
        bigPct.setText(String.format(Locale.US, "%.1f%%", pct));
        progressBar.setIndeterminate(running && target == 0);
        if (target > 0) {
            progressBar.setProgress((int) Math.round(pct * 10.0));
        }
        speedSummary.setText(String.format(
                Locale.US,
                "%.2f Mbps ↓ · 0.00 Mbps ↑ · %d / %d pieces",
                mbps, verified, Math.max(0, target)
        ));

        gridDown.setText(formatSize(bytes) + " / " + formatSize(targetBytes));
        gridRemain.setText(formatSize(Math.max(0L, targetBytes - bytes)));
        long sumNet = Math.max(1L, wb + cb);
        gridWifi.setText(String.format(Locale.US, "%s (%.0f%%)", formatSize(wb), (wb * 100.0) / sumNet));
        gridCell.setText(String.format(Locale.US, "%s (%.0f%%)", formatSize(cb), (cb * 100.0) / sumNet));
        infoHashView.setText(hash);

        netSummary.setText(formatNetworkDetail(snap, wb, cb));
        renderFilesTab(filesJsonStr, running);
        piecesHeader.setText(String.format(
                Locale.US,
                "Verified: %d / %d pieces (bitmap buckets: %d)",
                verified, Math.max(0, target), pMap.length()
        ));
        pieceMap.setPieceBitmap(pMap, verified, Math.max(1, target), running);
        peersText.setText(formatPeersDetail(snap));
    }

    @SuppressLint("SetTextI18n")
    private void renderFilesTab(String filesJsonStr, boolean running) {
        String sig = filesJsonStr + "|" + running;
        if (sig.equals(lastRenderedFilesSignature) && filesContainer.getChildCount() > 0) {
            return;
        }
        lastRenderedFilesSignature = sig;

        filesContainer.removeAllViews();
        try {
            JSONArray arr = new JSONArray(filesJsonStr);
            if (arr.length() == 0) {
                filesEmpty.setVisibility(View.VISIBLE);
                return;
            }
            filesEmpty.setVisibility(View.GONE);
            LayoutInflater inflater = LayoutInflater.from(this);

            for (int i = 0; i < arr.length(); i++) {
                JSONObject f = arr.optJSONObject(i);
                if (f == null) continue;
                int fileIndex = f.optInt("index", i);
                String fname = f.optString("name", "file");
                String relPath = f.optString("relPath", fname);
                long size = f.optLong("size", 0);
                double pct = f.optDouble("progressPct", 0.0);
                boolean playable = f.optBoolean("streamable", false);

                View row = inflater.inflate(R.layout.item_file_row, filesContainer, false);
                ImageView icon = row.findViewById(R.id.file_icon);
                TextView title = row.findViewById(R.id.file_title);
                TextView sub = row.findViewById(R.id.file_subtitle);
                MaterialButton btn = row.findViewById(R.id.file_action_btn);

                title.setText(fname);
                sub.setText(String.format(Locale.US, "%s · %.0f%%", formatSize(size), pct));
                icon.setImageResource(playable ? R.drawable.ic_movie : R.drawable.ic_doc);
                icon.setImageTintList(ContextCompat.getColorStateList(this,
                        playable ? R.color.bt_accent : R.color.bt_cell));

                btn.setText(playable ? "Preview" : "Export");
                View.OnClickListener click = v -> onFileTap(fileIndex, fname, relPath, playable);
                row.setOnClickListener(click);
                btn.setOnClickListener(click);
                filesContainer.addView(row);
            }
        } catch (Exception e) {
            filesEmpty.setVisibility(View.VISIBLE);
        }
    }

    private void onFileTap(int fileIndex, String fname, String relPath, boolean playable) {
        File local = (record != null && !record.outDir.isEmpty())
                ? new File(record.outDir, relPath) : null;

        if (playable) {
            if (local != null && local.exists()
                    && record != null && DownloadRecord.STATUS_COMPLETED.equals(record.status)) {
                openPlayer(local.getAbsolutePath(), fname);
                return;
            }
            if (infoHash == null) return;
            Toast.makeText(this, "Starting loopback Media3 stream...", Toast.LENGTH_SHORT).show();
            new Thread(() -> {
                String url = NativeEngine.seekStream(infoHash, fileIndex, 0L);
                runOnUiThread(() -> {
                    if (url != null && !url.isEmpty()) {
                        openPlayer(url, fname);
                    } else if (local != null && local.exists()) {
                        openPlayer(local.getAbsolutePath(), fname);
                    } else {
                        Toast.makeText(this, "Start/resume download first to stream", Toast.LENGTH_SHORT).show();
                    }
                });
            }, "det-stream-thread").start();
        } else {
            if (local == null || !local.exists()) {
                Toast.makeText(this, "File not yet written on disk", Toast.LENGTH_SHORT).show();
                return;
            }
            new Thread(() -> {
                try {
                    Uri uri = StorageHelper.exportToDownloads(this, local, fname, "application/octet-stream");
                    runOnUiThread(() -> Toast.makeText(this, "Exported: " + uri, Toast.LENGTH_LONG).show());
                } catch (Exception e) {
                    runOnUiThread(() -> Toast.makeText(this, "Export failed: " + e.getMessage(), Toast.LENGTH_LONG).show());
                }
            }).start();
        }
    }

    private void openPlayer(String uriOrPath, String title) {
        Intent i = new Intent(this, PlayerActivity.class);
        i.putExtra(PlayerActivity.EXTRA_URI, uriOrPath);
        i.putExtra(PlayerActivity.EXTRA_TITLE, title);
        startActivity(i);
    }

    private String formatSize(long bytes) {
        if (bytes >= 1024L * 1024L * 1024L) {
            return String.format(Locale.US, "%.2f GB", bytes / (1024.0 * 1024.0 * 1024.0));
        }
        return String.format(Locale.US, "%.2f MB", bytes / (1024.0 * 1024.0));
    }

    private String formatNetworkDetail(@Nullable JSONObject snap, long wb, long cb) {
        if (snap == null) {
            return String.format(
                    Locale.US,
                    "Wi-Fi total    : %s\nCellular total : %s\nTracker / Source : %s",
                    formatSize(wb),
                    formatSize(cb),
                    record != null && !record.sourceUri.isEmpty() ? "Magnet/Swarm" : "—"
            );
        }
        JSONObject w = snap.optJSONObject("wifi");
        JSONObject c = snap.optJSONObject("cell");
        StringBuilder sb = new StringBuilder();
        if (w != null) {
            sb.append(String.format(Locale.US,
                    "Wi-Fi: %s (%.1f%%) · %.2f Mbps · RTT %d ms · Pipe %d · %s\n",
                    formatSize(w.optLong("bytes")),
                    w.optDouble("sharePct"),
                    w.optDouble("speedMbps"),
                    w.optLong("rttMs"),
                    w.optInt("pipeline"),
                    w.optString("decision")
            ));
        }
        if (c != null) {
            sb.append(String.format(Locale.US,
                    "Cell : %s (%.1f%%) · %.2f Mbps · RTT %d ms · Pipe %d · %s\n",
                    formatSize(c.optLong("bytes")),
                    c.optDouble("sharePct"),
                    c.optDouble("speedMbps"),
                    c.optLong("rttMs"),
                    c.optInt("pipeline"),
                    c.optString("decision")
            ));
        }
        sb.append(String.format(
                Locale.US,
                "Trackers: %d · Active peers: %d · DHT nodes: %d",
                snap.optInt("trackersCount"),
                snap.optInt("peersCount"),
                snap.optInt("dhtNodes")
        ));
        return sb.toString();
    }

    private String formatPeersDetail(@Nullable JSONObject snap) {
        if (snap == null) return "Start download to inspect live peer endpoints, DHT nodes & events.";
        StringBuilder sb = new StringBuilder();
        JSONObject w = snap.optJSONObject("wifi");
        JSONObject c = snap.optJSONObject("cell");
        sb.append("Wi-Fi Peer    : ").append(w != null && !w.optString("peer").isEmpty() ? w.optString("peer") : "idle").append('\n');
        sb.append("Cellular Peer : ").append(c != null && !c.optString("peer").isEmpty() ? c.optString("peer") : "idle").append("\n");
        sb.append("DHT Nodes     : ").append(snap.optInt("dhtNodes")).append("\n\n");
        JSONArray recent = snap.optJSONArray("recent");
        if (recent != null) {
            for (int i = 0; i < recent.length(); i++) {
                sb.append("• ").append(recent.optString(i)).append('\n');
            }
        }
        return sb.toString().trim();
    }
}
