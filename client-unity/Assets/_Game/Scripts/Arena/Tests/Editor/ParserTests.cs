using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    public class ParserTests
    {
        private readonly ArenaParser _p = new ArenaParser();
        private FrameRec _f;

        private ArenaMessage Parse(string json, ArenaMessageType expect)
        {
            var t = _p.Parse(json, ref _f, out var m);
            Assert.AreEqual(expect, t, json);
            return m;
        }

        [Test]
        public void Frame_IntoPooledRecord_AnyKeyOrder()
        {
            // "t" first here, last in the gateway's output: both must work
            Parse("{\"t\":\"frame\",\"tick\":4322,\"beat\":9,\"pending\":true,\"p\":[[0,5949,35,-783,187,129,33],[3,-1,2,3,255,8,2]],\"lids\":\"EiNA\"}", ArenaMessageType.Frame);
            Assert.AreEqual(4322, _f.Tick);
            Assert.AreEqual(9, _f.Beat);
            Assert.IsTrue(_f.Pending);
            Assert.AreEqual(2, _f.Count);
            CollectionAssert.AreEqual(new[] { 0, 5949, 35, -783, 187, 129, 33, 3, -1, 2, 3, 255, 8, 2 }, T.Take(_f.P, 14));
            // "EiNA" = 0x12 0x23 0x40 → nibbles low first: 2,1,3,2,0,4
            Assert.AreEqual(6, _f.LidsLength);
            CollectionAssert.AreEqual(new byte[] { 2, 1, 3, 2, 0, 4 }, T.Take(_f.Lids, 6));
            var arrays = (_f.P, _f.Lids);
            Parse(T.SimpleFrame(1, 2), ArenaMessageType.Frame);
            Assert.AreEqual(-1, _f.LidsLength, "no lids outside Lid Flip");
            Assert.AreSame(arrays.P, _f.P, "pooled");
            Assert.AreSame(arrays.Lids, _f.Lids, "pooled");
        }

        [Test]
        public void Snapshot_AllFields()
        {
            var s = (SnapshotMessage)Parse(T.Snapshot(beat: 9, tick: 4321, mode: "survival", mapKey: 1, round: 2), ArenaMessageType.Snapshot);
            Assert.AreEqual(1, s.V);
            Assert.AreEqual("w-test", s.World);
            Assert.AreEqual("M", s.Match);
            Assert.AreEqual("league", s.Format);
            Assert.AreEqual("full", s.Rounds);
            Assert.AreEqual(2, s.Round);
            Assert.AreEqual("Goo Tower (Survival)", s.RoundName);
            Assert.AreEqual(ArenaMode.Survival, s.Mode);
            Assert.AreEqual(1, s.MapKey);
            Assert.AreEqual(9, s.Beat);
            Assert.AreEqual(4321, s.Tick);
            Assert.AreEqual(4, s.Seats.Length);
            Assert.AreEqual(SeatKind.Byte, s.Seats[0].Kind);
            Assert.AreEqual(SeatKind.House, s.Seats[1].Kind);
            Assert.AreEqual(SeatKind.Bot, s.Seats[3].Kind);
            Assert.AreEqual("Seat 2", s.Seats[2].Name);
            Assert.AreEqual("seat-2", s.Seats[2].Id);
            Assert.AreEqual(2, s.Seats[2].Color);
            Assert.IsTrue(s.Seats[2].Alive);
            Assert.AreEqual(1910, s.WorldBytes.Length);
        }

        [Test]
        public void Events_ActorRules()
        {
            var e = (EventMessage)Parse(T.Event("eliminate", 3751, 1), ArenaMessageType.Event);
            Assert.AreEqual(EventKind.Eliminate, e.Kind);
            Assert.AreEqual(1, e.A);
            Assert.AreEqual(-1, e.B);
            Assert.AreEqual(3751, e.Tick);
            Assert.AreEqual(-1, ((EventMessage)Parse(T.Event("round_end", 5, 255), ArenaMessageType.Event)).A, "255 = no actor");
            Assert.AreEqual(-1, ((EventMessage)Parse("{\"a\":null,\"kind\":\"champion\",\"t\":\"event\",\"tick\":9}", ArenaMessageType.Event)).A, "champion may be null");
            var rs = (EventMessage)Parse("{\"kind\":\"round_start\",\"map_key\":3,\"t\":\"event\",\"tick\":0}", ArenaMessageType.Event);
            Assert.AreEqual(EventKind.RoundStart, rs.Kind);
            Assert.AreEqual(3, rs.MapKey);
            Assert.AreEqual(-1, rs.A);
            var bump = (EventMessage)Parse("{\"a\":3,\"b\":5,\"kind\":\"bump\",\"t\":\"event\",\"tick\":7}", ArenaMessageType.Event);
            Assert.AreEqual(EventKind.Bump, bump.Kind);
            Assert.AreEqual(5, bump.B);
            foreach (var k in new[] { "checkpoint", "qualify", "fall", "star", "finish", "chaos", "lid_open", "near_miss" })
                Assert.AreNotEqual(EventKind.Unknown, ((EventMessage)Parse(T.Event(k, 1, 2), ArenaMessageType.Event)).Kind, k);
            var unk = (EventMessage)Parse(T.Event("future_thing", 1, 2), ArenaMessageType.Event);
            Assert.AreEqual(EventKind.Unknown, unk.Kind);
            Assert.AreEqual("future_thing", unk.KindText);
        }

        [Test]
        public void Beat_Thoughts()
        {
            var b = (BeatMessage)Parse(T.Beat(10, 8.444089889526367, "{\"slot\":3,\"text\":\"Going for the NE lids.\"},{\"slot\":4,\"text\":\"Quote \\\"x\\\" \\u00e9\"}"), ArenaMessageType.Beat);
            Assert.AreEqual(10, b.Beat);
            Assert.AreEqual("decide", b.Phase);
            Assert.AreEqual(8.444089889526367, b.DeadlineS, 1e-12);
            Assert.AreEqual(2, b.Thoughts.Length);
            Assert.AreEqual(3, b.Thoughts[0].Slot);
            Assert.AreEqual("Going for the NE lids.", b.Thoughts[0].Text);
            Assert.AreEqual("Quote \"x\" é", b.Thoughts[1].Text);
        }

        [Test]
        public void Chain_AllKinds()
        {
            var c = (ChainMessage)Parse(T.Chain("commit", 9, "mock:commit:1", 3), ArenaMessageType.Chain);
            Assert.AreEqual(ChainKind.Commit, c.Kind);
            Assert.AreEqual(9, c.Beat);
            Assert.AreEqual(3, c.Slot);
            Assert.AreEqual("mock:commit:1", c.Tx);
            Assert.AreEqual(ChainKind.Reveal, ((ChainMessage)Parse(T.Chain("reveal", 9, "x", 1), ArenaMessageType.Chain)).Kind);
            var adv = (ChainMessage)Parse(T.Chain("advance", 9, "5Kx"), ArenaMessageType.Chain);
            Assert.AreEqual(ChainKind.Advance, adv.Kind);
            Assert.AreEqual(-1, adv.Slot);
            var settle = (ChainMessage)Parse(T.Chain("settle", -1, "S1"), ArenaMessageType.Chain);
            Assert.AreEqual(ChainKind.Settle, settle.Kind);
            Assert.AreEqual(-1, settle.Beat, "settle has no beat");
            Assert.AreEqual(ChainKind.Abort, ((ChainMessage)Parse(T.Chain("abort", -1, "A"), ArenaMessageType.Chain)).Kind);
            Assert.AreEqual(ChainKind.Crown, ((ChainMessage)Parse(T.Chain("crown", 9, "C"), ArenaMessageType.Chain)).Kind);
        }

        [Test]
        public void Verify_And_Reload()
        {
            var v = (VerifyMessage)Parse(T.Verify(9, 4380), ArenaMessageType.Verify);
            Assert.IsTrue(v.Ok);
            Assert.AreEqual(4380, v.Tick);
            Assert.AreEqual("00ff", v.Hash);
            var u = (VerifyMessage)Parse(T.Verify(9, 4380, false, true), ArenaMessageType.Verify);
            Assert.IsFalse(u.Ok);
            Assert.IsTrue(u.Unverified);
            var r = (ReloadMessage)Parse(T.Reload(9, 4380, true), ArenaMessageType.Reload);
            Assert.AreEqual(9, r.Beat);
            Assert.AreEqual(4380, r.Tick);
            Assert.IsTrue(r.Resync);
            CollectionAssert.AreEqual(new byte[] { 0, 1, 2 }, r.WorldBytes);
        }

        [Test]
        public void Caster_Market_Radio_Chaos()
        {
            var f = (CasterMessage)Parse("{\"action\":\"focus\",\"focus\":3,\"t\":\"caster\"}", ArenaMessageType.Caster);
            Assert.AreEqual(CasterAction.Focus, f.Action);
            Assert.AreEqual(3, f.Focus);
            var h = (CasterMessage)Parse("{\"action\":\"call_highlight\",\"highlight\":\"h17\",\"t\":\"caster\"}", ArenaMessageType.Caster);
            Assert.AreEqual(CasterAction.CallHighlight, h.Action);
            Assert.AreEqual("h17", h.Highlight);
            var m = (MarketMessage)Parse("{\"odds\":{\"byte-7a1\":2.4,\"house-bolt\":3.1},\"t\":\"market\"}", ArenaMessageType.Market);
            Assert.AreEqual(2, m.Odds.Length);
            Assert.AreEqual("house-bolt", m.Odds[1].SeatId);
            Assert.AreEqual(3.1, m.Odds[1].Odds, 1e-12);
            var r = (RadioMessage)Parse("{\"from\":\"house-bolt\",\"t\":\"radio\",\"text\":\"Coming for you\"}", ArenaMessageType.Radio);
            Assert.AreEqual("house-bolt", r.From);
            Assert.AreEqual("Coming for you", r.Text);
            var c = (ChaosMessage)Parse("{\"buyer\":\"Bolt\",\"name\":\"Lid Frenzy\",\"t\":\"chaos\",\"tick\":40}", ArenaMessageType.Chaos);
            Assert.AreEqual("Lid Frenzy", c.Name);
            Assert.AreEqual("Bolt", c.Buyer);
            Assert.AreEqual(40, c.Tick);
        }

        [Test]
        public void Unknown_And_Malformed_AreIgnored()
        {
            var before = _p.Ignored;
            Parse("{\"t\":\"future\",\"x\":{\"y\":[1,2,{\"z\":\"]\"}]}}", ArenaMessageType.Unknown);
            Assert.AreEqual(before + 1, _p.Ignored);
            var errs = _p.Errors;
            Parse("{\"t\":\"frame\",\"p\":[[0,1,2]]}", ArenaMessageType.Unknown); // short row
            Parse("{\"t\":\"frame\",\"tick\":", ArenaMessageType.Unknown);
            Parse("not json", ArenaMessageType.Unknown);
            Assert.AreEqual(errs + 3, _p.Errors);
            // unknown keys of every value type are skipped
            Parse("{\"zzz\":[true,false,null,-1.5e3,\"s\\\"\"],\"t\":\"verify\",\"beat\":1,\"tick\":2,\"ok\":true,\"extra\":{}}", ArenaMessageType.Verify);
        }

        [Test]
        public void Numbers()
        {
            var b = T.U8("[-0.25, 1e2, 3.5E-1, 12345678901234, 0.1, null]");
            var r = new ArenaJson(b, 0, b.Length);
            r.BeginArray();
            r.NextElement(); Assert.AreEqual(-0.25, r.ReadDouble(), 1e-15);
            r.NextElement(); Assert.AreEqual(100.0, r.ReadDouble(), 1e-12);
            r.NextElement(); Assert.AreEqual(0.35, r.ReadDouble(), 1e-15);
            r.NextElement(); Assert.AreEqual(12345678901234L, r.ReadLong());
            r.NextElement(); Assert.AreEqual(0.1, r.ReadDouble(), 1e-17);
            r.NextElement(); Assert.IsTrue(double.IsNaN(r.ReadDouble()));
            Assert.IsFalse(r.NextElement());
        }
    }
}
