package com.example.bytorrent.data;

import android.net.Uri;

import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Locale;

/**
 * Lightweight parser helpers for extracting normalized 40-char hex info-hash & display name
 * from magnet:? URIs or filenames in Java before dispatching to Rust.
 */
public final class MagnetUtil {

    private MagnetUtil() {}

    public static boolean isMagnetUri(String text) {
        return text != null && text.trim().toLowerCase(Locale.US).startsWith("magnet:?");
    }

    /** Extracts lowercase 40-char hex key from btih (supports 40-char hex or 32-char Base32), or hashes URI. */
    public static String extractKey(String magnetUri) {
        if (magnetUri == null) return "";
        String trimmed = magnetUri.trim();
        try {
            int q = trimmed.indexOf('?');
            if (q >= 0 && q + 1 < trimmed.length()) {
                String[] parts = trimmed.substring(q + 1).split("&");
                for (String p : parts) {
                    int eq = p.indexOf('=');
                    if (eq <= 0) continue;
                    String k = p.substring(0, eq).toLowerCase(Locale.US);
                    String v = Uri.decode(p.substring(eq + 1));
                    if ("xt".equals(k) && v.toLowerCase(Locale.US).startsWith("urn:btih:")) {
                        String hash = v.substring("urn:btih:".length()).trim();
                        if (hash.length() == 40 && hash.matches("[0-9a-fA-F]{40}")) {
                            return hash.toLowerCase(Locale.US);
                        }
                        if (hash.length() == 32) {
                            byte[] raw = decodeBase32(hash);
                            if (raw != null && raw.length == 20) {
                                return bytesToHex(raw);
                            }
                        }
                    }
                }
            }
        } catch (Exception ignored) {
        }
        return sha1Hex(trimmed.getBytes(StandardCharsets.UTF_8));
    }

    public static String extractDisplayName(String magnetUri) {
        if (magnetUri == null) return "Magnet Download";
        try {
            int q = magnetUri.indexOf('?');
            if (q >= 0 && q + 1 < magnetUri.length()) {
                String[] parts = magnetUri.substring(q + 1).split("&");
                for (String p : parts) {
                    int eq = p.indexOf('=');
                    if (eq <= 0) continue;
                    if ("dn".equalsIgnoreCase(p.substring(0, eq))) {
                        String decoded = Uri.decode(p.substring(eq + 1).replace('+', ' ')).trim();
                        if (!decoded.isEmpty()) {
                            return decoded;
                        }
                    }
                }
            }
        } catch (Exception ignored) {
        }
        String key = extractKey(magnetUri);
        return key.length() >= 8 ? "Magnet " + key.substring(0, 8) : "Magnet Download";
    }

    public static String sha1Hex(byte[] input) {
        try {
            MessageDigest md = MessageDigest.getInstance("SHA-1");
            return bytesToHex(md.digest(input));
        } catch (Exception e) {
            return Long.toHexString(System.currentTimeMillis());
        }
    }

    private static String bytesToHex(byte[] bytes) {
        StringBuilder sb = new StringBuilder(bytes.length * 2);
        for (byte b : bytes) {
            sb.append(String.format(Locale.US, "%02x", b & 0xff));
        }
        return sb.toString();
    }

    private static byte[] decodeBase32(String s) {
        String clean = s.trim().toUpperCase(Locale.US);
        String alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        int buffer = 0;
        int bitsLeft = 0;
        byte[] out = new byte[(clean.length() * 5) / 8];
        int idx = 0;
        for (int i = 0; i < clean.length(); i++) {
            int val = alphabet.indexOf(clean.charAt(i));
            if (val < 0) return null;
            buffer = (buffer << 5) | val;
            bitsLeft += 5;
            if (bitsLeft >= 8) {
                if (idx < out.length) {
                    out[idx++] = (byte) ((buffer >> (bitsLeft - 8)) & 0xFF);
                }
                bitsLeft -= 8;
            }
        }
        return idx == out.length ? out : null;
    }
}
