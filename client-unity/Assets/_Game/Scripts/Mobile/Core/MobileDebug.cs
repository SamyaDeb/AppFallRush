using System;

namespace FallRush.Mobile
{
    /// <summary>
    /// A11 S2: the only place mobile code reads launch arguments (the Unity command line and the <c>unity</c> Intent
    /// extra). Release builds compile it to "no arguments": <c>DEVELOPMENT_BUILD</c> is defined only for development
    /// players, and FallRushActivity also drops the extra when the APK is not debuggable. Every debug trigger
    /// (<c>-m0parity</c>, <c>-m0wallet</c>, <c>-m5notify</c>, <c>-fallrushQuickPlay</c>, the chain overrides) goes through
    /// here; <c>MobileReleaseSurfaceTests</c> fails if any other mobile file reads arguments or the Intent.
    /// </summary>
    public static class MobileDebug
    {
        /// <summary>True only in development players (and the editor): launch arguments are honoured and loopback
        /// (adb reverse to the local stack) is allowed. Release players: false.</summary>
        public const bool IsDevelopment =
#if DEVELOPMENT_BUILD || UNITY_EDITOR
            true;
#else
            false;
#endif

        /// <summary>The value after <paramref name="name"/> in the launch arguments, or null (always null in release).</summary>
        public static string Value(string name)
        {
#if DEVELOPMENT_BUILD || UNITY_EDITOR
            var a = All();
            for (var i = 0; i < a.Length - 1; i++)
                if (a[i] == name)
                    return a[i + 1];
#endif
            return null;
        }

        /// <summary>True if the flag is among the launch arguments (always false in release).</summary>
        public static bool Has(string name)
        {
#if DEVELOPMENT_BUILD || UNITY_EDITOR
            return Array.IndexOf(All(), name) >= 0;
#else
            return false;
#endif
        }

#if DEVELOPMENT_BUILD || UNITY_EDITOR
        private static string[] _all;

        /// <summary>Command line + the <c>unity</c> Intent extra (not every Unity version copies it into the command line).</summary>
        private static string[] All()
        {
            if (_all != null)
                return _all;
            var cmd = Environment.GetCommandLineArgs();
            var extra = IntentExtra();
            if (string.IsNullOrWhiteSpace(extra))
                return _all = cmd;
            var more = extra.Split(new[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
            var all = new string[cmd.Length + more.Length];
            cmd.CopyTo(all, 0);
            more.CopyTo(all, cmd.Length);
            return _all = all;
        }

        private static string IntentExtra()
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            try
            {
                using var player = new UnityEngine.AndroidJavaClass("com.unity3d.player.UnityPlayer");
                using var activity = player.GetStatic<UnityEngine.AndroidJavaObject>("currentActivity");
                using var intent = activity.Call<UnityEngine.AndroidJavaObject>("getIntent");
                return intent.Call<string>("getStringExtra", "unity") ?? "";
            }
            catch (Exception)
            {
                return "";
            }
#else
            return "";
#endif
        }
#endif
    }
}
