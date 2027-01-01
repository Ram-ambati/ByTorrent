package com.example.bytorrent.ui;

import android.annotation.SuppressLint;
import android.content.Intent;
import android.os.Bundle;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.fragment.app.Fragment;

import com.example.bytorrent.R;
import com.example.bytorrent.data.AppSettings;
import com.example.bytorrent.storage.StorageHelper;

import java.io.File;
import java.util.Locale;

/**
 * LibreTorrent-style 7-category Settings hub; tapping ANY row opens the dedicated
 * {@link SettingsCategoryActivity} full scrollable screen.
 */
public class SettingsFragment extends Fragment {

    private TextView appearanceSub;
    private TextView multiNetSub;
    private TextView behaviorSub;
    private TextView protocolSub;
    private TextView storageSub;
    private TextView streamingSub;
    private TextView limitsSub;

    @Nullable
    @Override
    public View onCreateView(
            @NonNull LayoutInflater inflater,
            @Nullable ViewGroup container,
            @Nullable Bundle savedInstanceState
    ) {
        return inflater.inflate(R.layout.fragment_settings, container, false);
    }

    @Override
    public void onViewCreated(@NonNull View view, @Nullable Bundle savedInstanceState) {
        appearanceSub = view.findViewById(R.id.cat_appearance_sub);
        multiNetSub = view.findViewById(R.id.cat_multinet_sub);
        behaviorSub = view.findViewById(R.id.cat_behavior_sub);
        protocolSub = view.findViewById(R.id.cat_protocol_sub);
        storageSub = view.findViewById(R.id.cat_storage_sub);
        streamingSub = view.findViewById(R.id.cat_streaming_sub);
        limitsSub = view.findViewById(R.id.cat_limits_sub);

        view.findViewById(R.id.cat_appearance).setOnClickListener(v -> openCategory(SettingsCategoryActivity.CAT_APPEARANCE));
        view.findViewById(R.id.cat_multinet).setOnClickListener(v -> openCategory(SettingsCategoryActivity.CAT_MULTINET));
        view.findViewById(R.id.cat_behavior).setOnClickListener(v -> openCategory(SettingsCategoryActivity.CAT_BEHAVIOR));
        view.findViewById(R.id.cat_protocol).setOnClickListener(v -> openCategory(SettingsCategoryActivity.CAT_PROTOCOL));
        view.findViewById(R.id.cat_storage).setOnClickListener(v -> openCategory(SettingsCategoryActivity.CAT_STORAGE));
        view.findViewById(R.id.cat_streaming).setOnClickListener(v -> openCategory(SettingsCategoryActivity.CAT_STREAMING));
        view.findViewById(R.id.cat_limits).setOnClickListener(v -> openCategory(SettingsCategoryActivity.CAT_LIMITS));

        render();
    }

    @Override
    public void onResume() {
        super.onResume();
        render();
    }

    private void openCategory(String category) {
        Intent i = new Intent(requireContext(), SettingsCategoryActivity.class);
        i.putExtra(SettingsCategoryActivity.EXTRA_CATEGORY, category);
        startActivity(i);
    }

    @SuppressLint("SetTextI18n")
    public void render() {
        if (!isAdded() || multiNetSub == null) return;
        MainHost host = host();
        if (host == null) return;

        AppSettings s = host.getSettings();

        String themeLabel = s.getThemeMode() == 1 ? "AMOLED Dark" : s.getThemeMode() == 2 ? "System" : "Obsidian Dark";
        appearanceSub.setText(themeLabel + (s.isFunctionalColorBars() ? " · Telemetry colors ON" : " · Monochrome"));

        long quota = s.getCellularQuotaBytes();
        String qText = quota > 0 ? (quota / (1024L * 1024L) + " MB quota") : "Unlimited quota";
        int capMbps = s.getCellularSpeedCapMbps();
        multiNetSub.setText(s.getNetworkModeLabel() + " · " + qText + (capMbps > 0 ? (" · " + capMbps + " Mbps cap") : ""));

        behaviorSub.setText((s.isBatteryControlEnabled() ? "Battery guard <" + s.getBatteryThresholdPct() + "%" : "Battery guard OFF")
                + (s.isDownloadOnlyWhileCharging() ? " · Charging only" : "")
                + (s.isKeepCpuAwake() ? " · WakeLock ON" : ""));

        String portStr = s.isRandomPortEnabled() ? "Random port" : "Port " + s.getListenPort();
        protocolSub.setText((s.isDhtEnabled() ? "DHT ON · " : "DHT OFF · ")
                + (s.isPexEnabled() ? "PEX ON · " : "")
                + portStr
                + (s.isCellularSeedingAllowed() ? " · Cell seed ON" : " · Cell seed OFF"));

        File dir = s.resolveDownloadsRoot(requireContext());
        long freeGb = StorageHelper.getAvailableBytes(dir) / (1024L * 1024L * 1024L);
        storageSub.setText(dir.getName() + "/ · " + freeGb + " GB free");

        streamingSub.setText((s.isStreamingEnabled() ? "127.0.0.1 HTTP Range ON" : "Disabled")
                + " · Buffer " + s.getStreamBufferMb() + " MB");

        int maxDown = s.getMaxDownloadKbps();
        String downStr = maxDown > 0 ? (maxDown + " KB/s") : "Unlimited";
        limitsSub.setText(String.format(
                Locale.US,
                "Down: %s · Active max %d%s",
                downStr,
                s.getMaxActiveDownloads(),
                s.isOvernightScheduleEnabled()
                        ? String.format(Locale.US, " · Night %02d:00–%02d:00", s.getScheduleStartHour(), s.getScheduleEndHour())
                        : ""
        ));
    }

    @Nullable
    private MainHost host() {
        return getActivity() instanceof MainHost ? (MainHost) getActivity() : null;
    }
}
