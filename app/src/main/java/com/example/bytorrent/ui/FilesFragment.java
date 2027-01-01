package com.example.bytorrent.ui;

import android.annotation.SuppressLint;
import android.os.Bundle;
import android.text.Editable;
import android.text.TextWatcher;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.EditText;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.content.ContextCompat;
import androidx.fragment.app.Fragment;

import com.example.bytorrent.R;
import com.example.bytorrent.data.DownloadRecord;
import com.example.bytorrent.storage.StorageHelper;
import com.google.android.material.button.MaterialButton;
import com.google.android.material.chip.ChipGroup;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.File;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;

/**
 * Bottom navigation "Files" tab showing all downloaded & active torrent files with top-row
 * normal file filters (All · Video · Audio · Docs · Other) and direct tap-to-preview playback.
 */
public class FilesFragment extends Fragment {

    private static final int CAT_ALL = 0;
    private static final int CAT_VIDEO = 1;
    private static final int CAT_AUDIO = 2;
    private static final int CAT_DOCS = 3;
    private static final int CAT_OTHER = 4;

    private static final int SORT_RECENT = 0;
    private static final int SORT_NAME = 1;
    private static final int SORT_SIZE = 2;

    private EditText searchInput;
    private MaterialButton sortBtn;
    private LinearLayout listContainer;
    private View emptyState;

    private int category = CAT_ALL;
    private int sortOrder = SORT_RECENT;
    private String searchQuery = "";

    private static class FileItem {
        String name;
        String torrentKey;
        String torrentTitle;
        int fileIndex;
        String localPath;
        long sizeBytes;
        double progressPct;
        int cat;
        boolean playable;
        long modifiedMs;
    }

    @Nullable
    @Override
    public View onCreateView(
            @NonNull LayoutInflater inflater,
            @Nullable ViewGroup container,
            @Nullable Bundle savedInstanceState
    ) {
        return inflater.inflate(R.layout.fragment_files, container, false);
    }

    @SuppressLint("SetTextI18n")
    @Override
    public void onViewCreated(@NonNull View view, @Nullable Bundle savedInstanceState) {
        searchInput = view.findViewById(R.id.files_search_input);
        sortBtn = view.findViewById(R.id.files_btn_sort);
        listContainer = view.findViewById(R.id.files_list_container);
        emptyState = view.findViewById(R.id.files_empty_state);
        ChipGroup filterChips = view.findViewById(R.id.files_filter_chips);

        view.findViewById(R.id.files_btn_drawer).setOnClickListener(v -> {
            MainHost h = host();
            if (h != null) h.openDrawer();
        });

        sortBtn.setOnClickListener(v -> {
            sortOrder = (sortOrder + 1) % 3;
            sortBtn.setText(sortOrder == SORT_NAME ? "Name" : sortOrder == SORT_SIZE ? "Size" : "Recent");
            render();
        });

        filterChips.setOnCheckedStateChangeListener((g, ids) -> {
            int id = g.getCheckedChipId();
            if (id == R.id.chip_file_video) category = CAT_VIDEO;
            else if (id == R.id.chip_file_audio) category = CAT_AUDIO;
            else if (id == R.id.chip_file_docs) category = CAT_DOCS;
            else if (id == R.id.chip_file_other) category = CAT_OTHER;
            else category = CAT_ALL;
            render();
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

        render();
    }

    @SuppressLint("SetTextI18n")
    public void render() {
        if (!isAdded() || listContainer == null) return;
        MainHost h = host();
        if (h == null) return;

        List<FileItem> items = filterAndSort(collectAllFiles(h));
        listContainer.removeAllViews();
        if (items.isEmpty()) {
            emptyState.setVisibility(View.VISIBLE);
            return;
        }
        emptyState.setVisibility(View.GONE);

        LayoutInflater inflater = LayoutInflater.from(requireContext());
        for (FileItem item : items) {
            View row = inflater.inflate(R.layout.item_file_row, listContainer, false);
            ImageView icon = row.findViewById(R.id.file_icon);
            TextView title = row.findViewById(R.id.file_title);
            TextView sub = row.findViewById(R.id.file_subtitle);
            MaterialButton actionBtn = row.findViewById(R.id.file_action_btn);

            title.setText(item.name);

            if (item.cat == CAT_VIDEO) {
                icon.setImageResource(R.drawable.ic_movie);
                icon.setImageTintList(ContextCompat.getColorStateList(requireContext(), R.color.bt_accent));
            } else if (item.cat == CAT_AUDIO) {
                icon.setImageResource(R.drawable.ic_audio);
                icon.setImageTintList(ContextCompat.getColorStateList(requireContext(), R.color.bt_wifi));
            } else {
                icon.setImageResource(R.drawable.ic_doc);
                icon.setImageTintList(ContextCompat.getColorStateList(requireContext(), R.color.bt_cell));
            }

            String sizeStr = formatSize(item.sizeBytes);
            String stateStr = item.progressPct >= 99.9 ? "Ready"
                    : String.format(Locale.US, "%.0f%%", item.progressPct);
            String parentLabel = item.torrentTitle != null && !item.torrentTitle.isEmpty()
                    ? item.torrentTitle + " · " : "";
            sub.setText(parentLabel + sizeStr + " · " + stateStr);

            if (item.playable) {
                actionBtn.setText("Play");
                actionBtn.setTextColor(ContextCompat.getColor(requireContext(), R.color.bt_accent));
            } else {
                actionBtn.setText("Export");
                actionBtn.setTextColor(ContextCompat.getColor(requireContext(), R.color.bt_text_primary));
            }

            View.OnClickListener openAction = v -> onFileClicked(item, h);
            row.setOnClickListener(openAction);
            actionBtn.setOnClickListener(openAction);
            listContainer.addView(row);
        }
    }

    private void onFileClicked(FileItem item, MainHost h) {
        if (item.playable) {
            // Immediate Media3 preview (direct local file when done, or M6 127.0.0.1 HTTP stream while downloading!)
            h.playFileImmediately(item.torrentKey, item.fileIndex, item.localPath, item.name);
        } else {
            if (item.localPath == null || !new File(item.localPath).exists()) {
                Toast.makeText(requireContext(), "Wait until download finishes to export", Toast.LENGTH_SHORT).show();
                return;
            }
            new Thread(() -> {
                android.net.Uri saved = null;
                try {
                    saved = StorageHelper.exportToDownloads(
                            requireContext(),
                            new File(item.localPath),
                            item.name,
                            "application/octet-stream"
                    );
                } catch (java.io.IOException ignored) {
                }
                final android.net.Uri resultUri = saved;
                if (!isAdded()) return;
                requireActivity().runOnUiThread(() -> Toast.makeText(
                        requireContext(),
                        resultUri != null ? "Saved to Downloads/ByTorrent/" + item.name : "Export failed",
                        Toast.LENGTH_SHORT
                ).show());
            }, "export-file-thread").start();
        }
    }

    private List<FileItem> collectAllFiles(MainHost h) {
        List<FileItem> out = new ArrayList<>();
        Set<String> seenPaths = new HashSet<>();

        for (DownloadRecord rec : h.getRecords()) {
            JSONObject live = h.getLiveSnapshots().get(rec.infoHash);
            JSONArray filesArr = live != null ? live.optJSONArray("files") : null;
            if ((filesArr == null || filesArr.length() == 0) && rec.filesJson != null && !rec.filesJson.isEmpty()) {
                try {
                    filesArr = new JSONArray(rec.filesJson);
                } catch (Exception ignored) {
                }
            }
            if (filesArr != null) {
                for (int i = 0; i < filesArr.length(); i++) {
                    JSONObject fObj = filesArr.optJSONObject(i);
                    if (fObj == null) continue;
                    String fname = fObj.optString("name", "");
                    String relPath = fObj.optString("relPath", fname);
                    if (fname.isEmpty()) continue;

                    File localFile = !rec.outDir.isEmpty() ? new File(rec.outDir, relPath) : null;
                    String abs = localFile != null ? localFile.getAbsolutePath() : null;
                    if (abs != null) seenPaths.add(abs);

                    FileItem item = new FileItem();
                    item.name = fname;
                    item.torrentKey = rec.infoHash;
                    item.torrentTitle = rec.name;
                    item.fileIndex = fObj.optInt("index", i);
                    item.localPath = abs;
                    item.sizeBytes = fObj.optLong("size", 0);
                    item.progressPct = fObj.optDouble("progressPct", 0.0);
                    item.cat = classifyFile(fname);
                    item.playable = fObj.optBoolean("streamable", false)
                            || item.cat == CAT_VIDEO || item.cat == CAT_AUDIO;
                    item.modifiedMs = rec.updatedAtMs;
                    out.add(item);
                }
            }
        }

        // Also scan downloads directory on disk so offline / legacy downloads show up automatically.
        File root = h.getSettings().resolveDownloadsRoot(requireContext());
        scanDirectory(root, out, seenPaths, 0);
        return out;
    }

    private void scanDirectory(File dir, List<FileItem> out, Set<String> seenPaths, int depth) {
        if (dir == null || !dir.isDirectory() || depth > 3) return;
        File[] children = dir.listFiles();
        if (children == null) return;
        for (File f : children) {
            if (f.isDirectory()) {
                scanDirectory(f, out, seenPaths, depth + 1);
            } else {
                String name = f.getName();
                if ("session.resume".equals(name) || "metadata.torrent".equals(name)
                        || "source.torrent".equals(name) || name.endsWith(".tmp")) {
                    continue;
                }
                String abs = f.getAbsolutePath();
                if (seenPaths.contains(abs)) continue;
                seenPaths.add(abs);

                FileItem item = new FileItem();
                item.name = name;
                item.torrentKey = null;
                item.torrentTitle = f.getParentFile() != null ? f.getParentFile().getName() : "";
                item.fileIndex = -1;
                item.localPath = abs;
                item.sizeBytes = f.length();
                item.progressPct = 100.0;
                item.cat = classifyFile(name);
                item.playable = item.cat == CAT_VIDEO || item.cat == CAT_AUDIO;
                item.modifiedMs = f.lastModified();
                out.add(item);
            }
        }
    }

    private List<FileItem> filterAndSort(List<FileItem> raw) {
        List<FileItem> out = new ArrayList<>();
        for (FileItem item : raw) {
            if (category != CAT_ALL && item.cat != category) continue;
            if (!searchQuery.isEmpty() && !item.name.toLowerCase(Locale.US).contains(searchQuery)) continue;
            out.add(item);
        }
        if (sortOrder == SORT_NAME) {
            Collections.sort(out, (a, b) -> a.name.compareToIgnoreCase(b.name));
        } else if (sortOrder == SORT_SIZE) {
            Collections.sort(out, (a, b) -> Long.compare(b.sizeBytes, a.sizeBytes));
        } else {
            Collections.sort(out, (a, b) -> Long.compare(b.modifiedMs, a.modifiedMs));
        }
        return out;
    }

    private int classifyFile(String name) {
        String n = name.toLowerCase(Locale.US);
        if (n.endsWith(".mp4") || n.endsWith(".mkv") || n.endsWith(".webm")
                || n.endsWith(".mov") || n.endsWith(".m4v") || n.endsWith(".avi") || n.endsWith(".ts")) {
            return CAT_VIDEO;
        }
        if (n.endsWith(".mp3") || n.endsWith(".aac") || n.endsWith(".m4a")
                || n.endsWith(".flac") || n.endsWith(".ogg") || n.endsWith(".opus") || n.endsWith(".wav")) {
            return CAT_AUDIO;
        }
        if (n.endsWith(".pdf") || n.endsWith(".txt") || n.endsWith(".md")
                || n.endsWith(".epub") || n.endsWith(".doc") || n.endsWith(".docx") || n.endsWith(".srt")) {
            return CAT_DOCS;
        }
        return CAT_OTHER;
    }

    private String formatSize(long bytes) {
        if (bytes >= 1024L * 1024L * 1024L) {
            return String.format(Locale.US, "%.2f GB", bytes / (1024.0 * 1024.0 * 1024.0));
        }
        if (bytes >= 1024L * 1024L) {
            return String.format(Locale.US, "%.2f MB", bytes / (1024.0 * 1024.0));
        }
        return String.format(Locale.US, "%.0f KB", Math.max(1.0, bytes / 1024.0));
    }

    @Nullable
    private MainHost host() {
        return getActivity() instanceof MainHost ? (MainHost) getActivity() : null;
    }
}
