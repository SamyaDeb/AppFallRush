using System;
using System.Collections.Generic;
using System.IO;
using System.Security.Cryptography;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Wallet;

namespace FallRush.Mobile.Duel
{
    /// <summary>
    /// M4 Ghost Duels, stub stage (MOBILE-REMAINING-PROMPT §10: "non-colliding ghost replays from a recorded match"): a
    /// ghost is one Rushling's run as kinematic samples, one per World tick, taken from a frames.md v1 stream (a watched
    /// match or a recording). It replays byte-exact: the same stream always gives the same bytes and the same id
    /// (EditMode compares against tools/mobile-relay/ghost-track-ref.py, written independently).
    /// <para>Format v1, little-endian: <c>"FRGT" | u8 version | u8 slot | u16 0 | u32 first_tick | u32 count |
    /// 32 B source (match pubkey or zeros) | count × [i32 x_mm, i32 y_mm, i32 z_mm, u8 yaw256, u8 motor, u8 state, u8 held]</c>;
    /// a tick without a frame for the slot repeats the previous sample with held = 1. <c>id</c> = hex(sha256)[0..32].</para>
    /// <para>What this is not (yet): rush-core ghost bodies (R10, core) and the Duel program's optimistic verification
    /// (doc 10 §3, no owner): a Duel cannot settle on chain until both exist. Copy: "replayable and physically valid"
    /// applies only once the program verifies runs; until then a ghost is "a replay of a recorded run".</para>
    /// </summary>
    public sealed class GhostTrack
    {
        public const int Version = 1, HeaderBytes = 48, SampleBytes = 16;
        public const int MaxTicks = 30 * 60 * 10; // 10 minutes
        private static readonly byte[] Magic = { (byte)'F', (byte)'R', (byte)'G', (byte)'T' };

        public struct Sample
        {
            public int X, Y, Z;
            public byte Yaw, Motor, State;
            public bool Held;
        }

        public int Slot;
        public uint FirstTick;
        public byte[] Source = new byte[32];
        public Sample[] Samples = Array.Empty<Sample>();

        public uint LastTick => FirstTick + (uint)Math.Max(0, Samples.Length - 1);

        /// <summary>Builds the track of <paramref name="slot"/> from frames.md v1 messages (frames of other slots and other
        /// message types are ignored; a repeated tick keeps its first frame, like the watch model). Null if the slot never
        /// appears.</summary>
        public static GhostTrack FromMessages(IEnumerable<string> messages, int slot)
        {
            var byTick = new SortedDictionary<uint, Sample>();
            string match = null;
            foreach (var json in messages)
            {
                object m;
                try { m = MiniJson.Parse(json); } catch (FormatException) { continue; }
                var t = MiniJson.Str(m, "t");
                if (t == "snapshot" && MiniJson.Str(m, "match") is string mm)
                    match = mm;
                if (t != "frame" || !(MiniJson.Get(m, "tick") is double tk) || !(MiniJson.Get(m, "p") is List<object> p))
                    continue;
                var tick = (uint)tk;
                if (byTick.ContainsKey(tick))
                    continue;
                foreach (var row in p)
                    if (row is List<object> r && r.Count >= 7 && (int)D(r[0]) == slot)
                    {
                        byTick[tick] = new Sample
                        {
                            X = (int)D(r[1]), Y = (int)D(r[2]), Z = (int)D(r[3]),
                            Yaw = (byte)((int)D(r[4]) & 255), Motor = (byte)((int)D(r[5]) & 255), State = (byte)((int)D(r[6]) & 255),
                        };
                        break;
                    }
            }

            if (byTick.Count == 0)
                return null;
            uint first = 0, last = 0;
            var any = false;
            foreach (var k in byTick.Keys)
            {
                if (!any)
                    first = k;
                last = k;
                any = true;
            }

            var n = (int)Math.Min(MaxTicks, last - first + 1);
            var g = new GhostTrack { Slot = slot, FirstTick = first, Samples = new Sample[n] };
            Sample prev = default;
            for (var i = 0; i < n; i++)
            {
                if (byTick.TryGetValue(first + (uint)i, out var s))
                    prev = s;
                else
                {
                    s = prev;
                    s.Held = true;
                }
                g.Samples[i] = s;
            }

            if (match != null)
            {
                try
                {
                    var b = Base58.Decode(match);
                    if (b.Length == 32)
                        g.Source = b;
                }
                catch (Exception) { /* not a pubkey: zeros */ }
            }
            return g;
        }

        public byte[] ToBytes()
        {
            var o = new byte[HeaderBytes + SampleBytes * Samples.Length];
            Buffer.BlockCopy(Magic, 0, o, 0, 4);
            o[4] = Version;
            o[5] = (byte)Slot;
            W32(o, 8, FirstTick);
            W32(o, 12, (uint)Samples.Length);
            Buffer.BlockCopy(Source, 0, o, 16, 32);
            for (var i = 0; i < Samples.Length; i++)
            {
                var at = HeaderBytes + i * SampleBytes;
                var s = Samples[i];
                W32(o, at, (uint)s.X);
                W32(o, at + 4, (uint)s.Y);
                W32(o, at + 8, (uint)s.Z);
                o[at + 12] = s.Yaw;
                o[at + 13] = s.Motor;
                o[at + 14] = s.State;
                o[at + 15] = (byte)(s.Held ? 1 : 0);
            }
            return o;
        }

        /// <summary>Parses v1 bytes (strict: magic, version, exact length, ≤ <see cref="MaxTicks"/>); null when invalid.</summary>
        public static GhostTrack FromBytes(byte[] b)
        {
            if (b == null || b.Length < HeaderBytes || b[0] != 'F' || b[1] != 'R' || b[2] != 'G' || b[3] != 'T' || b[4] != Version)
                return null;
            var n = R32(b, 12);
            if (n > MaxTicks || b.Length != HeaderBytes + SampleBytes * (long)n)
                return null;
            var g = new GhostTrack { Slot = b[5], FirstTick = R32(b, 8), Samples = new Sample[n] };
            Buffer.BlockCopy(b, 16, g.Source, 0, 32);
            for (var i = 0; i < n; i++)
            {
                var at = HeaderBytes + i * SampleBytes;
                g.Samples[i] = new Sample
                {
                    X = (int)R32(b, at), Y = (int)R32(b, at + 4), Z = (int)R32(b, at + 8),
                    Yaw = b[at + 12], Motor = b[at + 13], State = b[at + 14], Held = b[at + 15] != 0,
                };
            }
            return g;
        }

        public static string IdOf(byte[] bytes)
        {
            using (var sha = SHA256.Create())
            {
                var h = sha.ComputeHash(bytes);
                return BitConverter.ToString(h, 0, 16).Replace("-", "").ToLowerInvariant();
            }
        }

        public string Id => IdOf(ToBytes());

        /// <summary>The sample at a World tick (clamped to the track's ends): the ghost's kinematic position.</summary>
        public Sample At(uint tick)
        {
            if (Samples.Length == 0)
                return default;
            var i = tick <= FirstTick ? 0 : (int)Math.Min(Samples.Length - 1, tick - FirstTick);
            return Samples[i];
        }

        /// <summary>The track as frames.md v1 frame messages (so the 2D board can replay it with its own model).</summary>
        public IEnumerable<string> AsFrames()
        {
            for (var i = 0; i < Samples.Length; i++)
            {
                var s = Samples[i];
                yield return $"{{\"t\":\"frame\",\"tick\":{FirstTick + (uint)i},\"beat\":0,\"p\":[[{Slot},{s.X},{s.Y},{s.Z},{s.Yaw},{s.Motor},{s.State}]]}}";
            }
        }

        // ------------------------------------------------------------------ local store (this phone's ghosts)

        /// <summary>A ghost id as the deep link carries it: 32 lowercase hex characters.</summary>
        public static bool IsId(string id)
        {
            if (id == null || id.Length != 32)
                return false;
            foreach (var c in id)
                if (!((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f')))
                    return false;
            return true;
        }

        public static string PathFor(string dir, string id) => IsId(id) ? Path.Combine(dir, "ghosts", id + ".frgt") : null;

        /// <summary>Saves under <c>dir/ghosts/&lt;id&gt;.frgt</c>; returns the id.</summary>
        public string Save(string dir)
        {
            var bytes = ToBytes();
            var id = IdOf(bytes);
            var p = PathFor(dir, id);
            Directory.CreateDirectory(Path.GetDirectoryName(p));
            File.WriteAllBytes(p, bytes);
            return id;
        }

        /// <summary>Loads a saved ghost and checks that its bytes still hash to its id (null otherwise).</summary>
        public static GhostTrack Load(string dir, string id)
        {
            var p = PathFor(dir, id);
            if (p == null || !File.Exists(p))
                return null;
            var b = File.ReadAllBytes(p);
            return IdOf(b) == id ? FromBytes(b) : null;
        }

        private static double D(object o) => o is double d ? d : 0;

        private static void W32(byte[] b, int o, uint v)
        {
            b[o] = (byte)v;
            b[o + 1] = (byte)(v >> 8);
            b[o + 2] = (byte)(v >> 16);
            b[o + 3] = (byte)(v >> 24);
        }

        private static uint R32(byte[] b, int o) => (uint)(b[o] | (b[o + 1] << 8) | (b[o + 2] << 16) | (b[o + 3] << 24));
    }
}
