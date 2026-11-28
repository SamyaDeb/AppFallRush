using System.Collections;
using FallRush.Mobile.Net;
using UnityEngine;

namespace FallRush.Mobile.Watch
{
    /// <summary>M2 test hook (development builds only, S2): <c>-fallrushArenaWatch</c> opens the League board at boot,
    /// for the scripted emulator / phone run against a recorded match (tools/arena-frames/serve.mjs over adb reverse).
    /// The phone's chain config (which pins the gateway) is read by a boot coroutine, so the hook waits for it.</summary>
    public static class MobileArenaWatchDev
    {
        public const string Arg = "-fallrushArenaWatch";

        /// <summary>How long the hook waits for the chain config before it opens anyway (and reports why not).</summary>
        public const float ConfigWaitS = 10f;

        public enum BootStep { Wait, Open }

        /// <summary>Pure (EditMode-tested): open once the config has settled, or after <see cref="ConfigWaitS"/>.</summary>
        public static BootStep Step(bool configSettled, float waitedS) =>
            configSettled || waitedS >= ConfigWaitS ? BootStep.Open : BootStep.Wait;

#if UNITY_ANDROID && DEVELOPMENT_BUILD
        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void AutoWatch()
        {
            if (!MobileDebug.Has(Arg))
                return;
            var go = new GameObject("MobileArenaWatchDev");
            Object.DontDestroyOnLoad(go);
            go.AddComponent<Waiter>();
        }

        private sealed class Waiter : MonoBehaviour
        {
            private IEnumerator Start()
            {
                var t0 = Time.unscaledTime;
                while (Step(MobileChainConfig.Settled, Time.unscaledTime - t0) == BootStep.Wait)
                    yield return null;
                var why = ArenaBoard2D.Open();
                Debug.Log("[mwatch] auto watch" + (why == null ? "" : ": " + why));
                Destroy(gameObject);
            }
        }
#endif
    }
}
