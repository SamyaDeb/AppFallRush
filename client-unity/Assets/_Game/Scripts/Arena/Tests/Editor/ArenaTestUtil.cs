using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    /// <summary>Synthetic messages, a feeding harness and fixture lookup.</summary>
    public static class T
    {
        /// <summary>The repo root (has tools/arena-frames/rec), or null: ARENA_REPO_ROOT, else walk up from the
        /// working directory (Unity: client-unity/) and the test assembly.</summary>
        public static string RepoRoot()
        {
            var env = Environment.GetEnvironmentVariable("ARENA_REPO_ROOT");
            if (!string.IsNullOrEmpty(env) && Directory.Exists(Path.Combine(env, "tools", "arena-frames", "rec")))
                return env;
            foreach (var start in new[] { Directory.GetCurrentDirectory(), AppContext.BaseDirectory })
            {
                var d = new DirectoryInfo(start);
                for (var i = 0; i < 8 && d != null; i++, d = d.Parent)
                    if (Directory.Exists(Path.Combine(d.FullName, "tools", "arena-frames", "rec")))
                        return d.FullName;
            }

            return null;
        }

        public static string RecDir()
        {
            var r = RepoRoot();
            return r == null ? null : Path.Combine(r, "tools", "arena-frames", "rec");
        }

        /// <summary>A recording's text, or Assert.Ignore when the recordings are not checked out here.</summary>
        public static string Recording(string relative)
        {
            var d = RecDir();
            var p = d == null ? null : Path.Combine(d, relative);
            if (p == null || !File.Exists(p))
                Assert.Ignore("recording not found: " + relative);
            return File.ReadAllText(p);
        }

        public static string Row(int slot, int x, int y, int z, int yaw = 0, int motor = 1, int state = 33) => $"[{slot},{x},{y},{z},{yaw},{motor},{state}]";

        public static string Frame(int beat, int tick, string rows, bool pending = false, string lids = null) =>
            "{\"beat\":" + beat + (lids != null ? ",\"lids\":\"" + lids + "\"" : "") + ",\"p\":[" + rows + "],\"pending\":" + (pending ? "true" : "false") + ",\"t\":\"frame\",\"tick\":" + tick + "}";

        /// <summary>A frame where every listed slot stands at (slot·3 m, 0, z).</summary>
        public static string SimpleFrame(int beat, int tick, int zMm = 0, int slots = 4, int state = 33) =>
            Frame(beat, tick, string.Join(",", Range(slots, s => Row(s, s * 3000, 0, zMm, 0, 1, state))));

        private static IEnumerable<string> Range(int n, Func<int, string> f)
        {
            for (var i = 0; i < n; i++)
                yield return f(i);
        }

        public static string Snapshot(int beat = 1, int tick = 0, string mode = "race", int mapKey = 0, int round = 1, string world = "w-test", int seats = 4, string kind0 = "BYTE") =>
            "{\"beat\":" + beat + ",\"format\":\"league\",\"map_key\":" + mapKey + ",\"match\":\"M\",\"mode\":\"" + mode + "\",\"round\":" + round +
            ",\"round_name\":\"" + MapKeys.RoundNames[round] + "\",\"rounds\":\"full\",\"seats\":[" +
            string.Join(",", Range(seats, s => "{\"alive\":true,\"color\":" + s + ",\"id\":\"seat-" + s + "\",\"kind\":\"" + (s == 0 ? kind0 : s == seats - 1 ? "BOT" : "HOUSE") + "\",\"name\":\"Seat " + s + "\",\"out\":false,\"slot\":" + s + "}")) +
            "],\"t\":\"snapshot\",\"tick\":" + tick + ",\"v\":1,\"world\":\"" + world + "\",\"world_bytes\":\"" + Convert.ToBase64String(new byte[1910]) + "\"}";

        public static string Event(string kind, int tick, int a = 255) => "{\"a\":" + a + ",\"kind\":\"" + kind + "\",\"t\":\"event\",\"tick\":" + tick + "}";
        public static string Verify(int beat, int tick, bool ok = true, bool unverified = false) =>
            "{\"beat\":" + beat + ",\"hash\":\"00ff\",\"ok\":" + (ok ? "true" : "false") + (unverified ? ",\"unverified\":true" : "") + ",\"t\":\"verify\",\"tick\":" + tick + "}";
        public static string Reload(int beat, int tick, bool resync = false) =>
            "{\"beat\":" + beat + ",\"hash\":\"abcd\"" + (resync ? ",\"resync\":true" : "") + ",\"t\":\"reload\",\"tick\":" + tick + ",\"world_bytes\":\"AAEC\"}";
        public static string Beat(int beat, double deadline, string thoughts = "") =>
            "{\"beat\":" + beat + ",\"deadline_s\":" + deadline.ToString(System.Globalization.CultureInfo.InvariantCulture) + ",\"phase\":\"decide\",\"t\":\"beat\",\"thoughts\":[" + thoughts + "]}";
        public static string Chain(string kind, int beat, string tx, int slot = -1) =>
            "{" + (beat >= 0 ? "\"beat\":" + beat + "," : "") + "\"kind\":\"" + kind + "\"," + (slot >= 0 ? "\"slot\":" + slot + "," : "") + "\"t\":\"chain\",\"tx\":\"" + tx + "\"}";

        public static byte[] U8(string s) => Encoding.UTF8.GetBytes(s);

        public static TV[] Take<TV>(TV[] a, int n)
        {
            var o = new TV[n];
            Array.Copy(a, o, n);
            return o;
        }
    }

    /// <summary>An <see cref="ArenaSession"/> fed by hand: messages go straight into its stream.</summary>
    public sealed class Harness
    {
        public readonly ManualClock Clock = new ManualClock();
        public readonly ArenaSession S;
        public int ConnGen = 1;

        public Harness()
        {
            S = new ArenaSession(null, Clock);
        }

        public bool Feed(string json)
        {
            var b = T.U8(json);
            return S.Stream.FeedMessage(b, 0, b.Length, ConnGen, Clock.NowMs);
        }

        public void FeedAll(IEnumerable<string> msgs)
        {
            foreach (var m in msgs)
                Feed(m);
        }

        /// <summary>Advances the clock in steps of <paramref name="stepMs"/>, stepping the session each time.</summary>
        public void Run(double ms, double stepMs = 1000.0 / 30.0)
        {
            var end = Clock.NowMs + ms;
            while (Clock.NowMs < end - 1e-9)
            {
                Clock.NowMs = Math.Min(end, Clock.NowMs + stepMs);
                S.Step();
            }
        }

        /// <summary>A burst of <paramref name="n"/> frames of a beat (ticks from <paramref name="firstTick"/>), then its verify.</summary>
        public void Burst(int beat, int firstTick, int n, Func<int, string> frameAt = null, bool verify = true)
        {
            for (var i = 0; i < n; i++)
                Feed(frameAt != null ? frameAt(firstTick + i) : T.SimpleFrame(beat, firstTick + i));
            if (verify)
                Feed(T.Verify(beat, firstTick + n - 1));
        }
    }

    /// <summary>Feeds a whole recording through a session at a fixed step and logs every director cut.</summary>
    public static class RecordingRun
    {
        public static ArenaSession Run(string jsonl, double speed, double stepMs, out List<string> cuts, Func<string, string> transform = null, double tailMs = 15000)
        {
            var text = transform != null ? transform(jsonl) : jsonl;
            var clock = new ManualClock { NowMs = 0 };
            var src = new ReplayFrameSource(text, clock) { Speed = speed };
            var s = new ArenaSession(src, clock);
            src.Connect("replay", -1);
            var endMs = src.DurationMs / speed + tailMs;
            while (clock.NowMs < endMs)
            {
                clock.NowMs += stepMs;
                s.Update();
            }

            cuts = new List<string>();
            foreach (var c in s.Director.Cuts)
                cuts.Add(((int)(c.StartMs / 100) / 10.0).ToString("0.0", System.Globalization.CultureInfo.InvariantCulture) + " " + c.Kind + " " + c.TargetSlot + (c.SecondarySlot >= 0 ? "/" + c.SecondarySlot : ""));
            return s;
        }
    }
}
