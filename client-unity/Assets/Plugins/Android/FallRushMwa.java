package com.fallrusharena.mobile;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.util.Base64;

import com.solana.mobilewalletadapter.clientlib.protocol.MobileWalletAdapterClient;
import com.solana.mobilewalletadapter.clientlib.protocol.MobileWalletAdapterClient.AuthorizationResult;
import com.solana.mobilewalletadapter.clientlib.protocol.MobileWalletAdapterClient.GetCapabilitiesResult;
import com.solana.mobilewalletadapter.clientlib.scenario.LocalAssociationIntentCreator;
import com.solana.mobilewalletadapter.clientlib.scenario.LocalAssociationScenario;
import com.solana.mobilewalletadapter.clientlib.scenario.Scenario;
import com.solana.mobilewalletadapter.common.ProtocolContract;

import java.util.concurrent.ExecutionException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

/**
 * MD-01: thin bridge over Solana Mobile's official Java client (mobile-wallet-adapter-clientlib 2.1.1, mainTemplate.gradle).
 * One call = one local association = one switch to the wallet app: authorize (with the stored auth token if any), then the
 * operation, then close. Bytes cross JNI as base64 (NO_WRAP). Devnet only: MWA has no localnet chain.
 * The auth token goes back to C#, which keeps it Keystore-wrapped (never PlayerPrefs). Never logs key material.
 */
public final class FallRushMwa {
    private static final int B64 = Base64.NO_WRAP;
    // A11 G6: the wallet shows "Fall Rush Arena" from our own host (icon = https://app.fallrush.fun/favicon.png, 200 OK)
    private static final Uri IDENTITY = Uri.parse("https://app.fallrush.fun");
    private static final Uri ICON = Uri.parse("favicon.png");
    private static final String NAME = "Fall Rush Arena";
    private static final ExecutorService WORKER = Executors.newSingleThreadExecutor();

    private FallRushMwa() {}

    private interface Op { String run(MobileWalletAdapterClient c, AuthorizationResult auth) throws Exception; }

    private static String b64(byte[] b) { return Base64.encodeToString(b, B64); }

    private static String esc(String s) { return s == null ? "" : s.replace("\\", "\\\\").replace("\"", "\\\""); }

    private static String head(AuthorizationResult a) {
        byte[] pk = a.accounts != null && a.accounts.length > 0 ? a.accounts[0].publicKey : a.publicKey;
        return "\"pubkey\":\"" + b64(pk) + "\",\"authToken\":\"" + esc(a.authToken) + "\",\"wallet\":\""
                + esc(a.walletUriBase != null ? a.walletUriBase.toString() : "") + "\"";
    }

    private static void session(final Activity activity, final String authToken, final MwaCallback cb, final Op op) {
        session(activity, authToken, cb, op, true);
    }

    private static void session(final Activity activity, final String authToken, final MwaCallback cb, final Op op, final boolean authorizeFirst) {
        WORKER.execute(() -> {
            LocalAssociationScenario sc = new LocalAssociationScenario(Scenario.DEFAULT_CLIENT_TIMEOUT_MS);
            try {
                final Intent intent = LocalAssociationIntentCreator.createAssociationIntent(null, sc.getPort(), sc.getSession());
                final Exception[] launch = new Exception[1];
                final Object lock = new Object();
                synchronized (lock) {
                    activity.runOnUiThread(() -> {
                        try { activity.startActivityForResult(intent, 0x4D57); } catch (Exception e) { launch[0] = e; }
                        synchronized (lock) { lock.notifyAll(); }
                    });
                    lock.wait(5000);
                }
                if (launch[0] instanceof ActivityNotFoundException) { cb.done(null, "no_wallet"); return; }
                if (launch[0] != null) { cb.done(null, "launch: " + launch[0].getClass().getSimpleName()); return; }
                MobileWalletAdapterClient c = sc.start().get(60, TimeUnit.SECONDS);
                String token = authToken == null || authToken.isEmpty() ? null : authToken;
                if (!authorizeFirst) { cb.done("{\"ok\":true" + op.run(c, null) + "}", null); return; }
                AuthorizationResult auth = (AuthorizationResult) c.authorize(IDENTITY, ICON, NAME, ProtocolContract.CHAIN_SOLANA_DEVNET,
                        token, null, null, null).get(90, TimeUnit.SECONDS);
                cb.done("{" + head(auth) + op.run(c, auth) + "}", null);
            } catch (ExecutionException e) {
                Throwable t = e.getCause() != null ? e.getCause() : e;
                cb.done(null, "failure: " + t.getClass().getSimpleName() + (t.getMessage() != null ? ": " + t.getMessage() : ""));
            } catch (TimeoutException e) {
                cb.done(null, "timeout");
            } catch (Exception e) {
                cb.done(null, "failure: " + e.getClass().getSimpleName());
            } finally {
                try { sc.close().get(5, TimeUnit.SECONDS); } catch (Exception ignored) { }
            }
        });
    }

    /** A11 G6: is an MWA wallet installed? (an activity for solana-wallet: VIEW; the manifest's <queries> makes wallet
     *  apps visible on Android 11+). Never opens anything. */
    public static boolean walletInstalled(Activity a) {
        try {
            Intent i = new Intent(Intent.ACTION_VIEW, Uri.parse("solana-wallet:/v1/associate/local?association=x&port=1"));
            i.addCategory(Intent.CATEGORY_BROWSABLE);
            return !a.getPackageManager().queryIntentActivities(i, PackageManager.MATCH_DEFAULT_ONLY).isEmpty();
        } catch (Exception e) {
            return false;
        }
    }

    /** A11 G6: "manufacturer|model|brand" (Build constants; for the Seed Vault wording only, never a security check). */
    public static String deviceInfo() {
        return Build.MANUFACTURER + "|" + Build.MODEL + "|" + Build.BRAND;
    }

    /** authorize + get_capabilities (kill test step 1). */
    public static void connect(Activity a, String authToken, MwaCallback cb) {
        session(a, authToken, cb, (c, auth) -> {
            GetCapabilitiesResult r = (GetCapabilitiesResult) c.getCapabilities().get(30, TimeUnit.SECONDS);
            StringBuilder f = new StringBuilder();
            if (r.supportedOptionalFeatures != null)
                for (String s : r.supportedOptionalFeatures) f.append(f.length() == 0 ? "" : ",").append("\"").append(esc(s)).append("\"");
            return ",\"maxTx\":" + r.maxTransactionsPerSigningRequest + ",\"maxMsg\":" + r.maxMessagesPerSigningRequest
                    + ",\"signAndSend\":" + r.supportsSignAndSendTransactions + ",\"features\":[" + f + "]";
        });
    }

    /** sign_messages (detached): the 64-byte signature of the first message by the authorized account. */
    public static void signMessage(Activity a, String authToken, String msgB64, MwaCallback cb) {
        session(a, authToken, cb, (c, auth) -> {
            byte[] pk = auth.accounts != null && auth.accounts.length > 0 ? auth.accounts[0].publicKey : auth.publicKey;
            MobileWalletAdapterClient.SignMessagesResult r = (MobileWalletAdapterClient.SignMessagesResult)
                    c.signMessagesDetached(new byte[][] { Base64.decode(msgB64, B64) }, new byte[][] { pk }).get(90, TimeUnit.SECONDS);
            return ",\"sig\":\"" + b64(r.messages[0].signatures[0]) + "\"";
        });
    }

    /** sign_transactions: the wallet adds its signature to a tx the phone may already have partially signed. */
    public static void signTransaction(Activity a, String authToken, String txB64, MwaCallback cb) {
        session(a, authToken, cb, (c, auth) -> {
            MobileWalletAdapterClient.SignPayloadsResult r = (MobileWalletAdapterClient.SignPayloadsResult)
                    c.signTransactions(new byte[][] { Base64.decode(txB64, B64) }).get(90, TimeUnit.SECONDS);
            return ",\"tx\":\"" + b64(r.signedPayloads[0]) + "\"";
        });
    }

    /** A11 S8 / S9: deauthorize (sign out): the wallet forgets this app's auth token. No authorize first (MWA 2.0 §
     *  deauthorize is an unprivileged method). */
    public static void deauthorize(Activity a, String authToken, MwaCallback cb) {
        if (authToken == null || authToken.isEmpty()) { cb.done("{\"ok\":true}", null); return; }
        session(a, authToken, cb, (c, auth) -> {
            c.deauthorize(authToken).get(30, TimeUnit.SECONDS);
            return "";
        }, false);
    }

    /** sign_and_send (fallback when sign_transactions is not offered): the signature. */
    public static void signAndSend(Activity a, String authToken, String txB64, MwaCallback cb) {
        session(a, authToken, cb, (c, auth) -> {
            MobileWalletAdapterClient.SignAndSendTransactionsResult r = (MobileWalletAdapterClient.SignAndSendTransactionsResult)
                    c.signAndSendTransactions(new byte[][] { Base64.decode(txB64, B64) }, null).get(90, TimeUnit.SECONDS);
            return ",\"sig\":\"" + b64(r.signatures[0]) + "\"";
        });
    }
}
