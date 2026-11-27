using UnityEngine;

namespace FallRush.Mobile.Watch
{
    /// <summary>M2 test hook (development builds only, S2): <c>-fallrushArenaWatch</c> opens the League board at boot,
    /// for the scripted emulator / phone run against a recorded match (tools/arena-frames/serve.mjs over adb reverse).</summary>
    public static class MobileArenaWatchDev
    {
        public const string Arg = "-fallrushArenaWatch";

#if UNITY_ANDROID && DEVELOPMENT_BUILD
        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void AutoWatch()
        {
            if (!MobileDebug.Has(Arg))
                return;
            var why = ArenaBoard2D.Open();
            Debug.Log("[mwatch] auto watch" + (why == null ? "" : ": " + why));
        }
#endif
    }
}
