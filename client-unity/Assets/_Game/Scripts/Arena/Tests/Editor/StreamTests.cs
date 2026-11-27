using System.Collections.Generic;
using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    /// <summary>A sink that records what it was given.</summary>
    public sealed class LogSink : IArenaSink
    {
        public readonly List<string> Log = new List<string>();
        public readonly List<int> FrameEpochs = new List<int>();
        public void OnSnapshot(SnapshotMessage m) => Log.Add("snapshot e" + m.Epoch);
        public void OnFrame(in FrameRec f)
        {
            Log.Add("frame " + f.Beat + ":" + f.Tick + " e" + f.Epoch);
            FrameEpochs.Add(f.Epoch);
        }

        public void OnEvent(EventMessage m) => Log.Add("event " + m.KindText + " " + m.Tick + " e" + m.Epoch);
        public void OnBeat(BeatMessage m) => Log.Add("beat " + m.Beat);
        public void OnVerify(VerifyMessage m) => Log.Add("verify " + m.Beat);
        public void OnReload(ReloadMessage m) => Log.Add("reload " + m.Beat + ":" + m.Tick + " e" + m.Epoch);
        public void OnChain(ChainMessage m) => Log.Add("chain " + m.KindText + " " + m.Beat);
        public void OnCaster(CasterMessage m) => Log.Add("caster " + m.ActionText);
        public void OnMarket(MarketMessage m) => Log.Add("market");
        public void OnOther(ArenaMessage m) => Log.Add("other " + m.Type);
    }

    public class StreamTests
    {
        private static void Feed(ArenaStream s, string json, int gen = 1, double recv = 0)
        {
            var b = T.U8(json);
            s.FeedMessage(b, 0, b.Length, gen, recv);
        }

        [Test]
        public void DeliversInWireOrder_DropsDuplicateFrames_EpochOnSnapshotAndReload()
        {
            var sink = new LogSink();
            var s = new ArenaStream(sink);
            Feed(s, T.Snapshot());
            Feed(s, T.SimpleFrame(1, 10));
            Feed(s, T.SimpleFrame(1, 11));
            Feed(s, T.SimpleFrame(1, 11)); // duplicate
            Feed(s, T.SimpleFrame(1, 9)); // stale
            Feed(s, T.Event("fall", 12, 2));
            Feed(s, T.SimpleFrame(1, 12));
            Feed(s, T.Reload(1, 11));
            Feed(s, T.SimpleFrame(1, 13)); // after the reload's tick of the reloaded beat: stale preview
            Feed(s, T.SimpleFrame(2, 12));
            CollectionAssert.AreEqual(new[]
            {
                "snapshot e1", "frame 1:10 e1", "frame 1:11 e1", "event fall 12 e1", "frame 1:12 e1", "reload 1:11 e2", "frame 2:12 e2",
            }, sink.Log);
            Assert.AreEqual(2, s.DuplicateFrames);
            Assert.AreEqual(1, s.StaleFrames);
        }

        [Test]
        public void RoundStart_IsAtTheNextFrame()
        {
            var sink = new LogSink();
            var s = new ArenaStream(sink);
            Feed(s, T.SimpleFrame(1, 181));
            Feed(s, "{\"kind\":\"round_start\",\"map_key\":0,\"t\":\"event\",\"tick\":0}");
            Feed(s, T.SimpleFrame(2, 182));
            CollectionAssert.AreEqual(new[] { "frame 1:181 e0", "event round_start -1 e0", "frame 2:182 e0" }, sink.Log);

            // the session pins it to the next frame's seq and switches the round card when that frame is shown
            var h = new Harness();
            h.Feed(T.Snapshot(mode: "none", mapKey: 254, round: 0));
            h.Feed(T.SimpleFrame(1, 181));
            h.Feed("{\"kind\":\"round_start\",\"map_key\":3,\"t\":\"event\",\"tick\":0}");
            h.Feed(T.SimpleFrame(2, 182));
            h.Run(100);
            Assert.AreEqual(ArenaMode.None, h.S.State.Mode, "not shown yet (buffer delay)");
            h.Run(1000);
            Assert.AreEqual(ArenaMode.Final, h.S.State.Mode);
            Assert.AreEqual(4, h.S.State.Round);
            Assert.AreEqual(1, h.S.State.RoundStartSeq);
        }

        [Test]
        public void Reconnect_NewConnGenBumpsEpoch_RingReplayIsDeduped()
        {
            var sink = new LogSink();
            var s = new ArenaStream(sink);
            var ring = new[] { T.Beat(2, 8), T.SimpleFrame(2, 61), T.SimpleFrame(2, 62), T.Event("fall", 62, 1), T.Verify(2, 62), T.Chain("advance", 2, "tx2") };
            Feed(s, T.Snapshot(), 1);
            foreach (var m in ring)
                Feed(s, m, 1);
            var before = sink.Log.Count;
            // drop + resume from beat 2: the server sends the snapshot and its ring again, then new messages
            Feed(s, T.Snapshot(), 2);
            foreach (var m in ring)
                Feed(s, m, 2);
            Feed(s, T.SimpleFrame(3, 63), 2);
            CollectionAssert.AreEqual(new[] { "snapshot e3", "frame 3:63 e3" }, sink.Log.GetRange(before, sink.Log.Count - before));
            Assert.AreEqual(2, s.DuplicateFrames);
            Assert.AreEqual(4, s.DuplicateMessages);
        }

        [Test]
        public void RecordQueue_FormatAndLastBeat()
        {
            var q = new ArenaRecordQueue();
            Assert.AreEqual(1, q.NewConnection());
            var msgs = new[] { T.SimpleFrame(4, 1), T.Verify(4, 1), T.Event("star", 1, 0), T.Reload(5, 9) };
            for (var i = 0; i < msgs.Length; i++)
            {
                var b = T.U8(msgs[i]);
                q.Enqueue(b, 0, b.Length, 1000 + i);
            }

            Assert.AreEqual(5, q.LastBeat, "verify 4 then reload 5");
            var tiny = new byte[8];
            Assert.Less(q.Drain(tiny, tiny.Length, 10), 0, "too small: −size");
            var buf = new byte[4096];
            var n = q.Drain(buf, buf.Length, 2);
            ArenaRecords.ReadHeader(buf, 0, out var len, out var gen, out var recv);
            Assert.AreEqual(T.U8(msgs[0]).Length, len);
            Assert.AreEqual(1, gen);
            Assert.AreEqual(1000.0, recv);
            Assert.AreEqual(2 * ArenaRecords.HeaderBytes + T.U8(msgs[0]).Length + T.U8(msgs[1]).Length, n, "maxMsgs = 2");
            var sink = new LogSink();
            var s = new ArenaStream(sink);
            s.FeedRecords(buf, n);
            n = q.Drain(buf, buf.Length, 10);
            s.FeedRecords(buf, n);
            CollectionAssert.AreEqual(new[] { "frame 4:1 e0", "verify 4", "event star 1 e0", "reload 5:9 e1" }, sink.Log);
            Assert.AreEqual(0, q.Drain(buf, buf.Length, 10));
        }

        [Test]
        public void CompleteBeatSniff_And_Backoff_And_Url()
        {
            int Sniff(string j) { var b = T.U8(j); return ArenaRecords.CompleteBeatOf(b, 0, b.Length); }
            Assert.AreEqual(7, Sniff(T.Verify(7, 1)));
            Assert.AreEqual(8, Sniff(T.Reload(8, 1)));
            Assert.AreEqual(-1, Sniff(T.SimpleFrame(7, 1)));
            Assert.AreEqual(-1, Sniff(T.Chain("advance", 7, "verify")), "a tx text containing 'verify' is not a verify");
            Assert.AreEqual(0.25, ArenaUrls.BackoffSeconds(0), 1e-9);
            Assert.AreEqual(1.0, ArenaUrls.BackoffSeconds(2), 1e-9);
            Assert.LessOrEqual(ArenaUrls.BackoffSeconds(30, 0.999), 5.0 + 1e-9, "capped at 5 s");
            Assert.AreEqual("wss://a.b/v1/watch/w-1?from_beat=3", ArenaUrls.Watch("wss://a.b/", "w-1", 3));
            Assert.AreEqual("wss://a.b/v1/watch/w-1?from_beat=9", ArenaUrls.WithFromBeat("wss://a.b/v1/watch/w-1?from_beat=3", 9));
        }

        [Test]
        public void ReplaySource_TimingAndReconnect()
        {
            var jsonl = string.Join("\n", new[]
            {
                "{\"at\":0,\"m\":" + T.Snapshot() + "}",
                "{\"at\":0,\"m\":" + T.SimpleFrame(1, 1) + "}",
                "{\"at\":0,\"m\":" + T.Verify(1, 1) + "}",
                "{\"at\":1000,\"m\":" + T.SimpleFrame(2, 2) + "}",
                "{\"at\":1000,\"m\":" + T.Verify(2, 2) + "}",
                "{\"at\":2000,\"m\":" + T.SimpleFrame(3, 3) + "}",
                "{\"at\":20",
            });
            var clock = new ManualClock { NowMs = 500 };
            var src = new ReplayFrameSource(jsonl, clock);
            Assert.AreEqual(6, src.LineCount);
            Assert.AreEqual(1, src.SkippedLines, "the truncated last line");
            var sink = new LogSink();
            var s = new ArenaStream(sink);
            src.Connect("x", -1);
            s.Pump(src);
            Assert.AreEqual(3, sink.Log.Count);
            clock.NowMs = 1500;
            s.Pump(src);
            Assert.AreEqual(5, sink.Log.Count);
            Assert.AreEqual(2, src.LastBeat);
            src.SimulateReconnect();
            Assert.AreEqual(2, src.ConnGen);
            clock.NowMs = 2600;
            s.Pump(src);
            CollectionAssert.AreEqual(new[] { "snapshot e1", "frame 1:1 e1", "verify 1", "frame 2:2 e1", "verify 2", "snapshot e3", "frame 3:3 e3" }, sink.Log);
            Assert.IsTrue(src.Exhausted);
        }
    }
}
