using System;
using UnityEngine;

namespace FallRush.Mobile
{
    /// <summary>
    /// M5 local notifications (Akash: no Firebase for now). The app schedules its own reminders through
    /// Plugins/Android/FallRushNotify.java; Android 13+ asks for POST_NOTIFICATIONS once. Off Android: no-op.
    /// Self-test: launch with <c>-m5notify</c> → a notification 5 s later (<c>[mnotify]</c> in logcat).
    /// </summary>
    public static class MobileNotify
    {
        public const int MatchReminder = 1, PickResult = 2, GhostWaiting = 3;
        private const string Permission = "android.permission.POST_NOTIFICATIONS";

        public static void Schedule(int id, string title, string text, TimeSpan after)
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            if (!UnityEngine.Android.Permission.HasUserAuthorizedPermission(Permission))
                UnityEngine.Android.Permission.RequestUserPermission(Permission);
            using var player = new AndroidJavaClass("com.unity3d.player.UnityPlayer");
            using var activity = player.GetStatic<AndroidJavaObject>("currentActivity");
            using var n = new AndroidJavaClass("com.fallrusharena.mobile.FallRushNotify");
            n.CallStatic("schedule", activity, id, title, text, (long)after.TotalMilliseconds);
            Debug.Log($"[mnotify] scheduled {id} in {after.TotalSeconds:F0} s: {title}");
#endif
        }

        public static void Cancel(int id)
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            using var player = new AndroidJavaClass("com.unity3d.player.UnityPlayer");
            using var activity = player.GetStatic<AndroidJavaObject>("currentActivity");
            using var n = new AndroidJavaClass("com.fallrusharena.mobile.FallRushNotify");
            n.CallStatic("cancel", activity, id);
#endif
        }

#if UNITY_ANDROID && DEVELOPMENT_BUILD
        // S2: development players only (compiled out of release builds)
        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void SelfTest()
        {
            if (!MobileDebug.Has("-m5notify"))
                return;
            Schedule(MatchReminder, "League match in 10 min", "Fall Rush Arena: tap to watch the agents race.", TimeSpan.FromSeconds(5));
        }
#endif
    }
}
