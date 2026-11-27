using System.IO;
using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    public class OverlayTests
    {
        /// <summary>Phrases the overlays must never say (they overclaim what the chain does).</summary>
        private static readonly string[] Banned =
        {
            "fully on-chain", "cheat-proof", "trustless", "hidden from everyone", "proof of human", "Private ER", "sealed plans revealed",
        };

        [Test]
        public void Wording_ExactStrings()
        {
            Assert.AreEqual("Beat 9 ✓ on Solana · 5KxA…", ArenaWording.Verified(9, "5KxAbcdef"));
            Assert.AreEqual("Beat 9 ✓ on the mock chain (test) · mock:advan…", ArenaWording.Verified(9, "mock:advance:39"));
            Assert.AreEqual("Beat 9 ✓ checked", ArenaWording.Verified(9, null));
            Assert.AreEqual("Beat 9 · pending chain check", ArenaWording.PendingChainCheck(9));
            Assert.AreEqual("Beat 9 · not verified separately", ArenaWording.NotVerifiedSeparately(9));
            Assert.AreEqual("Beat 9 · corrected from chain", ArenaWording.CorrectedFromChain(9));
            Assert.AreEqual("Beat 9 · 3 intents committed", ArenaWording.Committed(9, 3));
            Assert.AreEqual("Beat 9 · 3 revealed ✓", ArenaWording.Revealed(9, 3));
            Assert.AreEqual("🔒 intents committed before the beat · deciding 4.2 s", ArenaWording.Deciding(4.24));
            Assert.AreEqual("🔒 intents committed before the beat · deciding 0.0 s", ArenaWording.Deciding(-1));
            Assert.AreEqual("Match settled on Solana · 5KxA…", ArenaWording.Settled("5KxAbcdef"));
            Assert.AreEqual("Match settled on the mock chain (test) · mock:settl…", ArenaWording.Settled("mock:settle:1"));
            Assert.AreEqual("Match settled", ArenaWording.Settled(null));
            Assert.AreEqual("Match aborted on chain", ArenaWording.MatchAborted);
            Assert.AreEqual("Agents choose a strategy each beat; the 3D view replays what the server and the chain decided.", ArenaWording.FinePrint);
            Assert.AreEqual("5Kx", ArenaWording.ShortTx("5Kx"), "short ids whole");
        }

        [Test]
        public void Wording_MockRunNeverSaysSolana()
        {
            foreach (var tx in new[] { "mock:advance:1", "mock:settle:2" })
            {
                StringAssert.DoesNotContain("Solana", ArenaWording.Verified(1, tx));
                StringAssert.DoesNotContain("Solana", ArenaWording.Settled(tx));
            }

            StringAssert.DoesNotContain("Solana", ArenaWording.Verified(1, ""));
            StringAssert.DoesNotContain("Solana", ArenaWording.Settled(""));
        }

        [Test]
        public void Wording_HasNoBannedPhrase()
        {
            foreach (var s in ArenaWording.AllSamples())
                foreach (var b in Banned)
                    StringAssert.DoesNotContain(b.ToLowerInvariant(), s.ToLowerInvariant(), s);
            // and the source file itself (any string a later edit adds)
            var root = T.RepoRoot();
            var path = root == null ? null : Path.Combine(root, "client-unity", "Assets", "_Game", "Scripts", "Arena", "Core", "ArenaWording.cs");
            if (path != null && File.Exists(path))
            {
                var src = File.ReadAllText(path).ToLowerInvariant();
                foreach (var b in Banned)
                    StringAssert.DoesNotContain(b.ToLowerInvariant(), src, "ArenaWording.cs contains a banned phrase");
            }
        }

        [Test]
        public void Ticker_ProgressThenPendingThenVerified()
        {
            var h = new Harness();
            h.Feed(T.Snapshot());
            h.Burst(4, 0, 30); // beat 4, verified, no advance tx
            h.Run(2000);
            Assert.AreEqual("Beat 4 ✓ checked", h.S.Overlay.ChainTicker);
            h.Feed(T.Beat(5, 8));
            h.Feed(T.Chain("commit", 5, "mock:commit:1", 0));
            h.Feed(T.Chain("commit", 5, "mock:commit:2", 1));
            h.Run(100);
            Assert.AreEqual("Beat 5 · 2 intents committed", h.S.Overlay.ChainTicker);
            h.Feed(T.Chain("reveal", 5, "mock:reveal:1", 0));
            h.Run(100);
            Assert.AreEqual("Beat 5 · 1 revealed ✓", h.S.Overlay.ChainTicker);
            Assert.AreEqual(TickerStatus.Revealed, h.S.Overlay.ChainStatus, "a reveal is not a verification");
            h.Feed(T.Chain("advance", 5, "4vJ9xyz"));
            h.Burst(5, 30, 30, verify: false);
            h.Run(500);
            Assert.AreEqual("Beat 5 · pending chain check", h.S.Overlay.ChainTicker, "frames playing, no verify yet");
            Assert.AreEqual(TickerStatus.PendingCheck, h.S.Overlay.ChainStatus);
            h.Feed(T.Verify(5, 59));
            h.Run(100);
            Assert.AreEqual("Beat 5 ✓ on Solana · 4vJ9…", h.S.Overlay.ChainTicker);
        }

        [Test]
        public void Ticker_UnverifiedThenCoveredByTheNextBeat_AndCorrected()
        {
            var h = new Harness();
            h.Burst(6, 0, 10, verify: false);
            h.Feed(T.Verify(6, 9, ok: false, unverified: true));
            h.Run(1000);
            Assert.AreEqual("Beat 6 · not verified separately", h.S.Overlay.ChainTicker);
            Assert.AreEqual(TickerStatus.NotVerifiedSeparately, h.S.Overlay.ChainStatus);
            h.Feed(T.Chain("advance", 7, "mock:advance:7"));
            h.Burst(7, 10, 10);
            Assert.AreEqual(BeatVerify.Unverified, h.S.State.Chain(6).Verify, "never upgraded by a later verify");
            h.Run(1000);
            Assert.AreEqual("Beat 7 ✓ on the mock chain (test) · mock:advan…", h.S.Overlay.ChainTicker);
            Assert.AreEqual(TickerStatus.Verified, h.S.Overlay.ChainStatus);
            h.Burst(8, 20, 10, verify: false);
            h.Feed(T.Reload(8, 25));
            h.Run(1000);
            Assert.AreEqual("Beat 8 · corrected from chain", h.S.Overlay.ChainTicker);
            Assert.AreEqual(TickerStatus.Corrected, h.S.Overlay.ChainStatus);
        }

        [Test]
        public void Overlay_AgentsChipOddsRadioChaosEndCard()
        {
            var h = new Harness();
            h.Feed(T.Snapshot(seats: 4));
            h.Burst(2, 0, 10);
            h.Run(800);
            h.Feed(T.Beat(3, 8.0, "{\"slot\":1,\"text\":\"Hmm.\"}"));
            h.Feed("{\"odds\":{\"seat-0\":2.0,\"seat-1\":4.0},\"t\":\"market\"}");
            h.Feed("{\"from\":\"seat-1\",\"t\":\"radio\",\"text\":\"one\"}");
            h.Feed("{\"from\":\"seat-2\",\"t\":\"radio\",\"text\":\"two\"}");
            h.Feed("{\"from\":\"seat-0\",\"t\":\"radio\",\"text\":\"three\"}");
            h.Feed("{\"buyer\":\"Bolt\",\"name\":\"Lid Frenzy\",\"t\":\"chaos\"}");
            h.S.Overlay.SetIntentLabel(1, "hunting Seat 0");
            h.Run(1200);
            var o = h.S.Overlay;
            Assert.AreEqual("🔒 intents committed before the beat · deciding 6.8 s", o.DecidingChip);
            Assert.AreEqual("Seat 0", o.Agents[0].Name);
            Assert.AreEqual("BYTE", o.Agents[0].Badge);
            Assert.AreEqual("HOUSE", o.Agents[1].Badge);
            Assert.AreEqual("BOT", o.Agents[3].Badge);
            Assert.AreEqual(2, o.Agents[2].ColorIndex);
            Assert.IsTrue(o.Agents[0].Deciding);
            Assert.IsFalse(o.Agents[3].Deciding, "bots do not decide");
            Assert.AreEqual("hunting Seat 0", o.Agents[1].IntentLabel);
            Assert.IsNull(o.Agents[2].IntentLabel, "hook: not in the stream");
            Assert.AreEqual(1, o.Thoughts.Length);
            Assert.AreEqual(2, o.OddsBar.Length);
            Assert.AreEqual("Seat 0", o.OddsBar[0].Name);
            Assert.AreEqual(2.0 / 3.0, o.OddsBar[0].Share, 1e-9);
            Assert.AreEqual("2.0×", o.OddsBar[0].Label);
            Assert.AreEqual(2, o.Radio.Count, "≤ 2 bubbles");
            Assert.AreEqual("three", o.Radio[1].Text);
            Assert.AreEqual("Seat 0", o.Radio[1].Name);
            Assert.AreEqual("Bolt dropped Lid Frenzy!", o.ChaosBanner);
            Assert.AreEqual("Round 1 · Capsule Run (Race)", o.RoundCard);
            Assert.AreEqual("Beat 2", o.BeatCounter);
            Assert.IsFalse(o.ShowEndCard);
            h.Run(8000);
            Assert.IsNull(o.DecidingChip, "window over");
            Assert.IsNull(o.ChaosBanner);
            h.Feed(T.Chain("settle", -1, "mock:settle:1"));
            h.Feed(T.Event("champion", 9, 2));
            h.Run(500);
            Assert.IsTrue(o.ShowEndCard);
            Assert.AreEqual("Seat 2 is the champion", o.EndChampion);
            Assert.AreEqual("Match settled on the mock chain (test) · mock:settl…", o.EndChain);
            Assert.AreEqual("Match settled on the mock chain (test) · mock:settl…", o.ChainTicker);
        }

        [Test]
        public void Overlay_Abort()
        {
            var h = new Harness();
            h.Burst(2, 0, 10);
            h.Feed(T.Chain("abort", -1, "mock:abort:1"));
            h.Run(500);
            Assert.AreEqual("Match aborted on chain", h.S.Overlay.ChainTicker);
            Assert.IsTrue(h.S.Overlay.ShowEndCard);
            Assert.AreEqual("Match aborted on chain", h.S.Overlay.EndChain);
        }
    }
}
