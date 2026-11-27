package com.fallrusharena.mobile;

import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;

import java.io.File;
import java.io.FileOutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.security.KeyStore;
import java.util.Arrays;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/**
 * MD-02 / A11 S4 / S10: wraps the phone's secrets (session-key seeds, the MWA auth token) with an AES-256-GCM key that
 * lives in the Android Keystore and never leaves it. File = 12-byte IV || ciphertext+tag, in the app's private files dir.
 * <ul>
 * <li><b>AAD per blob</b>: every blob is bound to its role (e.g. {@code fallrush-arena/session/v2}), so a file copied over
 * another role's file does not decrypt.</li>
 * <li><b>Missing vs failed</b>: {@link #load} returns null only when the file does not exist and <b>throws</b> when it
 * exists but cannot be read or decrypted (a transient Keystore error, a restored backup, tampering). The caller moves a
 * failed file aside; nothing here ever deletes or overwrites a key file.</li>
 * <li><b>No overwrite</b>: {@link #saveNew} and {@link #move} refuse an existing destination ({@code Files.move} without
 * REPLACE_EXISTING). Only {@link #saveBlob} (the MWA auth token, not a key) replaces.</li>
 * <li>Plaintext arrays passed in are zeroed after encryption. Never logs secret material.</li>
 * </ul>
 * Called from C# (Mobile/Wallet/SessionKeyStore.cs) through AndroidJavaClass.
 */
public final class FallRushKeystore {
    private static final String ALIAS = "fallrusharena.session.wrap.v1";
    private static final String STORE = "AndroidKeyStore";

    private FallRushKeystore() {}

    private static SecretKey wrapKey() throws Exception {
        KeyStore ks = KeyStore.getInstance(STORE);
        ks.load(null);
        if (ks.containsAlias(ALIAS)) return ((KeyStore.SecretKeyEntry) ks.getEntry(ALIAS, null)).getSecretKey();
        KeyGenerator g = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE);
        g.init(new KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build());
        return g.generateKey();
    }

    private static byte[] seal(byte[] secret, String aad) throws Exception {
        Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.ENCRYPT_MODE, wrapKey());
        if (aad != null) c.updateAAD(aad.getBytes(StandardCharsets.UTF_8));
        byte[] iv = c.getIV();
        byte[] ct = c.doFinal(secret);
        byte[] all = new byte[iv.length + ct.length];
        System.arraycopy(iv, 0, all, 0, iv.length);
        System.arraycopy(ct, 0, all, iv.length, ct.length);
        return all;
    }

    private static File writeTmp(String path, byte[] all) throws Exception {
        File tmp = new File(path + ".tmp-" + System.nanoTime() + "-" + Thread.currentThread().getId());
        try (FileOutputStream o = new FileOutputStream(tmp)) {
            o.write(all);
            o.getFD().sync();
        }
        return tmp;
    }

    /**
     * Encrypts {@code secret} into a NEW file at {@code path}. Refuses ("exists") when the file is already there.
     * Returns null on success, else a short reason (an error class name). Zeroes {@code secret}.
     */
    public static String saveNew(String path, byte[] secret, String aad) {
        File tmp = null;
        try {
            if (new File(path).exists()) return "exists";
            tmp = writeTmp(path, seal(secret, aad));
            Files.move(tmp.toPath(), new File(path).toPath()); // no REPLACE_EXISTING: never overwrites
            return null;
        } catch (Exception e) {
            if (tmp != null) tmp.delete();
            return e.getClass().getSimpleName();
        } finally {
            if (secret != null) Arrays.fill(secret, (byte) 0);
        }
    }

    /** A non-key blob (the MWA auth token): atomic replace. Null on success. Zeroes {@code data}. */
    public static String saveBlob(String path, byte[] data, String aad) {
        File tmp = null;
        try {
            tmp = writeTmp(path, seal(data, aad));
            Files.move(tmp.toPath(), new File(path).toPath(), StandardCopyOption.REPLACE_EXISTING);
            return null;
        } catch (Exception e) {
            if (tmp != null) tmp.delete();
            return e.getClass().getSimpleName();
        } finally {
            if (data != null) Arrays.fill(data, (byte) 0);
        }
    }

    /**
     * Decrypts {@code path} with {@code aad} (null = the v1 format without AAD). Returns null if the file does not exist;
     * THROWS if it exists but cannot be read or decrypted.
     */
    public static byte[] load(String path, String aad) throws Exception {
        File f = new File(path);
        if (!f.exists()) return null;
        byte[] all = Files.readAllBytes(f.toPath());
        if (all.length < 12 + 16) throw new IllegalStateException("short blob");
        Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.DECRYPT_MODE, wrapKey(), new GCMParameterSpec(128, all, 0, 12));
        if (aad != null) c.updateAAD(aad.getBytes(StandardCharsets.UTF_8));
        return c.doFinal(all, 12, all.length - 12);
    }

    /** Renames {@code from} to {@code to}; refuses an existing {@code to}. Null on success. */
    public static String move(String from, String to) {
        try {
            Files.move(new File(from).toPath(), new File(to).toPath());
            return null;
        } catch (Exception e) {
            return e.getClass().getSimpleName();
        }
    }

    public static boolean exists(String path) {
        return new File(path).exists();
    }

    /** File names in {@code dir} starting with {@code prefix} (the moved-aside copies), newest first. */
    public static String[] list(String dir, String prefix) {
        File[] fs = new File(dir).listFiles((d, n) -> n.startsWith(prefix));
        if (fs == null) return new String[0];
        Arrays.sort(fs, (a, b) -> Long.compare(b.lastModified(), a.lastModified()));
        String[] out = new String[fs.length];
        for (int i = 0; i < fs.length; i++) out[i] = fs[i].getName();
        return out;
    }

    /** Deletes a non-key blob only (the MWA auth token after deauthorize). Key files are never deleted. */
    public static boolean deleteBlob(String path) {
        return new File(path).delete();
    }
}
