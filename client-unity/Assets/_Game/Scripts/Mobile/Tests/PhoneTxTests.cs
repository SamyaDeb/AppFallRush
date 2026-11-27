using System;
using System.IO;
using System.Linq;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Wallet;
using NUnit.Framework;
using UnityEngine;

namespace FallRush.Tests.Mobile
{
    /// <summary>
    /// MD-04: the phone builds and signs every transaction itself; its bytes must equal the browser / relay code's
    /// (packages/chain ix.ts + p2.ts + session.ts with web3.js 1.99.0; tools/mobile-relay/fixtures/make-phone-fixtures.mjs).
    /// </summary>
    public sealed class PhoneTxTests
    {
        [Serializable] private class KeyF { public string seed, pubkey; }
        [Serializable] private class Keys { public KeyF wallet, session; }
        [Serializable] private class InF { public string batch, wire; }
        [Serializable] private class JoinF { public int slot, cosmetic; public string wire; }
        [Serializable] private class WireF { public string wire; }
        [Serializable] private class Fx
        {
            public Keys keys;
            public string erBlockhash, baseBlockhash, arena, world, sessionToken;
            public InF[] submitInput;
            public JoinF[] joinLobby;
            public WireF revokeSession;
        }

        private static string Dir => Path.Combine(Application.dataPath, "_Game/Scripts/Mobile");
        private static Fx F => JsonUtility.FromJson<Fx>(File.ReadAllText(Path.Combine(Dir, "Tests/Fixtures/phone_tx_v1.json")));
        private static string Config => File.ReadAllText(Path.Combine(Dir, "Config/chain-local-arena.json"));
        private static object Raw => MiniJson.Parse(File.ReadAllText(Path.Combine(Dir, "Tests/Fixtures/phone_tx_v1.json")));
        private static string ToHex(byte[] b) => BitConverter.ToString(b).Replace("-", "").ToLowerInvariant();

        private static PhoneTx Phone(Fx f, out Ed25519Key wallet)
        {
            wallet = new Ed25519Key(IxSpec.Hex(f.keys.wallet.seed));
            var p = new PhoneTx(Config);
            p.SetKeys(wallet.PublicKey, new Ed25519Key(IxSpec.Hex(f.keys.session.seed)));
            return p;
        }

        [Test]
        public void ConfigIsTheArenaProgramNotTheLiveOne()
        {
            Assert.AreEqual("7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4", new PhoneTx(Config).ProgramB58);
            StringAssert.DoesNotContain("4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4", Config);
        }

        [Test]
        public void AddressesMatchTheTs()
        {
            var f = F;
            var p = Phone(f, out var w);
            Assert.AreEqual(f.keys.wallet.pubkey, w.Address);
            Assert.AreEqual(f.keys.session.pubkey, p.Session.Address);
            Assert.AreEqual(f.arena, Base58.Encode(p.Arena));
            Assert.AreEqual(f.world, Base58.Encode(p.World));
            Assert.AreEqual(f.sessionToken, Base58.Encode(p.SessionToken));
        }

        [Test]
        public void SubmitInputBytesMatchTheTs()
        {
            var f = F;
            var p = Phone(f, out _);
            Assert.AreEqual(3, f.submitInput.Length);
            foreach (var c in f.submitInput)
            {
                var b = IxSpec.Hex(c.batch);
                Assert.AreEqual(c.wire, ToHex(p.SubmitInput(b, b.Length, Base58.Decode(f.erBlockhash))), c.batch);
            }
        }

        [Test]
        public void JoinLobbyBytesMatchTheTs()
        {
            var f = F;
            var p = Phone(f, out _);
            foreach (var c in f.joinLobby)
                Assert.AreEqual(c.wire, ToHex(p.JoinLobby(c.slot, c.cosmetic, Base58.Decode(f.erBlockhash))), "slot " + c.slot);
        }

        [Test]
        public void CreateAndRevokeSessionBytesMatchTheTs()
        {
            var f = F;
            var p = Phone(f, out var wallet);
            var cases = (System.Collections.Generic.List<object>)MiniJson.Get(Raw, "createSession");
            Assert.AreEqual(3, cases.Count);
            foreach (var c in cases)
            {
                bool? topUp = MiniJson.Get(c, "topUp") is bool t ? t : (bool?)null;
                long? until = MiniJson.Get(c, "validUntil") is double u ? (long)u : (long?)null;
                long? lam = MiniJson.Get(c, "lamports") is double l ? (long)l : (long?)null;
                var tx = p.CreateSessionV2(topUp, until, lam, Base58.Decode(f.baseBlockhash));
                Assert.AreEqual(MiniJson.Str(c, "message"), ToHex(tx.CompileMessage()));
                Assert.AreEqual(MiniJson.Str(c, "wire"), ToHex(tx.SignPartial(p.Session, wallet)));
            }

            Assert.AreEqual(f.revokeSession.wire, ToHex(p.RevokeSessionV2(Base58.Decode(f.baseBlockhash)).SignPartial(wallet)));
        }

        [Test]
        public void MiniJsonReadsTheConfig()
        {
            var o = MiniJson.Parse("{\"a\":[1,-2.5e1,\"x\\\"y\\u0041\"],\"b\":{\"c\":true,\"d\":null}}");
            var a = (System.Collections.Generic.List<object>)MiniJson.Get(o, "a");
            Assert.AreEqual(1.0, a[0]);
            Assert.AreEqual(-25.0, a[1]);
            Assert.AreEqual("x\"yA", a[2]);
            Assert.IsTrue(MiniJson.Bool(MiniJson.Get(o, "b"), "c"));
            Assert.Throws<FormatException>(() => MiniJson.Parse("{\"a\":}"));
        }

        [Test]
        public void SubmitInputIsFastEnough()
        {
            var f = F;
            var p = Phone(f, out _);
            var b = IxSpec.Hex(f.submitInput.Last().batch);
            var bh = Base58.Decode(f.erBlockhash);
            var sw = System.Diagnostics.Stopwatch.StartNew();
            for (var i = 0; i < 100; i++)
                p.SubmitInput(b, b.Length, bh);
            var ms = sw.Elapsed.TotalMilliseconds / 100;
            Debug.Log($"[phone-tx] submit_input build+sign {ms:F3} ms (editor; includes 1 PDA search)");
            Assert.Less(ms, 30);
        }
    }
}
