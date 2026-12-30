package com.example.bytorrent.network;

import android.net.Network;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.charset.StandardCharsets;

/**
 * M2 proof-of-concept: opens ONE raw TCP socket bound to a specific Android Network
 * and asks api.ipify.org for the public IP address seen on that network.
 * <p>
 * This mirrors the exact steps our Rust engine will perform in M4:
 *   1. Resolve DNS on that specific network
 *   2. Create a TCP socket
 *   3. Bind the socket to that network BEFORE connecting
 *   4. Connect, write raw request bytes, read response bytes, close
 */
public class TcpProbe {

    private static final String HOST = "api.ipify.org";
    private static final int PORT = 80;
    private static final int TIMEOUT_MS = 5000;

    /**
     * Fetches the public IP visible through the given Network.
     * IMPORTANT: Must be called on a background thread—never on Android's UI thread!
     */
    public static String fetchPublicIp(Network network) {
        if (network == null) {
            return "No network available";
        }

        // Measure how long the full DNS + connect + request + response takes.
        long startMs = System.currentTimeMillis();

        try (Socket socket = new Socket()) {
            // 1. Resolve hostname SPECIFICALLY over this network.
            // Crucial on IPv6-only/NAT64 cellular where Wi-Fi's DNS answer may not work!
            InetAddress address = network.getByName(HOST);

            // 2. Bind the socket to this exact network BEFORE calling connect().
            // Without this, Android sends packets out the default network (usually Wi-Fi).
            network.bindSocket(socket);

            socket.connect(new InetSocketAddress(address, PORT), TIMEOUT_MS);
            socket.setSoTimeout(TIMEOUT_MS);

            // 4. Send a minimal raw HTTP/1.1 GET request over TCP.
            // "Connection: close" asks the server to close right after the reply.
            String request = "GET / HTTP/1.1\r\n"
                    + "Host: " + HOST + "\r\n"
                    + "Connection: close\r\n"
                    + "\r\n";
            OutputStream out = socket.getOutputStream();
            out.write(request.getBytes(StandardCharsets.UTF_8));
            out.flush();

            // 5. Read the response line by line.
            // For api.ipify.org, the last non-empty line is the IP address.
            String lastLine = null;
            try (BufferedReader reader = new BufferedReader(
                    new InputStreamReader(socket.getInputStream(), StandardCharsets.UTF_8))) {
                String line;
                while ((line = reader.readLine()) != null) {
                    if (!line.trim().isEmpty()) {
                        lastLine = line.trim();
                    }
                }
            }

            long elapsedMs = System.currentTimeMillis() - startMs;
            if (lastLine == null) {
                return "Empty response (" + elapsedMs + " ms)";
            }

            return lastLine + " (" + elapsedMs + " ms, dns=" + address.getHostAddress() + ")";
        } catch (IOException e) {
            // Return the error as text instead of throwing RuntimeException,
            // so a dropped network shows up cleanly on screen instead of crashing the app.
            long elapsedMs = System.currentTimeMillis() - startMs;
            return "Error (" + elapsedMs + " ms): " + e.getMessage();
        }
    }
}
