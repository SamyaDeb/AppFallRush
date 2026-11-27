using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using FallRush.Mobile.Chain;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>
    /// A11 B5: the phone signs transactions and reads accounts from its own chain config (Mobile/Config/*.json). Every
    /// instruction discriminator, account list, argument list and account offset in it must match the committed Arena
    /// IDL (docs/arena/interfaces/fall_rush_arena.json); offsets are computed from the IDL types (bytemuck repr(C) for
    /// Arena / WorldAcc, borsh for Match). The gated tail (gate_mode) follows program-gated.md §2.1: right after Arena.
    /// </summary>
    public sealed class ChainConfigIdlTests
    {
        private const string IdlPath = "../docs/arena/interfaces/fall_rush_arena.json";
        private const string ConfigDir = "Assets/_Game/Scripts/Mobile/Config";

        private static object _idl;
        private static object Idl => _idl ??= MiniJson.Parse(File.ReadAllText(IdlPath));

        private static IEnumerable<string> Configs() =>
            Directory.GetFiles(ConfigDir, "*.json").Select(Path.GetFileName);

        private static object Cfg(string file) => MiniJson.Parse(File.ReadAllText(Path.Combine(ConfigDir, file)));

        private static List<object> L(object o) => o as List<object> ?? new List<object>();

        private static object Instruction(string name) =>
            L(MiniJson.Get(Idl, "instructions")).FirstOrDefault(i => MiniJson.Str(i, "name") == name)
            ?? throw new AssertionException("IDL has no instruction " + name);

        private static object Type(string name) =>
            L(MiniJson.Get(Idl, "types")).FirstOrDefault(t => MiniJson.Str(t, "name") == name)
            ?? throw new AssertionException("IDL has no type " + name);

        private static string Hex(object bytes) => string.Concat(L(bytes).Select(b => ((int)(double)b).ToString("x2")));

        [TestCaseSource(nameof(Configs))]
        public void InstructionsMatchTheIdl(string file)
        {
            var rollup = MiniJson.Get(Cfg(file), "rollup");
            Check(MiniJson.Get(rollup, "submitInput"), "submit_input", file);
            Check(MiniJson.Get(MiniJson.Get(rollup, "p2"), "joinLobby"), "join_lobby", file);
        }

        private static void Check(object spec, string ixName, string file)
        {
            Assert.IsNotNull(spec, $"{file}: no spec for {ixName}");
            var ix = Instruction(ixName);
            Assert.AreEqual(Hex(MiniJson.Get(ix, "discriminator")), MiniJson.Str(spec, "discriminator"), $"{file} {ixName} discriminator");
            var want = L(MiniJson.Get(ix, "accounts"));
            var got = L(MiniJson.Get(spec, "accounts"));
            Assert.AreEqual(want.Count, got.Count, $"{file} {ixName}: account count");
            for (var i = 0; i < want.Count; i++)
            {
                var w = want[i];
                var g = got[i];
                var at = $"{file} {ixName} account {i}";
                Assert.AreEqual(MiniJson.Str(w, "name"), MiniJson.Str(g, "name"), at + " name");
                Assert.AreEqual(MiniJson.Bool(w, "signer"), MiniJson.Bool(g, "signer"), at + " signer");
                Assert.AreEqual(MiniJson.Bool(w, "writable"), MiniJson.Bool(g, "writable"), at + " writable");
                Assert.AreEqual(MiniJson.Bool(w, "optional"), MiniJson.Bool(g, "optional"), at + " optional");
            }

            var wantArgs = L(MiniJson.Get(ix, "args")).Select(a => ArgType(MiniJson.Get(a, "type"))).ToArray();
            var gotArgs = L(MiniJson.Get(spec, "args")).Select(a => MiniJson.Str(a, "type") == "raw"
                ? "u8[" + RawLen(MiniJson.Str(a, "from")) + "]"
                : MiniJson.Str(a, "type")).ToArray();
            CollectionAssert.AreEqual(wantArgs, gotArgs, $"{file} {ixName} args");
        }

        private static string ArgType(object t)
        {
            if (t is string s)
                return s;
            var arr = L(MiniJson.Get(t, "array"));
            if (arr.Count == 2)
                return ArgType(arr[0]) + "[" + (int)(double)arr[1] + "]";
            throw new AssertionException("unsupported IDL arg type");
        }

        private static int RawLen(string from)
        {
            var digits = new string((from ?? "").Reverse().TakeWhile(char.IsDigit).Reverse().ToArray());
            return digits.Length == 0 ? -1 : int.Parse(digits);
        }

        // ---------- account layouts from the IDL ----------

        private static readonly Dictionary<string, (int size, int align)> Prim = new Dictionary<string, (int, int)>
        {
            ["u8"] = (1, 1), ["i8"] = (1, 1), ["bool"] = (1, 1), ["u16"] = (2, 2), ["i16"] = (2, 2), ["u32"] = (4, 4),
            ["i32"] = (4, 4), ["u64"] = (8, 8), ["i64"] = (8, 8), ["u128"] = (16, 16), ["i128"] = (16, 16), ["pubkey"] = (32, 1),
        };

        private static string Defined(object t) => MiniJson.Get(t, "defined") is string s ? s : MiniJson.Str(MiniJson.Get(t, "defined"), "name");

        /// <summary>repr(C) size / alignment (bytemuck accounts).</summary>
        private static (int size, int align) CSize(object t)
        {
            if (t is string s)
                return Prim[s];
            var arr = L(MiniJson.Get(t, "array"));
            if (arr.Count == 2)
            {
                var (es, ea) = CSize(arr[0]);
                return (es * (int)(double)arr[1], ea);
            }

            var (fields, size, align) = CLayout(Defined(t));
            return (size, align);
        }

        private static (Dictionary<string, int> fields, int size, int align) CLayout(string type)
        {
            var off = 0;
            var align = 1;
            var fields = new Dictionary<string, int>();
            foreach (var f in L(MiniJson.Get(MiniJson.Get(Type(type), "type"), "fields")))
            {
                var (s, a) = CSize(MiniJson.Get(f, "type"));
                off = (off + a - 1) / a * a;
                fields[MiniJson.Str(f, "name")] = off;
                off += s;
                align = Math.Max(align, a);
            }

            return (fields, (off + align - 1) / align * align, align);
        }

        /// <summary>Borsh size (fixed arrays, unit enums = 1 byte).</summary>
        private static int BSize(object t)
        {
            if (t is string s)
                return Prim[s].size;
            var arr = L(MiniJson.Get(t, "array"));
            if (arr.Count == 2)
                return BSize(arr[0]) * (int)(double)arr[1];
            var ty = MiniJson.Get(Type(Defined(t)), "type");
            if (MiniJson.Str(ty, "kind") == "enum")
            {
                Assert.IsTrue(L(MiniJson.Get(ty, "variants")).All(v => MiniJson.Get(v, "fields") == null), "only unit enums");
                return 1;
            }

            return L(MiniJson.Get(ty, "fields")).Sum(f => BSize(MiniJson.Get(f, "type")));
        }

        private static Dictionary<string, int> BLayout(string type)
        {
            var off = 0;
            var fields = new Dictionary<string, int>();
            foreach (var f in L(MiniJson.Get(MiniJson.Get(Type(type), "type"), "fields")))
            {
                fields[MiniJson.Str(f, "name")] = off;
                off += BSize(MiniJson.Get(f, "type"));
            }

            fields["$end"] = off;
            return fields;
        }

        private static int Num(object o, string k)
        {
            Assert.IsTrue(MiniJson.Get(o, k) is double, "config has no " + k);
            return (int)(double)MiniJson.Get(o, k);
        }

        private const int Disc = 8;

        [TestCaseSource(nameof(Configs))]
        public void ArenaLayoutMatchesTheIdl(string file)
        {
            var a = MiniJson.Get(MiniJson.Get(MiniJson.Get(Cfg(file), "rollup"), "p2"), "arenaLayout");
            var (f, size, _) = CLayout("Arena");
            Assert.AreEqual(Disc + f["match_account"], Num(a, "matchOffset"));
            Assert.AreEqual(Disc + f["owners"], Num(a, "ownersOffset"));
            Assert.AreEqual(Disc + f["wallets"], Num(a, "walletsOffset"));
            Assert.AreEqual(Disc + f["status"], Num(a, "statusOffset"));
            Assert.AreEqual(Disc + f["human_mask"], Num(a, "humanMaskOffset"));
            Assert.AreEqual(Disc + size, Num(a, "minLen"));
            // program-gated.md §2.1: the ArenaGate tail starts right after Arena; gate_mode is its first byte (1432)
            Assert.AreEqual(Disc + size, Num(a, "gateModeOffset"), "gate_mode = first byte of the ArenaGate tail");
            Assert.AreEqual(1432, Num(a, "gateModeOffset"), "program-gated.md v1.1 §2.1");
        }

        [TestCaseSource(nameof(Configs))]
        public void WorldLayoutMatchesTheIdl(string file)
        {
            var w = MiniJson.Get(Cfg(file), "world");
            var (f, _, _) = CLayout("WorldAcc");
            Assert.AreEqual(Disc + f["tick"], Num(w, "tickOffset"));
            Assert.AreEqual(Disc + f["len"], Num(w, "lenOffset"));
            Assert.AreEqual(Disc + f["applied_tick"], Num(w, "appliedTickOffset"));
            Assert.AreEqual(Disc + f["core_version"], Num(w, "coreVersionOffset"));
            Assert.AreEqual(Disc + f["serial"], Num(w, "arenaSeqOffset"));
            Assert.AreEqual(Disc + f["part_pending"], Num(w, "completeOffset"));
            Assert.AreEqual(Disc + f["phase"], Num(w, "phaseOffset"));
            Assert.AreEqual(Disc + f["input_lead"], Num(w, "inputLeadOffset"), "N1: the arena's real input window");
            Assert.AreEqual(Disc + f["world"], Num(w, "offset"));
        }

        [TestCaseSource(nameof(Configs))]
        public void MatchLayoutMatchesTheIdl(string file)
        {
            var m = MiniJson.Get(MiniJson.Get(MiniJson.Get(Cfg(file), "rollup"), "p2"), "matchLayout");
            var f = BLayout("Match");
            Assert.AreEqual(Disc + f["match_id"], Num(m, "matchIdOffset"));
            Assert.AreEqual(Disc + f["status"], Num(m, "statusOffset"));
            Assert.AreEqual(Disc + f["player_count"], Num(m, "playerCountOffset"));
            Assert.AreEqual(Disc + f["current_round"], Num(m, "currentRoundOffset"));
            Assert.AreEqual(Disc + f["round_targets"], Num(m, "roundTargetsOffset"));
            Assert.AreEqual(Disc + f["slots"], Num(m, "slotsOffset"));
            Assert.AreEqual((f["champion_slot"] - f["slots"]) / 20, Num(m, "slotStride"), "20 SlotResult entries");
            Assert.AreEqual(Disc + f["champion_slot"] + 1, Num(m, "minLen"));
        }

        [Test]
        public void GatedErrorsAreInTheIdl()
        {
            var codes = L(MiniJson.Get(Idl, "errors")).Select(e => (int)(double)MiniJson.Get(e, "code")).ToHashSet();
            for (var c = 6100; c <= 6113; c++)
                Assert.IsTrue(codes.Contains(c), "IDL error " + c);
            foreach (var c in FallRush.Mobile.Net.ChainErrors.Known)
                Assert.IsTrue(codes.Contains(c), "the phone maps error " + c + ", which the IDL does not declare");
        }
    }
}
