using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Wallet;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>M3: the phone's crowd instructions are byte-equal to Anchor's encoding of the committed Arena IDL
    /// (tools/mobile-relay/fixtures/econ_v1.json, make-econ-fixture.mjs), and the account readers follow markets.md §3.
    /// What Anchor checks: discriminator, args, the declared accounts (econ's signer; all of delegate_sim, PDAs resolved
    /// by Anchor). The remaining-account ORDER of econ comes from markets.md §4 in the generator (the same order as the
    /// keeper's tools/keeper/econ.ts placeBet / buy_drop); the production PhoneTx builders are compared against it.</summary>
    public sealed class PhoneEconTests
    {
        private static object _fx;
        private static object Fx => _fx ??= MiniJson.Parse(File.ReadAllText("../tools/mobile-relay/fixtures/econ_v1.json"));
        private static byte[] K(string name) => Base58.Decode(MiniJson.Str(Fx, name));
        private static byte[] Program => Base58.Decode("7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4");
        private static int ArenaId => (int)(double)MiniJson.Get(Fx, "arenaId");
        private static byte[] Arena => Pda.Find(new List<byte[]> { System.Text.Encoding.UTF8.GetBytes("arena"), new[] { (byte)ArenaId } }, Program).address;
        private static byte[] World => Pda.Find(new List<byte[]> { System.Text.Encoding.UTF8.GetBytes("world"), Arena }, Program).address;
        private static AccountMeta W(byte[] k) => new AccountMeta(k, false, true);
        private static AccountMeta R(byte[] k) => new AccountMeta(k, false, false);

        private static void Same(string name, Instruction ix)
        {
            var want = MiniJson.Get(Fx, name);
            Assert.AreEqual(MiniJson.Str(want, "program"), Base58.Encode(ix.ProgramId), name + " program");
            Assert.AreEqual(MiniJson.Str(want, "data"), BitConverter.ToString(ix.Data).Replace("-", "").ToLowerInvariant(), name + " data");
            var keys = (List<object>)MiniJson.Get(want, "keys");
            Assert.AreEqual(keys.Count, ix.Accounts.Count, name + " account count");
            for (var i = 0; i < keys.Count; i++)
            {
                var k = (List<object>)keys[i];
                Assert.AreEqual((string)k[0], Base58.Encode(ix.Accounts[i].Key), $"{name} account {i}");
                Assert.AreEqual((bool)k[1], ix.Accounts[i].Signer, $"{name} account {i} signer");
                Assert.AreEqual((bool)k[2], ix.Accounts[i].Writable, $"{name} account {i} writable");
            }
        }

        [Test]
        public void TokenPdaMatchesTheFixture() =>
            Assert.AreEqual(MiniJson.Str(Fx, "token"), Base58.Encode(PhoneTx.SessionTokenPda(Base58.Decode("KeyspM2ssCJbqUhQ4k7sveSiY4WjnYsrXkC8oDbwde5"), Program, K("session"), K("wallet"))));

        [Test]
        public void EconInstructionsEqualAnchor()
        {
            var wallet = K("wallet");
            var session = K("session");
            var token = K("token");
            var match = K("match");
            var chips = PhoneEcon.Chips(Program, wallet);
            Same("init_chips", PhoneEcon.Econ(Program, wallet, PhoneEcon.OpInitChips, 0, 0, W(chips), R(Base58.Decode(PhoneTx.SystemProgram))));
            Same("delegate_chips", PhoneEcon.DelegateChips(Program, wallet, K("validator")));
            Same("faucet_session", PhoneEcon.Econ(Program, session, PhoneEcon.OpFaucet, 0, 0, W(chips), R(token)));
            Same("place_bet_session", PhoneEcon.Econ(Program, session, PhoneEcon.OpPlaceBet, 5, 3_000_000, W(chips),
                W(PhoneEcon.Market(Program, ArenaId, 0)), R(match), R(Arena), R(World), R(token)));
            Same("place_bet_wallet", PhoneEcon.Econ(Program, wallet, PhoneEcon.OpPlaceBet, 11, 1_000_000, W(chips),
                W(PhoneEcon.Market(Program, ArenaId, 1)), R(match), R(Arena), R(World)));
            Same("buy_drop_session", PhoneEcon.Econ(Program, session, PhoneEcon.OpBuyDrop, 3, 0, W(chips),
                W(PhoneEcon.Drops(Program, Arena)), R(Arena), R(World), R(token)));
        }

        /// <summary>red team M3 #15: the production builders (PhoneTx.PlaceBetIx / BuyDropIx / FaucetIx / AddInitChips),
        /// on a config for the fixture's arena and keys.</summary>
        [Test]
        public void ProductionBuildersEqualTheFixture()
        {
            var cfg = File.ReadAllText("Assets/_Game/Scripts/Mobile/Config/chain-local-arena.json").Replace("\"arenaId\": 0", "\"arenaId\": " + ArenaId);
            StringAssert.Contains("\"arenaId\": " + ArenaId, cfg, "config shape changed: fix the test's arena override");
            var tx = new PhoneTx(cfg);
            var seed = new byte[32];
            for (var i = 0; i < 32; i++)
                seed[i] = (byte)((i * 7 + 2) & 255); // make-econ-fixture.mjs seed(2)
            var session = new Ed25519Key(seed);
            Assert.AreEqual(MiniJson.Str(Fx, "session"), session.Address);
            tx.SetKeys(K("wallet"), session);
            Assert.AreEqual(MiniJson.Str(Fx, "token"), Base58.Encode(tx.SessionToken));
            Same("place_bet_session", tx.PlaceBetIx(0, 5, 3_000_000, K("match")));
            Same("buy_drop_session", tx.BuyDropIx(3));
            Same("faucet_session", tx.FaucetIx());
            var lt = new LegacyTx { FeePayer = K("wallet"), RecentBlockhash = new byte[32] };
            tx.AddInitChips(lt, K("validator"));
            Same("init_chips", lt.Instructions[0]);
            Same("delegate_chips", lt.Instructions[1]);
            Assert.Throws<ArgumentException>(() => tx.PlaceBetIx(0, 5, 999_999, K("match")), "below 1 RUSH");
        }

        [Test]
        public void MarketReaderAndPayout()
        {
            var d = new byte[3288];
            BitConverter.GetBytes(30_000_000UL).CopyTo(d, 72); // pool 30 RUSH
            BitConverter.GetBytes(10_000_000UL).CopyTo(d, 104 + 8 * 2); // 10 RUSH on slot 2
            BitConverter.GetBytes(20_000_000UL).CopyTo(d, 104 + 8 * 7);
            d[203] = 0;
            d[205] = 1;
            d[207] = 2;
            var m = PhoneEcon.ReadMarket(d).Value;
            Assert.IsTrue(m.Open);
            Assert.AreEqual(3.0, PhoneEcon.Payout(m, 2), 1e-9);
            Assert.AreEqual(1.5, PhoneEcon.Payout(m, 7), 1e-9);
            Assert.AreEqual(0, PhoneEcon.Payout(m, 0), "nobody backed it yet");
            Assert.IsNull(PhoneEcon.ReadMarket(new byte[100]));
        }

        [Test]
        public void DropsAndChipsReaders()
        {
            var d = new byte[416];
            d[92] = 2;
            d[96 + 36] = 1;
            d[96 + 40 + 36] = 3;
            BitConverter.GetBytes(5123u).CopyTo(d, 88);
            var v = PhoneEcon.ReadDrops(d).Value;
            Assert.AreEqual(2, v.Count);
            CollectionAssert.AreEqual(new[] { 1, 3 }, v.Kinds);
            Assert.AreEqual(5123u, v.LastTick);
            var c = new byte[104];
            BitConverter.GetBytes(1_000_000_000L).CopyTo(c, 40);
            Assert.AreEqual(1_000_000_000L, PhoneEcon.ChipBalance(c));
            Assert.AreEqual(4, PhoneEcon.DropNames.Length - 1);
            CollectionAssert.AreEqual(new[] { 0, 50, 40, 30, 40 }, PhoneEcon.DropPriceRush);
        }

        [Test]
        public void EconErrorsHavePlainLanguage()
        {
            foreach (var c in new[] { 6027, 6029, 6030, 6031, 6032, 6034, 6035, 6036, 6037 })
                Assert.IsNotNull(FallRush.Mobile.Net.ChainErrors.For(c), "error " + c);
        }
    }
}
