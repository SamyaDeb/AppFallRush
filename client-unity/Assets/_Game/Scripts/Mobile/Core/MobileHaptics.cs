using UnityEngine;

namespace FallRush.Mobile
{
    /// <summary>M3/M4 haptics (Plugins/Android/FallRushHaptics.java). Respects a player setting; no-op off Android.</summary>
    public static class MobileHaptics
    {
        private const string PrefKey = "fra.mobile.haptics.v1";

        public static bool Enabled
        {
            get => PlayerPrefs.GetInt(PrefKey, 1) == 1;
            set { PlayerPrefs.SetInt(PrefKey, value ? 1 : 0); PlayerPrefs.Save(); }
        }

        /// <summary>A Chaos Drop landed: one firm pulse.</summary>
        public static void DropLanded() => Pulse(60, 200);

        /// <summary>A lid / hazard warning: a light double tap.</summary>
        public static void Warning() => Pattern(25, 70, 25);

        /// <summary>Eliminated or crowned: one long pulse.</summary>
        public static void Big() => Pulse(180, 255);

        public static void Pulse(int ms, int amplitude)
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            if (!Enabled)
                return;
            using var player = new AndroidJavaClass("com.unity3d.player.UnityPlayer");
            using var activity = player.GetStatic<AndroidJavaObject>("currentActivity");
            using var h = new AndroidJavaClass("com.fallrusharena.mobile.FallRushHaptics");
            h.CallStatic("pulse", activity, ms, Mathf.Clamp(amplitude, 1, 255));
#endif
        }

        public static void Pattern(params long[] onOff)
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            if (!Enabled)
                return;
            using var player = new AndroidJavaClass("com.unity3d.player.UnityPlayer");
            using var activity = player.GetStatic<AndroidJavaObject>("currentActivity");
            using var h = new AndroidJavaClass("com.fallrusharena.mobile.FallRushHaptics");
            h.CallStatic("pattern", activity, onOff);
#endif
        }
    }
}
