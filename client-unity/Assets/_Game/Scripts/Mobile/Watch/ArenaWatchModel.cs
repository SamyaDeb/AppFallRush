using System;
using System.Collections.Generic;
using FallRush.Mobile.Chain;

namespace FallRush.Mobile.Watch
{
    public sealed class ArenaSeat
    {
        public int Slot, Color;
        public string Id, Name, Kind;
        public bool Alive, Out;
    }

    public struct ArenaPlayer
    {
        public int Slot;
        public float X, Y, Z; // metres (the stream sends mm)
        public byte Yaw256, Motor, State;
        public bool Out => (State & (2 | 16)) != 0; // sf OUT | ELIMINATED
        public bool Qualified => (State & 8) != 0;
        public bool Bot => (Motor & 128) != 0;
    }

    public sealed class ArenaFrame
    {
        public uint Tick;
        public int Beat;
        public bool Pending;
        public ArenaPlayer[] P;
        public byte[] Lids;
    }

    /// <summary>
    /// M2: the spectator state built from the League gateway's frame stream v1 (arena-cp
    /// <c>services/arena-gateway/schema/frames.md</c>, frozen W2-0), shown by <see cref="ArenaBoard2D"/>. Pure (no Unity):
    /// EditMode replays recorded matches through it. Rules from frames.md:
    /// <list type="bullet">
    /// <item><c>frame.tick</c> strictly increases within a connection except after <c>reload</c>: a frame at or below the
    /// newest tick already held is a resume's replay and is skipped;</item>
    /// <item><c>reload</c> (the chain disagreed with the preview, or a resync): frames after its tick are dropped;</item>
    /// <item><c>verify ok</c> = that beat's preview equals the chain's World ("✓ on Solana" for that beat);
    /// <c>unverified</c> is not a failure (the next beat's verify covers it).</item>
    /// </list>
    /// Playback runs on wall time at 30 ticks/s behind the newest frame (frames arrive in per-beat bursts), and jumps
    /// forward when more than <see cref="MaxBehindTicks"/> behind.
    /// </summary>
    public sealed class ArenaWatchModel
    {
        public const double TickRate = 30;
        public const double MaxBehindTicks = 150;
        public const int KeepTicksBehind = 300;

        public readonly Dictionary<int, ArenaSeat> Seats = new Dictionary<int, ArenaSeat>();
        public string World, Match, Format, Mode, RoundName, Phase = "-";
        public int Round, Beat = -1, DeadlineS, MapKey;
        public readonly List<(int slot, string text)> Thoughts = new List<(int, string)>();
        public readonly List<string> Events = new List<string>();
        public int VerifiedBeats, UnverifiedBeats, Reloads, PendingFrames, Snapshots, ParseErrors, Duplicates;
        public readonly Dictionary<string, int> ChainCounts = new Dictionary<string, int>();
        public int Champion = -1;
        public bool Aborted;
        public long Messages;

        private readonly List<ArenaFrame> _frames = new List<ArenaFrame>();
        private uint _newest;
        private bool _any;
        public double Playhead { get; private set; } = -1;
        public int Skips { get; private set; }
        public float MinX = float.MaxValue, MaxX = float.MinValue, MinZ = float.MaxValue, MaxZ = float.MinValue;

        /// <summary>Replay of a saved run (all frames known up front): play every tick, never jump ahead.</summary>
        public bool NoCatchUp;

        public int FrameCount => _frames.Count;
        public uint NewestTick => _newest;

        // red team M2 #4-#6: every field of the stream is untrusted: bounded sizes, slots 0..11, known kinds only
        public const int MaxSlots = 12, MaxLidBytes = 5 * 113, MaxName = 40, MaxThought = 200, MaxThoughts = 12, MaxText = 64;
        private static readonly HashSet<string> ChainKinds = new HashSet<string> { "commit", "reveal", "advance", "settle", "abort", "crown" };

        public static string Clip(string s, int n) => s == null ? null : s.Length <= n ? s : s.Substring(0, n);

        /// <summary>Applies one message; a bad one is counted and skipped (nothing escapes: the board's Update must go on).</summary>
        public void Apply(string json)
        {
            Messages++;
            try { ApplyParsed(MiniJson.Parse(json)); }
            catch (Exception) { ParseErrors++; }
        }

        private void ApplyParsed(object m)
        {
            switch (MiniJson.Str(m, "t"))
            {
                case "snapshot": OnSnapshot(m); break;
                case "frame": OnFrame(m); break;
                case "event": OnEvent(m); break;
                case "beat":
                    Beat = Int(m, "beat", Beat);
                    Phase = MiniJson.Str(m, "phase") ?? Phase;
                    DeadlineS = Int(m, "deadline_s", 0);
                    Thoughts.Clear();
                    if (MiniJson.Get(m, "thoughts") is List<object> th)
                        foreach (var t in th)
                        {
                            if (Thoughts.Count >= MaxThoughts)
                                break;
                            Thoughts.Add((Int(t, "slot", -1), Clip(MiniJson.Str(t, "text") ?? "", MaxThought)));
                        }
                    break;
                case "chain":
                    var k = MiniJson.Str(m, "kind");
                    if (k == null || !ChainKinds.Contains(k))
                        k = "other";
                    ChainCounts[k] = ChainCounts.TryGetValue(k, out var c) ? c + 1 : 1;
                    if (k == "abort")
                        Aborted = true;
                    break;
                case "verify":
                    if (MiniJson.Bool(m, "ok"))
                        VerifiedBeats++;
                    else if (MiniJson.Bool(m, "unverified"))
                        UnverifiedBeats++;
                    break;
                case "reload": OnReload(m); break;
            }
        }

        private void OnSnapshot(object m)
        {
            Snapshots++;
            World = Clip(MiniJson.Str(m, "world"), MaxText) ?? World;
            Match = Clip(MiniJson.Str(m, "match"), MaxText) ?? Match;
            Format = Clip(MiniJson.Str(m, "format"), MaxText) ?? Format;
            Mode = Clip(MiniJson.Str(m, "mode"), MaxText) ?? Mode;
            RoundName = Clip(MiniJson.Str(m, "round_name"), MaxText) ?? RoundName;
            Round = Int(m, "round", Round);
            MapKey = Int(m, "map_key", MapKey);
            Beat = Math.Max(Beat, Int(m, "beat", Beat));
            if (MiniJson.Get(m, "seats") is List<object> seats)
                foreach (var s in seats)
                {
                    var slot = Int(s, "slot", -1);
                    if (slot < 0 || slot >= MaxSlots)
                        continue;
                    Seats[slot] = new ArenaSeat
                    {
                        Slot = slot, Color = ((Int(s, "color", slot) % MaxSlots) + MaxSlots) % MaxSlots, Id = Clip(MiniJson.Str(s, "id") ?? "", MaxText),
                        Name = Clip(MiniJson.Str(s, "name") ?? "", MaxName), Kind = Clip(MiniJson.Str(s, "kind") ?? "", 16), Alive = MiniJson.Bool(s, "alive"), Out = MiniJson.Bool(s, "out"),
                    };
                }
            if (MiniJson.Get(m, "frames") is List<object> fr) // frames.md: the last 3 s (the gateway sends them after it today)
                for (var i = 0; i < fr.Count && i < 120; i++)
                    OnFrame(fr[i]);
        }

        private void OnFrame(object m)
        {
            var tick = (uint)Math.Max(0, Int(m, "tick", 0));
            if (_any && tick <= _newest)
            {
                Duplicates++; // a resume's replay (frames.md: ticks strictly increase except after a reload)
                return;
            }

            var f = new ArenaFrame { Tick = tick, Beat = Int(m, "beat", Beat), Pending = MiniJson.Bool(m, "pending") };
            if (f.Pending)
                PendingFrames++;
            var list = new List<ArenaPlayer>();
            if (MiniJson.Get(m, "p") is List<object> p)
                foreach (var row in p)
                {
                    if (list.Count >= MaxSlots)
                        break;
                    if (!(row is List<object> r) || r.Count < 7 || D(r[0]) < 0 || D(r[0]) >= MaxSlots || list.Exists(q => q.Slot == (int)D(r[0])))
                        continue;
                    var pl = new ArenaPlayer
                    {
                        Slot = (int)D(r[0]), X = (float)(D(r[1]) / 1000.0), Y = (float)(D(r[2]) / 1000.0), Z = (float)(D(r[3]) / 1000.0),
                        Yaw256 = (byte)D(r[4]), Motor = (byte)D(r[5]), State = (byte)D(r[6]),
                    };
                    list.Add(pl);
                    if (!pl.Out)
                    {
                        MinX = Math.Min(MinX, pl.X);
                        MaxX = Math.Max(MaxX, pl.X);
                        MinZ = Math.Min(MinZ, pl.Z);
                        MaxZ = Math.Max(MaxZ, pl.Z);
                    }
                }
            f.P = list.ToArray();
            var lids = MiniJson.Str(m, "lids");
            if (!string.IsNullOrEmpty(lids) && lids.Length <= (MaxLidBytes + 2) / 3 * 4)
            {
                try { f.Lids = Convert.FromBase64String(lids); }
                catch (FormatException) { ParseErrors++; }
            }

            _frames.Add(f);
            _newest = tick;
            _any = true;
            if (Playhead < 0)
                Playhead = tick;
        }

        private void OnEvent(object m)
        {
            var kind = Clip(MiniJson.Str(m, "kind") ?? "?", 24);
            var a = Int(m, "a", -1);
            var b = Int(m, "b", -1);
            if (kind == "champion")
                Champion = a;
            Events.Add($"{kind} {NameOf(a)}{(b >= 0 ? " · " + NameOf(b) : "")}");
            if (Events.Count > 30)
                Events.RemoveAt(0);
        }

        private void OnReload(object m)
        {
            Reloads++;
            var tick = (uint)Math.Max(0, Int(m, "tick", 0));
            _frames.RemoveAll(f => f.Tick > tick); // the chain wins: frames after its tick were the preview's
            _newest = tick;
            if (Playhead > tick)
                Playhead = tick;
        }

        public string NameOf(int slot) => slot < 0 ? "" : Seats.TryGetValue(slot, out var s) && s.Name.Length > 0 ? s.Name : "#" + slot;

        /// <summary>Advances the playhead by <paramref name="dt"/> seconds of wall time; frees frames well behind it.</summary>
        public void Advance(double dt)
        {
            if (_frames.Count == 0 || Playhead < 0)
                return;
            Playhead = Math.Min(_newest, Playhead + TickRate * Math.Max(0, dt));
            if (!NoCatchUp && _newest - Playhead > MaxBehindTicks)
            {
                Playhead = _newest - TickRate;
                Skips++;
            }

            var cut = 0;
            while (cut < _frames.Count - 2 && _frames[cut + 1].Tick + KeepTicksBehind < Playhead)
                cut++;
            if (cut > 0)
                _frames.RemoveRange(0, cut);
        }

        /// <summary>The players at the playhead, interpolated between the two frames around it; the frame used for lids.</summary>
        public ArenaFrame Sample(List<ArenaPlayer> into)
        {
            into.Clear();
            if (_frames.Count == 0)
                return null;
            var i = IndexAtOrBefore(Playhead);
            var a = _frames[Math.Max(0, i)];
            var b = i + 1 < _frames.Count ? _frames[i + 1] : a;
            var span = (double)b.Tick - a.Tick;
            var t = span > 0 ? (float)Math.Max(0, Math.Min(1, (Playhead - a.Tick) / span)) : 0f;
            foreach (var pa in a.P)
            {
                var pl = pa;
                foreach (var pb in b.P)
                    if (pb.Slot == pa.Slot)
                    {
                        pl.X += (pb.X - pa.X) * t;
                        pl.Y += (pb.Y - pa.Y) * t;
                        pl.Z += (pb.Z - pa.Z) * t;
                        break;
                    }
                into.Add(pl);
            }
            return a;
        }

        private int IndexAtOrBefore(double tick)
        {
            int lo = 0, hi = _frames.Count - 1, best = 0;
            while (lo <= hi)
            {
                var mid = (lo + hi) / 2;
                if (_frames[mid].Tick <= tick)
                {
                    best = mid;
                    lo = mid + 1;
                }
                else
                    hi = mid - 1;
            }
            return best;
        }

        /// <summary>Lid states (rush-core LidState: 0 solid, 1 lit, 2 open, 3 retired, 4 retire-warn), low nibble first.</summary>
        public static int LidCount(byte[] lids) => lids == null ? 0 : lids.Length * 2;

        public static int LidState(byte[] lids, int i) => lids == null || i / 2 >= lids.Length ? 0 : (i % 2 == 0 ? lids[i / 2] & 15 : lids[i / 2] >> 4);

        private static double D(object o) => o is double d ? d : 0;

        private static int Int(object o, string k, int dflt) => MiniJson.Get(o, k) is double d ? (int)d : dflt;
    }
}
