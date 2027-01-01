package com.example.bytorrent.ui;

import android.net.Uri;
import android.os.Bundle;
import android.widget.TextView;
import android.widget.Toast;

import androidx.annotation.Nullable;
import androidx.appcompat.app.AppCompatActivity;
import androidx.media3.common.MediaItem;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.ui.PlayerView;

import com.example.bytorrent.R;

import java.io.File;

/**
 * Fullscreen dark Media3 ExoPlayer viewer supporting both local files and
 * loopback HTTP Range streams (`http://127.0.0.1:...`) from ByTorrent's M6 StreamServer.
 */
public class PlayerActivity extends AppCompatActivity {

    public static final String EXTRA_URI = "media_uri";
    public static final String EXTRA_TITLE = "media_title";

    private ExoPlayer player;

    @Override
    protected void onCreate(@Nullable Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_player);

        String rawUri = getIntent().getStringExtra(EXTRA_URI);
        String title = getIntent().getStringExtra(EXTRA_TITLE);
        TextView titleView = findViewById(R.id.player_title);
        if (title != null && !title.isEmpty()) {
            titleView.setText(title);
        }

        if (rawUri == null || rawUri.isEmpty()) {
            Toast.makeText(this, "No media URI provided", Toast.LENGTH_SHORT).show();
            finish();
            return;
        }

        Uri mediaUri = rawUri.startsWith("http://") || rawUri.startsWith("https://")
                || rawUri.startsWith("content://") || rawUri.startsWith("file://")
                ? Uri.parse(rawUri)
                : Uri.fromFile(new File(rawUri));

        PlayerView playerView = findViewById(R.id.player_view);
        player = new ExoPlayer.Builder(this).build();
        playerView.setPlayer(player);
        player.setMediaItem(MediaItem.fromUri(mediaUri));
        player.prepare();
        player.play();
    }

    @Override
    protected void onStop() {
        super.onStop();
        if (player != null) {
            player.pause();
        }
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        if (player != null) {
            player.release();
            player = null;
        }
    }
}
