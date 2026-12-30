package com.example.bytorrent.ui;

import android.os.Bundle;
import android.widget.TextView;

import androidx.annotation.Nullable;
import androidx.appcompat.app.AppCompatActivity;

import com.example.bytorrent.R;
import com.example.bytorrent.network.NetworkMonitor;

public class MainActivity extends AppCompatActivity {

    private NetworkMonitor networkMonitor;
    private TextView wifiStatus;
    private TextView cellStatus;

    @Override
    protected void onCreate(@Nullable Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_main);

        // Save both TextViews into variables so we can update their text later.
        wifiStatus = findViewById(R.id.wifi_status);
        cellStatus = findViewById(R.id.cell_status);

        // Create NetworkMonitor and pass a listener lambda:
        // Whenever NetworkMonitor calls listener.onNetworkStatusChanged(label, status),
        // this block runs.
        networkMonitor = new NetworkMonitor(this, (label, status) -> {
            // NetworkCallback runs on a background thread, but Android ONLY allows
            // updating UI (TextViews) on the main thread. runOnUiThread() switches
            // us back to the main thread safely.
            runOnUiThread(() -> {
                String message = label + ": " + status;
                if ("Wi-Fi".equals(label)) {
                    wifiStatus.setText(message);
                } else if ("Cellular".equals(label)) {
                    cellStatus.setText(message);
                }
            });
        });
    }

    @Override
    protected void onStart() {
        super.onStart();
        // Start requesting Wi-Fi and cellular when the screen becomes visible.
        networkMonitor.start();
    }

    @Override
    protected void onStop() {
        super.onStop();
        // Release the network requests when you leave the app so cellular doesn't
        // keep draining battery in the background.
        networkMonitor.stop();
    }
}
