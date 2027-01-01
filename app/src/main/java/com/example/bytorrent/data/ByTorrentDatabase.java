package com.example.bytorrent.data;

import android.content.Context;

import androidx.room.Database;
import androidx.room.Room;
import androidx.room.RoomDatabase;

/**
 * Singleton Room SQLite database for ByTorrent (M10 v2 schema).
 */
@Database(entities = {DownloadRecord.class}, version = 2, exportSchema = false)
public abstract class ByTorrentDatabase extends RoomDatabase {

    private static final String DB_NAME = "bytorrent.db";
    private static volatile ByTorrentDatabase instance;

    public abstract DownloadDao downloadDao();

    public static ByTorrentDatabase getInstance(Context context) {
        if (instance == null) {
            synchronized (ByTorrentDatabase.class) {
                if (instance == null) {
                    instance = Room.databaseBuilder(
                                    context.getApplicationContext(),
                                    ByTorrentDatabase.class,
                                    DB_NAME
                            )
                            .fallbackToDestructiveMigration(true)
                            .build();
                }
            }
        }
        return instance;
    }
}
