package com.example.bytorrent.ui;

import androidx.annotation.Nullable;

import com.example.bytorrent.data.AppSettings;
import com.example.bytorrent.data.DownloadRecord;
import com.example.bytorrent.data.DownloadRepository;

import org.json.JSONObject;

import java.util.List;
import java.util.Map;

/**
 * Shared contract implemented by {@link MainActivity} for all 4 tabs, drawer, and sheets.
 */
public interface MainHost {

    int TAB_FILTER_ALL = 0;
    int TAB_FILTER_ACTIVE = 1;
    int TAB_FILTER_COMPLETED = 2;

    void startFullMagnet(String magnetUri);

    void pickAndOpenTorrentFile();

    void startOrResumeSample();

    void toggleTorrent(DownloadRecord record);

    void deleteTorrent(DownloadRecord record);

    void pauseAllDownloads();

    void resumeAllDownloads();

    void resetDownloadCheckpoint();

    void runM8Probe(String magnetUri);

    void openDrawer();

    void openAddTorrentSheet(@Nullable String prefillMagnet);

    void openTorrentDetails(DownloadRecord record);

    void openMediaPreview(String mediaUriOrPath, String title);

    void playFileImmediately(@Nullable String torrentKey, int fileIndex, @Nullable String localPath, String title);

    boolean isDownloadRunning();

    long getWifiHandle();

    long getCellHandle();

    @Nullable
    JSONObject getLatestSnapshot();

    Map<String, JSONObject> getLiveSnapshots();

    List<DownloadRecord> getRecords();

    @Nullable
    DownloadRecord getLatestRecord();

    String getLastProbeOutput();

    AppSettings getSettings();

    DownloadRepository getRepository();

    void refreshAfterSettingsChange();
}
