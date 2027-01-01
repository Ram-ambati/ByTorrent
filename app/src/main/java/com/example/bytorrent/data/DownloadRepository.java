package com.example.bytorrent.data;

import android.content.Context;

import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * Thin background-threaded wrapper around {@link DownloadDao}.
 * Keeps all SQLite reads/writes strictly off the Android main thread.
 */
public class DownloadRepository {

    public interface Callback<T> {
        void onResult(T value);
    }

    private final DownloadDao dao;
    private final ExecutorService executor = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "bytorrent-db");
        t.setDaemon(true);
        return t;
    });

    public DownloadRepository(Context context) {
        this.dao = ByTorrentDatabase.getInstance(context).downloadDao();
    }

    public void upsertAsync(DownloadRecord record) {
        record.updatedAtMs = System.currentTimeMillis();
        executor.execute(() -> dao.upsert(record));
    }

    public void upsertSync(DownloadRecord record) {
        record.updatedAtMs = System.currentTimeMillis();
        dao.upsert(record);
    }

    public void updateStatusAsync(String infoHash, String status) {
        long now = System.currentTimeMillis();
        executor.execute(() -> dao.updateStatusByHash(infoHash, status, now));
    }

    public void getByHashAsync(String infoHash, Callback<DownloadRecord> callback) {
        executor.execute(() -> callback.onResult(dao.getByHash(infoHash)));
    }

    public void getLatestAsync(Callback<DownloadRecord> callback) {
        executor.execute(() -> {
            List<DownloadRecord> rows = dao.getAll();
            callback.onResult(rows.isEmpty() ? null : rows.get(0));
        });
    }

    public void getAllAsync(Callback<List<DownloadRecord>> callback) {
        executor.execute(() -> callback.onResult(dao.getAll()));
    }

    public List<DownloadRecord> getResumableSync() {
        return dao.getResumable();
    }

    public int markDownloadingInterruptedSync() {
        return dao.transitionStatus(
                DownloadRecord.STATUS_DOWNLOADING,
                DownloadRecord.STATUS_INTERRUPTED,
                System.currentTimeMillis()
        );
    }

    public void reconcileStaleStatesThenLoadAll(Callback<List<DownloadRecord>> callback) {
        executor.execute(() -> {
            dao.clearStaleActiveStates(System.currentTimeMillis());
            callback.onResult(dao.getAll());
        });
    }

    public void deleteAsync(String infoHash) {
        executor.execute(() -> dao.deleteByHash(infoHash));
    }
}
