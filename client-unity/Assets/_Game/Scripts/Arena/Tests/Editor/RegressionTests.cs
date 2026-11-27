using System;
using System.Collections.Generic;
using System.Globalization;
using System.Text;
using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    /// <summary>A recording as (at, message text, parsed info) for slicing fixtures.</summary>
    public sealed class RecLines
    {
        public struct L
        {
            public double At;
            public string Msg;
            public ArenaMessageType Type;
            public int Beat;
            public int Tick;
            public ArenaMessage M;
        }

        public readonly List<L> Lines = new List<L>();

        public RecLines(string jsonl)
        {
            var p = new ArenaParser();
            var rec = new FrameRec();
            foreach (var raw in jsonl.Split('\n'))
            {
                var b = T.U8(raw);
                if (!ArenaParser.ParseRecordLine(b, 0, b.Length, out var at, out var s, out var e))
                    continue;
                var t = p.Parse(b, s, e - s, ref rec, out var m);
                var beat = t == ArenaMessageType.Frame ? rec.Beat : m is VerifyMessage v ? v.Beat : m is ReloadMessage r ? r.Beat : m is BeatMessage bm ? bm.Beat : m is ChainMessage c ? c.Beat : -1;
                Lines.Add(new L { At = at, Msg = Encoding.UTF8.GetString(b, s, e - s), Type = t, Beat = beat, Tick = t == ArenaMessageType.Frame ? rec.Tick : (m as EventMessage)?.Tick ?? -1, M = m });
            }
        }

        public int Find(Func<L, bool> f, int from = 0)
        {
            for (var i = from; i < Lines.Count; i++)
                if (f(Lines[i]))
                    return i;
            return -1;
        }

        public static string Jsonl(IEnumerable<(double at, string msg)> lines)
        {
            var sb = new StringBuilder();
            foreach (var (at, msg) in lines)
                sb.Append("{\"at\":").Append(at.ToString(CultureInfo.InvariantCulture)).Append(",\"m\":").Append(msg).Append("}\n");
            return sb.ToString();
        }
    }

    /// <summary>The three 2D-page bugs (review), proven impossible here.</summary>
    public class RegressionTests
    {
        private static void Step(ArenaSession s, ManualClock c, double ms, Action each = null)
        {
            var end = c.NowMs + ms;
            while (c.NowMs < end)
            {
                c.NowMs += 1000.0 / 30.0;
                s.Update();
                each?.Invoke();
            }
        }

        /// <summary>1) A fresh connect in a new round's first decision window: the snapshot names the NEW map, the ring's
        /// old-round frames come first, then round_start. Those frames must never be labelled with the new map.</summary>
        [Test]
        public void FreshConnect_InANewRoundsFirstWindow_NeverLabelsOldFramesWithTheNewMap()
        {
            var rec = new RecLines(T.Recording("league-seed1.jsonl"));
            var rs = rec.Find(l => l.M is EventMessage e && e.Kind == EventKind.RoundStart && e.MapKey == MapKeys.GooTower);
            Assert.Greater(rs, 0);
            var oldBeat = rec.Lines[rs - 1].Beat; // the verify just before round_start: the old round's last beat
            var newBeat = rec.Lines[rec.Find(l => l.Type == ArenaMessageType.Frame, rs)].Beat;
            var firstOld = rec.Find(l => l.Type == ArenaMessageType.Frame && l.Beat == oldBeat);
            var liveBeatAt = rec.Find(l => l.Type == ArenaMessageType.Frame && l.Beat > newBeat, rs);
            Assert.Greater(liveBeatAt, rs);
            // snapshot of the open beat (new map), from the recording's own snapshot
            var snap = rec.Lines[0].Msg.Replace("\"map_key\":254", "\"map_key\":1").Replace("\"mode\":\"none\"", "\"mode\":\"survival\"")
                .Replace("\"round\":0", "\"round\":2").Replace("\"round_name\":\"Lobby\"", "\"round_name\":\"Goo Tower (Survival)\"").Replace("\"beat\":1,", "\"beat\":" + (newBeat + 1) + ",");
            var lines = new List<(double, string)> { (0, snap) };
            for (var i = firstOld; i < rs; i++)
                lines.Add((0, rec.Lines[i].Msg)); // the ring: old-round frames
            var t0 = rec.Lines[rs].At;
            for (var i = rs; i < liveBeatAt + 200 && i < rec.Lines.Count; i++)
                lines.Add((Math.Max(0, rec.Lines[i].At - t0) + 8000, rec.Lines[i].Msg)); // round_start arrives with the live beat
            var clock = new ManualClock();
            var src = new ReplayFrameSource(RecLines.Jsonl(lines), clock);
            var s = new ArenaSession(src, clock);
            src.Connect("x", -1);
            int shownOld = 0, shownNew = 0;
            Step(s, clock, 30000, () =>
            {
                var f = FrameInterpolator.FrameAt(s.Buffer, s.Playback.Position);
                if (f == null)
                    return;
                if (f.Beat <= oldBeat)
                {
                    shownOld++;
                    Assert.AreEqual(-1, s.State.MapKey, "old-round frame labelled with a map");
                    Assert.IsNull(s.Overlay.RoundCard);
                }
                else if (f.Beat >= newBeat)
                {
                    shownNew++;
                    Assert.AreEqual(MapKeys.GooTower, s.State.MapKey);
                    Assert.AreEqual("Round 2 · Goo Tower (Survival)", s.Overlay.RoundCard);
                }
            });
            Assert.Greater(shownOld, 30);
            Assert.Greater(shownNew, 30);
        }

        /// <summary>1b) A plain mid-round fresh connect: unknown until a live frame confirms the snapshot's map, then that
        /// map — never a different one.</summary>
        [Test]
        public void FreshConnect_MidRound_ConfirmsTheSnapshotMap()
        {
            var h = new Harness();
            h.Feed(T.Snapshot(beat: 9, mode: "final", mapKey: 3, round: 4));
            h.Burst(8, 0, 60); // the ring
            h.Run(1000);
            Assert.AreEqual(-1, h.S.State.MapKey, "not confirmed yet");
            h.Burst(9, 60, 60); // live
            h.Run(100);
            Assert.AreEqual(MapKeys.CrumbleShelf, h.S.State.MapKey, "confirmed: the ring beat was the same round");
            h.Run(3000);
            Assert.AreEqual("Round 4 · Lid Flip (Final)", h.S.Overlay.RoundCard);
        }

        /// <summary>2) A reconnect across a round boundary: the replayed old-round events and round_start are deduped by
        /// an epoch-independent key; the round is not split, highlights are not renumbered.</summary>
        [Test]
        public void Reconnect_AcrossARoundBoundary_DoesNotSplitTheRoundOrRenumber()
        {
            var text = T.Recording("league-seed1.jsonl");
            var rec = new RecLines(text);
            var rs = rec.Find(l => l.M is EventMessage e && e.Kind == EventKind.RoundStart && e.MapKey == MapKeys.GooTower);
            var cutAt = rec.Lines[rec.Find(l => l.Type == ArenaMessageType.Frame, rs + 1)].At + 50;
            ArenaSession Run(bool reconnect, out ReplayFrameSource src)
            {
                var clock = new ManualClock();
                src = new ReplayFrameSource(text, clock) { Speed = 50 };
                var s = new ArenaSession(src, clock);
                src.Connect("x", -1);
                var done = false;
                var endMs = (cutAt + 120000) / 50.0;
                while (clock.NowMs < endMs)
                {
                    clock.NowMs += 1000.0 / 30.0;
                    if (reconnect && !done && clock.NowMs * 50 >= cutAt)
                    {
                        src.SimulateReconnect(Math.Max(0, src.LastBeat - 3)); // the ring reaches back into the old round
                        done = true;
                    }

                    s.Update();
                }

                return s;
            }

            var a = Run(false, out _);
            var b = Run(true, out var srcB);
            Assert.Greater(b.Stream.DuplicateMessages + b.Stream.DuplicateFrames, 10, "the ring was replayed");
            int RoundStarts(ArenaSession s) { var n = 0; foreach (var e in s.State.Timeline) if (e.Kind == EventKind.RoundStart) n++; return n; }
            Assert.AreEqual(RoundStarts(a), RoundStarts(b), "one round_start per round");
            Assert.AreEqual(a.State.Timeline.Count, b.State.Timeline.Count, "no event twice");
            Assert.AreEqual(a.State.Highlights.Count, b.State.Highlights.Count);
            for (var i = 0; i < a.State.Highlights.Count; i++)
                Assert.AreEqual(a.State.Highlights[i].Id + a.State.Highlights[i].Kind, b.State.Highlights[i].Id + b.State.Highlights[i].Kind, "same ids");
            Assert.AreEqual(a.Buffer.EndSeq, b.Buffer.EndSeq, "no frame twice");
            Assert.AreEqual(a.State.MapKey, b.State.MapKey);
            Assert.AreEqual(2, srcB.ConnGen);
        }

        /// <summary>3) A resume that replays an applied reload is a no-op: nothing dropped, the playhead does not rewind.</summary>
        [Test]
        public void ResumeReplayingAnAppliedReload_IsANoOp()
        {
            var text = T.Recording("synthetic-reload-pending.jsonl");
            var rec = new RecLines(text);
            var ri = rec.Find(l => l.Type == ArenaMessageType.Reload);
            Assert.Greater(ri, 0);
            var reloadBeat = rec.Lines[ri].Beat;
            var clock = new ManualClock();
            var src = new ReplayFrameSource(text, clock);
            var s = new ArenaSession(src, clock);
            src.Connect("x", -1);
            // play until two beats after the reload have been shown
            var guard = 0;
            while (guard++ < 200000)
            {
                clock.NowMs += 1000.0 / 30.0;
                s.Update();
                var f = FrameInterpolator.FrameAt(s.Buffer, s.Playback.Position);
                if (f != null && f.Beat >= reloadBeat + 2)
                    break;
            }

            Assert.Greater(s.ReloadDrops, 0, "the synthetic reload dropped its beat's later frames");
            var drops = s.ReloadDrops;
            var end = s.Buffer.EndSeq;
            var pos = s.Playback.Position;
            var epoch = s.Stream.Epoch;
            src.SimulateReconnect(reloadBeat); // the ring from the reloaded beat: its frames, the reload, later beats
            var maxBack = 0.0;
            for (var i = 0; i < 90; i++)
            {
                clock.NowMs += 1000.0 / 30.0;
                s.Update();
                maxBack = Math.Max(maxBack, pos - s.Playback.Position);
                pos = Math.Max(pos, s.Playback.Position);
            }

            Assert.AreEqual(drops, s.ReloadDrops, "no frame dropped again");
            Assert.GreaterOrEqual(s.Buffer.EndSeq, end, "nothing removed");
            Assert.AreEqual(0, maxBack, 1e-9, "the playhead never rewound");
            Assert.AreEqual(epoch + 2, s.Stream.Epoch, "only the reconnect + snapshot epochs; the replayed reload adds none");
            Assert.Greater(s.Stream.DuplicateMessages, 0);
        }
    }
}
