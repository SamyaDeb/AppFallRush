package com.fallrusharena.mobile;

import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.net.Uri;
import android.os.Bundle;

import com.unity3d.player.UnityPlayerGameActivity;

/**
 * A11 S1 / S2: the app's only exported activity. Every Intent is cleaned before Unity sees it.
 * <ul>
 * <li><b>Deep links</b> carry only a kind and an id: {@code fallrusharena://watch} or {@code fallrusharena://duel/<id>}
 * (id = 1..64 ASCII letters / digits). Anything else (a query string, a fragment, other paths, other schemes, user
 * info, a host with a port) is dropped, so {@code Application.absoluteURL} can never carry a parameter that shared
 * game code reads ({@code ?onchain=}, {@code ?onchainurl=}, {@code ?server=}, {@code ?dev=}, ...).
 * Mirrors {@code MobileDeepLinks.Parse} (EditMode-tested); hostile links are checked on the device by
 * {@code scripts/m1-android-check.sh}.</li>
 * <li><b>Launch arguments</b> (the {@code unity} extra, which Unity turns into its command line) and every other extra
 * are removed in non-debuggable (release) builds. Development builds keep {@code unity} only for explicit adb starts
 * (never for a VIEW / BROWSABLE / data-carrying Intent).</li>
 * </ul>
 */
public class FallRushActivity extends UnityPlayerGameActivity {
    private boolean debuggable() {
        return (getApplicationInfo().flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0;
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        clean(getIntent());
        super.onCreate(savedInstanceState);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        clean(intent);
        super.onNewIntent(intent);
    }

    @Override
    protected String updateUnityCommandLineArguments(String cmdLine) {
        return debuggable() ? cmdLine : null;
    }

    private void clean(Intent intent) {
        if (intent == null) return;
        // red team A7: launch arguments only from an explicit launcher-less start (adb am start -n …), and only in a
        // debuggable APK. A link (VIEW) or a web page (BROWSABLE / intent://) never carries them, even in development.
        boolean fromLink = Intent.ACTION_VIEW.equals(intent.getAction()) || intent.hasCategory(Intent.CATEGORY_BROWSABLE)
                || intent.getData() != null || intent.getSelector() != null;
        String unity = debuggable() && !fromLink ? intent.getStringExtra("unity") : null;
        intent.setSelector(null);
        intent.replaceExtras((Bundle) null);
        if (unity != null) intent.putExtra("unity", unity);
        Uri data = intent.getData();
        if (data != null) {
            String safe = sanitize(data.toString());
            intent.setData(safe == null ? null : Uri.parse(safe));
        }
    }

    /** The canonical link for a raw URI string, or null. Pure; same rules as MobileDeepLinks.Parse. */
    public static String sanitize(String raw) {
        if (raw == null) return null;
        String u = raw.trim();
        final String scheme = "fallrusharena://";
        if (u.length() > 128 || !u.regionMatches(true, 0, scheme, 0, scheme.length())) return null;
        String rest = u.substring(scheme.length());
        if (rest.indexOf('?') >= 0 || rest.indexOf('#') >= 0 || rest.indexOf('@') >= 0 || rest.indexOf(':') >= 0
                || rest.indexOf('%') >= 0 || rest.indexOf('\\') >= 0) return null;
        while (rest.endsWith("/")) rest = rest.substring(0, rest.length() - 1);
        String[] p = rest.split("/", -1);
        if (p.length == 1 && p[0].equalsIgnoreCase("watch")) return "fallrusharena://watch";
        if (p.length == 2 && p[0].equalsIgnoreCase("duel") && isId(p[1])) return "fallrusharena://duel/" + p[1];
        return null;
    }

    private static boolean isId(String s) {
        if (s.isEmpty() || s.length() > 64) return false;
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            boolean ok = (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z');
            if (!ok) return false;
        }
        return true;
    }
}
