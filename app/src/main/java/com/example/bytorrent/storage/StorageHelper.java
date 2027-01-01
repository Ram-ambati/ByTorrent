package com.example.bytorrent.storage;

import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.net.Uri;
import android.os.Environment;
import android.os.StatFs;
import android.provider.MediaStore;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.OutputStream;

/**
 * Storage safety & scoped-storage export helpers (M9).
 *
 * - Pre-flight disk-space check via {@link StatFs} before starting/resuming downloads.
 * - Safe export to the user's public Downloads collection via {@link MediaStore.Downloads}
 *   (Android 10+ / minSdk 29 compliant — requires zero legacy storage permissions).
 */
public final class StorageHelper {

    /** Safety buffer kept free above the expected download size (32 MiB). */
    public static final long SAFETY_MARGIN_BYTES = 32L * 1024L * 1024L;

    private StorageHelper() {}

    /** Returns available free bytes on the filesystem backing {@code dir}. */
    public static long getAvailableBytes(File dir) {
        File check = dir;
        while (check != null && !check.exists()) {
            check = check.getParentFile();
        }
        if (check == null) {
            return 0L;
        }
        StatFs stats = new StatFs(check.getAbsolutePath());
        return stats.getAvailableBytes();
    }

    /** Returns true if {@code dir} has enough free space for {@code requiredBytes} plus margin. */
    public static boolean hasEnoughSpace(File dir, long requiredBytes) {
        long available = getAvailableBytes(dir);
        return available >= Math.max(0L, requiredBytes) + SAFETY_MARGIN_BYTES;
    }

    /**
     * Copies a completed file from app-private storage into {@code Downloads/ByTorrent/}.
     *
     * @return The inserted {@link Uri} inside {@link MediaStore.Downloads}.
     */
    public static Uri exportToDownloads(
            Context context,
            File sourceFile,
            String displayName,
            String mimeType
    ) throws IOException {
        if (sourceFile == null || !sourceFile.isFile()) {
            throw new IOException("Source file does not exist: " + sourceFile);
        }

        ContentResolver resolver = context.getContentResolver();
        ContentValues values = new ContentValues();
        values.put(MediaStore.Downloads.DISPLAY_NAME, displayName);
        values.put(MediaStore.Downloads.MIME_TYPE, mimeType);
        values.put(
                MediaStore.Downloads.RELATIVE_PATH,
                Environment.DIRECTORY_DOWNLOADS + "/ByTorrent"
        );
        values.put(MediaStore.Downloads.IS_PENDING, 1);

        Uri targetUri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values);
        if (targetUri == null) {
            throw new IOException("Failed to create MediaStore Downloads entry");
        }

        try (FileInputStream in = new FileInputStream(sourceFile);
             OutputStream out = resolver.openOutputStream(targetUri)) {
            if (out == null) {
                throw new IOException("Failed to open MediaStore output stream");
            }
            byte[] buf = new byte[64 * 1024];
            int n;
            while ((n = in.read(buf)) != -1) {
                out.write(buf, 0, n);
            }
            out.flush();
        } catch (IOException e) {
            resolver.delete(targetUri, null, null);
            throw e;
        }

        ContentValues doneValues = new ContentValues();
        doneValues.put(MediaStore.Downloads.IS_PENDING, 0);
        resolver.update(targetUri, doneValues, null, null);
        return targetUri;
    }

    /** Recursively removes a directory or file (checkpoints, metadata, and partial media). */
    public static void deleteRecursive(File target) {
        if (target == null || !target.exists()) {
            return;
        }
        if (target.isDirectory()) {
            File[] children = target.listFiles();
            if (children != null) {
                for (File child : children) {
                    deleteRecursive(child);
                }
            }
        }
        //noinspection ResultOfMethodCallIgnored
        target.delete();
    }
}
