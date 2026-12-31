package com.example.bytorrent.ui;

import android.annotation.SuppressLint;
import android.net.Network;
import android.os.Bundle;
import android.util.Log;
import android.widget.Button;
import android.widget.TextView;

import androidx.annotation.Nullable;
import androidx.appcompat.app.AppCompatActivity;

import com.example.bytorrent.R;
import com.example.bytorrent.engine.NativeEngine;
import com.example.bytorrent.network.NetworkMonitor;
import com.example.bytorrent.network.TcpProbe;

public class MainActivity extends AppCompatActivity {

    private static final String TAG = "MainActivity";

    private NetworkMonitor networkMonitor;
    private TextView wifiStatus;
    private TextView cellStatus;
    private TextView wifiProbeResult;
    private TextView cellProbeResult;
    private TextView rustStatus;

    @Override
    protected void onCreate(@Nullable Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_main);

        // Save views into variables so we can update them or attach listeners later.
        wifiStatus = findViewById(R.id.wifi_status);
        cellStatus = findViewById(R.id.cell_status);
        Button searchButton = findViewById(R.id.search_button);
        wifiProbeResult = findViewById(R.id.wifi_probe_result);
        cellProbeResult = findViewById(R.id.cell_probe_result);
        rustStatus = findViewById(R.id.rust_status);

        // Create NetworkMonitor and pass a listener lambda:
        // Whenever NetworkMonitor calls listener.onNetworkStatusChanged(label, status),
        // this block runs.
        networkMonitor = new NetworkMonitor(this, (label, status) -> {
            // NetworkCallback runs on a background thread, but Android ONLY allows
            // updating UI (TextViews) on the main thread. runOnUiThread() switches
            // us back to the main thread safely.
            runOnUiThread(() -> {
                String message = label + ": " + status;
                if (NetworkMonitor.LABEL_WIFI.equals(label)) {
                    wifiStatus.setText(message);
                } else if (NetworkMonitor.LABEL_CELL.equals(label)) {
                    cellStatus.setText(message);
                }
            });
        });

        // When the button is tapped, test Wi-Fi and Cellular AT THE SAME TIME.
        searchButton.setOnClickListener(v -> {
            Network wifi = networkMonitor.getWifiNetwork();
            Network cell = networkMonitor.getCellNetwork();

            // Send both live NetworkHandle IDs across JNI into our Rust library!
            long wifiHandle = (wifi != null) ? wifi.getNetworkHandle() : 0L;
            long cellHandle = (cell != null) ? cell.getNetworkHandle() : 0L;
            String rustMessage = NativeEngine.describeNetworks(wifiHandle, cellHandle);
            Log.d(TAG, "Rust -> " + rustMessage);
            rustStatus.setText(rustMessage != null ? rustMessage : "Rust: error creating string");

            runProbe(NetworkMonitor.LABEL_WIFI, wifi, wifiProbeResult);
            runProbe(NetworkMonitor.LABEL_CELL, cell, cellProbeResult);
        });
    }

    /**
     * Launches a TCP probe on its own background thread so:
     *   1. Android never throws NetworkOnMainThreadException.
     *   2. Wi-Fi and Cellular run in parallel instead of waiting for each other.
     */
    @SuppressLint("SetTextI18n")
    private void runProbe(String label, Network network, TextView targetView) {
        targetView.setText(label + " IP: Testing...");

        new Thread(() -> {
            String result = TcpProbe.fetchPublicIp(network);
            Log.d(TAG, label + " probe -> " + result);

            // Switch back to the UI thread before touching the TextView.
            runOnUiThread(() -> targetView.setText(label + " IP: " + result));
        }).start();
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
