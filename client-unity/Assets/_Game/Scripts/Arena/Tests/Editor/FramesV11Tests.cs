using System.IO;
using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    /// <summary>
    /// frames.md v1.1 is additive: the parser reads every line of the gateway's v1.1 fixture
    /// (services/arena-gateway/schema/examples/frames-v1.1.jsonl, written by the gateway's frames_v11 test) with no
    /// malformed message, and the v1 fields of v1 messages keep their meaning.
    /// </summary>
    public class FramesV11Tests
    {
        private static string[] Lines()
        {
            var r = T.RepoRoot();
            var p = r == null ? null : Path.Combine(r, "services", "arena-gateway", "schema", "examples", "frames-v1.1.jsonl");
            if (p == null || !File.Exists(p))
                Assert.Ignore("frames-v1.1.jsonl not found");
            return File.ReadAllLines(p);
        }

        [Test]
        public void V11Fixture_ParsesWithNoErrors_V1FieldsUnchanged()
        {
            var parser = new ArenaParser();
            var rec = new FrameRec();
            var n = 0;
            foreach (var line in Lines())
            {
                if (line.Trim().Length == 0)
                    continue;
                n++;
                var t = parser.Parse(line, ref rec, out var m);
                if (line.Contains("\"t\":\"snapshot\""))
                {
                    Assert.AreEqual(ArenaMessageType.Snapshot, t);
                    var s = (SnapshotMessage)m;
                    Assert.AreEqual(1, s.V);
                    Assert.AreEqual(3, s.MapKey);
                    Assert.IsNotNull(s.WorldBytes);
                }
                else if (line.Contains("\"kind\":\"round_start\""))
                {
                    Assert.AreEqual(ArenaMessageType.Event, t);
                    Assert.AreEqual(EventKind.RoundStart, ((EventMessage)m).Kind);
                    Assert.AreEqual(3, ((EventMessage)m).MapKey);
                }
                else if (line.Contains("\"t\":\"frame\""))
                {
                    Assert.AreEqual(ArenaMessageType.Frame, t);
                    Assert.Greater(rec.Count, 0);
                }
                else if (line.Contains("\"t\":\"market\""))
                {
                    Assert.AreEqual(ArenaMessageType.Market, t);
                    Assert.Greater(((MarketMessage)m).Odds.Length, 0);
                }
                else if (line.Contains("\"kind\":\"bump\""))
                {
                    var e = (EventMessage)m;
                    Assert.AreEqual(EventKind.Bump, e.Kind);
                    Assert.AreEqual(3, e.A);
                    Assert.AreEqual(5, e.B);
                }
                else if (line.Contains("\"t\":\"chaos\""))
                {
                    var c = (ChaosMessage)m;
                    Assert.AreEqual("Lid Frenzy", c.Name);
                    Assert.IsNotNull(c.Buyer);
                }
                else if (line.Contains("\"t\":\"radio\""))
                {
                    Assert.AreEqual("Nell clings on!", ((RadioMessage)m).Text);
                }
            }

            Assert.GreaterOrEqual(n, 12);
            Assert.AreEqual(0, parser.Errors, "no v1.1 line is malformed for this parser");
        }
    }
}
