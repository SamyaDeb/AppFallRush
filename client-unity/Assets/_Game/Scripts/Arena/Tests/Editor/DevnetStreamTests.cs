using System;
using System.Collections.Generic;
using System.Runtime.ExceptionServices;
using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    /// <summary>
    /// D3: real Solana devnet streams from app.fallrush.fun (frames v1.1: radio, chaos, market_book, market, crown),
    /// recorded 28 Nov (rec-v11/devnet-*.jsonl.gz; not in rec/, whose v1.0 contract test does not list v1.1 types): a whole League joined at beat 32 and played to the settle, and a join of an
    /// already ended match (the Final, champion, settle). The spectator's WebGL player has exception support None, where
    /// ANY throw halts the page, even one a try/catch handles. So the core must play these streams without a single thrown
    /// exception (first-chance), not merely without an uncaught one.
    /// </summary>
    public class DevnetStreamTests
    {
        /// <summary>tools/arena-frames/rec-v11/&lt;name&gt; (unpacked by unpack.mjs), or Assert.Ignore.</summary>
        private static string Rec(string name)
        {
            var r = T.RepoRoot();
            var p = r == null ? null : System.IO.Path.Combine(r, "tools", "arena-frames", "rec-v11", name);
            if (p == null || !System.IO.File.Exists(p))
                Assert.Ignore("recording not found: rec-v11/" + name + " (node tools/arena-frames/unpack.mjs)");
            return System.IO.File.ReadAllText(p);
        }

        private static List<string> PlayCountingThrows(string rec, out ArenaSession s)
        {
            var thrown = new List<string>();
            EventHandler<FirstChanceExceptionEventArgs> h = (_, e) => { if (thrown.Count < 5) thrown.Add(e.Exception.GetType().Name + ": " + e.Exception.Message); };
            AppDomain.CurrentDomain.FirstChanceException += h;
            try
            {
                s = RecordingRun.Run(Rec(rec), 8, 33.3, out _);
            }
            finally
            {
                AppDomain.CurrentDomain.FirstChanceException -= h;
            }

            return thrown;
        }

        [Test]
        public void DevnetLeague_LiveJoin_PlaysToTheEnd_WithNoThrow()
        {
            var thrown = PlayCountingThrows("devnet-league-live.jsonl", out var s);
            Assert.IsEmpty(thrown, string.Join("\n", thrown));
            Assert.IsTrue(s.State.ChampionAnnounced, "champion");
            Assert.AreEqual(MapKeys.CrumbleShelf, s.State.MapKey, "ends on the Final");
        }

        [Test]
        public void DevnetEndedMatch_Join_ShowsTheChampion_WithNoThrow()
        {
            var thrown = PlayCountingThrows("devnet-ended-final.jsonl", out var s);
            Assert.IsEmpty(thrown, string.Join("\n", thrown));
            Assert.IsTrue(s.State.ChampionAnnounced, "champion");
            Assert.Greater(s.Buffer.EndSeq, 0, "frames buffered");
        }
    }
}
