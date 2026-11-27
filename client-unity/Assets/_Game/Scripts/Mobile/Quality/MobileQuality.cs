using System;
using System.Collections.Generic;
using FallRush.Client;
using UnityEngine;

namespace FallRush.Mobile.Quality
{
    /// <summary>
    /// M1 quality tiers. Android caps at 30 fps by default; the game wants 60 (M1 gate: ≥ 50 fps). The tier only picks
    /// the first-launch Graphics default (GameSettings.GraphicsHigh: High = bloom/vignette + full render scale, Low = 0.8
    /// scale, see GraphicsQuality); the player's choice in Settings wins after that. <c>[mperf]</c> logs frame-time
    /// percentiles every 10 s (the numbers in docs/proof/A11-mobile.md).
    /// </summary>
    public sealed class MobileQuality : MonoBehaviour
    {
        public enum Tier { Low, Mid, High }

        private const string TierInitKey = "fra.mobile.tier.v1";

        public static Tier Current { get; private set; }

        private readonly List<float> _frames = new List<float>(1024);
        private float _windowStart;

        /// <summary>Pure: RAM MB, graphics memory MB, cores → tier (EditMode-tested).</summary>
        public static Tier Classify(int ramMb, int gpuMb, int cores)
        {
            if (ramMb >= 7000 && cores >= 8 && gpuMb >= 2000)
                return Tier.High;
            if (ramMb >= 3500 && cores >= 6)
                return Tier.Mid;
            return Tier.Low;
        }

        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.BeforeSceneLoad)]
        private static void Install()
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            QualitySettings.vSyncCount = 0;
            Application.targetFrameRate = 60;
            Screen.sleepTimeout = SleepTimeout.NeverSleep;
            Current = Classify(SystemInfo.systemMemorySize, SystemInfo.graphicsMemorySize, SystemInfo.processorCount);
            if (PlayerPrefs.GetInt(TierInitKey, 0) == 0)
            {
                GameSettings.GraphicsHigh = Current == Tier.High;
                PlayerPrefs.SetInt(TierInitKey, 1);
                PlayerPrefs.Save();
            }

            Debug.Log($"[mperf] tier {Current} (ram {SystemInfo.systemMemorySize} MB, gpu {SystemInfo.graphicsMemorySize} MB {SystemInfo.graphicsDeviceName}, " +
                      $"{SystemInfo.processorCount} cores, {SystemInfo.deviceModel}) gfx {(GameSettings.GraphicsHigh ? "high" : "low")} refresh {Screen.currentResolution.refreshRateRatio.value:F0} Hz");
            var go = new GameObject("MobileQuality");
            DontDestroyOnLoad(go);
            go.AddComponent<MobileQuality>();
#endif
        }

        private void Update()
        {
            _frames.Add(Time.unscaledDeltaTime * 1000f);
            if (Time.unscaledTime - _windowStart < 10f)
                return;
            _windowStart = Time.unscaledTime;
            if (_frames.Count < 10)
            {
                _frames.Clear();
                return;
            }

            _frames.Sort();
            float P(float q) => _frames[Math.Min(_frames.Count - 1, (int)(q * _frames.Count))];
            var fps = 1000f / P(0.5f);
            var low1 = 1000f / P(0.99f);
            var over20 = 0;
            foreach (var f in _frames)
                if (f > 20f)
                    over20++;
            Debug.Log($"[mperf] fps p50 {fps:F1} 1%low {low1:F1} frame p95 {P(0.95f):F1} ms >20ms {over20}/{_frames.Count} target {Application.targetFrameRate}");
            _frames.Clear();
        }

        private void OnApplicationPause(bool paused)
        {
            if (!paused)
            {
                Application.targetFrameRate = 60; // OnChainSession restores its previous value on destroy
                _frames.Clear();
                _windowStart = Time.unscaledTime;
            }
        }
    }
}
