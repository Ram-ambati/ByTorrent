package com.example.bytorrent.ui;

import android.annotation.SuppressLint;
import android.os.Bundle;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.widget.EditText;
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
import com.example.bytorrent.storage.StorageHelper;
import com.google.android.material.dialog.MaterialAlertDialogBuilder;
import com.google.android.material.materialswitch.MaterialSwitch;

import java.io.File;
import java.util.Locale;

/**
 * Dedicated LibreTorrent-style scrollable settings sub-screens for all 7 categories,
 * wired directly to {@link AppSettings} and pushed live to the Rust Tokio engine.
 */
public class SettingsCategoryActivity extends AppCompatActivity {

    public static final String EXTRA_CATEGORY = "category";

    public static final String CAT_APPEARANCE = "appearance";
    public static final String CAT_MULTINET = "multinet";
    public static final String CAT_BEHAVIOR = "behavior";
    public static final String CAT_PROTOCOL = "protocol";
    public static final String CAT_STORAGE = "storage";
    public static final String CAT_STREAMING = "streaming";
    public static final String CAT_LIMITS = "limits";

    private AppSettings settings;
    private LinearLayout container;
    private String category;

    @Override
    protected void onCreate(@Nullable Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_settings_category);
        View root = findViewById(R.id.sc_root);
        ViewCompat.setOnApplyWindowInsetsListener(root, (v, insets) -> {
            Insets bars = insets.getInsets(WindowInsetsCompat.Type.systemBars());
            v.setPadding(bars.left, bars.top, bars.right, bars.bottom);
            return insets;
        });

        settings = new AppSettings(this);
        container = findViewById(R.id.sc_items_container);
        category = getIntent().getStringExtra(EXTRA_CATEGORY);
        if (category == null) category = CAT_MULTINET;

        findViewById(R.id.sc_btn_back).setOnClickListener(v -> finish());
        TextView titleView = findViewById(R.id.sc_toolbar_title);
        titleView.setText(titleForCategory(category));

        renderCategory();
    }

    private String titleForCategory(String cat) {
        switch (cat) {
            case CAT_APPEARANCE: return "Appearance";
            case CAT_BEHAVIOR: return "Behavior & Battery";
            case CAT_PROTOCOL: return "Protocol & Seeding";
            case CAT_STORAGE: return "Storage";
            case CAT_STREAMING: return "Streaming & Media Preview";
            case CAT_LIMITS: return "Limits & Scheduling";
            default: return "Multi-Network & Estimator";
        }
    }

    @SuppressLint("SetTextI18n")
    private void renderCategory() {
        container.removeAllViews();
        switch (category) {
            case CAT_APPEARANCE:
                buildAppearance();
                break;
            case CAT_BEHAVIOR:
                buildBehavior();
                break;
            case CAT_PROTOCOL:
                buildProtocol();
                break;
            case CAT_STORAGE:
                buildStorage();
                break;
            case CAT_STREAMING:
                buildStreaming();
                break;
            case CAT_LIMITS:
                buildLimits();
                break;
            default:
                buildMultiNet();
                break;
        }
    }

    private void buildAppearance() {
        addSectionHeader("THEME");
        String[] themes = {"Obsidian Dark (Default)", "AMOLED Black", "Follow System"};
        addChoiceRow("App theme", themes[Math.min(2, Math.max(0, settings.getThemeMode()))], themes,
                settings.getThemeMode(), idx -> settings.setThemeMode(idx));

        addSectionHeader("TELEMETRY STYLING");
        addSwitchRow(
                "Dual-path radio color bars",
                "Highlight Wi-Fi (#4ADE80) and Cellular (#38BDF8) telemetry bars",
                settings.isFunctionalColorBars(),
                checked -> settings.setFunctionalColorBars(checked)
        );
    }

    private void buildMultiNet() {
        addSectionHeader("SCHEDULER POLICY");
        String[] modes = {
                "Wi-Fi Only (Zero cellular)",
                "Cellular Only",
                "Wi-Fi Preferred (Failover to Cellular)",
                "Combined (Wi-Fi + Cellular simultaneously)"
        };
        addChoiceRow(
                "Multi-network mode",
                settings.getNetworkModeLabel(),
                modes,
                settings.getNetworkMode(),
                idx -> settings.setNetworkMode(idx)
        );

        long qBytes = settings.getCellularQuotaBytes();
        String[] qLabels = {"Unlimited", "500 MB / day", "1 GB / day", "2 GB / day", "5 GB / day"};
        long[] qVals = {-1L, 500L * 1024 * 1024, 1024L * 1024 * 1024, 2048L * 1024 * 1024, 5120L * 1024 * 1024};
        int curQIdx = 0;
        for (int i = 0; i < qVals.length; i++) {
            if (qVals[i] == qBytes) curQIdx = i;
        }
        String qSummary = qBytes > 0 ? (qBytes / (1024L * 1024L) + " MB limit") : "Unlimited";
        addChoiceRow("Hard cellular data quota", qSummary, qLabels, curQIdx,
                idx -> settings.setCellularQuotaBytes(qVals[idx]));

        int cap = settings.getCellularSpeedCapMbps();
        addNumberRow(
                "Cellular speed cap (Mbps)",
                cap > 0 ? cap + " Mbps max over cellular" : "Unlimited",
                cap,
                "Mbps (0 = unlimited)",
                val -> settings.setCellularSpeedCapMbps(val)
        );

        addSwitchRow(
                "Automatic failover on drops",
                "Reassign stalled leases instantaneously if Wi-Fi or Cellular drops",
                settings.isAutoFailoverEnabled(),
                checked -> settings.setAutoFailoverEnabled(checked)
        );

        addSectionHeader("CELLULAR DATA-COST ESTIMATOR");
        String estSummary = String.format(
                Locale.US,
                "Under %s policy (+~8%% protocol overhead):\n\n"
                        + "• 250 MB file   →  %.1f MB cellular\n"
                        + "• 1.0 GB file   →  %.1f MB cellular\n"
                        + "• 4.0 GB ISO    →  %.1f MB cellular\n\n%s",
                settings.getNetworkModeLabel(),
                settings.estimateCellularBytes(250L * 1024 * 1024) / (1024.0 * 1024.0),
                settings.estimateCellularBytes(1024L * 1024 * 1024) / (1024.0 * 1024.0),
                settings.estimateCellularBytes(4096L * 1024 * 1024) / (1024.0 * 1024.0),
                getString(R.string.estimator_disclaimer)
        );
        addInfoCard(estSummary);
    }

    private void buildBehavior() {
        addSectionHeader("POWER & LIFECYCLE");
        addSwitchRow(
                "Keep CPU awake",
                "Hold partial WakeLock during active multi-network downloads",
                settings.isKeepCpuAwake(),
                checked -> settings.setKeepCpuAwake(checked)
        );
        addSwitchRow(
                "Auto-shutdown when finished",
                "Detach foreground service once queue finishes",
                settings.isShutdownOnComplete(),
                checked -> settings.setShutdownOnComplete(checked)
        );
        addSwitchRow(
                "Auto-start added torrents",
                "Launch downloads right away unless stopped by battery/charging rules",
                settings.isAutoStartDownloads(),
                checked -> settings.setAutoStartDownloads(checked)
        );

        addSectionHeader("BATTERY & CHARGING GUARDS");
        addSwitchRow(
                "Download only while charging",
                "Pause or defer queue until USB/AC power is connected",
                settings.isDownloadOnlyWhileCharging(),
                checked -> settings.setDownloadOnlyWhileCharging(checked)
        );
        addSwitchRow(
                "Battery control",
                "Prevent heavy swarms when battery drops below threshold",
                settings.isBatteryControlEnabled(),
                checked -> settings.setBatteryControlEnabled(checked)
        );
        addNumberRow(
                "Minimum battery threshold (%)",
                settings.getBatteryThresholdPct() + "% (pause below when unplugged)",
                settings.getBatteryThresholdPct(),
                "Percentage (5–80)",
                val -> settings.setBatteryThresholdPct(val)
        );
        addSwitchRow(
                "Battery saver cellular pause",
                "Skip cellular boost if Wi-Fi is already connected",
                settings.isBatterySaverPolicyEnabled(),
                checked -> settings.setBatterySaverPolicyEnabled(checked)
        );
    }

    private void buildProtocol() {
        addSectionHeader("DISCOVERY & TRANSPORT");
        addSwitchRow(
                "Enable DHT (BEP-5)",
                "Distributed Hash Table peer discovery over bound UDP sockets",
                settings.isDhtEnabled(),
                checked -> settings.setDhtEnabled(checked)
        );
        addSwitchRow(
                "Enable PeX (BEP-11)",
                "Exchange peer lists directly over BEP-10 extension messages",
                settings.isPexEnabled(),
                checked -> settings.setPexEnabled(checked)
        );
        addSwitchRow(
                "Use random listen port",
                "Bind an ephemeral port on startup",
                settings.isRandomPortEnabled(),
                checked -> settings.setRandomPortEnabled(checked)
        );
        if (!settings.isRandomPortEnabled()) {
            addNumberRow(
                    "Listen port",
                    String.valueOf(settings.getListenPort()),
                    settings.getListenPort(),
                    "TCP port (1024–65535)",
                    val -> settings.setListenPort(val)
            );
        }

        String[] enc = {"Prefer encryption", "Require encryption", "Allow unencrypted"};
        addChoiceRow("Encryption policy", enc[Math.min(2, Math.max(0, settings.getEncryptionMode()))],
                enc, settings.getEncryptionMode(), idx -> settings.setEncryptionMode(idx));

        addSectionHeader("SEEDING PROTECTION");
        addSwitchRow(
                "Allow seeding on Cellular",
                "Keep OFF to prevent unexpected mobile data upload charges",
                settings.isCellularSeedingAllowed(),
                checked -> settings.setCellularSeedingAllowed(checked)
        );
    }

    private void buildStorage() {
        File activeRoot = settings.resolveDownloadsRoot(this);
        long freeMb = StorageHelper.getAvailableBytes(activeRoot) / (1024L * 1024L);

        addSectionHeader("DIRECTORY & ALLOCATION");
        addActionRow(
                "Download folder",
                activeRoot.getAbsolutePath() + "\nFree: " + freeMb + " MB (32 MB safety reserve)",
                this::promptCustomDownloadPath
        );
        addSwitchRow(
                "Sparse file preallocation",
                "Pre-size multi-file layouts safely on open without blocking",
                settings.isPreallocateEnabled(),
                checked -> settings.setPreallocateEnabled(checked)
        );
        addSwitchRow(
                "Auto-export completed media",
                "Copy completed videos/audio to public Downloads/ByTorrent/ via MediaStore",
                settings.isAutoExportMedia(),
                checked -> settings.setAutoExportMedia(checked)
        );
    }

    private void buildStreaming() {
        addSectionHeader("LOOPBACK PLAYBACK ENGINE");
        addSwitchRow(
                "Play while downloading (127.0.0.1)",
                "Bind ephemeral loopback HTTP Range server + prioritize head & MOOV tail pieces",
                settings.isStreamingEnabled(),
                checked -> settings.setStreamingEnabled(checked)
        );
        addNumberRow(
                "Sequential look-ahead buffer (MB)",
                settings.getStreamBufferMb() + " MB priority window ahead of playback head",
                settings.getStreamBufferMb(),
                "MB (1–32)",
                val -> settings.setStreamBufferMb(val)
        );
        addSwitchRow(
                "Prefer external video player",
                "Keep OFF to open inside ByTorrent's built-in Media3 ExoPlayer preview",
                settings.isExternalPlayerPreferred(),
                checked -> settings.setExternalPlayerPreferred(checked)
        );
    }

    private void buildLimits() {
        addSectionHeader("SPEED CAPS & QUEUE");
        int down = settings.getMaxDownloadKbps();
        int up = settings.getMaxUploadKbps();
        addNumberRow(
                "Global download limit (KB/s)",
                down > 0 ? down + " KB/s" : "Unlimited",
                down,
                "KB/s (0 = unlimited)",
                val -> settings.setMaxDownloadKbps(val)
        );
        addNumberRow(
                "Global upload limit (KB/s)",
                up > 0 ? up + " KB/s" : "Unlimited",
                up,
                "KB/s (0 = unlimited)",
                val -> settings.setMaxUploadKbps(val)
        );
        addNumberRow(
                "Max active downloads",
                settings.getMaxActiveDownloads() + " concurrent torrents",
                settings.getMaxActiveDownloads(),
                "Count (1–5)",
                val -> settings.setMaxActiveDownloads(val)
        );

        addSectionHeader("SCHEDULER");
        addSwitchRow(
                "Overnight download window",
                String.format(Locale.US, "Schedule high-bandwidth jobs (%02d:00 – %02d:00)",
                        settings.getScheduleStartHour(), settings.getScheduleEndHour()),
                settings.isOvernightScheduleEnabled(),
                checked -> settings.setOvernightScheduleEnabled(checked)
        );
        addActionRow(
                "Reset overnight hours",
                "Current window: " + String.format(Locale.US, "%02d:00 to %02d:00",
                        settings.getScheduleStartHour(), settings.getScheduleEndHour()),
                () -> {
                    settings.setScheduleHours(0, 6);
                    renderCategory();
                    Toast.makeText(this, "Window set to 00:00 – 06:00", Toast.LENGTH_SHORT).show();
                }
        );
    }

    // --- UI Row Builders (Zero-Border LibreTorrent Styling) ---

    private void addSectionHeader(String label) {
        TextView tv = new TextView(this);
        tv.setText(label);
        tv.setTextSize(11f);
        tv.setLetterSpacing(0.08f);
        tv.setTextColor(ContextCompat.getColor(this, R.color.bt_accent));
        tv.setTypeface(null, android.graphics.Typeface.BOLD);
        int h = dp(20);
        int top = dp(18);
        int bot = dp(6);
        tv.setPadding(h, top, h, bot);
        container.addView(tv);
    }

    private void addSwitchRow(String title, String subtitle, boolean initial, OnToggleListener listener) {
        LinearLayout row = createRowContainer();
        LinearLayout textCol = createTextColumn(title, subtitle);

        MaterialSwitch sw = new MaterialSwitch(this);
        sw.setChecked(initial);
        sw.setOnCheckedChangeListener((buttonView, isChecked) -> listener.onChanged(isChecked));

        row.addView(textCol);
        row.addView(sw);
        row.setOnClickListener(v -> sw.toggle());
        container.addView(row);
    }

    private void addChoiceRow(String title, String currentVal, String[] options, int checkedIndex, OnChoiceListener listener) {
        LinearLayout row = createRowContainer();
        LinearLayout textCol = createTextColumn(title, currentVal);
        row.addView(textCol);
        row.setOnClickListener(v -> new MaterialAlertDialogBuilder(this)
                .setTitle(title)
                .setSingleChoiceItems(options, checkedIndex, (d, which) -> {
                    listener.onSelected(which);
                    d.dismiss();
                    renderCategory();
                })
                .setNegativeButton("Cancel", null)
                .show());
        container.addView(row);
    }

    private void addNumberRow(String title, String currentVal, int currentNum, String hint, OnIntListener listener) {
        LinearLayout row = createRowContainer();
        row.addView(createTextColumn(title, currentVal));
        row.setOnClickListener(v -> {
            EditText input = new EditText(this);
            input.setInputType(InputType.TYPE_CLASS_NUMBER);
            input.setHint(hint);
            input.setText(String.valueOf(currentNum));
            int p = dp(20);
            LinearLayout wrap = new LinearLayout(this);
            wrap.setPadding(p, dp(10), p, 0);
            wrap.addView(input, new LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT
            ));

            new MaterialAlertDialogBuilder(this)
                    .setTitle(title)
                    .setView(wrap)
                    .setPositiveButton("Save", (d, w) -> {
                        try {
                            int val = Integer.parseInt(input.getText().toString().trim());
                            listener.onValue(val);
                            renderCategory();
                        } catch (NumberFormatException e) {
                            Toast.makeText(this, "Enter a valid number", Toast.LENGTH_SHORT).show();
                        }
                    })
                    .setNegativeButton("Cancel", null)
                    .show();
        });
        container.addView(row);
    }

    private void addActionRow(String title, String subtitle, Runnable action) {
        LinearLayout row = createRowContainer();
        row.addView(createTextColumn(title, subtitle));
        row.setOnClickListener(v -> action.run());
        container.addView(row);
    }

    private void addInfoCard(String text) {
        TextView card = new TextView(this);
        card.setBackgroundResource(R.drawable.bg_tonal_card);
        card.setText(text);
        card.setTextSize(13f);
        card.setLineSpacing(dp(4), 1f);
        card.setTextColor(ContextCompat.getColor(this, R.color.bt_text_secondary));
        int p = dp(16);
        card.setPadding(p, p, p, p);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
        );
        lp.setMargins(dp(20), dp(8), dp(20), dp(12));
        container.addView(card, lp);
    }

    private void promptCustomDownloadPath() {
        EditText input = new EditText(this);
        input.setHint("Leave empty for default app downloads directory");
        input.setText(settings.getCustomDownloadDir());
        int p = dp(20);
        LinearLayout wrap = new LinearLayout(this);
        wrap.setPadding(p, dp(10), p, 0);
        wrap.addView(input, new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
        ));
        new MaterialAlertDialogBuilder(this)
                .setTitle("Download Path")
                .setView(wrap)
                .setPositiveButton("Save", (d, w) -> {
                    settings.setCustomDownloadDir(input.getText().toString().trim());
                    renderCategory();
                })
                .setNeutralButton("Use Default", (d, w) -> {
                    settings.setCustomDownloadDir("");
                    renderCategory();
                })
                .setNegativeButton("Cancel", null)
                .show();
    }

    private LinearLayout createRowContainer() {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        android.util.TypedValue outValue = new android.util.TypedValue();
        getTheme().resolveAttribute(android.R.attr.selectableItemBackground, outValue, true);
        row.setBackgroundResource(outValue.resourceId);
        row.setPadding(dp(20), dp(14), dp(20), dp(14));
        return row;
    }

    private LinearLayout createTextColumn(String title, String subtitle) {
        LinearLayout col = new LinearLayout(this);
        col.setOrientation(LinearLayout.VERTICAL);
        col.setLayoutParams(new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f));
        col.setPadding(0, 0, dp(12), 0);

        TextView t = new TextView(this);
        t.setText(title);
        t.setTextSize(15f);
        t.setTextColor(ContextCompat.getColor(this, R.color.bt_text_primary));
        col.addView(t);

        if (subtitle != null && !subtitle.isEmpty()) {
            TextView s = new TextView(this);
            s.setText(subtitle);
            s.setTextSize(12.5f);
            s.setTextColor(ContextCompat.getColor(this, R.color.bt_text_secondary));
            s.setPadding(0, dp(2), 0, 0);
            col.addView(s);
        }
        return col;
    }

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }

    private interface OnToggleListener { void onChanged(boolean checked); }
    private interface OnChoiceListener { void onSelected(int index); }
    private interface OnIntListener { void onValue(int value); }
}
