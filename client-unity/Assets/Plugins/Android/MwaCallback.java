package com.fallrusharena.mobile;

/** C# implements this through AndroidJavaProxy (Mobile/Wallet/MwaBridge.cs); called on a worker thread. */
public interface MwaCallback {
    /** ok: JSON on success; err: a short reason (never key material). */
    void done(String ok, String err);
}
