package com.example.bytorrent.ui;

import android.annotation.SuppressLint;
import android.os.Bundle;
import android.text.Editable;
import android.text.TextWatcher;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.ImageButton;
import android.widget.LinearLayout;
import android.widget.PopupMenu;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.content.ContextCompat;
import androidx.fragment.app.Fragment;

import com.example.bytorrent.R;
import com.example.bytorrent.data.DownloadRecord;
import com.google.android.material.button.MaterialButton;
import com.google.android.material.dialog.MaterialAlertDialogBuilder;
import com.google.android.material.floatingactionbutton.ExtendedFloatingActionButton;
import com.google.android.material.progressindicator.LinearProgressIndicator;
import com.google.android.material.tabs.TabLayout;

import org.json.JSONObject;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * Primary Torrents Home screen with clean Search Pill, All/Active/Completed tabs,
 * uTorrent-style Pause All / Resume All strip above the list, and scannable multi-torrent rows.
 */
public class TorrentsFragment extends Fragment {

    private EditText searchInput;
    private TabLayout filterTabs;
    private View actionStrip;
    private TextView countLabel;
    private MaterialButton toggleAllBtn;
    private LinearLayout listContainer;
    private View emptyState;
    private int selectedTab = MainHost.TAB_FILTER_ALL;
    private String searchQuery = "";

    private final Map<String, View> rowViews = new HashMap<>();

    @Nullable
    @Override
    public View onCreateView(
            @NonNull LayoutInflater inflater,
            @Nullable ViewGroup container,
            @Nullable Bundle savedInstanceState
    ) {
        return inflater.inflate(R.layout.fragment_torrents, container, false);
    }

    @Override
    public void onViewCreated(@NonNull View view, @Nullable Bundle savedInstanceState) {
        searchInput = view.findViewById(R.id.tor_search_input);
        filterTabs = view.findViewById(R.id.tor_filter_tabs);
        actionStrip = view.findViewById(R.id.tor_action_strip);
        countLabel = view.findViewById(R.id.tor_count_label);
        toggleAllBtn = view.findViewById(R.id.tor_btn_toggle_all);
        listContainer = view.findViewById(R.id.tor_list_container);
        emptyState = view.findViewById(R.id.tor_empty_state);

        ImageButton drawerBtn = view.findViewById(R.id.tor_btn_drawer);
        ImageButton moreBtn = view.findViewById(R.id.tor_btn_more);
        ExtendedFloatingActionButton addFab = view.findViewById(R.id.tor_fab_add);

        drawerBtn.setOnClickListener(v -> {
            MainHost h = host();
            if (h != null) h.openDrawer();
        });
        toggleAllBtn.setOnClickListener(v -> {
            MainHost h = host();
            if (h == null) return;
            if (h.isDownloadRunning()) {
                h.pauseAllDownloads();
            } else {
                h.resumeAllDownloads();
            }
        });
        moreBtn.setOnClickListener(this::showOverflowMenu);
        addFab.setOnClickListener(v -> {
            MainHost h = host();
            if (h != null) h.openAddTorrentSheet(null);
        });

        filterTabs.addOnTabSelectedListener(new TabLayout.OnTabSelectedListener() {
            @Override
            public void onTabSelected(TabLayout.Tab tab) {
                selectedTab = tab.getPosition();
                render();
            }

            @Override
            public void onTabUnselected(TabLayout.Tab tab) {}

            @Override
            public void onTabReselected(TabLayout.Tab tab) {}
        });

        searchInput.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {
                searchQuery = s != null ? s.toString().trim().toLowerCase(Locale.US) : "";
                render();
            }

            @Override
            public void afterTextChanged(Editable s) {}
        });

        rowViews.clear();
        render();
    }

    private void showOverflowMenu(View anchor) {
        MainHost h = host();
        if (h == null) return;
        PopupMenu popup = new PopupMenu(requireContext(), anchor);
        popup.getMenu().add(0, 1, 0, "Add Magnet Link");
        popup.getMenu().add(0, 2, 1, "Open .torrent File");
        popup.getMenu().add(0, 3, 2, "Reset 4 MB Demo Checkpoint");
        popup.setOnMenuItemClickListener(item -> {
            if (item.getItemId() == 1) {
                h.openAddTorrentSheet(null);
            } else if (item.getItemId() == 2) {
                h.pickAndOpenTorrentFile();
            } else if (item.getItemId() == 3) {
                h.resetDownloadCheckpoint();
            }
            return true;
        });
        popup.show();
    }

    @SuppressLint("SetTextI18n")
    public void render() {
        if (!isAdded() || listContainer == null) return;
        MainHost h = host();
        if (h == null) return;

        List<DownloadRecord> all = h.getRecords();
        List<DownloadRecord> filtered = applyFilters(all, h);

        if (filtered.isEmpty()) {
            actionStrip.setVisibility(View.GONE);
            listContainer.removeAllViews();
            rowViews.clear();
            emptyState.setVisibility(View.VISIBLE);
            return;
        }
        emptyState.setVisibility(View.GONE);
        actionStrip.setVisibility(View.VISIBLE);

        String tabPrefix = selectedTab == MainHost.TAB_FILTER_ACTIVE ? "Active"
                : selectedTab == MainHost.TAB_FILTER_COMPLETED ? "Completed" : "All";
        countLabel.setText(String.format(Locale.US, "%s (%d)", tabPrefix, filtered.size()));

        boolean anyRunning = h.isDownloadRunning();
        for (JSONObject s : h.getLiveSnapshots().values()) {
            if (s.optBoolean("running", false)) {
                anyRunning = true;
                break;
            }
        }
        boolean anyResumable = false;
        for (DownloadRecord r : all) {
            boolean done = r.targetPieces > 0 && r.verifiedPieces >= r.targetPieces
                    && DownloadRecord.STATUS_COMPLETED.equals(r.status);
            if (!done) {
                anyResumable = true;
                break;
            }
        }

        if (anyRunning) {
            toggleAllBtn.setVisibility(View.VISIBLE);
            toggleAllBtn.setText(R.string.action_pause_all);
            toggleAllBtn.setIconResource(R.drawable.ic_pause);
        } else if (anyResumable) {
            toggleAllBtn.setVisibility(View.VISIBLE);
            toggleAllBtn.setText(R.string.action_resume_all);
            toggleAllBtn.setIconResource(R.drawable.ic_play);
        } else {
            toggleAllBtn.setVisibility(View.GONE);
        }

        boolean sameKeys = filtered.size() == rowViews.size()
                && filtered.stream().allMatch(r -> rowViews.containsKey(r.infoHash));
        if (!sameKeys) {
            listContainer.removeAllViews();
            rowViews.clear();
            LayoutInflater inflater = LayoutInflater.from(requireContext());
            for (DownloadRecord rec : filtered) {
                View row = inflater.inflate(R.layout.item_torrent_row, listContainer, false);
                listContainer.addView(row);
                rowViews.put(rec.infoHash, row);
            }
        }

        for (DownloadRecord rec : filtered) {
            View row = rowViews.get(rec.infoHash);
            if (row != null) {
                bindRow(row, rec, h);
            }
        }
    }

    @SuppressLint("SetTextI18n")
    private void bindRow(View row, DownloadRecord rec, MainHost h) {
        ImageButton toggleBtn = row.findViewById(R.id.row_btn_toggle);
        TextView titleView = row.findViewById(R.id.row_title);
        View dotWifi = row.findViewById(R.id.row_dot_wifi);
        View dotCell = row.findViewById(R.id.row_dot_cell);
        TextView pctView = row.findViewById(R.id.row_pct);
        TextView subView = row.findViewById(R.id.row_subtitle);
        LinearProgressIndicator progressBar = row.findViewById(R.id.row_progress);

        JSONObject snap = h.getLiveSnapshots().get(rec.infoHash);
        boolean rowRunning = snap != null && snap.optBoolean("running", false);

        String name = rec.name;
        int verified = rec.verifiedPieces;
        int target = rec.targetPieces;
        long bytes = rec.bytesDownloaded;
        long targetBytes = rec.targetBytes;
        double speedMbps = rec.speedBps * 8.0 / 1_000_000.0;
        long wb = rec.wifiBytes;
        long cb = rec.cellBytes;
        String status = rec.status;
        String error = rec.errorMessage;
        boolean wifiLive = h.getWifiHandle() != 0;
        boolean cellLive = h.getCellHandle() != 0;

        if (snap != null) {
            String snapName = snap.optString("torrent", "");
            if (!snapName.isEmpty()) name = snapName;
            verified = snap.optInt("verified", verified);
            target = snap.optInt("target", target);
            bytes = snap.optLong("totalBytes", bytes);
            targetBytes = snap.optLong("targetBytes", targetBytes);
            speedMbps = snap.optDouble("combinedMbps", speedMbps);
            status = snap.optString("status", status);
            if ("ERROR".equals(status)) {
                error = snap.optString("error", error);
            }
            JSONObject wifi = snap.optJSONObject("wifi");
            JSONObject cell = snap.optJSONObject("cell");
            if (wifi != null) {
                wb = wifi.optLong("bytes", wb);
                wifiLive = wifi.optBoolean("available", wifiLive);
            }
            if (cell != null) {
                cb = cell.optLong("bytes", cb);
                cellLive = cell.optBoolean("available", cellLive);
            }
        }

        boolean resolving = rowRunning && ("RESOLVING_METADATA".equals(status) || target == 0);
        boolean done = !resolving && target > 0 && (verified >= target || DownloadRecord.STATUS_COMPLETED.equals(status));
        double pct = target > 0 ? Math.min(100.0, (verified * 100.0) / target) : 0.0;

        titleView.setText(name);
        pctView.setText(resolving ? "…" : String.format(Locale.US, "%.1f%%", pct));
        progressBar.setIndeterminate(resolving);
        if (!resolving) {
            progressBar.setProgress((int) Math.round(pct * 10.0));
        }

        dotWifi.setVisibility((rowRunning && wifiLive) || wb > 0 ? View.VISIBLE : View.GONE);
        dotCell.setVisibility((rowRunning && cellLive) || cb > 0 ? View.VISIBLE : View.GONE);

        if (rowRunning) {
            toggleBtn.setBackgroundResource(R.drawable.bg_circle_pause);
            toggleBtn.setImageResource(R.drawable.ic_pause);
            toggleBtn.setImageTintList(ContextCompat.getColorStateList(requireContext(), R.color.bt_text_primary));
            progressBar.setIndicatorColor(ContextCompat.getColor(requireContext(), R.color.bt_accent));

            if (resolving) {
                subView.setText("Resolving BEP-9 metadata via DHT & Trackers...");
            } else {
                String eta = estimateEta(speedMbps, Math.max(0L, targetBytes - bytes));
                subView.setText(String.format(
                        Locale.US,
                        "%s / %s · %.2f Mbps%s",
                        formatSize(bytes),
                        formatSize(targetBytes),
                        speedMbps,
                        eta
                ));
            }
        } else {
            toggleBtn.setBackgroundResource(R.drawable.bg_circle_play);
            toggleBtn.setImageResource(R.drawable.ic_play);
            int iconColor = done ? R.color.bt_wifi : (DownloadRecord.STATUS_ERROR.equals(status) ? R.color.bt_error : R.color.bt_accent);
            toggleBtn.setImageTintList(ContextCompat.getColorStateList(requireContext(), iconColor));
            progressBar.setIndicatorColor(ContextCompat.getColor(requireContext(), iconColor));
            if (DownloadRecord.STATUS_ERROR.equals(status) && !error.isEmpty()) {
                subView.setText("Error: " + error);
            } else if (target == 0) {
                subView.setText("Paused · Metadata pending");
            } else {
                subView.setText(String.format(
                        Locale.US,
                        "%s · %s / %s · %d/%d pcs",
                        done ? "Completed" : "Paused",
                        formatSize(bytes),
                        formatSize(targetBytes),
                        verified,
                        target
                ));
            }
        }

        final String displayName = name;
        toggleBtn.setOnClickListener(v -> h.toggleTorrent(rec));
        row.setOnClickListener(v -> h.openTorrentDetails(rec));
        row.setOnLongClickListener(v -> {
            new MaterialAlertDialogBuilder(requireContext())
                    .setTitle("Remove torrent?")
                    .setMessage("Stop download and remove files for \"" + displayName + "\"?")
                    .setPositiveButton("Delete", (d, w) -> h.deleteTorrent(rec))
                    .setNegativeButton("Cancel", null)
                    .show();
            return true;
        });
    }

    private String formatSize(long bytes) {
        if (bytes >= 1024L * 1024L * 1024L) {
            return String.format(Locale.US, "%.2f GB", bytes / (1024.0 * 1024.0 * 1024.0));
        }
        return String.format(Locale.US, "%.2f MB", bytes / (1024.0 * 1024.0));
    }

    private String estimateEta(double mbps, long remainBytes) {
        if (mbps <= 0.05 || remainBytes <= 0) return "";
        double bytesPerSec = (mbps * 1_000_000.0) / 8.0;
        long sec = Math.round(remainBytes / bytesPerSec);
        if (sec < 60) return String.format(Locale.US, " · %ds left", sec);
        if (sec < 3600) return String.format(Locale.US, " · %dm %ds left", sec / 60, sec % 60);
        return String.format(Locale.US, " · %dh %dm left", sec / 3600, (sec % 3600) / 60);
    }

    private List<DownloadRecord> applyFilters(List<DownloadRecord> raw, MainHost h) {
        List<DownloadRecord> out = new ArrayList<>();
        for (DownloadRecord r : raw) {
            JSONObject snap = h.getLiveSnapshots().get(r.infoHash);
            boolean isDone = snap != null ? snap.optBoolean("done", false)
                    : (r.targetPieces > 0 && r.verifiedPieces >= r.targetPieces
                            && DownloadRecord.STATUS_COMPLETED.equals(r.status));

            if (selectedTab == MainHost.TAB_FILTER_ACTIVE && isDone) continue;
            if (selectedTab == MainHost.TAB_FILTER_COMPLETED && !isDone) continue;

            if (!searchQuery.isEmpty() && !r.name.toLowerCase(Locale.US).contains(searchQuery)) {
                continue;
            }
            out.add(r);
        }
        return out;
    }

    @Nullable
    private MainHost host() {
        return getActivity() instanceof MainHost ? (MainHost) getActivity() : null;
    }
}
