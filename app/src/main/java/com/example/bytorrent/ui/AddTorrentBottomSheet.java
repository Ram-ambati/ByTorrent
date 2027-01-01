package com.example.bytorrent.ui;

import android.annotation.SuppressLint;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.os.Bundle;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.TextView;
import android.widget.Toast;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.example.bytorrent.R;
import com.example.bytorrent.data.AppSettings;
import com.example.bytorrent.data.MagnetUtil;
import com.google.android.material.bottomsheet.BottomSheetDialogFragment;
import com.google.android.material.button.MaterialButton;

import java.util.Locale;

/**
 * Add Magnet / .torrent bottom sheet launching full real multi-network downloads
 * (arbitrary magnets via BEP-9 + DHT + UDP + HTTP + PEX, or document-picked .torrent files).
 */
public class AddTorrentBottomSheet extends BottomSheetDialogFragment {

    private static final String ARG_PREFILL = "prefill_magnet";
    private static final String SAMPLE_MAGNET =
            "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c"
                    + "&dn=Big+Buck+Bunny"
                    + "&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce"
                    + "&tr=http%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce";

    private TextView probeOutput;
    private MaterialButton probeBtn;

    public static AddTorrentBottomSheet newInstance(@Nullable String prefillMagnet) {
        AddTorrentBottomSheet sheet = new AddTorrentBottomSheet();
        if (prefillMagnet != null && !prefillMagnet.isEmpty()) {
            Bundle args = new Bundle();
            args.putString(ARG_PREFILL, prefillMagnet);
            sheet.setArguments(args);
        }
        return sheet;
    }

    @Nullable
    @Override
    public View onCreateView(
            @NonNull LayoutInflater inflater,
            @Nullable ViewGroup container,
            @Nullable Bundle savedInstanceState
    ) {
        return inflater.inflate(R.layout.sheet_add_torrent, container, false);
    }

    @SuppressLint("SetTextI18n")
    @Override
    public void onViewCreated(@NonNull View view, @Nullable Bundle savedInstanceState) {
        TextView estView = view.findViewById(R.id.sheet_estimator);
        EditText magnetInput = view.findViewById(R.id.sheet_magnet_input);
        MaterialButton pasteBtn = view.findViewById(R.id.sheet_btn_paste);
        MaterialButton downloadMagnetBtn = view.findViewById(R.id.sheet_btn_download_magnet);
        MaterialButton pickTorrentBtn = view.findViewById(R.id.sheet_btn_pick_torrent);
        MaterialButton startSampleBtn = view.findViewById(R.id.sheet_btn_start_sample);
        probeBtn = view.findViewById(R.id.sheet_btn_probe_magnet);
        probeOutput = view.findViewById(R.id.sheet_probe_output);

        MainHost host = getActivity() instanceof MainHost ? (MainHost) getActivity() : null;

        String prefill = getArguments() != null ? getArguments().getString(ARG_PREFILL) : null;
        if (prefill != null && !prefill.isEmpty()) {
            magnetInput.setText(prefill);
        } else {
            // Auto-fill if clipboard currently holds a magnet:? link!
            String clip = readClipboardMagnet();
            if (clip != null) {
                magnetInput.setText(clip);
            }
        }

        if (host != null) {
            AppSettings s = host.getSettings();
            long est1Gb = s.estimateCellularBytes(1024L * 1024L * 1024L);
            estView.setText(String.format(
                    Locale.US,
                    "Policy: %s · Est. Cellular Data per 1 GB: %.0f MB",
                    s.getNetworkModeLabel(),
                    est1Gb / (1024.0 * 1024.0)
            ));
            String prev = host.getLastProbeOutput();
            if (prev != null && !prev.isEmpty()) {
                probeOutput.setVisibility(View.VISIBLE);
                probeOutput.setText(prev);
            }
        }

        pasteBtn.setOnClickListener(v -> {
            String clip = readClipboardText();
            if (clip != null && !clip.isEmpty()) {
                magnetInput.setText(clip);
            } else {
                Toast.makeText(requireContext(), "Clipboard empty", Toast.LENGTH_SHORT).show();
            }
        });

        downloadMagnetBtn.setOnClickListener(v -> {
            if (host == null) return;
            String uri = magnetInput.getText().toString().trim();
            if (uri.isEmpty()) {
                Toast.makeText(requireContext(), "Paste a magnet:? URI first", Toast.LENGTH_SHORT).show();
                return;
            }
            host.startFullMagnet(uri);
            dismiss();
        });

        pickTorrentBtn.setOnClickListener(v -> {
            if (host != null) {
                host.pickAndOpenTorrentFile();
            }
            dismiss();
        });

        startSampleBtn.setOnClickListener(v -> {
            if (host != null) {
                host.startOrResumeSample();
            }
            dismiss();
        });

        probeBtn.setOnClickListener(v -> {
            if (host == null) return;
            String uri = magnetInput.getText().toString().trim();
            if (uri.isEmpty()) uri = SAMPLE_MAGNET;
            probeBtn.setEnabled(false);
            probeOutput.setVisibility(View.VISIBLE);
            probeOutput.setText("Running live magnet/UDP/DHT/PEX probe on device...");
            host.runM8Probe(uri);
        });
    }

    @Nullable
    private String readClipboardMagnet() {
        String text = readClipboardText();
        return MagnetUtil.isMagnetUri(text) ? text : null;
    }

    @Nullable
    private String readClipboardText() {
        ClipboardManager cm = (ClipboardManager) requireContext().getSystemService(Context.CLIPBOARD_SERVICE);
        if (cm == null || !cm.hasPrimaryClip()) return null;
        ClipData clip = cm.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) return null;
        CharSequence cs = clip.getItemAt(0).coerceToText(requireContext());
        return cs != null ? cs.toString().trim() : null;
    }

    public void updateProbeOutput(String text) {
        if (!isAdded() || probeOutput == null) return;
        probeOutput.setVisibility(View.VISIBLE);
        probeOutput.setText(text);
        if (probeBtn != null) {
            probeBtn.setEnabled(!text.startsWith("Running"));
        }
    }
}
