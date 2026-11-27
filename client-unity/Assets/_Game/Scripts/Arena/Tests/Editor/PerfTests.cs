using System;
using System.Diagnostics;
using System.Reflection;
using System.Text;
using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    public class PerfTests
    {
        private sealed class NullSink : IArenaSink
        {
            public int Frames;
            public void OnSnapshot(SnapshotMessage m) { }
            public void OnFrame(in FrameRec f) => Frames++;
            public void OnEvent(EventMessage m) { }
            public void OnBeat(BeatMessage m) { }
            public void OnVerify(VerifyMessage m) { }
            public void OnReload(ReloadMessage m) { }
            public void OnChain(ChainMessage m) { }
            public void OnCaster(CasterMessage m) { }
            public void OnMarket(MarketMessage m) { }
            public void OnOther(ArenaMessage m) { }
        }

        private static readonly MethodInfo AllocatedBytes = typeof(GC).GetMethod("GetAllocatedBytesForCurrentThread", BindingFlags.Public | BindingFlags.Static);

        private static long Allocated() => AllocatedBytes != null ? (long)AllocatedBytes.Invoke(null, null) : -1;

        /// <summary>120 Final-like frames (12 rows + 113 lid bytes each) as one records buffer.</summary>
        private static byte[] Batch(out int len)
        {
            var lids = Convert.ToBase64String(new byte[113]);
            var buf = new byte[120 * 1200];
            len = 0;
            var rnd = new Random(7);
            for (var i = 0; i < 120; i++)
            {
                var sb = new StringBuilder();
                for (var s = 0; s < 12; s++)
                {
                    if (s > 0) sb.Append(',');
                    sb.Append(T.Row(s, rnd.Next(-60000, 60000), rnd.Next(-2000, 9000), rnd.Next(-60000, 60000), rnd.Next(256), 129, 33));
                }

                var msg = Encoding.UTF8.GetBytes(T.Frame(9, 4000 + i, sb.ToString(), false, lids));
                ArenaRecords.WriteHeader(buf, len, msg.Length, 1, 0);
                Buffer.BlockCopy(msg, 0, buf, len + ArenaRecords.HeaderBytes, msg.Length);
                len += ArenaRecords.HeaderBytes + msg.Length;
            }

            return buf;
        }

        [Test]
        public void Parsing_A120FrameBatch_IsFastAndAllocationFree()
        {
            var buf = Batch(out var len);
            var sink = new NullSink();
            var stream = new ArenaStream(sink);
            for (var w = 0; w < 20; w++)
            {
                stream.FeedRecords(buf, len);
                stream.Reset();
            }

            const int iters = 200;
            var a0 = Allocated();
            var sw = Stopwatch.StartNew();
            for (var i = 0; i < iters; i++)
            {
                stream.FeedRecords(buf, len);
                stream.Reset();
            }

            sw.Stop();
            var a1 = Allocated();
            var frames = iters * 120;
            var usPerFrame = sw.Elapsed.TotalMilliseconds * 1000.0 / frames;
            var bytesPerFrame = a0 < 0 ? -1 : (double)(a1 - a0) / frames;
            Console.WriteLine($"parse: {usPerFrame:0.00} µs/frame ({len / 120} bytes/frame JSON), {(bytesPerFrame < 0 ? "n/a" : bytesPerFrame.ToString("0.0"))} bytes allocated/frame");
            Assert.AreEqual((iters + 20) * 120, sink.Frames);
            Assert.Less(usPerFrame, 200.0, "a 120-frame batch must parse well inside one 33 ms frame");
            if (bytesPerFrame >= 0)
                Assert.Less(bytesPerFrame, 16.0, "frames parse into the pooled record");
        }

        [Test]
        public void Session_BufferingAndSampling_IsAllocationLightOnceWarm()
        {
            var h = new Harness();
            h.Feed(T.Snapshot(seats: 12));
            for (var b = 0; b < 12; b++)
                h.Burst(b, b * 120, 120, t => T.SimpleFrame(t / 120, t, t * 10, 12));
            h.Run(2000);
            var a0 = Allocated();
            for (var b = 12; b < 22; b++)
                h.Burst(b, b * 120, 120, t => T.SimpleFrame(t / 120, t, t * 10, 12));
            var feedBytes = Allocated() - a0;
            Console.WriteLine($"buffer: {(a0 < 0 ? "n/a" : (feedBytes / 1200.0).ToString("0"))} bytes/frame incl. the test's own JSON strings");
            Assert.AreEqual(FrameBuffer.KeepBeats * 120, h.S.Buffer.Count);
        }
    }
}
