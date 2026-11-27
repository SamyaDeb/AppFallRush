using System;
using System.Collections.Generic;
using System.IO;
using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    /// <summary>
    /// Parses every line of every recorded stream (tools/arena-frames/rec/**/*.jsonl) and checks the frames.md
    /// guarantees the spectator relies on. Skipped when the recordings are not on disk (e.g. a Unity checkout without
    /// tools/). A recording that is still growing may end mid-line / mid-beat: its last line and last beat are exempt.
    /// </summary>
    public class ContractTests
    {
        private static string[] Files()
        {
            var d = T.RecDir();
            if (d == null)
                Assert.Ignore("tools/arena-frames/rec not found");
            var f = Directory.GetFiles(d, "*.jsonl", SearchOption.AllDirectories);
            Array.Sort(f, StringComparer.Ordinal);
            if (f.Length == 0)
                Assert.Ignore("no recordings");
            return f;
        }

        [Test]
        public void EveryRecordedLine_ParsesAndHoldsTheOrderingGuarantees()
        {
            var problems = new List<string>();
            var summary = new List<string>();
            foreach (var path in Files())
            {
                var name = Path.GetFileName(Path.GetDirectoryName(path)) + "/" + Path.GetFileName(path);
                var lines = File.ReadAllLines(path);
                var parser = new ArenaParser();
                var rec = new FrameRec();
                int lastTick = int.MinValue, lastFrameBeat = -1, frames = 0, msgs = 0;
                var reloadSince = false;
                var open = new HashSet<int>(); // beats with frames but no verify/reload yet
                var closed = new HashSet<int>();
                var counts = new Dictionary<ArenaMessageType, int>();
                for (var i = 0; i < lines.Length; i++)
                {
                    var where = name + ":" + (i + 1);
                    var isLast = i == lines.Length - 1;
                    if (lines[i].Trim().Length == 0)
                        continue;
                    var b = T.U8(lines[i]);
                    if (!ArenaParser.ParseRecordLine(b, 0, b.Length, out _, out var ms, out var me))
                    {
                        if (!isLast)
                            problems.Add(where + ": unparseable record line");
                        continue;
                    }

                    var t = parser.Parse(b, ms, me - ms, ref rec, out var m);
                    if (t == ArenaMessageType.Unknown)
                    {
                        if (!isLast)
                            problems.Add(where + ": unknown or malformed message");
                        continue;
                    }

                    msgs++;
                    counts[t] = counts.TryGetValue(t, out var c) ? c + 1 : 1;
                    if (msgs == 1 && t != ArenaMessageType.Snapshot)
                        problems.Add(where + ": the first message is not a snapshot");
                    switch (t)
                    {
                        case ArenaMessageType.Snapshot:
                        {
                            var s = (SnapshotMessage)m;
                            if (s.WorldBytes == null || s.WorldBytes.Length < 1910)
                                problems.Add(where + ": world_bytes " + (s.WorldBytes?.Length ?? 0) + " < 1910 bytes");
                            if (s.Seats.Length == 0 || s.Seats.Length > 12)
                                problems.Add(where + ": " + s.Seats.Length + " seats");
                            break;
                        }
                        case ArenaMessageType.Frame:
                        {
                            frames++;
                            if (rec.Tick <= lastTick && !reloadSince)
                                problems.Add(where + ": frame tick " + rec.Tick + " not after " + lastTick);
                            if (rec.Beat < lastFrameBeat)
                                problems.Add(where + ": frame beat " + rec.Beat + " after beat " + lastFrameBeat);
                            if (closed.Contains(rec.Beat))
                                problems.Add(where + ": frame of beat " + rec.Beat + " after its verify/reload");
                            // frames.md: beat(b) → frames → verify|reload. A pending beat's verify may land after
                            // the next beat's frames (synthetic-reload-pending beat 6), so only "eventually" is checked
                            if (open.Count > 2)
                                problems.Add(where + ": " + open.Count + " beats with frames still unchecked");
                            open.Add(rec.Beat);
                            lastTick = rec.Tick;
                            lastFrameBeat = rec.Beat;
                            reloadSince = false;
                            var prevSlot = -1;
                            for (var r = 0; r < rec.Count; r++)
                            {
                                var o = r * FrameRec.RowInts;
                                var slot = rec.P[o];
                                if (slot < 0 || slot > 11)
                                    problems.Add(where + ": slot " + slot);
                                if (slot <= prevSlot)
                                    problems.Add(where + ": p rows not in slot order");
                                prevSlot = slot;
                                if (rec.P[o + 4] < 0 || rec.P[o + 4] > 255)
                                    problems.Add(where + ": yaw " + rec.P[o + 4]);
                                if (rec.P[o + 5] < 0 || rec.P[o + 5] > 255 || rec.P[o + 6] < 0 || rec.P[o + 6] > 63)
                                    problems.Add(where + ": motor/state out of range");
                            }

                            for (var l = 0; l < rec.LidsLength; l++)
                                if (rec.Lids[l] > LidStates.RetireWarn)
                                    problems.Add(where + ": lid nibble " + rec.Lids[l]);
                            break;
                        }
                        case ArenaMessageType.Verify:
                        {
                            var v = (VerifyMessage)m;
                            open.Remove(v.Beat);
                            closed.Add(v.Beat);
                            break;
                        }
                        case ArenaMessageType.Reload:
                        {
                            var r = (ReloadMessage)m;
                            open.Remove(r.Beat);
                            closed.Add(r.Beat);
                            reloadSince = true;
                            break;
                        }
                        case ArenaMessageType.Event:
                        {
                            var e = (EventMessage)m;
                            if (e.Kind == EventKind.Unknown)
                                problems.Add(where + ": unknown event kind " + e.KindText);
                            break;
                        }
                    }

                    if (problems.Count > 50)
                        break;
                }

                // a beat still open at the end is allowed only as the file's last beat (a growing recording)
                foreach (var ob in open)
                    if (ob != lastFrameBeat)
                        problems.Add(name + ": beat " + ob + " never verified / reloaded");
                var cs = new List<string>();
                foreach (var kv in counts)
                    cs.Add(kv.Key + "=" + kv.Value);
                summary.Add(name + ": " + lines.Length + " lines, " + string.Join(" ", cs));
            }

            foreach (var s in summary)
                Console.WriteLine(s);
            if (problems.Count > 0)
                Assert.Fail(string.Join("\n", problems));
        }

        [Test]
        public void RecordedStreams_PlayThroughTheSession()
        {
            foreach (var path in Files())
            {
                var text = File.ReadAllText(path);
                var clock = new ManualClock();
                var src = new ReplayFrameSource(text, clock);
                var s = new ArenaSession(src, clock);
                src.Connect("replay", -1);
                src.Speed = 1000; // everything arrives quickly; the session must still cope
                for (var i = 0; i < 400 && !src.Exhausted; i++)
                {
                    clock.Advance(100);
                    s.Update();
                }

                for (var i = 0; i < 50; i++)
                {
                    clock.Advance(100);
                    s.Update();
                }

                Assert.IsTrue(src.Exhausted, path);
                Assert.Greater(s.Buffer.Count, 0, path);
                Assert.AreEqual(0, s.Stream.ParseErrors, path);
                Assert.AreEqual(0, s.Stream.DuplicateFrames + s.Stream.StaleFrames, path + ": a recording has no duplicates");
                Assert.LessOrEqual(s.Buffer.Count, FrameBuffer.KeepBeats * 200, "ring bound");
                Assert.IsNotNull(s.State.World);
            }
        }
    }
}
