package com.fallrusharena.mobile;

import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.os.Build;

/**
 * M5 local notifications (no server, no account): the app schedules its own reminders ("League match in 10 min").
 * AlarmManager.set (inexact: no SCHEDULE_EXACT_ALARM permission) → FallRushNotify.Receiver posts on the "fallrush"
 * channel; a tap opens the game. Android 13+ needs POST_NOTIFICATIONS (asked from C# before the first schedule).
 */
public final class FallRushNotify {
    static final String CHANNEL = "fallrush";
    static final String EXTRA_TITLE = "fra.title", EXTRA_TEXT = "fra.text", EXTRA_ID = "fra.id";

    private FallRushNotify() {}

    static void ensureChannel(Context c) {
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationManager nm = c.getSystemService(NotificationManager.class);
            if (nm != null && nm.getNotificationChannel(CHANNEL) == null)
                nm.createNotificationChannel(new NotificationChannel(CHANNEL, "Fall Rush Arena", NotificationManager.IMPORTANCE_DEFAULT));
        }
    }

    private static PendingIntent alarmIntent(Context c, int id, String title, String text) {
        Intent i = new Intent(c, Receiver.class).putExtra(EXTRA_ID, id).putExtra(EXTRA_TITLE, title).putExtra(EXTRA_TEXT, text);
        return PendingIntent.getBroadcast(c, id, i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    /** Schedule (or replace) reminder {@code id} in {@code delayMs}. */
    public static void schedule(Context c, int id, String title, String text, long delayMs) {
        ensureChannel(c);
        AlarmManager am = (AlarmManager) c.getSystemService(Context.ALARM_SERVICE);
        am.set(AlarmManager.RTC_WAKEUP, System.currentTimeMillis() + Math.max(0, delayMs), alarmIntent(c, id, title, text));
    }

    public static void cancel(Context c, int id) {
        AlarmManager am = (AlarmManager) c.getSystemService(Context.ALARM_SERVICE);
        am.cancel(alarmIntent(c, id, "", ""));
    }

    static void post(Context c, int id, String title, String text) {
        ensureChannel(c);
        Intent open = c.getPackageManager().getLaunchIntentForPackage(c.getPackageName());
        PendingIntent tap = open == null ? null : PendingIntent.getActivity(c, id, open, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        Notification.Builder b = Build.VERSION.SDK_INT >= 26 ? new Notification.Builder(c, CHANNEL) : new Notification.Builder(c);
        b.setSmallIcon(android.R.drawable.ic_dialog_info).setContentTitle(title).setContentText(text).setAutoCancel(true);
        if (tap != null) b.setContentIntent(tap);
        NotificationManager nm = (NotificationManager) c.getSystemService(Context.NOTIFICATION_SERVICE);
        nm.notify(id, b.build());
    }

    public static final class Receiver extends BroadcastReceiver {
        @Override
        public void onReceive(Context c, Intent i) {
            post(c, i.getIntExtra(EXTRA_ID, 1), i.getStringExtra(EXTRA_TITLE), i.getStringExtra(EXTRA_TEXT));
        }
    }
}
