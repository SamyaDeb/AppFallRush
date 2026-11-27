using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Text;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Net;
using FallRush.Mobile.Watch;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>M2 Watch: the phone's feed queue (W6 record format), the watch model on W6's recorded League matches
    /// (tools/mobile-relay/fixtures, copied from arena-w6), and the URL / pin rules. Expected numbers were computed from
    /// the recordings independently (python over the JSONL).</summary>
    public sealed class ArenaWatchTests
    {
        private const string Fixtures = "../tools/mobile-relay/fixtures/";

        /// <summary>The recorded messages as the gateway sent them: the raw text of each line's "m" value (red team M2 #15:
        /// no re-serialization).</summary>
        private static List<string> Messages(string file)
        {
            var list = new List<string>();
            using (var gz = new GZipStream(File.OpenRead(Fixtures + file), CompressionMode.Decompress))
            using (var r = new StreamReader(gz, Encoding.UTF8))
            {
                string line;
                while ((line = r.ReadLine()) != null)
                {
                    var i = line.IndexOf("\"m\":", System.StringComparison.Ordinal);
                    if (i > 0 && line.EndsWith("}"))
                        list.Add(line.Substring(i + 4, line.Length - i - 5));
                }
            }
            return list;
        }

        /// <summary>The raw bytes through the socket path (queue → records → model), as on the phone.</summary>
        [Test]
        public void RecordedFinalThroughTheQueue()
        {
            var q = new ArenaFeedQueue();
            var m = new ArenaWatchModel();
            var buf = new byte[1 << 16];
            foreach (var s in Messages("arena-final-seed2.jsonl.gz"))
            {
                q.Enqueue(1, 0, s);
                var n = q.Drain(buf, buf.Length, 64);
                if (n < 0)
                {
                    buf = new byte[-n];
                    n = q.Drain(buf, buf.Length, 64);
                }
                foreach (var (_, _, text) in ArenaFeedQueue.Records(buf, n))
                    m.Apply(text);
            }
            Assert.AreEqual(0, m.ParseErrors);
            Assert.AreEqual(4172, m.FrameCount);
            Assert.AreEqual(71, m.VerifiedBeats);
            Assert.GreaterOrEqual(q.LastBeat, 0, "LastBeat from the raw verify messages");
        }

        [Test]
        public void HostileMessagesAreBounded()
        {
            var m = new ArenaWatchModel();
            m.Apply(new string('[', 100000) + new string(']', 100000)); // deep nesting: no stack overflow
            m.Apply("{\"t\":\"beat\",\"phase\":\"x\\u12");          // truncated \\u
            m.Apply("{\"t\":\"snapshot\",\"seats\":[{\"slot\":-1,\"name\":\"a\"},{\"slot\":0,\"color\":-7,\"name\":\"" + new string('n', 5000) + "\"}]}");
            Assert.AreEqual(2, m.ParseErrors);
            Assert.IsFalse(m.Seats.ContainsKey(-1));
            Assert.AreEqual(ArenaWatchModel.MaxName, m.Seats[0].Name.Length);
            Assert.That(m.Seats[0].Color, Is.InRange(0, 11));
            var rows = string.Join(",", Enumerable.Range(-5, 60).Select(s => $"[{s},0,0,0,0,1,1]"));
            var lids = System.Convert.ToBase64String(new byte[100000]);
            m.Apply($"{{\"t\":\"frame\",\"tick\":5,\"p\":[{rows}],\"lids\":\"{lids}\"}}");
            var ps = new List<ArenaPlayer>();
            var f = m.Sample(ps);
            Assert.AreEqual(12, ps.Count, "slots 0..11 only, once each");
            Assert.IsTrue(ps.All(p => p.Slot >= 0 && p.Slot < 12));
            Assert.IsNull(f.Lids, "lids larger than frames.md allows are dropped");
            for (var i = 0; i < 50; i++)
                m.Apply("{\"t\":\"chain\",\"kind\":\"k" + i + "\"}");
            Assert.AreEqual(1, m.ChainCounts.Count, "unknown chain kinds fold into one");
        }

        [Test]
        public void QueueByteBudgetAndOversizeSignal()
        {
            var q = new ArenaFeedQueue();
            var big = new byte[ArenaFeedQueue.MaxMessageBytes];
            for (var i = 0; i < 40; i++)
                q.Enqueue(1, 0, big, big.Length);
            Assert.LessOrEqual(q.Count, (int)(ArenaFeedQueue.MaxQueuedBytes / big.Length), "bounded in bytes");
            Assert.Greater(q.Dropped, 0);
            var small = new byte[1024];
            Assert.AreEqual(-(ArenaFeedQueue.HeaderBytes + big.Length), q.Drain(small, small.Length, 1), "W6-02: −size, stays queued");
        }

        // re-serialize the inner message (the recording wraps each in {"at":…, "m":…})
        private static string Serialize(object o)
        {
            switch (o)
            {
                case null: return "null";
                case bool b: return b ? "true" : "false";
                case double d: return d.ToString("R", System.Globalization.CultureInfo.InvariantCulture);
                case string s: return "\"" + s.Replace("\\", "\\\\").Replace("\"", "\\\"") + "\"";
                case List<object> l: return "[" + string.Join(",", l.Select(Serialize)) + "]";
                case Dictionary<string, object> d: return "{" + string.Join(",", d.Select(kv => Serialize(kv.Key) + ":" + Serialize(kv.Value))) + "}";
            }
            return "null";
        }

        private static ArenaWatchModel Replay(string file, bool twice = false)
        {
            var m = new ArenaWatchModel();
            var msgs = Messages(file);
            foreach (var s in msgs)
                m.Apply(s);
            if (twice)
                foreach (var s in msgs)
                    m.Apply(s);
            return m;
        }

        [Test]
        public void RecordedFinalPlaysThrough()
        {
            var m = Replay("arena-final-seed2.jsonl.gz");
            Assert.AreEqual(0, m.ParseErrors);
            Assert.AreEqual(1, m.Snapshots);
            Assert.AreEqual(4172, m.FrameCount, "every frame kept (no playback yet)");
            Assert.AreEqual(4173u, m.NewestTick);
            Assert.AreEqual(71, m.VerifiedBeats, "71 verify ok");
            Assert.AreEqual(0, m.Reloads);
            Assert.AreEqual(2, m.Champion, "champion event a = 2");
            Assert.AreEqual("Lid Flip (Final)", m.RoundName);
            Assert.AreEqual(12, m.Seats.Count);
            Assert.AreEqual(-4.252f, m.MinX, 1e-3f);
            Assert.AreEqual(4.555f, m.MaxZ, 1e-3f);
            var ps = new List<ArenaPlayer>();
            var f = m.Sample(ps);
            Assert.AreEqual(106, ArenaWatchModel.LidCount(f.Lids), "53 bytes of lid nibbles");
            Assert.Greater(ps.Count, 0);
        }

        [Test]
        public void AResumeReplayIsDeduplicated()
        {
            var m = Replay("arena-final-seed2.jsonl.gz", twice: true);
            Assert.AreEqual(4172, m.FrameCount);
            Assert.AreEqual(4172, m.Duplicates);
        }

        [Test]
        public void AReloadDropsThePreviewFramesAfterItsTick()
        {
            var m = Replay("arena-synthetic-reload-pending.jsonl.gz");
            Assert.AreEqual(1, m.Reloads);
            Assert.AreEqual(4172 - 29, m.FrameCount, "29 frames past the reload tick 482 dropped");
            Assert.AreEqual(60, m.PendingFrames);
            Assert.AreEqual(70, m.VerifiedBeats);
        }

        [Test]
        public void PlaybackRunsAt30TicksAndCatchesUp()
        {
            var m = new ArenaWatchModel();
            for (var t = 100; t <= 130; t++)
                m.Apply($"{{\"t\":\"frame\",\"tick\":{t},\"beat\":1,\"p\":[[0,{t * 100},0,0,0,1,1]]}}");
            Assert.AreEqual(100, m.Playhead, 1e-9);
            m.Advance(0.5);
            Assert.AreEqual(115, m.Playhead, 1e-9);
            var ps = new List<ArenaPlayer>();
            m.Advance(1.0 / 60);
            m.Sample(ps);
            Assert.AreEqual(11.55f, ps[0].X, 1e-3f, "interpolated between ticks 115 and 116");
            m.Advance(10);
            Assert.AreEqual(130, m.Playhead, 1e-9, "never past the newest frame");
            for (var t = 131; t <= 400; t++)
                m.Apply($"{{\"t\":\"frame\",\"tick\":{t},\"beat\":2,\"p\":[]}}");
            m.Advance(0.01);
            Assert.AreEqual(1, m.Skips);
            Assert.AreEqual(370, m.Playhead, 1e-9, "jumped to 1 s behind the newest");
        }

        [Test]
        public void QueueKeepsW6RecordFormatAndLastBeat()
        {
            var q = new ArenaFeedQueue();
            q.Enqueue(1, 12.5, "{\"t\":\"frame\",\"tick\":5}");
            q.Enqueue(1, 13.0, "{\"t\":\"verify\",\"beat\":7,\"ok\":true}");
            q.Enqueue(2, 14.0, "{\"t\":\"reload\",\"beat\":6,\"tick\":9}");
            Assert.AreEqual(7, q.LastBeat, "the newest complete beat");
            var buf = new byte[64];
            var n = q.Drain(buf, buf.Length, 10);
            var recs = ArenaFeedQueue.Records(buf, n).ToList();
            Assert.AreEqual(1, recs.Count, "only whole records that fit");
            Assert.AreEqual((1, 12.5, "{\"t\":\"frame\",\"tick\":5}"), recs[0]);
            var big = new byte[4096];
            recs = ArenaFeedQueue.Records(big, q.Drain(big, big.Length, 10)).ToList();
            Assert.AreEqual(2, recs.Count);
            Assert.AreEqual(2, recs[1].gen);
            Assert.AreEqual(0, q.Count);
            Assert.AreEqual(-1, ArenaFeedQueue.CompleteBeatOf(Encoding.UTF8.GetBytes("{\"t\":\"beat\",\"beat\":3}")));
        }

        [Test]
        public void UrlsAndBackoff()
        {
            Assert.AreEqual("ws://127.0.0.1:8790/v1/watch/w-1?from_beat=4", ArenaFrameFeed.WatchUrl("ws://127.0.0.1:8790/", "w-1", 4));
            Assert.AreEqual("wss://g.example/v1/watch/a%20b", ArenaFrameFeed.WatchUrl("wss://g.example", "a b", -1));
            Assert.AreEqual("https://g.example", ArenaBoard2D.HttpBase("wss://g.example/"));
            Assert.AreEqual(0.25, ArenaFrameFeed.BackoffSeconds(0, .5), 1e-9);
            Assert.AreEqual(5.0, ArenaFrameFeed.BackoffSeconds(30, .5), 1e-9, "capped");
            Assert.LessOrEqual(ArenaFrameFeed.BackoffSeconds(30, 1.0), 5.0, "capped including the jitter (W6-02)");
            Assert.GreaterOrEqual(ArenaFrameFeed.EpochMs, 1.7e12, "Unix-epoch ms (W6's clock base)");
            Assert.AreEqual("w2", ArenaBoard2D.PickWorld("[{\"id\":\"w1\",\"phase\":\"done\"},{\"id\":\"w2\",\"phase\":\"rush\"}]"));
            Assert.IsNull(ArenaBoard2D.PickWorld("[]"));
        }

        [Test]
        public void FeedRefusesLiveAndPlainRemoteEndpoints()
        {
            using (var f = new ArenaFrameFeed(false))
            {
                Assert.IsNotNull(f.Connect("wss://arena.fallrush.fun/v1/watch/x", -1), "hard rule 1");
                Assert.IsNotNull(f.Connect("ws://203.0.113.9/v1/watch/x", -1), "plain ws off loopback");
                Assert.IsNotNull(f.Connect("ws://127.0.0.1:8790/v1/watch/x", -1), "loopback only in development builds");
            }
        }

        [Test]
        public void GatewayPinFollowsTheRelayRules()
        {
            const string dev = "{\"mobile\":{\"relay\":\"ws://127.0.0.1:8788/\",\"gateway\":\"ws://127.0.0.1:8790/\",\"devOnly\":true}}";
            Assert.AreEqual("ws://127.0.0.1:8790/", MobileProfile.GatewayOf(dev, true));
            Assert.IsNull(MobileProfile.GatewayOf(dev, false), "devOnly: not in release");
            Assert.IsNull(MobileProfile.GatewayOf("{\"mobile\":{\"relay\":\"wss://r.example/\"}}", false));
        }

        [Test]
        public void UntrustedTextCannotCarryMarkup()
        {
            Assert.AreEqual("‹size=200›big‹/size›", ArenaBoard2D.Esc("<size=200>big</size>"));
            var m = new ArenaWatchModel();
            m.Apply("{\"t\":\"snapshot\",\"seats\":[{\"slot\":0,\"name\":\"<link=x>evil</link>\",\"kind\":\"BYTE\"}]}");
            StringAssert.DoesNotContain("<", ArenaBoard2D.Esc(m.NameOf(0)));
        }
    }
}
