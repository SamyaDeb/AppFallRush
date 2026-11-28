using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Text;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Duel;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>M4 (stub stage): the ghost track is byte-exact (same bytes and id as tools/mobile-relay/ghost-track-ref.py,
    /// written independently: slot 2 of the recorded Final = 66,800 B, id c58a9011…), round-trips, refuses tampering,
    /// and the lid haptic / link rules hold.</summary>
    public sealed class GhostDuelTests
    {
        private static List<string> Lines()
        {
            var list = new List<string>();
            using (var gz = new GZipStream(File.OpenRead("../tools/mobile-relay/fixtures/arena-final-seed2.jsonl.gz"), CompressionMode.Decompress))
            using (var r = new StreamReader(gz, Encoding.UTF8))
            {
                string line;
                while ((line = r.ReadLine()) != null)
                {
                    // the inner message, as text (the recording wraps it: {"at":…,"m":{…}})
                    var i = line.IndexOf("\"m\":", System.StringComparison.Ordinal);
                    if (i > 0)
                        list.Add(line.Substring(i + 4, line.Length - i - 5));
                }
            }
            return list;
        }

        [Test]
        public void ChampionGhostMatchesTheReference()
        {
            var g = GhostTrack.FromMessages(Lines(), 2);
            Assert.IsNotNull(g);
            var b = g.ToBytes();
            Assert.AreEqual(66800, b.Length);
            Assert.AreEqual(2u, g.FirstTick);
            Assert.AreEqual(4172, g.Samples.Length);
            Assert.AreEqual("c58a9011b3d87228e06b5ad7fe14950f", GhostTrack.IdOf(b), "ghost-track-ref.py id");
            var again = GhostTrack.FromMessages(Lines(), 2);
            CollectionAssert.AreEqual(b, again.ToBytes(), "replayable byte-exact");
        }

        [Test]
        public void RoundTripAndTamper()
        {
            var g = GhostTrack.FromMessages(Lines(), 2);
            var b = g.ToBytes();
            CollectionAssert.AreEqual(b, GhostTrack.FromBytes(b).ToBytes());
            Assert.IsNull(GhostTrack.FromBytes(b.Take(b.Length - 1).ToArray()), "exact length");
            var bad = (byte[])b.Clone();
            bad[4] = 9;
            Assert.IsNull(GhostTrack.FromBytes(bad), "version");
            var dir = Path.Combine(Path.GetTempPath(), "fra-ghost-" + System.Guid.NewGuid().ToString("N"));
            try
            {
                var id = g.Save(dir);
                Assert.IsNotNull(GhostTrack.Load(dir, id));
                var p = GhostTrack.PathFor(dir, id);
                var t = File.ReadAllBytes(p);
                t[100] ^= 1;
                File.WriteAllBytes(p, t);
                Assert.IsNull(GhostTrack.Load(dir, id), "bytes no longer hash to the id");
                Assert.IsNull(GhostTrack.PathFor(dir, "../../etc"), "ids are 32 hex only");
            }
            finally
            {
                if (Directory.Exists(dir))
                    Directory.Delete(dir, true);
            }
        }

        [Test]
        public void GhostReplaysOnTheWatchModel()
        {
            var g = GhostTrack.FromMessages(Lines(), 2);
            var m = new FallRush.Mobile.Watch.ArenaWatchModel { NoCatchUp = true };
            foreach (var f in g.AsFrames())
                m.Apply(f);
            Assert.AreEqual(4172, m.FrameCount);
            m.Advance(10);
            Assert.AreEqual(2 + 300, m.Playhead, 1e-9, "every tick, no jump (10 s = 300 ticks)");
            Assert.AreEqual(g.At(302).X / 1000f, m.Sample(new List<FallRush.Mobile.Watch.ArenaPlayer>()).P[0].X, 1e-3f);
        }

        [Test]
        public void LidUnderAndCues()
        {
            // grid at (−5000, −5000), 3 × 3 lids of 3000 mm with 500 mm gaps
            Assert.AreEqual(0, LidHaptics.LidUnder(-5000, -5000, -5000, -5000, 3, 3000, 500));
            Assert.AreEqual(4, LidHaptics.LidUnder(-1000, -1000, -5000, -5000, 3, 3000, 500), "row 1, col 1");
            Assert.AreEqual(-1, LidHaptics.LidUnder(-1800, -5000, -5000, -5000, 3, 3000, 500), "in the gap");
            Assert.AreEqual(-1, LidHaptics.LidUnder(6000, 0, -5000, -5000, 3, 3000, 500), "outside");
            Assert.AreEqual(LidHaptics.Cue.Lit, LidHaptics.Decide(1, 0, 30));
            Assert.AreEqual(LidHaptics.Cue.None, LidHaptics.Decide(1, 5, 30));
            Assert.AreEqual(LidHaptics.Cue.AboutToOpen, LidHaptics.Decide(1, 21, 30), "0.3 s before it opens");
            Assert.AreEqual(LidHaptics.Cue.None, LidHaptics.Decide(2, 0, 30), "already open");
        }

        [Test]
        public void LinksAreStrict()
        {
            Assert.AreEqual("fallrusharena://duel/c58a9011b3d87228e06b5ad7fe14950f", DuelScreen.Link("c58a9011b3d87228e06b5ad7fe14950f"));
            Assert.IsNull(DuelScreen.Link("C58A"), "32 lowercase hex only");
            Assert.IsTrue(GhostTrack.IsId("c58a9011b3d87228e06b5ad7fe14950f"));
            Assert.IsFalse(GhostTrack.IsId("c58a9011b3d87228e06b5ad7fe14950g"));
            // the activity's sanitizer accepts this shape (MobileDeepLinks.Parse mirrors FallRushActivity)
            Assert.AreEqual(FallRush.Mobile.MobileDeepLinks.Kind.Duel, FallRush.Mobile.MobileDeepLinks.Parse("fallrusharena://duel/c58a9011b3d87228e06b5ad7fe14950f").Kind);
        }

        [Test]
        public void DuelCopyIsPracticeOnly()
        {
            // FIN-03 fallback (judge wording): no settled Duel is claimed anywhere the player reads
            Assert.AreEqual("Practice Duel: ghost replay, no settlement", DuelScreen.PracticeLabel);
            StringAssert.Contains("no settlement", DuelScreen.ShareText("c58a9011b3d87228e06b5ad7fe14950f"));
            StringAssert.StartsWith("Beat my ghost — a replay of a recorded run", DuelScreen.ShareText("c58a9011b3d87228e06b5ad7fe14950f"));
            StringAssert.StartsWith(DuelScreen.PracticeLabel, DuelScreen.Open("00000000000000000000000000000000"));
        }
    }
}
