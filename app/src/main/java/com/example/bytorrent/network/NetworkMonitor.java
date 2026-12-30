package com.example.bytorrent.network;

import android.content.Context;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.util.Log;

import androidx.annotation.NonNull;

/**
 * Watches Wi-Fi and cellular networks using Android's ConnectivityManager.
 * <p>
 * Step 3 (M1): Actively requests BOTH Wi-Fi and cellular so Android can keep
 * them alive at the same time, then reports each network's handle and status
 * through a simple Listener interface.
 */
public class NetworkMonitor {
    private static final String TAG = "NetworkMonitor";
    private final ConnectivityManager connectivityManager;
    private final Listener listener;
    private ConnectivityManager.NetworkCallback wifiCallback;
    private ConnectivityManager.NetworkCallback cellCallback;
    private boolean isMonitoring = false;

    /**
     * Constructor: Notice we only ask for Context and Listener—NOT ConnectivityManager.
     * We fetch ConnectivityManager ourselves from the app context so callers stay simple
     * and so we don't accidentally hold a reference to a destroyed Activity.
     */
    public NetworkMonitor(Context context, Listener listener) {
        this.listener = listener;
        this.connectivityManager = (ConnectivityManager) context
                .getApplicationContext()
                .getSystemService(Context.CONNECTIVITY_SERVICE);
    }

    /**
     * Simple callback contract so NetworkMonitor never touches TextView or UI classes.
     */
    public interface Listener {
        void onNetworkStatusChanged(String label, String status);
    }

    /**
     * Small helper that logs every event to Logcat AND sends it to our Listener.
     */
    private void notifyStatus(String label, String status) {
        Log.d(TAG, label + ": " + status);
        if (listener != null) {
            listener.onNetworkStatusChanged(label, status);
        }
    }

    /**
     * Creates a NetworkCallback (an "anonymous inner class" using curly braces { ... }).
     * We pass a label ("Wi-Fi" or "Cellular") so we can reuse the same logic for both
     * instead of copy-pasting four overridden methods twice.
     */
    private ConnectivityManager.NetworkCallback createCallback(String label) {
        return new ConnectivityManager.NetworkCallback() {

            // Called when Android finds/brings up a matching network.
            @Override
            public void onAvailable(@NonNull Network network) {
                // getNetworkHandle() returns a unique long ID for this network.
                // Later (M3/M4), we pass this exact number into Rust to bind sockets!
                long handle = network.getNetworkHandle();
                notifyStatus(label, "Available\nhandle=" + handle);
            }

            // Called whenever details about this network change (speed, internet check, etc.).
            @Override
            public void onCapabilitiesChanged(
                    @NonNull Network network,
                    @NonNull NetworkCapabilities caps
            ) {
                long handle = network.getNetworkHandle();
                // VALIDATED = Android actually confirmed real internet access (not captive portal).
                boolean validated = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED);
                // Careful! The constant is NOT_METERED, so "!" flips it into "is metered?".
                boolean metered = !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
                // Rough bandwidth estimates reported by Android (in kilobits per second).
                int downKbps = caps.getLinkDownstreamBandwidthKbps();
                int upKbps = caps.getLinkUpstreamBandwidthKbps();

                String status = "Connected\n"
                        + "handle=" + handle + "\n"
                        + "validated=" + validated + ", metered=" + metered + "\n"
                        + "est down=" + downKbps + " kbps, up=" + upKbps + " kbps";
                notifyStatus(label, status);
            }

            // Called when this network disconnects or is lost.
            @Override
            public void onLost(@NonNull Network network) {
                notifyStatus(label, "Lost (handle=" + network.getNetworkHandle() + ")");
            }

            // Called when Android cannot satisfy the request (e.g. mobile data is turned off).
            @Override
            public void onUnavailable() {
                notifyStatus(label, "Unavailable");
            }
        };
    }

    /**
     * Starts requesting both Wi-Fi and Cellular networks simultaneously.
     */
    public void start() {
        if (isMonitoring || connectivityManager == null) {
            return;
        }

        // A NetworkRequest is a "wish list" describing what kind of network we want.
        NetworkRequest wifiRequest = new NetworkRequest.Builder()
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
                .build();

        NetworkRequest cellRequest = new NetworkRequest.Builder()
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                .addTransportType(NetworkCapabilities.TRANSPORT_CELLULAR)
                .build();

        wifiCallback = createCallback("Wi-Fi");
        cellCallback = createCallback("Cellular");

        // requestNetwork() asks Android to ACTUALLY bring up and keep cellular alive
        // even when Wi-Fi is already connected (unlike registerNetworkCallback, which
        // only passively watches whatever network is already active).
        connectivityManager.requestNetwork(wifiRequest, wifiCallback);
        connectivityManager.requestNetwork(cellRequest, cellCallback);

        isMonitoring = true;
        Log.d(TAG, "Started monitoring Wi-Fi and Cellular");
    }

    /**
     * Stops monitoring and releases both network requests so Android doesn't waste battery.
     */
    public void stop() {
        if (!isMonitoring || connectivityManager == null) {
            return;
        }

        safeUnregister(wifiCallback);
        safeUnregister(cellCallback);
        wifiCallback = null;
        cellCallback = null;

        isMonitoring = false;
        Log.d(TAG, "Stopped monitoring");
    }

    /**
     * Helper to unregister a callback safely. Android throws IllegalArgumentException
     * if a callback wasn't registered or was already unregistered.
     */
    private void safeUnregister(ConnectivityManager.NetworkCallback callback) {
        if (callback == null) {
            return;
        }
        try {
            connectivityManager.unregisterNetworkCallback(callback);
        } catch (IllegalArgumentException ignored) {
            // Already unregistered; nothing to clean up.
        }
    }
}

