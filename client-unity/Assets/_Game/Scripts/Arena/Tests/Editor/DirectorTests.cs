using System;
using System.Collections.Generic;
using System.Linq;
using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    public class DirectorTests
    {
        /// <summary>Slots 0..3 (0 BYTE, 1–2 HOUSE, 3 BOT), standing 5 m apart in x; slot s at z = zOf(s, tick).</summary>
        private static string Frame(int beat, int tick, Func<int, int, int> zOf = null, Func<int, int, int> xOf = null, bool pending = false, Func<int, int> stateOf = null) =>
            T.Frame(beat, tick, string.Join(",", Enumerable.Range(0, 4).Select(s =>
                T.Row(s, xOf != null ? xOf(s, tick) : s * 5000, 35, zOf != null ? zOf(s, tick) : s * 1000, 0, s == 3 ? 129 : 1, stateOf != null ? stateOf(s) : (s == 3 ? 1 : 33)))), pending);

        private static Harness Race(int beats = 1, Func<int, int, int> zOf = null, Func<int, int, int> xOf = null)
        {
            var h = new Harness();
            h.Feed(T.Snapshot(beat: 0, seats: 4));
            for (var b = 0; b < beats; b++)
                h.Burst(b, b * 120, 120, t => Frame(t / 120, t, zOf, xOf));
            return h;
        }

        private static List<string> Cuts(Harness h) => h.S.Director.Cuts.Select(c => c.Kind + " " + c.TargetSlot + (c.SecondarySlot >= 0 ? "/" + c.SecondarySlot : "")).ToList();

        [Test]
        public void Leader_IsFurthestNorthInARace_SkippingBotsNotAndFallen()
        {
            var h = Race(zOf: (s, t) => s == 2 ? 50000 : s * 1000);
            h.Run(1000);
            Assert.AreEqual(ShotKind.Leader, h.S.Shot.Kind);
            Assert.AreEqual(2, h.S.Shot.TargetSlot);
            // a leader who falls far below the start is skipped
            var h2 = new Harness();
            h2.Feed(T.Snapshot(beat: 0, seats: 4));
            h2.Burst(0, 0, 120, t => T.Frame(0, t, T.Row(0, 0, 35, 0) + "," + T.Row(1, 9000, 35, 9000) + "," + T.Row(2, 0, t < 10 ? 35 : -12000, 90000)));
            h2.Run(2600); // the first shot (slot 2, before its fall) holds for 2 s
            Assert.AreEqual(1, h2.S.Shot.TargetSlot, "slot 2 is 12 m below the round's lowest start");
        }

        [Test]
        public void Priorities_FocusThenKnockoutThenQualifyThenDuelThenLeader()
        {
            // a duel (slots 0 and 1 1 m apart) and a leader (slot 2); then a qualify, a knockout and a caster focus arrive
            var h = new Harness();
            h.Feed(T.Snapshot(beat: 0, seats: 4));
            h.Burst(0, 0, 300, t => Frame(0, t, (s, _) => s == 2 ? 30000 : 0, (s, _) => s == 0 ? 0 : s == 1 ? 1000 : s * 9000));
            h.Run(1000);
            Assert.AreEqual("Duel 0/1", Cuts(h).Last());
            h.Feed(T.Event("qualify", 120, 2)); // arrived late in this test; its frame (tick 120) is ≈ 3 s ahead of playback
            h.Run(500);
            Assert.AreEqual(ShotKind.Duel, h.S.Shot.Kind, "3 s ahead: outside the 2.5 s lookahead");
            h.Run(1000);
            Assert.AreEqual("Qualify 2", Cuts(h).Last());
            h.Feed(T.Event("eliminate", 130, 1)); // ≈ 2.1 s ahead
            h.Run(100);
            Assert.AreEqual("Knockout 1", Cuts(h).Last(), "a knockout outranks a qualify (and may break the 2 s gap once)");
            h.Feed("{\"action\":\"focus\",\"focus\":0,\"t\":\"caster\"}");
            h.Run(2100);
            Assert.AreEqual("Focus 0", Cuts(h).Last(), "the caster's focus outranks everything live");
        }

        [Test]
        public void Cuts_AreAtLeastTwoSecondsApart_ExceptOneKnockout()
        {
            // the leader changes every 15 ticks (0.5 s): the director may only follow every 2 s
            var h = new Harness();
            h.Feed(T.Snapshot(beat: 0, seats: 4));
            h.Burst(0, 0, 400, t => Frame(0, t, (s, tt) => s == (tt / 15) % 3 ? 90000 : s * 1000));
            h.Run(12000);
            var cuts = h.S.Director.Cuts;
            Assert.Greater(cuts.Count, 3);
            for (var i = 1; i < cuts.Count; i++)
                Assert.GreaterOrEqual(cuts[i].StartMs - cuts[i - 1].StartMs, 2000 - 1e-6, "cut " + i);
        }

        [Test]
        public void Knockout_BreaksTheGapOnlyOnce()
        {
            var h = new Harness();
            h.Feed(T.Snapshot(beat: 0, seats: 4));
            h.Feed(T.Event("fall", 90, 1));
            h.Burst(0, 0, 200, t => Frame(0, t, (s, _) => s * 3000));
            h.Run(334);
            Assert.AreEqual("Leader 2", Cuts(h).Last(), "the fall is 3 s ahead: outside the lookahead");
            h.Run(600);
            Assert.AreEqual("Knockout 1", Cuts(h).Last(), "the knockout broke the 2 s gap");
            var c = h.S.Director.Cuts;
            Assert.Less(c[1].StartMs - c[0].StartMs, 2000);
            // a second knockout (arriving late, earlier tick) may not break the gap again
            h.Feed(T.Event("fall", 80, 2));
            h.Run(500);
            Assert.AreEqual("Knockout 1", Cuts(h).Last());
            h.Run(1500);
            Assert.AreEqual("Knockout 2", Cuts(h).Last());
            Assert.GreaterOrEqual(c[2].StartMs - c[1].StartMs, 2000 - 1e-6);
        }

        [Test]
        public void Final_OpensWide_ThenClosesUpOnAKnockout()
        {
            var h = new Harness();
            h.Feed(T.Snapshot(beat: 1, mode: "final", mapKey: 3, round: 4, seats: 4));
            h.Feed(T.Event("eliminate", 330, 2));
            h.Burst(1, 0, 400, t => Frame(1, t, (s, _) => s * 3000));
            h.Run(5000);
            Assert.AreEqual(ShotKind.Wide, h.S.Shot.Kind);
            Assert.AreEqual("final opening", h.S.Shot.Reason);
            h.Run(4000);
            Assert.AreEqual("Knockout 2", Cuts(h).Last());
            h.Run(5000);
            Assert.AreEqual(ShotKind.Wide, h.S.Shot.Kind, "back to the shelf (no leader metric in the Final)");
        }

        [Test]
        public void Duel_TieBreak_NextEventDramaThenLowerSlot_NoBots()
        {
            // pairs (0,1) and (1,2) and (2,3-bot) all within 1.5 m
            var h = new Harness();
            h.Feed(T.Snapshot(beat: 0, seats: 4));
            h.Feed(T.Event("eliminate", 290, 2));
            h.Burst(0, 0, 300, t => Frame(0, t, (s, _) => 0, (s, _) => s * 1000));
            h.Run(1000);
            Assert.AreEqual("Duel 1/2", Cuts(h).Last(), "slot 2's next event is an eliminate: (1,2) beats (0,1); the bot pair never counts");
            var h2 = new Harness();
            h2.Feed(T.Snapshot(beat: 0, seats: 4));
            h2.Burst(0, 0, 300, t => Frame(0, t, (s, _) => 0, (s, _) => s * 1000));
            h2.Run(1000);
            Assert.AreEqual("Duel 0/1", Cuts(h2).Last(), "no events: the lower slot");
        }

        [Test]
        public void DecisionWindow_CallHighlight_ThenAuto_ThenOrbit()
        {
            var h = new Harness();
            h.Feed(T.Snapshot(beat: 0, seats: 4));
            h.Feed(T.Event("fall", 20, 1)); // h1
            h.Feed(T.Event("eliminate", 60, 2)); // h2
            h.Feed(T.Event("star", 80, 3)); // a BOT: never a highlight
            h.Burst(0, 0, 120, t => Frame(0, t, (s, _) => s * 3000));
            Assert.AreEqual(new[] { "h1", "h2" }, h.S.State.Highlights.Select(x => x.Id).ToArray());
            h.Run(4500); // played and holding
            h.Feed(T.Beat(1, 20));
            h.Run(2100);
            var s = h.S.Shot;
            Assert.AreEqual(ShotKind.Replay, s.Kind, s.ToString());
            Assert.AreEqual(2, s.TargetSlot, "the eliminate (0.9) outranks the fall (0.6)");
            Assert.AreEqual(0, s.ReplayFrom);
            Assert.AreEqual(105, s.ReplayTo);
            Assert.IsTrue(h.S.Playback.InReplay);
            Assert.AreEqual(0.5, h.S.Playback.ReplayRate);
            h.Run(8000); // 3.5 s of content at 0.5× = 7 s
            Assert.AreEqual(ShotKind.Orbit, h.S.Shot.Kind, "replayed once; then the orbit");
            // next window: the caster calls h1
            h.Burst(1, 120, 60, t => Frame(1, t, (s2, _) => s2 * 3000));
            h.Run(2500);
            h.Feed(T.Beat(2, 20));
            h.Feed("{\"action\":\"call_highlight\",\"highlight\":\"h1\",\"t\":\"caster\"}");
            h.Run(2100);
            Assert.AreEqual(ShotKind.Replay, h.S.Shot.Kind);
            Assert.AreEqual(1, h.S.Shot.TargetSlot, "the caster's call wins");
            StringAssert.Contains("h1", h.S.Shot.Reason);
        }

        [Test]
        public void Shot_IsUnverified_WhilePendingFramesShow_AndResetsOnANewEpoch()
        {
            var h = new Harness();
            h.Feed(T.Snapshot(beat: 0, seats: 4));
            for (var t = 0; t < 60; t++)
                h.Feed(Frame(0, t, pending: true));
            h.Run(1000);
            Assert.IsTrue(h.S.Shot.Unverified);
            Assert.AreEqual("Leader 2", Cuts(h).Last());
            h.Feed(T.Reload(0, 40));
            for (var t = 41; t < 100; t++)
                h.Feed(Frame(1, t, (s, _) => s == 1 ? 90000 : s * 1000)); // the chain's World: slot 1 leads
            h.Run(1000);
            Assert.IsFalse(h.S.Shot.Unverified);
            var c = h.S.Director.Cuts;
            Assert.AreEqual("Leader 1", Cuts(h).Last());
            Assert.Less(c[c.Count - 1].StartMs - c[c.Count - 2].StartMs, 2000, "the new epoch reset the director: an immediate cut");
        }

        // ------------------------------------------------------------------ recorded fixtures: exact shot lists

        private static List<string> Golden(string rec, out ArenaSession s, Func<string, string> transform = null)
        {
            s = RecordingRun.Run(T.Recording(rec), 1.0, 1000.0 / 30.0, out var cuts, transform);
            Console.WriteLine(rec + ": " + cuts.Count + " cuts\n  \"" + string.Join("\",\n  \"", cuts) + "\"");
            return cuts;
        }

        [Test]
        public void Golden_FinalSeed2()
        {
            var cuts = Golden("final-seed2.jsonl", out var s);
            CollectionAssert.AreEqual(Expected.FinalSeed2, cuts);
        }

        [Test]
        public void Golden_LeagueRound1()
        {
            // the league recording up to round 2's round_start (Capsule Run: leaders, duels, qualifies, the round-end
            // eliminations)
            string Cut(string text)
            {
                var i = text.IndexOf("\"kind\":\"round_start\",\"map_key\":1", StringComparison.Ordinal);
                return i < 0 ? text : text.Substring(0, text.LastIndexOf('\n', i) + 1);
            }

            var cuts = Golden("league-seed1.jsonl", out _, Cut);
            CollectionAssert.AreEqual(Expected.LeagueRound1, cuts);
        }

        /// <summary>Round 1 up to round 2, with a P0 reload injected in the middle of beat 17's burst (its later frames
        /// were already sent: they must be dropped; beat 17's verify is replaced by the reload).</summary>
        private static string LeagueRound1WithReload(string text)
        {
            var lines = new List<string>(text.Substring(0, text.IndexOf("\"kind\":\"round_start\",\"map_key\":1", StringComparison.Ordinal)).Split('\n'));
            lines.RemoveAt(lines.Count - 1);
            int seen = 0, insertAt = -1, tick = -1;
            for (var i = 0; i < lines.Count; i++)
            {
                if (!lines[i].Contains("\"beat\":17,") || !lines[i].Contains("\"t\":\"frame\""))
                    continue;
                if (++seen == 60)
                {
                    insertAt = i + 1;
                    var k = lines[i].IndexOf("\"tick\":", StringComparison.Ordinal) + 7;
                    tick = int.Parse(lines[i].Substring(k, lines[i].IndexOf('}', k) - k));
                }
            }

            var at = lines[insertAt].Substring(6, lines[insertAt].IndexOf(',') - 6);
            var vi = lines.FindIndex(l => l.Contains("\"t\":\"verify\"") && l.Contains("\"beat\":17,"));
            var reload = "{\"at\":" + at + ",\"m\":{\"beat\":17,\"hash\":\"synthetic\",\"t\":\"reload\",\"tick\":" + tick + ",\"world_bytes\":\"AA==\"}}";
            lines[vi] = reload; // the reload replaces beat 17's verify, after the whole burst (as the gateway sends it)
            return string.Join("\n", lines) + "\n";
        }

        [Test]
        public void Golden_LeagueRound1_ReloadMidBurst()
        {
            var cuts = Golden("league-seed1.jsonl", out var s, LeagueRound1WithReload);
            Assert.Greater(s.ReloadDrops, 0, "beat 17's frames after the reload tick were dropped");
            Assert.AreEqual(1, s.State.Timeline.Count(e => e.Kind == EventKind.RoundStart));
            CollectionAssert.AreEqual(Expected.LeagueRound1Reload, cuts);
        }

        [Test]
        public void Golden_SyntheticReloadMidBurst()
        {
            var cuts = Golden("synthetic-reload-pending.jsonl", out var s);
            Assert.Greater(s.ReloadDrops, 0);
            CollectionAssert.AreEqual(Expected.SyntheticReload, cuts);
        }

        private static class Expected
        {
            public static readonly string[] FinalSeed2 =
            {
                "0.0 Wide -1", "14.8 Orbit -1", "21.0 Wide -1", "23.3 Orbit -1", "29.5 Wide -1", "31.8 Orbit -1", "38.0 Wide -1",
                "40.4 Orbit -1", "46.6 Wide -1", "48.9 Orbit -1", "55.4 Wide -1", "57.4 Orbit -1", "63.6 Wide -1", "65.9 Orbit -1",
                "72.5 Wide -1", "74.5 Orbit -1", "80.6 Wide -1", "82.9 Orbit -1", "89.2 Wide -1", "91.5 Orbit -1", "97.7 Wide -1",
                "100.0 Orbit -1", "106.2 Wide -1", "108.5 Orbit -1", "114.7 Wide -1", "117.0 Orbit -1", "123.3 Wide -1", "125.6 Orbit -1",
                "132.1 Wide -1", "134.1 Orbit -1", "140.3 Wide -1", "142.6 Orbit -1", "149.1 Wide -1", "151.1 Orbit -1", "157.6 Wide -1",
                "159.6 Orbit -1", "165.8 Wide -1", "168.1 Orbit -1", "174.4 Wide -1", "176.7 Orbit -1", "182.9 Wide -1", "185.2 Orbit -1",
                "191.4 Wide -1", "193.7 Orbit -1", "199.9 Wide -1", "202.2 Orbit -1", "208.4 Wide -1", "210.7 Orbit -1", "216.9 Wide -1",
                "219.1 Duel 0/2", "221.1 Orbit -1", "225.5 Duel 0/2", "227.8 Orbit -1", "234.0 Duel 0/2", "236.0 Wide -1",
                "238.0 Orbit -1", "242.5 Wide -1", "244.8 Orbit -1", "251.1 Wide -1", "253.4 Orbit -1", "259.6 Wide -1", "261.9 Orbit -1",
                "268.1 Wide -1", "270.4 Orbit -1", "276.6 Wide -1", "278.9 Orbit -1", "285.1 Wide -1", "287.4 Orbit -1", "293.7 Wide -1",
                "295.7 Duel 0/1", "297.7 Orbit -1", "302.2 Duel 0/1", "304.2 Wide -1", "306.2 Orbit -1", "310.7 Wide -1", "313.0 Orbit -1",
                "319.2 Wide -1", "321.6 Orbit -1", "327.8 Wide -1", "330.1 Orbit -1", "336.4 Wide -1", "338.7 Orbit -1", "345.2 Wide -1",
                "347.2 Orbit -1", "353.4 Wide -1", "355.7 Orbit -1", "362.2 Wide -1", "364.3 Orbit -1", "370.4 Wide -1", "372.7 Orbit -1",
                "379.3 Knockout 0", "381.3 Replay 0", "387.8 Wide -1", "389.8 Orbit -1", "396.0 Wide -1", "398.3 Orbit -1",
                "404.5 Wide -1", "406.8 Orbit -1", "413.0 Wide -1", "415.3 Orbit -1", "421.8 Wide -1", "423.9 Orbit -1", "430.3 Wide -1",
                "432.3 Orbit -1", "438.5 Wide -1", "440.8 Orbit -1", "447.3 Wide -1", "449.4 Orbit -1", "455.5 Wide -1", "457.8 Orbit -1",
                "464.4 Wide -1", "466.4 Orbit -1", "472.6 Wide -1", "474.9 Orbit -1", "481.0 Wide -1", "483.3 Orbit -1", "489.6 Wide -1",
                "491.9 Orbit -1", "498.1 Wide -1", "500.4 Orbit -1", "506.6 Wide -1", "508.9 Orbit -1", "515.1 Wide -1",
                "515.2 Knockout 0", "518.0 Wide -1", "531.8 Podium 2",
            };
            public static readonly string[] SyntheticReload =
            {
                "0.0 Wide -1", "14.8 Orbit -1", "21.0 Wide -1", "23.3 Orbit -1", "29.5 Wide -1", "31.8 Orbit -1", "38.0 Wide -1",
                "40.4 Orbit -1", "46.6 Wide -1", "48.9 Orbit -1", "55.4 Wide -1", "57.4 Orbit -1", "63.6 Wide -1", "65.9 Orbit -1",
                "72.5 Wide -1", "74.5 Orbit -1", "80.6 Wide -1", "82.9 Orbit -1", "89.2 Wide -1", "91.5 Orbit -1", "97.7 Wide -1",
                "100.0 Orbit -1", "106.2 Wide -1", "108.5 Orbit -1", "114.7 Wide -1", "117.0 Orbit -1", "123.3 Wide -1", "125.6 Orbit -1",
                "132.1 Wide -1", "134.1 Orbit -1", "140.3 Wide -1", "142.6 Orbit -1", "149.1 Wide -1", "151.1 Orbit -1", "157.6 Wide -1",
                "159.6 Orbit -1", "165.8 Wide -1", "168.1 Orbit -1", "174.4 Wide -1", "176.7 Orbit -1", "182.9 Wide -1", "185.2 Orbit -1",
                "191.4 Wide -1", "193.7 Orbit -1", "199.9 Wide -1", "202.2 Orbit -1", "208.4 Wide -1", "210.7 Orbit -1", "216.9 Wide -1",
                "219.1 Duel 0/2", "221.1 Orbit -1", "225.5 Duel 0/2", "227.8 Orbit -1", "234.0 Duel 0/2", "236.0 Wide -1",
                "238.0 Orbit -1", "242.5 Wide -1", "244.8 Orbit -1", "251.1 Wide -1", "253.4 Orbit -1", "259.6 Wide -1", "261.9 Orbit -1",
                "268.1 Wide -1", "270.4 Orbit -1", "276.6 Wide -1", "278.9 Orbit -1", "285.1 Wide -1", "287.4 Orbit -1", "293.7 Wide -1",
                "295.7 Duel 0/1", "297.7 Orbit -1", "302.2 Duel 0/1", "304.2 Wide -1", "306.2 Orbit -1", "310.7 Wide -1", "313.0 Orbit -1",
                "319.2 Wide -1", "321.6 Orbit -1", "327.8 Wide -1", "330.1 Orbit -1", "336.4 Wide -1", "338.7 Orbit -1", "345.2 Wide -1",
                "347.2 Orbit -1", "353.4 Wide -1", "355.7 Orbit -1", "362.2 Wide -1", "364.3 Orbit -1", "370.4 Wide -1", "372.7 Orbit -1",
                "379.3 Knockout 0", "381.3 Replay 0", "387.8 Wide -1", "389.8 Orbit -1", "396.0 Wide -1", "398.3 Orbit -1",
                "404.5 Wide -1", "406.8 Orbit -1", "413.0 Wide -1", "415.3 Orbit -1", "421.8 Wide -1", "423.9 Orbit -1", "430.3 Wide -1",
                "432.3 Orbit -1", "438.5 Wide -1", "440.8 Orbit -1", "447.3 Wide -1", "449.4 Orbit -1", "455.5 Wide -1", "457.8 Orbit -1",
                "464.4 Wide -1", "466.4 Orbit -1", "472.6 Wide -1", "474.9 Orbit -1", "481.0 Wide -1", "483.3 Orbit -1", "489.6 Wide -1",
                "491.9 Orbit -1", "498.1 Wide -1", "500.4 Orbit -1", "506.6 Wide -1", "508.9 Orbit -1", "515.1 Wide -1",
                "515.2 Knockout 0", "518.0 Wide -1", "531.8 Podium 2",
            };
            public static readonly string[] LeagueRound1Reload =
            {
                "0.0 Wide -1", "6.3 Leader 8", "8.3 Orbit 8", "10.3 Leader 8", "12.3 Orbit 9", "16.6 Leader 9", "18.6 Duel 0/3",
                "20.6 Duel 0/1", "22.7 Orbit 5", "25.1 Duel 0/1", "27.2 Duel 0/7", "29.2 Duel 5/11", "31.2 Orbit 5", "33.8 Duel 5/11",
                "35.8 Duel 2/7", "37.8 Duel 3/6", "39.8 Orbit 5", "42.4 Duel 3/6", "44.4 Orbit 5", "50.9 Duel 3/6", "52.9 Orbit 5",
                "59.5 Duel 0/3", "61.5 Orbit 5", "68.0 Duel 3/9", "70.1 Orbit 5", "76.6 Duel 3/9", "78.6 Orbit 5", "85.1 Duel 4/6",
                "87.1 Orbit 5", "93.6 Duel 4/6", "95.6 Orbit 5", "102.1 Duel 0/9", "104.2 Orbit 11", "110.7 Duel 0/9", "112.7 Duel 2/7",
                "114.7 Duel 2/4", "116.8 Orbit 11", "119.3 Duel 2/4", "121.3 Duel 2/7", "123.3 Orbit 11", "127.8 Duel 2/7",
                "128.2 Duel 6/10", "131.3 Leader 11", "133.3 Orbit 11", "136.4 Leader 11", "138.4 Orbit 11", "144.9 Leader 11",
                "146.9 Orbit 11", "153.7 Leader 11", "155.7 Orbit 11", "162.0 Leader 11", "164.0 Orbit 11", "170.5 Leader 11",
                "172.5 Orbit 11", "179.0 Leader 11", "181.0 Orbit 11", "187.6 Leader 11", "189.6 Orbit 11", "196.2 Leader 11",
                "198.2 Orbit 11", "204.7 Leader 11", "206.7 Orbit 11", "213.2 Duel 0/1", "215.2 Leader 11", "217.2 Orbit 11",
                "221.8 Leader 11", "223.8 Orbit 11", "230.3 Leader 11", "232.3 Orbit 11", "238.9 Duel 0/1", "240.9 Orbit 11",
                "247.4 Leader 11", "249.4 Orbit 11", "256.0 Leader 11", "258.0 Orbit 11", "264.5 Duel 5/11", "266.5 Orbit 11",
                "273.1 Duel 5/11", "275.2 Orbit 11", "281.6 Duel 3/8", "283.7 Orbit 11", "290.1 Duel 3/8", "292.2 Orbit 11",
                "298.7 Duel 3/8", "300.7 Orbit 11", "307.2 Duel 3/8", "309.2 Orbit 11", "315.7 Duel 3/6", "317.7 Orbit 11",
                "324.2 Duel 3/6", "326.3 Orbit 11", "332.7 Duel 3/6", "334.8 Orbit 5", "341.2 Duel 3/6", "343.3 Orbit 5", "350.1 Duel 3/6",
                "352.1 Orbit 5", "358.3 Duel 3/6", "360.3 Orbit 5", "366.8 Duel 3/6", "368.8 Leader 5", "370.9 Orbit 5", "375.4 Leader 5",
                "377.4 Orbit 5", "383.9 Leader 5", "386.2 Orbit 5", "392.8 Qualify 5", "394.9 Replay 5", "398.9 Orbit 11",
                "401.3 Qualify 5", "403.3 Replay 11", "407.4 Orbit 1", "409.5 Qualify 5", "411.5 Orbit 1", "418.0 Qualify 11",
                "420.1 Replay 1", "424.1 Orbit 0", "426.9 Replay 0", "430.9 Orbit 3", "435.1 Qualify 1", "437.1 Qualify 6",
                "439.1 Replay 6", "443.2 Orbit 3", "452.1 Leader 3", "454.1 Replay 3", "458.2 Orbit 8", "460.9 Qualify 3", "463.0 Orbit 8",
                "469.4 Leader 8", "471.4 Orbit 8", "477.6 Leader 8", "479.6 Qualify 8", "481.7 Replay 8", "485.7 Orbit 9",
                "494.6 Leader 9", "496.7 Duel 2/10", "499.0 Orbit 9", "503.5 Duel 2/10", "505.5 Orbit 9", "511.7 Duel 2/10",
                "513.7 Orbit 9", "520.1 Duel 2/10", "522.2 Orbit 9", "528.7 Leader 9", "528.7 Knockout 2", "530.9 Wide -1",
            };
            public static readonly string[] LeagueRound1 =
            {
                "0.0 Wide -1", "6.3 Leader 8", "8.3 Orbit 8", "10.3 Leader 8", "12.3 Orbit 9", "16.6 Leader 9", "18.6 Duel 0/3",
                "20.6 Duel 0/1", "22.7 Orbit 5", "25.1 Duel 0/1", "27.2 Duel 0/7", "29.2 Duel 5/11", "31.2 Orbit 5", "33.8 Duel 5/11",
                "35.8 Duel 2/7", "37.8 Duel 3/6", "39.8 Orbit 5", "42.4 Duel 3/6", "44.4 Orbit 5", "50.9 Duel 3/6", "52.9 Orbit 5",
                "59.5 Duel 0/3", "61.5 Orbit 5", "68.0 Duel 3/9", "70.1 Orbit 5", "76.6 Duel 3/9", "78.6 Orbit 5", "85.1 Duel 4/6",
                "87.1 Orbit 5", "93.6 Duel 4/6", "95.6 Orbit 5", "102.1 Duel 0/9", "104.2 Orbit 11", "110.7 Duel 0/9", "112.7 Duel 2/7",
                "114.7 Duel 2/4", "116.8 Orbit 11", "119.3 Duel 2/4", "121.3 Duel 2/7", "123.3 Duel 1/9", "125.4 Orbit 11",
                "127.8 Duel 6/10", "131.3 Leader 11", "133.3 Orbit 11", "136.4 Leader 11", "138.4 Orbit 11", "144.9 Leader 11",
                "146.9 Orbit 11", "153.7 Leader 11", "155.7 Orbit 11", "162.0 Leader 11", "164.0 Orbit 11", "170.5 Leader 11",
                "172.5 Orbit 11", "179.0 Leader 11", "181.0 Orbit 11", "187.6 Leader 11", "189.6 Orbit 11", "196.2 Leader 11",
                "198.2 Orbit 11", "204.7 Leader 11", "206.7 Orbit 11", "213.2 Duel 0/1", "215.2 Leader 11", "217.2 Orbit 11",
                "221.8 Leader 11", "223.8 Orbit 11", "230.3 Leader 11", "232.3 Orbit 11", "238.9 Duel 0/1", "240.9 Orbit 11",
                "247.4 Leader 11", "249.4 Orbit 11", "256.0 Leader 11", "258.0 Orbit 11", "264.5 Duel 5/11", "266.5 Orbit 11",
                "273.1 Duel 5/11", "275.2 Orbit 11", "281.6 Duel 3/8", "283.7 Orbit 11", "290.1 Duel 3/8", "292.2 Orbit 11",
                "298.7 Duel 3/8", "300.7 Orbit 11", "307.2 Duel 3/8", "309.2 Orbit 11", "315.7 Duel 3/6", "317.7 Orbit 11",
                "324.2 Duel 3/6", "326.3 Orbit 11", "332.7 Duel 3/6", "334.8 Orbit 5", "341.2 Duel 3/6", "343.3 Orbit 5", "350.1 Duel 3/6",
                "352.1 Orbit 5", "358.3 Duel 3/6", "360.3 Orbit 5", "366.8 Duel 3/6", "368.8 Leader 5", "370.9 Orbit 5", "375.4 Leader 5",
                "377.4 Orbit 5", "383.9 Leader 5", "386.2 Orbit 5", "392.8 Qualify 5", "394.9 Replay 5", "398.9 Orbit 11",
                "401.3 Qualify 5", "403.3 Replay 11", "407.4 Orbit 1", "409.5 Qualify 5", "411.5 Orbit 1", "418.0 Qualify 11",
                "420.1 Replay 1", "424.1 Orbit 0", "426.9 Replay 0", "430.9 Orbit 3", "435.1 Qualify 1", "437.1 Qualify 6",
                "439.1 Replay 6", "443.2 Orbit 3", "452.1 Leader 3", "454.1 Replay 3", "458.2 Orbit 8", "460.9 Qualify 3", "463.0 Orbit 8",
                "469.4 Leader 8", "471.4 Orbit 8", "477.6 Leader 8", "479.6 Qualify 8", "481.7 Replay 8", "485.7 Orbit 9",
                "494.6 Leader 9", "496.7 Duel 2/10", "499.0 Orbit 9", "503.5 Duel 2/10", "505.5 Orbit 9", "511.7 Duel 2/10",
                "513.7 Orbit 9", "520.1 Duel 2/10", "522.2 Orbit 9", "528.7 Leader 9", "528.7 Knockout 2", "530.9 Wide -1",
            };
        }
    }
}
