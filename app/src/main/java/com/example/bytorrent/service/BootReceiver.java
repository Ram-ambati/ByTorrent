package com.example.bytorrent.service;

import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.util.Log;

import androidx.core.app.NotificationCompat;

import com.example.bytorrent.R;
import com.example.bytorrent.data.DownloadRecord;
import com.example.bytorrent.data.DownloadRepository;
import com.example.bytorrent.ui.MainActivity;

import java.util.List;
import java.util.concurrent.Executors;

/**
 * Handles {@link Intent#ACTION_BOOT_COMPLETED} for safe reboot recovery (M9).
 *
 * Marks any in-flight downloads left in {@code DOWNLOADING} as {@code INTERRUPTED}
 * and surfaces a tap-to-resume notification — never silently burning mobile data
 * after a device restart without user awareness.
 */
public class BootReceiver extends BroadcastReceiver {

    private static final String TAG = "BootReceiver";
    private static final int RECOVERY_NOTIFICATION_ID = 9002;

    @Override
    public void onReceive(Context context, Intent intent) {
        if (intent == null || !Intent.ACTION_BOOT_COMPLETED.equals(intent.getAction())) {
            return;
        }
        final PendingResult pending = goAsync();
        final Context appCtx = context.getApplicationContext();

        Executors.newSingleThreadExecutor().execute(() -> {
            try {
                DownloadRepository repo = new DownloadRepository(appCtx);
                int updated = repo.markDownloadingInterruptedSync();
                List<DownloadRecord> resumable = repo.getResumableSync();
                Log.i(TAG, "Boot recovery: marked " + updated + " interrupted; " + resumable.size() + " resumable");

                if (!resumable.isEmpty()) {
                    DownloadService.ensureNotificationChannel(appCtx);
                    Intent open = new Intent(appCtx, MainActivity.class);
                    PendingIntent pi = PendingIntent.getActivity(
                            appCtx, 2, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT
                    );
                    NotificationManager nm = (NotificationManager) appCtx.getSystemService(Context.NOTIFICATION_SERVICE);
                    if (nm != null) {
                        NotificationCompat.Builder b = new NotificationCompat.Builder(appCtx, DownloadService.CHANNEL_ID)
                                .setSmallIcon(R.mipmap.ic_launcher)
                                .setContentTitle(appCtx.getString(R.string.app_name))
                                .setContentText(resumable.size() + " interrupted download(s) ready to resume")
                                .setContentIntent(pi)
                                .setAutoCancel(true);
                        nm.notify(RECOVERY_NOTIFICATION_ID, b.build());
                    }
                }
            } catch (Exception e) {
                Log.e(TAG, "Boot recovery check failed", e);
            } finally {
                pending.finish();
            }
        });
    }
}
