package com.example.bytorrent.ui;

import android.annotation.SuppressLint;
import android.os.Bundle;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.content.ContextCompat;
import androidx.fragment.app.Fragment;

import com.example.bytorrent.R;
import com.example.bytorrent.data.AppSettings;
import com.example.bytorrent.data.DownloadRecord;
import com.google.android.material.progressindicator.LinearProgressIndicator;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.Locale;

/**
 * Pure Multi-Network Telemetry & Scheduler Diagnostics tab (no dev/test toggle controls).
 */
public class NetworkMonitorFragment extends Fragment {

    private TextView policyBadge;
    private TextView combinedSpeed;
    private TextView totalTransferred;
    private View stackedWifi;
    private View stackedCell;

    private TextView wifiState;
    private TextView wifiShare;
    private LinearProgressIndicator wifiBar;
    private TextView wifiMetrics;
    private TextView wifiPeer;

    private TextView cellState;
    private TextView cellShare;
    private LinearProgressIndicator cellBar;
    private TextView cellMetrics;
    private TextView cellPeer;

    private TextView eventsFeed;

    @Nullable
    @Override
    public View onCreateView(
            @NonNull LayoutInflater inflater,
            @Nullable ViewGroup container,
            @Nullable Bundle savedInstanceState
    ) {
        return inflater.inflate(R.layout.fragment_network, container, false);
    }

    @Override
    public void onViewCreated(@NonNull View view, @Nullable Bundle savedInstanceState) {
        policyBadge = view.findViewById(R.id.net_policy_badge);
        combinedSpeed = view.findViewById(R.id.net_combined_speed);
        totalTransferred = view.findViewById(R.id.net_total_transferred);
        stackedWifi = view.findViewById(R.id.net_stacked_wifi);
        stackedCell = view.findViewById(R.id.net_stacked_cell);

        wifiState = view.findViewById(R.id.net_wifi_state);
        wifiShare = view.findViewById(R.id.net_wifi_share);
        wifiBar = view.findViewById(R.id.net_wifi_progress);
        wifiMetrics = view.findViewById(R.id.net_wifi_metrics);
        wifiPeer = view.findViewById(R.id.net_wifi_peer);

        cellState = view.findViewById(R.id.net_cell_state);
        cellShare = view.findViewById(R.id.net_cell_share);
        cellBar = view.findViewById(R.id.net_cell_progress);
        cellMetrics = view.findViewById(R.id.net_cell_metrics);
        cellPeer = view.findViewById(R.id.net_cell_peer);

        eventsFeed = view.findViewById(R.id.net_events_feed);
        render();
    }

    @SuppressLint("SetTextI18n")
    public void render() {
        if (!isAdded() || combinedSpeed == null) return;
        MainHost host = host();
        if (host == null) return;

        AppSettings s = host.getSettings();
        policyBadge.setText(s.getNetworkModeLabel());

        boolean running = host.isDownloadRunning();
        JSONObject snap = host.getLatestSnapshot();

        if (running && snap != null) {
            double totalMbps = 0.0;
            long totalBytes = 0L;
            long wBytes = 0L;
            long cBytes = 0L;
            double wSpeed = 0.0;
            double cSpeed = 0.0;
            JSONObject primaryWifi = null;
            JSONObject primaryCell = null;

            for (JSONObject obj : host.getLiveSnapshots().values()) {
                totalMbps += obj.optDouble("combinedMbps", 0.0);
                JSONObject w = obj.optJSONObject("wifi");
                JSONObject c = obj.optJSONObject("cell");
                if (w != null) {
                    wBytes += w.optLong("bytes", 0);
                    wSpeed += w.optDouble("speedMbps", 0.0);
                    if (primaryWifi == null) primaryWifi = w;
                }
                if (c != null) {
                    cBytes += c.optLong("bytes", 0);
                    cSpeed += c.optDouble("speedMbps", 0.0);
                    if (primaryCell == null) primaryCell = c;
                }
            }
            totalBytes = wBytes + cBytes;

            combinedSpeed.setText(String.format(Locale.US, "%.2f", totalMbps));
            totalTransferred.setText(String.format(Locale.US, "%.2f MB", totalBytes / (1024.0 * 1024.0)));

            double wShare = totalBytes > 0 ? (wBytes * 100.0) / totalBytes : 50.0;
            double cShare = totalBytes > 0 ? (cBytes * 100.0) / totalBytes : 50.0;
            updateStackedBar(wShare, cShare);

            if (primaryWifi != null) {
                renderCard(primaryWifi, wBytes, wShare, wSpeed, wifiState, wifiShare, wifiBar, wifiMetrics, wifiPeer, R.color.bt_wifi);
            }
            if (primaryCell != null) {
                renderCard(primaryCell, cBytes, cShare, cSpeed, cellState, cellShare, cellBar, cellMetrics, cellPeer, R.color.bt_cell);
            }

            renderEvents(snap.optJSONArray("recent"));
        } else {
            long historicWifi = 0L;
            long historicCell = 0L;
            for (DownloadRecord r : host.getRecords()) {
                historicWifi += r.wifiBytes;
                historicCell += r.cellBytes;
            }
            long sum = historicWifi + historicCell;

            combinedSpeed.setText("0.00");
            totalTransferred.setText(String.format(Locale.US, "%.2f MB total", sum / (1024.0 * 1024.0)));

            boolean wUp = host.getWifiHandle() != 0;
            boolean cUp = host.getCellHandle() != 0;
            double wShare = sum > 0 ? (historicWifi * 100.0) / sum : (wUp ? 50.0 : 0.0);
            double cShare = sum > 0 ? (historicCell * 100.0) / sum : (cUp ? 50.0 : 0.0);
            updateStackedBar(wShare, cShare);

            wifiState.setText(wUp ? "Ready" : "Offline");
            wifiState.setTextColor(ContextCompat.getColor(requireContext(), wUp ? R.color.bt_wifi : R.color.bt_text_muted));
            wifiShare.setText(String.format(Locale.US, "%.1f%%", sum > 0 ? wShare : 0.0));
            wifiBar.setProgress((int) Math.round(sum > 0 ? wShare * 10.0 : 0.0));
            wifiMetrics.setText(String.format(Locale.US, "%.2f MB  ·  0.00 Mbps  ·  Standby", historicWifi / (1024.0 * 1024.0)));
            wifiPeer.setText(wUp ? "NDK socket binding ready" : "No Wi-Fi interface");

            cellState.setText(cUp ? "Ready" : "Offline");
            cellState.setTextColor(ContextCompat.getColor(requireContext(), cUp ? R.color.bt_cell : R.color.bt_text_muted));
            cellShare.setText(String.format(Locale.US, "%.1f%%", sum > 0 ? cShare : 0.0));
            cellBar.setProgress((int) Math.round(sum > 0 ? cShare * 10.0 : 0.0));
            cellMetrics.setText(String.format(Locale.US, "%.2f MB  ·  0.00 Mbps  ·  Standby", historicCell / (1024.0 * 1024.0)));
            cellPeer.setText(cUp ? "NDK socket binding ready" : "No Cellular interface");

            eventsFeed.setText("No active swarm session.\nAdjust Network Mode, Cellular Quota, or Speed Caps in Settings → Multi-Network.");
        }
    }

    private void updateStackedBar(double wifiPct, double cellPct) {
        float w = (float) Math.max(0.0, wifiPct);
        float c = (float) Math.max(0.0, cellPct);
        if (w + c <= 0.1f) {
            w = 0f;
            c = 0f;
        }
        ((LinearLayout.LayoutParams) stackedWifi.getLayoutParams()).weight = w;
        ((LinearLayout.LayoutParams) stackedCell.getLayoutParams()).weight = c;
        stackedWifi.requestLayout();
        stackedCell.requestLayout();
    }

    @SuppressLint("SetTextI18n")
    private void renderCard(
            JSONObject net,
            long totalBytes,
            double sharePct,
            double speedMbps,
            TextView stateView,
            TextView shareView,
            LinearProgressIndicator bar,
            TextView metricsView,
            TextView peerView,
            int activeColor
    ) {
        boolean available = net.optBoolean("available", false);
        long rtt = net.optLong("rttMs", 0);
        int pipe = net.optInt("pipeline", 0);
        double stab = net.optDouble("stability", 0.0);
        String decision = net.optString("decision", "Waiting");
        String peer = net.optString("peer", "");

        stateView.setText(decision);
        int color = "Active".equals(decision) && available ? activeColor
                : decision.contains("quota") ? R.color.bt_warn
                : R.color.bt_text_muted;
        stateView.setTextColor(ContextCompat.getColor(requireContext(), color));

        shareView.setText(String.format(Locale.US, "%.1f%%", sharePct));
        bar.setProgress((int) Math.round(sharePct * 10.0));
        metricsView.setText(String.format(
                Locale.US,
                "%.2f MB  ·  %.2f Mbps  ·  RTT %s  ·  Pipe %d  ·  Stab %.2f",
                totalBytes / (1024.0 * 1024.0),
                speedMbps,
                rtt > 0 ? (rtt + " ms") : "—",
                pipe,
                stab
        ));
        peerView.setText(peer.isEmpty() ? "Peer: scanning swarm..." : "Peer: " + peer);
    }

    private void renderEvents(@Nullable JSONArray recent) {
        if (recent == null || recent.length() == 0) {
            eventsFeed.setText("Initializing adaptive block scheduler...");
            return;
        }
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < recent.length(); i++) {
            sb.append("• ").append(recent.optString(i)).append('\n');
        }
        eventsFeed.setText(sb.toString().trim());
    }

    @Nullable
    private MainHost host() {
        return getActivity() instanceof MainHost ? (MainHost) getActivity() : null;
    }
}
