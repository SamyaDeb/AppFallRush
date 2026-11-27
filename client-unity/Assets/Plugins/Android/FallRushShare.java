package com.fallrusharena.mobile;

import android.app.Activity;
import android.content.Intent;

/** M4 "Beat my ghost": the system share sheet with a plain-text link (no data leaves the phone except what the user sends). */
public final class FallRushShare {
    private FallRushShare() {}

    public static void share(final Activity activity, final String text) {
        if (activity == null || text == null || text.length() > 300) return;
        activity.runOnUiThread(() -> {
            Intent send = new Intent(Intent.ACTION_SEND);
            send.setType("text/plain");
            send.putExtra(Intent.EXTRA_TEXT, text);
            activity.startActivity(Intent.createChooser(send, "Beat my ghost"));
        });
    }
}
