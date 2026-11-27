using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text;
using System.Threading;
using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    /// <summary>Regression tests for the independent review of c1f4a1a (items 1–7).</summary>
    public class ReviewRegressionTests
    {
        private sealed class QueueSource : IArenaFrameSource
        {
            public readonly ArenaRecordQueue Q = new ArenaRecordQueue();
            public ArenaLinkState State => ArenaLinkState.Live;
            public int LastBeat => Q.LastBeat;
            public int ConnGen => Q.ConnGen;
            public void Connect(string url, int fromBeat) { }
            public void Resume(int beat) { }
            public void Close() { }
            public int Drain(byte[] buf, int cap, int maxMsgs) => Q.Drain(buf, cap, maxMsgs);

            public void Send(string json, double recvMs)
            {
                var b = Encoding.UTF8.GetBytes(json);
                Q.Enqueue(b, 0, b.Length, recvMs);
            }
        }

        private static string Fr(int beat, int tick, int x = 0) => T.Frame(beat, tick, T.Row(0, x, 0, 0, 0, 1, 33) + "," + T.Row(1, 1000, 0, 0, 0, 1, 33));
        private static string Snap(string world, int beat) => "{\"t\":\"snapshot\",\"v\":1,\"world\":\"" + world + "\",\"beat\":" + beat + ",\"tick\":0,\"seats\":[]}";

        private static void Steps(ArenaSession s, ManualClock c, int n, double ms = 33)
        {
            for (var k = 0; k < n; k++)
            {
                c.Advance(ms);
                s.Update();
            }
        }

        // 1 ------------------------------------------------------------------------------------------------------------
        [Test]
        public void R1_ASnapshotOfAnotherWorld_ResetsTheStreamDedupe()
        {
            var clk = new ManualClock();
            var src = new QueueSource();
            src.Q.NewConnection();
            var s = new ArenaSession(src, clk);
            src.Send(Snap("A", 50), 0);
            src.Send(Fr(50, 4500), 0);
            src.Send("{\"t\":\"event\",\"tick\":0,\"kind\":\"round_start\",\"map_key\":0}", 0);
            s.Update();
            src.Send(Snap("B", 0), 0);
            src.Send("{\"t\":\"event\",\"tick\":0,\"kind\":\"round_start\",\"map_key\":0}", 0);
            for (var i = 1; i <= 30; i++)
                src.Send(Fr(0, i), 0);
            s.Update();
            Assert.AreEqual(30, s.Buffer.Count, "every frame of world B is kept");
            Assert.AreEqual(0, s.Stream.DuplicateFrames);
            Assert.AreEqual(0, s.Stream.DuplicateMessages, "world B's round_start is new");
            Assert.AreEqual("B", s.State.World);
            Assert.AreEqual(1, s.State.Timeline.Count(e => e.Kind == EventKind.RoundStart), "world A's timeline is gone");
        }

        // 2 ------------------------------------------------------------------------------------------------------------
        [Test]
        public void R2_AJumpLandsOnTheNewestBeatsFirstFrame_AndAHitchSkipsNothing()
        {
            var clk = new ManualClock();
            var src = new QueueSource();
            src.Q.NewConnection();
            var s = new ArenaSession(src, clk);
            src.Send(Snap("W", 0), 0);
            var tick = 0;
            for (var b = 0; b < 2; b++)
            {
                for (var i = 0; i < 90; i++)
                    src.Send(Fr(b, ++tick), clk.NowMs);
                Steps(s, clk, 300);
            }

            for (var b = 2; b < 14; b++)
            {
                for (var i = 0; i < 90; i++)
                    src.Send(Fr(b, ++tick), clk.NowMs);
                clk.Advance(10000); // a background tab: no updates for 120 s
            }

            s.Update();
            Assert.AreEqual(1, s.Playback.Jumps);
            Assert.AreEqual(s.Buffer.BeatStartSeq(13), s.Playback.Position, 1e-9, "on the newest beat's first frame, not its last");
            Assert.IsFalse(s.Playback.Holding);
            // a 1.5 s hitch advances one clamped step (0.1 s = 3 ticks), not 45 ticks
            var p = s.Playback.Position;
            clk.Advance(1500);
            s.Update();
            Assert.AreEqual(3, s.Playback.Position - p, 1e-9);
        }

        // 3 ------------------------------------------------------------------------------------------------------------
        [Test]
        public void R3_EventsWhoseFrameArrivesInALaterEpoch_Resolve_AndNothingBlocksTheChampion()
        {
            var clk = new ManualClock();
            var src = new QueueSource();
            src.Q.NewConnection();
            var s = new ArenaSession(src, clk);
            src.Send(Snap("W", 0), 0);
            for (var i = 1; i <= 50; i++)
                src.Send(Fr(0, i), 0);
            src.Send(T.Event("fall", 51, 0), 0); // a tick's events go out before its frame …
            src.Send(T.Event("fall", 51, 1), 0);
            s.Update();
            src.Q.NewConnection(); // … and the socket drops in between
            src.Send(Snap("W", 0), 0);
            for (var i = 1; i <= 90; i++)
                src.Send(Fr(0, i), 0);
            src.Send(T.Event("fall", 51, 0), 0);
            src.Send(T.Event("fall", 51, 1), 0);
            src.Send(T.Event("eliminate", 80, 0), 0);
            src.Send(T.Event("champion", 90, 0), 0);
            Steps(s, clk, 400);
            Assert.AreEqual(50, s.State.Timeline[0].Seq, "resolved by the global tick across epochs");
            Assert.AreEqual(50, s.State.Timeline[1].Seq);
            Assert.IsTrue(s.State.ChampionAnnounced);

            // an event whose frame never comes (a gap) applies once the shown tick passed it
            var h = new Harness();
            h.Feed(T.Snapshot());
            h.Feed(T.SimpleFrame(1, 10));
            h.Feed(T.Event("eliminate", 11, 1));
            h.Feed(T.Event("eliminate", 12, 2));
            h.Feed(T.SimpleFrame(1, 20)); // ticks 11..19 lost
            h.Feed(T.Event("champion", 20, 0));
            h.Run(1000);
            Assert.IsTrue(h.S.State.ChampionAnnounced);
            Assert.IsTrue(h.S.State.Seats[2].Eliminated);
        }

        // 4 ------------------------------------------------------------------------------------------------------------
        [Test]
        public void R4_CallHighlight_IsHonouredOnlyWhenOurIdsAreTheGateways()
        {
            Shot WindowShot(int firstBeat, out MatchState st)
            {
                var h = new Harness();
                h.Feed(T.Snapshot(beat: firstBeat, seats: 4));
                h.Feed(T.Event("fall", firstBeat * 120 + 20, 1)); // h1 locally
                h.Feed(T.Event("eliminate", firstBeat * 120 + 60, 2)); // h2 locally (top drama)
                h.Burst(firstBeat, firstBeat * 120, 120);
                h.Run(4500);
                h.Feed(T.Beat(firstBeat + 1, 20));
                h.Feed("{\"action\":\"call_highlight\",\"highlight\":\"h1\",\"t\":\"caster\"}");
                h.Run(2100);
                st = h.S.State;
                return h.S.Shot;
            }

            var fromStart = WindowShot(0, out var st0);
            Assert.IsTrue(st0.HighlightIdsReliable);
            Assert.AreEqual(ShotKind.Replay, fromStart.Kind);
            Assert.AreEqual(1, fromStart.TargetSlot, "connected from beat 0: h1 is the gateway's h1");
            StringAssert.Contains("caster", fromStart.Reason);

            var midMatch = WindowShot(5, out var st5);
            Assert.IsFalse(st5.HighlightIdsReliable);
            Assert.AreEqual(ShotKind.Replay, midMatch.Kind);
            Assert.AreEqual(2, midMatch.TargetSlot, "our h1 may not be the gateway's h1: the top auto-highlight instead");
            StringAssert.DoesNotContain("caster", midMatch.Reason);
        }

        [Test]
        public void R4b_AnEventOlderThanTheBuffer_IsGone_NeverResolvedToTheOldestFrame()
        {
            var h = new Harness();
            h.Feed(T.Snapshot(beat: 5, seats: 4));
            h.Feed(T.Event("eliminate", 100, 2)); // kept by the JS compaction; its frames were not
            h.Burst(5, 600, 60);
            h.Run(500);
            var e = h.S.State.Timeline.Single(x => x.Kind == EventKind.Eliminate);
            Assert.AreEqual(FrameBuffer.Gone, e.Seq);
            Assert.IsTrue(h.S.State.Seats[2].Eliminated, "still applied (it is past)");
            h.Run(2500);
            h.Feed(T.Beat(6, 20));
            h.Run(3000);
            Assert.AreNotEqual(ShotKind.Replay, h.S.Shot.Kind, "no replay of a moment whose frames are gone");
        }

        // 5 ------------------------------------------------------------------------------------------------------------
        [Test]
        public void R5_TheClockBaseIsUnixMs_AndAMismatchIsReportedLoudly()
        {
            var unixNow = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
            Assert.AreEqual(unixNow, SystemClock.Instance.NowMs, 1000.0);
            var clk = new ManualClock { NowMs = 0 }; // a clock in another base (e.g. ms since startup)
            var src = new QueueSource();
            src.Q.NewConnection();
            var s = new ArenaSession(src, clk);
            var diags = new List<string>();
            s.OnDiagnostic = diags.Add;
            src.Send(Snap("W", 0), unixNow); // recvMs in Unix ms
            src.Send(Fr(0, 1), unixNow);
            Steps(s, clk, 5);
            Assert.IsTrue(s.ClockBaseMismatch);
            Assert.AreEqual(1, diags.Count(d => d.Contains("time base")), "reported once");
            // the same records with a Unix-ms clock are fine
            var ok = new ArenaSession(null, new ManualClock { NowMs = unixNow + 500 });
            var b = T.U8(Fr(0, 1));
            ok.Stream.FeedMessage(b, 0, b.Length, 1, unixNow);
            ok.Step();
            Assert.IsFalse(ok.ClockBaseMismatch);
        }

        // 6 ------------------------------------------------------------------------------------------------------------
        [Test]
        public void R6_AReloadVoidsThePreviewsLaterEvents_TheirSeqsAreNotReused()
        {
            var h = new Harness();
            h.Feed(T.Snapshot(beat: 0, seats: 4));
            h.Feed(T.Event("fall", 5, 1)); // before the reload tick: real
            h.Feed(T.Event("eliminate", 25, 2)); // after it: the chain says it did not happen
            h.Burst(0, 0, 30, verify: false);
            h.Feed(T.Reload(0, 10));
            h.Burst(1, 11, 30); // seqs 11.. are reused by the chain's frames
            h.Run(3000);
            Assert.AreEqual(1, h.S.State.Timeline.Count(e => e.Kind != EventKind.RoundStart));
            Assert.AreEqual(EventKind.Fall, h.S.State.Timeline[0].Kind);
            Assert.IsFalse(h.S.State.Seats[2].Eliminated, "the voided eliminate never shows");
            Assert.IsTrue(h.S.State.FindHighlight("h2").Void, "numbering kept (the gateway counted it), never replayed");
            Assert.IsFalse(h.S.Director.Cuts.Any(c => c.Kind == ShotKind.Knockout && c.TargetSlot == 2), "no lookahead close-up on it");
        }

        // 7 ------------------------------------------------------------------------------------------------------------
        [Test]
        public void R7_HostileNumbers_AreClamped()
        {
            var p = new ArenaParser();
            var f = new FrameRec();
            Assert.AreEqual(ArenaMessageType.Frame, p.Parse("{\"t\":\"frame\",\"tick\":99999999999999999999,\"beat\":-1e300,\"p\":[[300,1e20,-9999999999,0,999,256,-1]]}", ref f, out _));
            Assert.AreEqual(int.MaxValue, f.Tick);
            Assert.AreEqual(int.MinValue, f.Beat);
            Assert.AreEqual(int.MaxValue, f.P[1]);
            Assert.AreEqual(int.MinValue, f.P[2]);
            var af = new ArenaFrame();
            af.CopyFrom(in f);
            Assert.AreEqual(255, af.Players[0].Slot, "clamped, then ignored as ≥ 12");
            Assert.AreEqual(255, af.Players[0].Yaw);
            Assert.AreEqual(0, af.Players[0].State);
            p.Parse("{\"t\":\"beat\",\"beat\":1,\"deadline_s\":1e400,\"thoughts\":[]}", ref f, out var m);
            Assert.AreEqual(ArenaParser.MaxDeadlineSeconds, ((BeatMessage)m).DeadlineS);
            p.Parse("{\"t\":\"beat\",\"beat\":1,\"deadline_s\":-3,\"thoughts\":[]}", ref f, out m);
            Assert.AreEqual(0, ((BeatMessage)m).DeadlineS);
        }

        [Test]
        public void R7_ABadRecordLength_IsReportedAndTheWalkResyncs()
        {
            var msgs = new[] { T.SimpleFrame(1, 1), T.SimpleFrame(1, 2), T.SimpleFrame(1, 3) };
            var buf = new byte[4096];
            var len = 0;
            var starts = new List<int>();
            foreach (var m in msgs)
            {
                var b = T.U8(m);
                starts.Add(len);
                ArenaRecords.WriteHeader(buf, len, b.Length, 1, 0);
                Buffer.BlockCopy(b, 0, buf, len + ArenaRecords.HeaderBytes, b.Length);
                len += ArenaRecords.HeaderBytes + b.Length;
            }

            ArenaRecords.WriteI32(buf, starts[1], 1 << 28); // corrupt the second record's length
            var sink = new LogSink();
            var s = new ArenaStream(sink);
            var diags = new List<string>();
            s.OnDiagnostic = diags.Add;
            s.FeedRecords(buf, len);
            CollectionAssert.AreEqual(new[] { "frame 1:1 e0", "frame 1:3 e0" }, sink.Log, "the third record is still delivered");
            Assert.AreEqual(1, s.BadRecords);
            Assert.AreEqual(1, diags.Count);
        }

        [Test]
        public void R7_Vec3ToString_IsCultureInvariant()
        {
            var prev = Thread.CurrentThread.CurrentCulture;
            try
            {
                Thread.CurrentThread.CurrentCulture = new CultureInfo("de-DE");
                Assert.AreEqual("(1.5, -0.25, 2)", new ArenaVec3(1.5, -0.25, 2).ToString());
            }
            finally
            {
                Thread.CurrentThread.CurrentCulture = prev;
            }
        }
    }
}
