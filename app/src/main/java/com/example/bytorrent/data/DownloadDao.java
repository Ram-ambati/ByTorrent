package com.example.bytorrent.data;

import androidx.room.Dao;
import androidx.room.Insert;
import androidx.room.OnConflictStrategy;
import androidx.room.Query;

import java.util.List;

/**
 * Room DAO for querying and updating persistent download records.
 */
@Dao
public interface DownloadDao {

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    void upsert(DownloadRecord record);

    @Query("SELECT * FROM downloads ORDER BY updated_at_ms DESC")
    List<DownloadRecord> getAll();

    @Query("SELECT * FROM downloads WHERE info_hash = :infoHash LIMIT 1")
    DownloadRecord getByHash(String infoHash);

    @Query("SELECT * FROM downloads WHERE status IN ('DOWNLOADING', 'RESOLVING_METADATA', 'INTERRUPTED', 'PAUSED', 'STOPPED') ORDER BY updated_at_ms DESC")
    List<DownloadRecord> getResumable();

    @Query("UPDATE downloads SET status = :newStatus, updated_at_ms = :updatedAtMs WHERE status IN (:currentStatus, 'RESOLVING_METADATA')")
    int transitionStatus(String currentStatus, String newStatus, long updatedAtMs);

    @Query("UPDATE downloads SET status = 'PAUSED', speed_bps = 0, updated_at_ms = :updatedAtMs WHERE status IN ('DOWNLOADING', 'RESOLVING_METADATA')")
    int clearStaleActiveStates(long updatedAtMs);

    @Query("UPDATE downloads SET status = :newStatus, speed_bps = 0, updated_at_ms = :updatedAtMs WHERE info_hash = :infoHash")
    int updateStatusByHash(String infoHash, String newStatus, long updatedAtMs);

    @Query("DELETE FROM downloads WHERE info_hash = :infoHash")
    void deleteByHash(String infoHash);
}
