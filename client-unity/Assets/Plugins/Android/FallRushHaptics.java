package com.fallrusharena.mobile;

import android.content.Context;
import android.os.Build;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.os.VibratorManager;

/** M3/M4 haptics: short pulses (a Chaos Drop lands, a lid warning). Silent when the device has no vibrator. */
public final class FallRushHaptics {
    private FallRushHaptics() {}

    private static Vibrator vibrator(Context c) {
        if (Build.VERSION.SDK_INT >= 31) {
            VibratorManager vm = (VibratorManager) c.getSystemService(Context.VIBRATOR_MANAGER_SERVICE);
            return vm == null ? null : vm.getDefaultVibrator();
        }
        return (Vibrator) c.getSystemService(Context.VIBRATOR_SERVICE);
    }

    /** One pulse: {@code ms} long, {@code amplitude} 1..255 (or -1 = the device default). */
    public static void pulse(Context c, int ms, int amplitude) {
        Vibrator v = vibrator(c);
        if (v == null || !v.hasVibrator()) return;
        if (Build.VERSION.SDK_INT >= 26) v.vibrate(VibrationEffect.createOneShot(Math.max(1, ms), amplitude));
        else v.vibrate(Math.max(1, ms));
    }

    /** A pattern of on/off milliseconds starting with "on" (e.g. a double tap: 30, 60, 30). */
    public static void pattern(Context c, long[] onOff) {
        Vibrator v = vibrator(c);
        if (v == null || !v.hasVibrator() || onOff.length == 0) return;
        long[] t = new long[onOff.length + 1];
        System.arraycopy(onOff, 0, t, 1, onOff.length); // leading 0 ms delay
        if (Build.VERSION.SDK_INT >= 26) v.vibrate(VibrationEffect.createWaveform(t, -1));
        else v.vibrate(t, -1);
    }
}
