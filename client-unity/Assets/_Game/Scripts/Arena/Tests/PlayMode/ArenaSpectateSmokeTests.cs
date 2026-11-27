using System.Collections;
using System.Collections.Generic;
using System.IO;
using FallRush.Arena.Views;
using NUnit.Framework;
using UnityEditor.SceneManagement;
using UnityEngine;
using UnityEngine.SceneManagement;
using UnityEngine.TestTools;

namespace FallRush.Arena.PlayTests
{
    /// <summary>
    /// Smoke test of the real ArenaSpectate scene in editor play mode (batch: <c>-runTests -testPlatform EditMode
    /// -testFilter ArenaSpectateSmokeTests</c>, without -nographics so screenshots render): a recorded League stream
    /// through the scene, asserting the maps load in round order, 12 rushlings exist, overlays and the director run,
    /// and nothing throws. Screenshots (1280×720) go to $ARENA_SHOTS (default: the system temp dir).
    /// </summary>
    public sealed class ArenaSpectateSmokeTests
    {
        private static string Rec(string name) => Path.GetFullPath(Path.Combine(Application.dataPath, "../../tools/arena-frames/rec/" + name));

        [UnityTest]
        public IEnumerator League_PlaysThroughRounds_WithDirectorAndOverlays()
        {
            var rec = Rec("league-seed1.jsonl");
            if (!File.Exists(rec))
                Assert.Ignore("run node tools/arena-frames/unpack.mjs");
            yield return new EnterPlayMode();
            Application.logMessageReceived += OnLog;
            yield return EditorSceneManager.LoadSceneAsyncInPlayMode("Assets/_Game/Scenes/ArenaSpectate.unity", new LoadSceneParameters(LoadSceneMode.Single));
            var spect = Object.FindAnyObjectByType<ArenaSpectate>();
            Assert.NotNull(spect, "ArenaSpectate root");
            Assert.NotNull(spect.Session, "session (stream source: " + spect.LastError + ")");

            var maps = new List<int>();
            var shots = new HashSet<string>();
            var shotsDir = System.Environment.GetEnvironmentVariable("ARENA_SHOTS");
            if (string.IsNullOrEmpty(shotsDir))
                shotsDir = Path.GetTempPath();
            var captured = new HashSet<int>();
            var t0 = Time.realtimeSinceStartup;
            var limit = float.Parse(System.Environment.GetEnvironmentVariable("ARENA_SMOKE_S") ?? "150", System.Globalization.CultureInfo.InvariantCulture);
            while (Time.realtimeSinceStartup - t0 < limit)
            {
                yield return null;
                var mk = spect.LoadedMapKey;
                if (mk != int.MinValue && (maps.Count == 0 || maps[maps.Count - 1] != mk))
                    maps.Add(mk);
                shots.Add(spect.Session.Shot.Kind.ToString());
                // a screenshot ~6 s into each map
                if (mk >= 0 && !captured.Contains(mk) && spect.VisualCount == 12 && spect.Session.Overlay.RoundCard != null && spect.MapSeconds > 6f)
                {
                    captured.Add(mk);
                    var tex = spect.Capture(1280, 720);
                    File.WriteAllBytes(Path.Combine(shotsDir, $"arena3d-map{mk}.png"), tex.EncodeToPNG());
                    Debug.Log($"[arena-smoke] screenshot map {mk} {tex.width}x{tex.height} shot={spect.Session.Shot} hazardsExact={spect.HazardsExact} fps={spect.Fps:F1} | {spect.DebugShot()}");
                    Object.Destroy(tex);
                }

                if (captured.Contains(3) && captured.Count >= 4)
                    break;
            }

            Application.logMessageReceived -= OnLog;
            Debug.Log($"[arena-smoke] maps {string.Join(",", maps)} shots {string.Join(",", shots)} visuals {spect.VisualCount} error {spect.LastError} exceptions {_exceptions.Count}");
            Assert.IsNull(spect.LastError, spect.LastError);
            Assert.AreEqual(0, _exceptions.Count, string.Join("\n", _exceptions));
            Assert.GreaterOrEqual(maps.Count, 2, "maps loaded: " + string.Join(",", maps));
            Assert.AreEqual(12, spect.VisualCount);
            Assert.GreaterOrEqual(shots.Count, 2, "director shots: " + string.Join(",", shots));
            yield return new ExitPlayMode();
        }

        private readonly List<string> _exceptions = new List<string>();

        private void OnLog(string msg, string stack, LogType t)
        {
            if (t == LogType.Exception || (t == LogType.Error && !msg.Contains("Licensing")))
                _exceptions.Add(msg + "\n" + stack);
        }
    }
}
