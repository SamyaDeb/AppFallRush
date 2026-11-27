using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using Chaos.NaCl;
using FallRush.Mobile.Wallet;
using NUnit.Framework;
using UnityEngine;

namespace FallRush.Tests.Mobile
{
    /// <summary>
    /// The phone's C# Solana layer == @solana/web3.js 1.99.0, byte for byte (fixtures from
    /// tools/mobile-relay/fixtures/make-tx-fixtures.mjs): keys from seeds, PDAs, compiled messages, partial-signed wire txs.
    /// </summary>
    public sealed class SolanaTxTests
    {
        [Serializable] private class KeyF { public string seed, pubkey; }
        [Serializable] private class Keys { public KeyF wallet, session, sponsor; }
        [Serializable] private class PdaF { public string[] seeds; public string program, address; public int bump; }
        [Serializable] private class AccF { public string key; public bool signer, writable; }
        [Serializable] private class IxF { public string program, data; public AccF[] accounts; }
        [Serializable] private class TxF { public string name, feePayer, message, wire; public IxF[] instructions; public string[] signedBy; }
        [Serializable] private class Fixture { public string web3, blockhash; public Keys keys; public PdaF[] pdas; public TxF[] txs; }

        private static Fixture _f;

        private static Fixture F => _f ??= JsonUtility.FromJson<Fixture>(File.ReadAllText(
            Path.Combine(Application.dataPath, "_Game/Scripts/Mobile/Tests/Fixtures/solana_tx_v1.json")));

        private static byte[] Hex(string h) => Enumerable.Range(0, h.Length / 2).Select(i => Convert.ToByte(h.Substring(i * 2, 2), 16)).ToArray();
        private static string ToHex(byte[] b) => BitConverter.ToString(b).Replace("-", "").ToLowerInvariant();

        private static Ed25519Key Key(KeyF k) => new Ed25519Key(Hex(k.seed));

        [Test]
        public void KeysFromSeedMatchWeb3()
        {
            foreach (var k in new[] { F.keys.wallet, F.keys.session, F.keys.sponsor })
                Assert.AreEqual(k.pubkey, Key(k).Address);
        }

        [Test]
        public void Base58RoundTrip()
        {
            foreach (var s in new[] { F.blockhash, F.keys.wallet.pubkey, "11111111111111111111111111111111" })
                Assert.AreEqual(s, Base58.Encode(Base58.Decode(s)));
            Assert.AreEqual(32, Base58.Decode("11111111111111111111111111111111").Length);
        }

        [Test]
        public void PdasMatchWeb3()
        {
            Assert.GreaterOrEqual(F.pdas.Length, 3);
            foreach (var p in F.pdas)
            {
                var (addr, bump) = Pda.Find(p.seeds.Select(Hex).ToList(), Base58.Decode(p.program));
                Assert.AreEqual(p.address, Base58.Encode(addr));
                Assert.AreEqual(p.bump, bump);
            }
        }

        [Test]
        public void MessagesAndPartialSignaturesMatchWeb3()
        {
            var keys = new Dictionary<string, Ed25519Key>();
            foreach (var k in new[] { F.keys.wallet, F.keys.session, F.keys.sponsor })
                keys[k.pubkey] = Key(k);
            foreach (var t in F.txs)
            {
                var tx = new LegacyTx { FeePayer = Base58.Decode(t.feePayer), RecentBlockhash = Base58.Decode(F.blockhash) };
                foreach (var ix in t.instructions)
                {
                    var i = new Instruction { ProgramId = Base58.Decode(ix.program), Data = Hex(ix.data) };
                    foreach (var a in ix.accounts)
                        i.Accounts.Add(new AccountMeta(Base58.Decode(a.key), a.signer, a.writable));
                    tx.Instructions.Add(i);
                }

                Assert.AreEqual(t.message, ToHex(tx.CompileMessage()), t.name + ": message");
                var wire = tx.SignPartial(t.signedBy.Select(s => keys[s]).ToArray());
                Assert.AreEqual(t.wire, ToHex(wire), t.name + ": wire");
            }
        }

        [Test]
        public void SignatureVerifies()
        {
            var k = Key(F.keys.session);
            var msg = Hex("0102030405");
            Assert.IsTrue(Ed25519.Verify(k.Sign(msg), msg, k.PublicKey));
        }

        [Test]
        public void SignAndSerializeIsFast()
        {
            // M0 budget: 10 submit_input/s on the phone; editor sanity check only (the device number goes in A11-mobile).
            var t = F.txs.First(x => x.name.StartsWith("submit_input"));
            var k = Key(F.keys.session);
            var tx = new LegacyTx { FeePayer = k.PublicKey, RecentBlockhash = Base58.Decode(F.blockhash) };
            var ix = new Instruction { ProgramId = Base58.Decode(t.instructions[0].program), Data = Hex(t.instructions[0].data) };
            foreach (var a in t.instructions[0].accounts)
                ix.Accounts.Add(new AccountMeta(Base58.Decode(a.key), a.signer, a.writable));
            tx.Instructions.Add(ix);
            var sw = System.Diagnostics.Stopwatch.StartNew();
            for (var i = 0; i < 200; i++)
                tx.SignPartial(k);
            var ms = sw.Elapsed.TotalMilliseconds / 200;
            Debug.Log($"[solana-tx] sign+serialize {ms:F3} ms per tx (editor)");
            Assert.Less(ms, 20);
        }
    }
}
