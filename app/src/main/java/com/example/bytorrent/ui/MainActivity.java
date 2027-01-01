package com.example.bytorrent.ui;

import android.Manifest;
import android.annotation.SuppressLint;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.PackageManager;
import android.net.Network;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.View;
import android.widget.TextView;
import android.widget.Toast;

import androidx.activity.result.ActivityResultLauncher;
import androidx.activity.result.contract.ActivityResultContracts;
import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.appcompat.app.AppCompatActivity;
import androidx.core.app.ActivityCompat;
import androidx.core.content.ContextCompat;
import androidx.core.graphics.Insets;
import androidx.core.view.GravityCompat;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;
import androidx.drawerlayout.widget.DrawerLayout;
import androidx.fragment.app.Fragment;

import com.example.bytorrent.R;
import com.example.bytorrent.data.AppSettings;
import com.example.bytorrent.data.DownloadRecord;
import com.example.bytorrent.data.DownloadRepository;
import com.example.bytorrent.data.MagnetUtil;
import com.example.bytorrent.engine.NativeEngine;
import com.example.bytorrent.network.NetworkMonitor;
import com.example.bytorrent.service.DownloadService;
import com.google.android.material.bottomnavigation.BottomNavigationView;
import com.google.android.material.chip.ChipGroup;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * Calm Material 3 4-tab shell (`Torrents · Files · Network · Settings`), utilitarian navigation drawer,
 * browser `magnet:` / `.torrent` intent handler, and live Rust snapshot polling coordinator.
 */
public class MainActivity extends AppCompatActivity implements MainHost {

    private static final String TAG = "ByTorrentUI";
    private static final String TRACKER_URL = "http://tracker.opentrackr.org:1337/announce";
    private static final String SAMPLE_ASSET = "big-buck-bunny.torrent";
    private static final String SAMPLE_INFO_HASH = "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c";
    private static final int SAMPLE_PIECES = 16;
    private static final long POLL_MS = 300L;
    private static final int REQ_NOTIFICATIONS = 1001;

    private NetworkMonitor networkMonitor;
    private DownloadRepository repository;
    private AppSettings settings;
    private final Handler uiHandler = new Handler(Looper.getMainLooper());

    private DrawerLayout drawerLayout;
    private BottomNavigationView bottomNav;
    private TextView drawerStatsText;
    private ChipGroup drawerModeGroup;

    private boolean isRunning = false;
    private JSONObject latestSnapshot;
    private final Map<String, JSONObject> liveSnapshots = new HashMap<>();
    private List<DownloadRecord> cachedRecords = new ArrayList<>();
    private String lastProbeOutput = "";
    private Fragment activeFragment;
    private AddTorrentBottomSheet openSheet;
    private boolean updatingDrawerMode = false;

    private final ActivityResultLauncher<String[]> pickTorrentLauncher =
            registerForActivityResult(new ActivityResultContracts.OpenDocument(), uri -> {
                if (uri != null) {
                    handleIncomingTorrentUri(uri);
                }
            });

    private final BroadcastReceiver serviceStateReceiver = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            isRunning = DownloadService.isActive();
            uiHandler.removeCallbacks(pollTask);
            if (isRunning) {
                uiHandler.post(pollTask);
            }
            reloadRecordsAndRender();
        }
    };

    private final Runnable pollTask = new Runnable() {
        @Override
        public void run() {
            try {
                refreshLiveSnapshotsFromEngine();
                renderDrawerStats();
                renderActiveFragment();

                if (!isRunning && !DownloadService.isActive()) {
                    reloadRecordsAndRender();
                    return;
                }
            } catch (Exception e) {
                Log.w(TAG, "Snapshot poll failed", e);
            }
            if (isRunning || DownloadService.isActive()) {
                uiHandler.postDelayed(this, POLL_MS);
            }
        }
    };

    @Override
    protected void onCreate(@Nullable Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_main);
        applyEdgeToEdgeInsets();

        drawerLayout = findViewById(R.id.drawer_layout);
        bottomNav = findViewById(R.id.bottom_nav);
        drawerStatsText = findViewById(R.id.drawer_stats_text);
        drawerModeGroup = findViewById(R.id.drawer_mode_group);

        settings = new AppSettings(this);
        repository = new DownloadRepository(this);
        networkMonitor = new NetworkMonitor(this, (label, status) -> runOnUiThread(() -> {
            long wh = getWifiHandle();
            long ch = getCellHandle();
            if (isRunning) {
                NativeEngine.updateNetworks(wh, ch);
            }
            renderDrawerStats();
            renderActiveFragment();
        }));

        setupDrawerControls();
        setupBottomNavigation(savedInstanceState);
        requestNotificationPermissionIfNeeded();
        if (!DownloadService.isActive()) {
            repository.reconcileStaleStatesThenLoadAll(records -> {
                cachedRecords = records != null ? records : new ArrayList<>();
                runOnUiThread(() -> {
                    renderDrawerStats();
                    syncDrawerModeSelection();
                    renderActiveFragment();
                });
            });
        } else {
            reloadRecordsAndRender();
        }
        handleIncomingIntent(getIntent());
    }

    @Override
    protected void onNewIntent(@NonNull Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        handleIncomingIntent(intent);
    }

    private void handleIncomingIntent(@Nullable Intent intent) {
        if (intent == null || !Intent.ACTION_VIEW.equals(intent.getAction())) return;
        Uri data = intent.getData();
        if (data == null) return;

        String raw = data.toString();
        String scheme = data.getScheme() != null ? data.getScheme().toLowerCase(Locale.US) : "";
        bottomNav.setSelectedItemId(R.id.nav_torrents);

        if ("magnet".equals(scheme)) {
            Toast.makeText(this, "Magnet link received", Toast.LENGTH_SHORT).show();
            openAddTorrentSheet(raw);
        } else {
            handleIncomingTorrentUri(data);
        }
    }

    private void handleIncomingTorrentUri(Uri uri) {
        new Thread(() -> {
            try (InputStream in = getContentResolver().openInputStream(uri)) {
                if (in == null) {
                    runOnUiThread(() -> Toast.makeText(this, "Cannot open .torrent file", Toast.LENGTH_SHORT).show());
                    return;
                }
                ByteArrayOutputStream bos = new ByteArrayOutputStream();
                byte[] buf = new byte[8192];
                int n;
                while ((n = in.read(buf)) != -1) {
                    bos.write(buf, 0, n);
                    if (bos.size() > 24 * 1024 * 1024) {
                        throw new IllegalStateException("Torrent file too large");
                    }
                }
                byte[] bytes = bos.toByteArray();
                String key = "tor_" + MagnetUtil.sha1Hex(bytes).substring(0, 16);
                File outDir = new File(settings.resolveDownloadsRoot(this), key);
                if (!outDir.exists()) //noinspection ResultOfMethodCallIgnored
                    outDir.mkdirs();
                File cachedTorrent = new File(outDir, "source.torrent");
                try (FileOutputStream fos = new FileOutputStream(cachedTorrent)) {
                    fos.write(bytes);
                }

                String displayName = uri.getLastPathSegment();
                if (displayName != null && displayName.contains("/")) {
                    displayName = displayName.substring(displayName.lastIndexOf('/') + 1);
                }
                final String finalName = (displayName != null && !displayName.isEmpty()) ? displayName : key;

                runOnUiThread(() -> {
                    Intent startIntent = DownloadService.buildTorrentFileStartIntent(
                            this,
                            key,
                            cachedTorrent.getAbsolutePath(),
                            finalName,
                            outDir.getAbsolutePath(),
                            -1 // full torrent!
                    );
                    launchForegroundDownload(startIntent);
                    Toast.makeText(this, "Starting " + finalName, Toast.LENGTH_SHORT).show();
                });
            } catch (Exception e) {
                Log.w(TAG, "Failed opening .torrent URI", e);
                runOnUiThread(() -> Toast.makeText(this, "Failed reading .torrent file", Toast.LENGTH_SHORT).show());
            }
        }, "open-torrent-thread").start();
    }

    private void refreshLiveSnapshotsFromEngine() {
        try {
            JSONObject wrapper = new JSONObject(NativeEngine.getAllSnapshotsJson());
            JSONArray sessions = wrapper.optJSONArray("sessions");
            liveSnapshots.clear();
            boolean anyRunning = false;
            JSONObject first = null;
            if (sessions != null) {
                for (int i = 0; i < sessions.length(); i++) {
                    JSONObject obj = sessions.optJSONObject(i);
                    if (obj == null) continue;
                    String id = obj.optString("id", "");
                    if (!id.isEmpty()) {
                        liveSnapshots.put(id, obj);
                    }
                    if (first == null || obj.optBoolean("running", false)) {
                        first = obj;
                    }
                    if (obj.optBoolean("running", false)) {
                        anyRunning = true;
                    }
                }
            }
            if (first != null) {
                latestSnapshot = first;
            } else {
                latestSnapshot = new JSONObject(NativeEngine.getDownloadSnapshot());
                anyRunning = latestSnapshot.optBoolean("running", false);
            }
            isRunning = anyRunning || DownloadService.isActive();
        } catch (Exception ignored) {
        }
    }

    private void applyEdgeToEdgeInsets() {
        View root = findViewById(R.id.root_container);
        ViewCompat.setOnApplyWindowInsetsListener(root, (v, insets) -> {
            Insets bars = insets.getInsets(WindowInsetsCompat.Type.systemBars());
            v.setPadding(bars.left, bars.top, bars.right, bars.bottom);
            return insets;
        });
    }

    private void setupDrawerControls() {
        findViewById(R.id.drawer_nav_torrents).setOnClickListener(v -> {
            bottomNav.setSelectedItemId(R.id.nav_torrents);
            drawerLayout.closeDrawer(GravityCompat.START);
        });
        findViewById(R.id.drawer_nav_files).setOnClickListener(v -> {
            bottomNav.setSelectedItemId(R.id.nav_files);
            drawerLayout.closeDrawer(GravityCompat.START);
        });
        findViewById(R.id.drawer_nav_network).setOnClickListener(v -> {
            bottomNav.setSelectedItemId(R.id.nav_network);
            drawerLayout.closeDrawer(GravityCompat.START);
        });
        findViewById(R.id.drawer_nav_add).setOnClickListener(v -> {
            drawerLayout.closeDrawer(GravityCompat.START);
            openAddTorrentSheet(null);
        });
        findViewById(R.id.drawer_nav_settings).setOnClickListener(v -> {
            bottomNav.setSelectedItemId(R.id.nav_settings);
            drawerLayout.closeDrawer(GravityCompat.START);
        });

        drawerModeGroup.setOnCheckedStateChangeListener((g, ids) -> {
            if (updatingDrawerMode) return;
            int id = g.getCheckedChipId();
            if (id == R.id.drawer_chip_wifi) {
                settings.setNetworkMode(AppSettings.MODE_WIFI_ONLY);
            } else if (id == R.id.drawer_chip_cell) {
                settings.setNetworkMode(AppSettings.MODE_CELL_ONLY);
            } else {
                settings.setNetworkMode(AppSettings.MODE_COMBINED);
            }
            renderDrawerStats();
            renderActiveFragment();
        });
        syncDrawerModeSelection();
    }

    private void syncDrawerModeSelection() {
        if (drawerModeGroup == null) return;
        updatingDrawerMode = true;
        int m = settings.getNetworkMode();
        if (m == AppSettings.MODE_WIFI_ONLY) drawerModeGroup.check(R.id.drawer_chip_wifi);
        else if (m == AppSettings.MODE_CELL_ONLY) drawerModeGroup.check(R.id.drawer_chip_cell);
        else drawerModeGroup.check(R.id.drawer_chip_combined);
        updatingDrawerMode = false;
    }

    private void setupBottomNavigation(@Nullable Bundle savedInstanceState) {
        bottomNav.setOnItemSelectedListener(item -> {
            int id = item.getItemId();
            Fragment next;
            if (id == R.id.nav_files) {
                next = new FilesFragment();
            } else if (id == R.id.nav_network) {
                next = new NetworkMonitorFragment();
            } else if (id == R.id.nav_settings) {
                next = new SettingsFragment();
            } else {
                next = new TorrentsFragment();
            }
            activeFragment = next;
            getSupportFragmentManager()
                    .beginTransaction()
                    .replace(R.id.fragment_container, next)
                    .commit();
            return true;
        });

        if (savedInstanceState == null) {
            bottomNav.setSelectedItemId(R.id.nav_torrents);
        }
    }

    private void requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            if (ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS)
                    != PackageManager.PERMISSION_GRANTED) {
                ActivityCompat.requestPermissions(
                        this,
                        new String[]{Manifest.permission.POST_NOTIFICATIONS},
                        REQ_NOTIFICATIONS
                );
            }
        }
    }

    private void reloadRecordsAndRender() {
        repository.getAllAsync(records -> {
            cachedRecords = records != null ? records : new ArrayList<>();
            runOnUiThread(() -> {
                renderDrawerStats();
                syncDrawerModeSelection();
                renderActiveFragment();
            });
        });
    }

    @SuppressLint("SetTextI18n")
    private void renderDrawerStats() {
        if (drawerStatsText == null) return;
        String wStatus = getWifiHandle() != 0 ? "Connected" : "Offline";
        String cStatus = getCellHandle() != 0 ? "Connected" : "Offline";
        double totalMbps = 0.0;
        for (JSONObject obj : liveSnapshots.values()) {
            if (obj.optBoolean("running", false)) {
                totalMbps += obj.optDouble("combinedMbps", 0.0);
            }
        }
        String portText = settings.isRandomPortEnabled() ? "Auto" : String.valueOf(settings.getListenPort());
        drawerStatsText.setText(String.format(
                Locale.US,
                "Wi-Fi: %s · Cell: %s\nMode: %s · DHT %s · Port %s\nTotal Down: ↓ %.2f Mbps",
                wStatus, cStatus, settings.getNetworkModeLabel(),
                settings.isDhtEnabled() ? "On" : "Off",
                portText,
                totalMbps
        ));
    }

    private void renderActiveFragment() {
        if (activeFragment instanceof TorrentsFragment) {
            ((TorrentsFragment) activeFragment).render();
        } else if (activeFragment instanceof FilesFragment) {
            ((FilesFragment) activeFragment).render();
        } else if (activeFragment instanceof NetworkMonitorFragment) {
            ((NetworkMonitorFragment) activeFragment).render();
        } else if (activeFragment instanceof SettingsFragment) {
            ((SettingsFragment) activeFragment).render();
        }
    }

    @Override
    protected void onStart() {
        super.onStart();
        ContextCompat.registerReceiver(
                this,
                serviceStateReceiver,
                new IntentFilter(DownloadService.ACTION_STATE_CHANGED),
                ContextCompat.RECEIVER_NOT_EXPORTED
        );
        networkMonitor.start();
        refreshLiveSnapshotsFromEngine();
        reloadRecordsAndRender();
        if (isRunning || DownloadService.isActive()) {
            uiHandler.removeCallbacks(pollTask);
            uiHandler.post(pollTask);
        }
    }

    @Override
    protected void onStop() {
        super.onStop();
        try {
            unregisterReceiver(serviceStateReceiver);
        } catch (IllegalArgumentException ignored) {
        }
        uiHandler.removeCallbacks(pollTask);
        networkMonitor.stop();
    }

    private void launchForegroundDownload(Intent intent) {
        ContextCompat.startForegroundService(this, intent);
        isRunning = true;
        uiHandler.removeCallbacks(pollTask);
        uiHandler.postDelayed(pollTask, 350L);
        uiHandler.postDelayed(this::reloadRecordsAndRender, 500L);
    }

    // --- MainHost ---

    @Override
    public void startFullMagnet(String magnetUri) {
        String trimmed = magnetUri != null ? magnetUri.trim() : "";
        if (!MagnetUtil.isMagnetUri(trimmed)) {
            Toast.makeText(this, "Enter a valid magnet:? URI", Toast.LENGTH_SHORT).show();
            return;
        }
        String key = MagnetUtil.extractKey(trimmed);
        String name = MagnetUtil.extractDisplayName(trimmed);
        File outDir = new File(settings.resolveDownloadsRoot(this), key);

        Intent intent = DownloadService.buildMagnetStartIntent(
                this,
                key,
                trimmed,
                name,
                outDir.getAbsolutePath(),
                -1 // Full real download: ALL pieces!
        );
        launchForegroundDownload(intent);
        bottomNav.setSelectedItemId(R.id.nav_torrents);
    }

    @Override
    public void pickAndOpenTorrentFile() {
        pickTorrentLauncher.launch(new String[]{
                "application/x-bittorrent",
                "application/torrent",
                "application/octet-stream",
                "*/*"
        });
    }

    @Override
    public void startOrResumeSample() {
        File outDir = new File(settings.resolveDownloadsRoot(this), "m7_live");
        Intent intent = DownloadService.buildStartIntent(
                this,
                SAMPLE_ASSET,
                TRACKER_URL,
                SAMPLE_PIECES,
                outDir.getAbsolutePath(),
                settings.getNetworkMode(),
                settings.getCellularQuotaBytes(),
                SAMPLE_INFO_HASH
        );
        launchForegroundDownload(intent);
        bottomNav.setSelectedItemId(R.id.nav_torrents);
    }

    @Override
    public void toggleTorrent(DownloadRecord rec) {
        JSONObject snap = liveSnapshots.get(rec.infoHash);
        boolean rowRunning = snap != null
                ? snap.optBoolean("running", false)
                : (DownloadRecord.STATUS_DOWNLOADING.equals(rec.status)
                        || DownloadRecord.STATUS_RESOLVING.equals(rec.status));

        if (rowRunning) {
            startService(DownloadService.buildPauseOneIntent(this, rec.infoHash));
            uiHandler.postDelayed(this::reloadRecordsAndRender, 300L);
            return;
        }

        // Resume! Check magnet sourceUri first, else metadata.torrent/source.torrent, else sample asset.
        if (MagnetUtil.isMagnetUri(rec.sourceUri)) {
            File outDir = !rec.outDir.isEmpty()
                    ? new File(rec.outDir)
                    : new File(settings.resolveDownloadsRoot(this), rec.infoHash);
            launchForegroundDownload(DownloadService.buildMagnetStartIntent(
                    this, rec.infoHash, rec.sourceUri, rec.name, outDir.getAbsolutePath(), -1
            ));
        } else if (!rec.outDir.isEmpty() && new File(rec.outDir, "source.torrent").exists()) {
            launchForegroundDownload(DownloadService.buildTorrentFileStartIntent(
                    this, rec.infoHash,
                    new File(rec.outDir, "source.torrent").getAbsolutePath(),
                    rec.name, rec.outDir, -1
            ));
        } else if (!rec.outDir.isEmpty() && new File(rec.outDir, "metadata.torrent").exists()) {
            int limit = SAMPLE_INFO_HASH.equals(rec.infoHash) ? SAMPLE_PIECES : -1;
            launchForegroundDownload(DownloadService.buildTorrentFileStartIntent(
                    this, rec.infoHash,
                    new File(rec.outDir, "metadata.torrent").getAbsolutePath(),
                    rec.name, rec.outDir, limit
            ));
        } else if (SAMPLE_INFO_HASH.equals(rec.infoHash)) {
            startOrResumeSample();
        } else {
            Toast.makeText(this, "No source found to resume " + rec.name, Toast.LENGTH_SHORT).show();
        }
    }

    @Override
    public void deleteTorrent(DownloadRecord rec) {
        if (rec == null || rec.infoHash.isEmpty()) return;
        DownloadService.deleteTorrent(this, repository, rec.infoHash, rec.outDir);
        liveSnapshots.remove(rec.infoHash);
        List<DownloadRecord> next = new ArrayList<>();
        for (DownloadRecord r : cachedRecords) {
            if (!rec.infoHash.equals(r.infoHash)) {
                next.add(r);
            }
        }
        cachedRecords = next;
        refreshLiveSnapshotsFromEngine();
        renderDrawerStats();
        renderActiveFragment();
        Toast.makeText(this, "Removed " + rec.name, Toast.LENGTH_SHORT).show();
    }

    @Override
    public void pauseAllDownloads() {
        startService(DownloadService.buildStopIntent(this));
        uiHandler.postDelayed(this::reloadRecordsAndRender, 300L);
    }

    @Override
    public void resumeAllDownloads() {
        boolean launched = false;
        for (DownloadRecord rec : cachedRecords) {
            boolean done = rec.targetPieces > 0 && rec.verifiedPieces >= rec.targetPieces
                    && DownloadRecord.STATUS_COMPLETED.equals(rec.status);
            if (!done && !DownloadRecord.STATUS_DOWNLOADING.equals(rec.status)) {
                toggleTorrent(rec);
                launched = true;
            }
        }
        if (!launched && cachedRecords.isEmpty()) {
            startOrResumeSample();
        }
    }

    @Override
    public void resetDownloadCheckpoint() {
        if (isRunning) {
            pauseAllDownloads();
        }
        File m7 = new File(settings.resolveDownloadsRoot(this), "m7_live");
        File resume = new File(m7, "session.resume");
        if (resume.exists()) {
            //noinspection ResultOfMethodCallIgnored
            resume.delete();
        }
        repository.deleteAsync(SAMPLE_INFO_HASH);
        liveSnapshots.clear();
        latestSnapshot = null;
        reloadRecordsAndRender();
        Toast.makeText(this, "Demo checkpoint cleared", Toast.LENGTH_SHORT).show();
    }

    @Override
    public void runM8Probe(String magnetUri) {
        long wh = getWifiHandle();
        long ch = getCellHandle();
        lastProbeOutput = "Running live M8 probe on device...";
        if (openSheet != null) openSheet.updateProbeOutput(lastProbeOutput);

        new Thread(() -> {
            String report = NativeEngine.probeM8(magnetUri, wh, ch);
            Log.i("ByTorrentM8", report);
            runOnUiThread(() -> {
                lastProbeOutput = report;
                if (openSheet != null) openSheet.updateProbeOutput(report);
            });
        }, "m8-probe-thread").start();
    }

    @Override
    public void openDrawer() {
        syncDrawerModeSelection();
        renderDrawerStats();
        drawerLayout.openDrawer(GravityCompat.START);
    }

    @Override
    public void openAddTorrentSheet(@Nullable String prefillMagnet) {
        AddTorrentBottomSheet sheet = AddTorrentBottomSheet.newInstance(prefillMagnet);
        openSheet = sheet;
        sheet.show(getSupportFragmentManager(), "add_torrent");
    }

    @Override
    public void openTorrentDetails(DownloadRecord record) {
        Intent i = new Intent(this, TorrentDetailsActivity.class);
        i.putExtra(TorrentDetailsActivity.EXTRA_INFO_HASH, record.infoHash);
        startActivity(i);
    }

    @Override
    public void openMediaPreview(String mediaUriOrPath, String title) {
        Intent i = new Intent(this, PlayerActivity.class);
        i.putExtra(PlayerActivity.EXTRA_URI, mediaUriOrPath);
        i.putExtra(PlayerActivity.EXTRA_TITLE, title);
        startActivity(i);
    }

    @Override
    public void playFileImmediately(
            @Nullable String torrentKey,
            int fileIndex,
            @Nullable String localPath,
            String title
    ) {
        // 1. If a completed local file exists & torrent is finished (or unknown torrent), open directly!
        boolean torrentDone = false;
        if (torrentKey != null) {
            for (DownloadRecord r : cachedRecords) {
                if (torrentKey.equals(r.infoHash) && DownloadRecord.STATUS_COMPLETED.equals(r.status)) {
                    torrentDone = true;
                    break;
                }
            }
        }
        if (localPath != null && (torrentDone || torrentKey == null)) {
            File f = new File(localPath);
            if (f.exists() && f.length() > 0) {
                openMediaPreview(f.getAbsolutePath(), title);
                return;
            }
        }

        // 2. Otherwise stream immediately via M6 127.0.0.1 HTTP Range server!
        if (torrentKey == null || fileIndex < 0) {
            if (localPath != null && new File(localPath).exists()) {
                openMediaPreview(localPath, title);
            } else {
                Toast.makeText(this, "Media stream unavailable yet", Toast.LENGTH_SHORT).show();
            }
            return;
        }

        Toast.makeText(this, "Starting media stream...", Toast.LENGTH_SHORT).show();
        new Thread(() -> {
            String url = NativeEngine.seekStream(torrentKey, fileIndex, 0L);
            if ((url == null || url.isEmpty())) {
                // Ensure the session is started if paused, then ask Rust for stream URL.
                DownloadRecord match = null;
                for (DownloadRecord r : cachedRecords) {
                    if (torrentKey.equals(r.infoHash)) {
                        match = r;
                        break;
                    }
                }
                final DownloadRecord recToStart = match;
                if (recToStart != null) {
                    runOnUiThread(() -> toggleTorrent(recToStart));
                    for (int attempt = 0; attempt < 20; attempt++) {
                        try {
                            Thread.sleep(150);
                        } catch (InterruptedException ignored) {
                        }
                        url = NativeEngine.seekStream(torrentKey, fileIndex, 0L);
                        if (url != null && !url.isEmpty()) break;
                    }
                }
            }
            final String finalUrl = url;
            runOnUiThread(() -> {
                if (finalUrl != null && !finalUrl.isEmpty()) {
                    openMediaPreview(finalUrl, title);
                } else if (localPath != null && new File(localPath).exists()) {
                    openMediaPreview(localPath, title);
                } else {
                    Toast.makeText(this, "Resolving torrent metadata — tap again shortly", Toast.LENGTH_SHORT).show();
                }
            });
        }, "seek-stream-thread").start();
    }

    @Override
    public boolean isDownloadRunning() {
        return isRunning;
    }

    @Override
    public long getWifiHandle() {
        Network n = networkMonitor != null ? networkMonitor.getWifiNetwork() : null;
        return n != null ? n.getNetworkHandle() : 0L;
    }

    @Override
    public long getCellHandle() {
        Network n = networkMonitor != null ? networkMonitor.getCellNetwork() : null;
        return n != null ? n.getNetworkHandle() : 0L;
    }

    @Nullable
    @Override
    public JSONObject getLatestSnapshot() {
        return latestSnapshot;
    }

    @Override
    public Map<String, JSONObject> getLiveSnapshots() {
        return liveSnapshots;
    }

    @Override
    public List<DownloadRecord> getRecords() {
        return cachedRecords;
    }

    @Nullable
    @Override
    public DownloadRecord getLatestRecord() {
        return cachedRecords.isEmpty() ? null : cachedRecords.get(0);
    }

    @Override
    public String getLastProbeOutput() {
        return lastProbeOutput;
    }

    @Override
    public AppSettings getSettings() {
        return settings;
    }

    @Override
    public DownloadRepository getRepository() {
        return repository;
    }

    @Override
    public void refreshAfterSettingsChange() {
        syncDrawerModeSelection();
        renderDrawerStats();
        renderActiveFragment();
    }
}
