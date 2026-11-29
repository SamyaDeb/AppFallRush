using System.Collections;
using System.Collections.Generic;
using System.Globalization;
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
    /// D4: the Final's (Lid Flip) wide shot over a recorded LIVE devnet stream (tools/arena-frames/rec-v11), watched from
    /// the match start and joined mid-Final (as the 28 Nov live check did, at beat 138: the camera framed the clouds from
    /// far above and the lids were small, docs/proof/a6s/live-2026-11-28/3d-d3-devnet-final.png). Every settled wide-shot
    /// frame of the Final (sampled 4 × / s, 16:9) must:
    /// <list type="bullet">
    /// <item>keep the main (largest) lid grid's bounds inside the frame;</item>
    /// <item>show that grid big: its projection spans ≥ <see cref="MinGridSpan"/> of the frame width or height;</item>
    /// <item>keep the horizon in the upper part of the frame (viewport y ≥ <see cref="MinHorizonY"/>, or above it);</item>
    /// <item>keep the claw machine's top rim and claw rail off the grid (from outside the rim they cut across it);</item>
    /// <item>keep every live player standing on the grid inside the frame.</item>
    /// </list>
    /// Batch (no -nographics, so the capture renders): <c>-runTests -testPlatform EditMode -testFilter ArenaFinalFramingTests</c>.
    /// Screenshots go to $ARENA_SHOTS/arena3d-final-{live|join138}-*.png (default: the temp dir).
    /// </summary>
    public sealed class ArenaFinalFramingTests
    {
        public const float MinGridSpan = 0.55f;
        public const float MinHorizonY = 0.6f;
        private const int FinalMapKey = 3; // MapPoolV1.CrumbleShelf
        private const float SettleSeconds = 1.2f; // the rig eases ~3.5/s inside a shot; a cut snaps

        private static string Rec(string name) => Path.GetFullPath(Path.Combine(Application.dataPath, "../../tools/arena-frames/rec-v11/" + name));

        /// <summary>
        /// The recording with the 16 min before the Final squeezed into its first second: every message before the
        /// Final's round_start is kept (match state: eliminations, out seats, beats, chain) except player frames, 0.25 ms
        /// apart; from the round_start on, the recorded timing is kept. Written to the temp dir.
        /// </summary>
        private static string FromMatchStart(string rec)
        {
            var lines = File.ReadAllLines(rec);
            var start = System.Array.FindIndex(lines, l => l.Contains("\"kind\":\"round_start\"") && l.Contains("\"map_key\":" + FinalMapKey + ","));
            Assert.Greater(start, 0, "the Final's round_start in " + rec);
            var t0 = At(lines[start]);
            var squeezed = 0;
            for (var i = 0; i < start; i++)
                if (!lines[i].Contains("\"t\":\"frame\""))
                    squeezed++;
            var outLines = new List<string>(lines.Length);
            for (var i = 0; i < lines.Length; i++)
            {
                if (i < start && lines[i].Contains("\"t\":\"frame\""))
                    continue;
                var at = i < start ? outLines.Count * 0.25 : squeezed * 0.25 + 500.0 + At(lines[i]) - t0;
                var rest = lines[i].Substring(lines[i].IndexOf(',') + 1);
                outLines.Add("{\"at\":" + at.ToString("0.###", CultureInfo.InvariantCulture) + "," + rest);
            }

            var path = Path.Combine(Path.GetTempPath(), "arena-final-from-start.jsonl");
            File.WriteAllLines(path, outLines);
            return path;
        }

        /// <summary>
        /// A viewer joining the same match mid-Final, at <paramref name="beat"/> (the 28 Nov live check joined at beat 138):
        /// the recording's snapshot moved to the join point as the gateway sends it (beat, tick, the Final's round fields
        /// and World, the seats knocked out so far marked out), then the recorded messages from that beat on.
        /// </summary>
        private static string JoinMidFinal(string rec, int beat)
        {
            var lines = File.ReadAllLines(rec);
            var start = System.Array.FindIndex(lines, l => l.Contains("\"kind\":\"round_start\"") && l.Contains("\"map_key\":" + FinalMapKey + ","));
            var join = System.Array.FindIndex(lines, start, l => l.Contains("\"t\":\"frame\"") && l.Contains("\"beat\":" + beat + ","));
            Assert.Greater(join, start, "beat " + beat + " in the Final of " + rec);
            var snap = lines[0];
            Assert.IsTrue(snap.Contains("\"t\":\"snapshot\""), "the recording starts with a snapshot");
            var rs = lines[start];
            snap = SetJson(snap, "beat", beat.ToString(CultureInfo.InvariantCulture));
            snap = SetJson(snap, "tick", JsonValue(lines[join], "tick"));
            foreach (var k in new[] { "map_key", "mode", "round", "world_bytes" })
                snap = SetJson(snap, k, JsonValue(rs, k));
            snap = SetJson(snap, "round_name", "\"Lid Flip (Final)\"");
            for (var i = 0; i < join; i++)
                if (lines[i].Contains("\"kind\":\"eliminate\""))
                {
                    var slot = JsonValue(lines[i], "a");
                    snap = snap.Replace("\"out\":false,\"slot\":" + slot + "}", "\"out\":true,\"slot\":" + slot + "}");
                }

            var t0 = At(lines[join]);
            var outLines = new List<string> { "{\"at\":0," + snap.Substring(snap.IndexOf(',') + 1) };
            for (var i = join; i < lines.Length; i++)
                outLines.Add("{\"at\":" + (300.0 + At(lines[i]) - t0).ToString("0.###", CultureInfo.InvariantCulture) + "," + lines[i].Substring(lines[i].IndexOf(',') + 1));
            var path = Path.Combine(Path.GetTempPath(), "arena-final-join-" + beat + ".jsonl");
            File.WriteAllLines(path, outLines);
            return path;
        }

        /// <summary>The raw JSON value of the first <c>"key":</c> (a number, or a string with its quotes).</summary>
        private static string JsonValue(string json, string key)
        {
            var k = "\"" + key + "\":";
            var v = json.IndexOf(k, System.StringComparison.Ordinal);
            Assert.GreaterOrEqual(v, 0, key);
            v += k.Length;
            var e = json[v] == '"' ? json.IndexOf('"', v + 1) + 1 : v;
            if (json[v] != '"')
                while (e < json.Length && json[e] != ',' && json[e] != '}')
                    e++;
            return json.Substring(v, e - v);
        }

        private static string SetJson(string json, string key, string raw)
        {
            var k = "\"" + key + "\":";
            var v = json.IndexOf(k, System.StringComparison.Ordinal);
            if (v < 0)
                return json;
            var old = JsonValue(json, key);
            v += k.Length;
            return json.Substring(0, v) + raw + json.Substring(v + old.Length);
        }

        private static double At(string line)
        {
            var a = line.IndexOf(':') + 1;
            return double.Parse(line.Substring(a, line.IndexOf(',') - a), CultureInfo.InvariantCulture);
        }

        /// <summary>The whole Final, watched from the start of the match.</summary>
        [UnityTest, Timeout(420000)]
        public IEnumerator FinalWideShot_FramesLidGridAndPlayers_DevnetLive()
        {
            if (!File.Exists(Rec("devnet-league-live.jsonl")))
                Assert.Ignore("run node tools/arena-frames/unpack.mjs");
            yield return new EnterPlayMode();
            // after the play-mode domain reload (it resets statics and this method's locals), before the scene's Awake
            ArenaSpectate.ReplayOverride = FromMatchStart(Rec("devnet-league-live.jsonl"));
            ArenaSpectate.ReplaySpeedOverride = 2; // the Final is ~6 min of recording
            yield return WatchFinal("live");
        }

        /// <summary>A viewer who opens the page mid-Final (the 28 Nov live check: joined at beat 138, wide shot in the
        /// clouds).</summary>
        [UnityTest, Timeout(420000)]
        public IEnumerator FinalWideShot_FramesLidGridAndPlayers_JoinMidFinal()
        {
            if (!File.Exists(Rec("devnet-league-live.jsonl")))
                Assert.Ignore("run node tools/arena-frames/unpack.mjs");
            yield return new EnterPlayMode();
            ArenaSpectate.ReplayOverride = JoinMidFinal(Rec("devnet-league-live.jsonl"), 138);
            ArenaSpectate.ReplaySpeedOverride = 2;
            yield return WatchFinal("join138");
        }

        private IEnumerator WatchFinal(string tag)
        {
            ArenaSpectate spect = null;
            var failures = new List<string>();
            var samples = 0;
            var shotsDir = System.Environment.GetEnvironmentVariable("ARENA_SHOTS");
            if (string.IsNullOrEmpty(shotsDir))
                shotsDir = Path.GetTempPath();
            try
            {
                // a nested enumerator: the runner does not wait on a yielded AsyncOperation here, so poll it
                var load = EditorSceneManager.LoadSceneAsyncInPlayMode("Assets/_Game/Scenes/ArenaSpectate.unity", new LoadSceneParameters(LoadSceneMode.Single));
                while (!load.isDone)
                    yield return null;
                yield return null;
                spect = Object.FindAnyObjectByType<ArenaSpectate>();
                Assert.NotNull(spect, "ArenaSpectate root");
                Assert.NotNull(spect.Session, "session: " + spect.LastError);

                var t0 = Time.realtimeSinceStartup;
                var shotSince = 0f;
                string shotKey = null;
                var finalSeen = 0f;
                var lastLog = 0f;
                var lastSample = 0f;
                var shots = new HashSet<string>();
                while (Time.realtimeSinceStartup - t0 < 260f)
                {
                    // the proof captures and the browser page are 16:9 (batch mode has no game view to size the camera)
                    spect.DirectorCamera.aspect = 16f / 9f;
                    yield return null;
                    var now = Time.realtimeSinceStartup;
                    if (now - lastLog > 10f)
                    {
                        lastLog = now;
                        Debug.Log($"[final-framing] t {now - t0:F0}s state map {spect.Session.State.MapKey} loaded {spect.LoadedMapKey} beat {spect.Session.State.NewestFrameBeat} shot {spect.Session.Shot} visuals {spect.VisualCount} grids {spect.LidGridBounds().Length}");
                    }

                    var key = spect.Session.Shot.Kind + "/" + spect.Session.Shot.TargetSlot;
                    if (key != shotKey)
                    {
                        shotKey = key;
                        shotSince = now;
                    }

                    if (spect.LoadedMapKey != FinalMapKey || spect.VisualCount != 12 || spect.LidGridBounds().Length == 0)
                        continue;
                    if (finalSeen == 0f)
                        finalSeen = now;
                    if (spect.Session.Shot.Kind == ShotKind.Podium)
                        break;
                    if (spect.Session.Shot.Kind != ShotKind.Wide || now - shotSince < SettleSeconds || now - lastSample < 0.25f)
                        continue;
                    lastSample = now;
                    samples++;
                    var beat = spect.Session.State.NewestFrameBeat;
                    var why = Check(spect, out var metrics);
                    if (samples == 1 || samples % 40 == 0 || why != null && failures.Count < 10)
                        Debug.Log($"[final-framing] {tag} sample {samples} beat {beat}: {metrics}" + (why != null ? " FAIL " + why : " ok"));
                    if (why != null)
                        failures.Add($"beat {beat}: {why} | {metrics}");
                    // screenshots: the first settled wide frame, one per beat decade (before / after comparisons), the
                    // first frame failing each way
                    var name = samples == 1 ? "first" : beat % 10 == 5 ? "beat" + beat : why != null ? "fail-" + why.Split(' ')[0] + "-" + why.Split(' ')[1] : null;
                    if (name != null && shots.Add(name))
                    {
                        var tex = spect.Capture(1280, 720);
                        File.WriteAllBytes(Path.Combine(shotsDir, $"arena3d-final-{tag}-{name}.png"), tex.EncodeToPNG());
                        Object.Destroy(tex);
                    }
                }

                Debug.Log($"[final-framing] {tag}: {samples} settled wide samples on the Final, {failures.Count} failing; error {spect.LastError}");
            }
            finally
            {
                ArenaSpectate.ReplayOverride = null;
                ArenaSpectate.ReplaySpeedOverride = 0;
            }

            Assert.IsNull(spect.LastError, spect.LastError);
            Assert.Greater(samples, 40, "settled wide shots on the Final");
            Assert.IsEmpty(failures, failures.Count + " of " + samples + " wide frames badly framed; first: " + (failures.Count > 0 ? failures[0] : ""));
            yield return new ExitPlayMode();
        }

        /// <summary>Null when the frame is good, else the first reason; <paramref name="metrics"/> always describes it.</summary>
        private static string Check(ArenaSpectate spect, out string metrics)
        {
            var cam = spect.DirectorCamera;
            var grids = spect.LidGridBounds();
            var main = grids[0];
            foreach (var g in grids)
                if (g.size.x * g.size.z > main.size.x * main.size.z)
                    main = g;

            float minX = 9, minY = 9, maxX = -9, maxY = -9;
            var behind = false;
            for (var i = 0; i < 8; i++)
            {
                var c = main.center + Vector3.Scale(main.extents, new Vector3((i & 1) != 0 ? 1 : -1, (i & 2) != 0 ? 1 : -1, (i & 4) != 0 ? 1 : -1));
                var v = cam.WorldToViewportPoint(c);
                behind |= v.z <= 0f;
                minX = Mathf.Min(minX, v.x); maxX = Mathf.Max(maxX, v.x);
                minY = Mathf.Min(minY, v.y); maxY = Mathf.Max(maxY, v.y);
            }

            var fwd = cam.transform.forward;
            var flat = new Vector3(fwd.x, 0f, fwd.z);
            var horizon = flat.sqrMagnitude < 1e-6f ? 99f : cam.WorldToViewportPoint(cam.transform.position + flat.normalized * 5000f).y;
            var span = Mathf.Max(maxX - minX, maxY - minY);

            string playerOut = null;
            var poses = spect.Session.Poses;
            for (var i = 0; i < poses.Length && playerOut == null; i++)
            {
                if (!poses[i].Present || spect.Session.Overlay.Agents[i].Out)
                    continue;
                var p = new Vector3((float)poses[i].Position.X, (float)poses[i].Position.Y, (float)poses[i].Position.Z);
                var onGrid = Mathf.Abs(p.x - main.center.x) <= main.extents.x + 1f && Mathf.Abs(p.z - main.center.z) <= main.extents.z + 1f && Mathf.Abs(p.y - main.max.y) < 3f;
                if (!onGrid)
                    continue;
                var v = cam.WorldToViewportPoint(p + Vector3.up * 0.8f);
                if (v.z <= 0f || v.x < 0f || v.x > 1f || v.y < 0f || v.y > 1f)
                    playerOut = $"player {i} at {F(p)} outside the frame ({v.x:F2},{v.y:F2})";
            }

            // the claw machine's top rim and rail (Map_CrumbleShelf: Frame*_19.8, ClawRail, 19.6–20 m up) must not cross the
            // grid: seen from outside the rim they cut across it
            string rim = null;
            foreach (var r in Object.FindObjectsByType<Renderer>(FindObjectsSortMode.None))
            {
                if (rim != null || !(r.name.StartsWith("Frame") || r.name == "ClawRail") || r.bounds.min.y < 15f)
                    continue;
                var rb = r.bounds;
                for (var t = 0; t <= 20 && rim == null; t++)
                {
                    var q = Vector3.Lerp(rb.min, rb.max, t / 20f);
                    q.y = rb.center.y;
                    if (rb.size.x < rb.size.z) q.x = rb.center.x; else q.z = rb.center.z;
                    var v = cam.WorldToViewportPoint(q);
                    if (v.z > 0f && v.x > minX && v.x < maxX && v.y > minY && v.y < maxY)
                        rim = $"{r.name} at {F(q)} over the grid ({v.x:F2},{v.y:F2})";
                }
            }

            metrics = string.Format(CultureInfo.InvariantCulture,
                "grid {0} size {1} | viewport x {2:F2}..{3:F2} y {4:F2}..{5:F2} span {6:F2} | horizon y {7:F2} | cam {8} pitch {9:F0} | grids {10} | wide frame {11}",
                F(main.center), F(main.size), minX, maxX, minY, maxY, span, horizon, F(cam.transform.position), cam.transform.eulerAngles.x,
                grids.Length, F(spect.WideFrame.center) + "±" + F(spect.WideFrame.extents));
            if (behind || minX < 0f || maxX > 1f || minY < 0f || maxY > 1f)
                return "lid grid not inside the frame";
            if (span < MinGridSpan)
                return $"lid grid small ({span:F2} of the frame)";
            if (horizon < MinHorizonY)
                return $"horizon low in the frame ({horizon:F2})";
            if (rim != null)
                return "rim crosses the grid: " + rim;
            return playerOut;
        }

        private static string F(Vector3 v) => string.Format(CultureInfo.InvariantCulture, "({0:F1},{1:F1},{2:F1})", v.x, v.y, v.z);
    }
}
