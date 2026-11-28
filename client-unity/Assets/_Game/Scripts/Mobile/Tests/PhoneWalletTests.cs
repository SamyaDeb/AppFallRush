using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Net;
using FallRush.Mobile.Wallet;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>A11 G4 (Akash: on his phone the app said it had no wallet): a fresh player gets a device wallet on first
    /// launch, it persists across restarts, and Quick Match is reachable with no wallet app (MWA is never opened unless
    /// the player linked one). Before the fix the play path always opened MWA ("wallet: no wallet app").</summary>
    public sealed class PhoneWalletTests
    {
        private const string MobileDir = "Assets/_Game/Scripts/Mobile";

        private static SessionKeyStore.MemoryFiles Fresh()
        {
            var f = new SessionKeyStore.MemoryFiles();
            SessionKeyStore.Files = f;
            return f;
        }

        [Test]
        public void FirstLaunchMakesADeviceWalletThatSurvivesARestart()
        {
            var files = Fresh();
            Assert.IsFalse(files.Exists(SessionKeyStore.FileOf(SessionKeyStore.Role.DeviceWallet)), "fresh install: no key yet");
            var first = PhoneWallet.EnsureOnLaunch();
            Assert.IsNotNull(first);
            Assert.IsTrue(files.Exists(SessionKeyStore.FileOf(SessionKeyStore.Role.DeviceWallet)), "the key is stored (Keystore-wrapped on Android)");
            Assert.AreEqual("fallrush-arena/devicewallet/v1", files.Map[SessionKeyStore.FileOf(SessionKeyStore.Role.DeviceWallet)].aad);
            // a restart: the same files, nothing cached in between
            SessionKeyStore.Files = files;
            Assert.AreEqual(first, PhoneWallet.EnsureOnLaunch(), "the same wallet after a restart");
            Assert.AreEqual(first, Base58.Encode(PhoneWallet.DeviceKey().PublicKey));
            // the device wallet is its own key: not the session key, not the local dev wallet
            Assert.AreNotEqual(first, SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session).Address);
            Assert.AreNotEqual(first, SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.DevWallet).Address);
        }

        [Test]
        public void AnUnreadableDeviceWalletIsNeverSilentlyReplaced()
        {
            var files = Fresh();
            var first = PhoneWallet.EnsureOnLaunch();
            files.FailNext.Add(SessionKeyStore.FileOf(SessionKeyStore.Role.DeviceWallet));
            Assert.IsNull(PhoneWallet.DeviceKey(), "S4: fail closed");
            StringAssert.Contains("kept", SessionKeyStore.LastError);
            Assert.AreEqual(first, PhoneWallet.EnsureOnLaunch(), "the set-aside copy is restored on the next try");
        }

        [Test]
        public void WithNoWalletAppTheDevnetPickIsTheDeviceWallet()
        {
            Assert.AreEqual(PhoneWallet.Kind.Device, PhoneWallet.Pick("devnet", false, false, false), "release, no wallet app");
            Assert.AreEqual(PhoneWallet.Kind.Device, PhoneWallet.Pick("devnet", true, false, false));
            Assert.AreEqual(PhoneWallet.Kind.WalletApp, PhoneWallet.Pick("devnet", false, true, false), "only after the player linked one");
            Assert.AreEqual(PhoneWallet.Kind.Dev, PhoneWallet.Pick("local", true, false, false), "the local stack keeps its dev wallet");
            Assert.AreEqual(PhoneWallet.Kind.Device, PhoneWallet.Pick("local", true, false, true), "-fallrushDeviceWallet: the device path on the local stack");
            Assert.AreEqual(PhoneWallet.Kind.Device, PhoneWallet.Pick("local", false, false, false), "release never uses the dev wallet");
        }

        [Test]
        public void QuickMatchSignsWithTheDeviceWalletAndNoWalletApp()
        {
            Fresh();
            Assert.IsFalse(PhoneWallet.WalletAppLinked);
            var open = PhoneWallet.Open("devnet");
            Assert.IsTrue(open.IsCompleted, "no wallet app round trip: it completes at once");
            var (wallet, err) = open.Result;
            Assert.IsNull(err);
            Assert.IsInstanceOf<DeviceWalletSigner>(wallet);
            Assert.AreEqual(Base58.Encode(PhoneWallet.DeviceKey().PublicKey), Base58.Encode(wallet.PublicKey));

            // the session the Quick Match join needs: create_session_v2 with the device wallet as authority + fee payer
            var cfg = File.ReadAllText(Path.Combine(MobileDir, "Config/chain-devnet-arena.json"));
            var phone = new PhoneTx(cfg);
            var session = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
            phone.SetKeys(wallet.PublicKey, session);
            var tx = phone.CreateSessionV2(true, null, phone.TopUpLamports, new byte[32]);
            var msg = tx.CompileMessage();
            var wire = wallet.SignTransaction(tx, session).Result;
            Assert.AreEqual(2, tx.SignerKeys.Count);
            for (var i = 0; i < tx.SignerKeys.Count; i++)
            {
                var sig = wire.Skip(1 + 64 * i).Take(64).ToArray();
                Assert.IsTrue(Chaos.NaCl.Ed25519.Verify(sig, msg, tx.SignerKeys[i]), "signature " + i + " verifies");
            }
            CollectionAssert.AreEqual(wallet.PublicKey, tx.FeePayer ?? tx.SignerKeys[0], "the device wallet pays the session rent (relay gas tank funds it)");
        }

        [Test]
        public void AnUnfundedDeviceWalletGetsPlainWords()
        {
            Assert.AreEqual(ChainErrors.NoSolText, ChainErrors.Explain("Transaction simulation failed: Attempt to debit an account but found no record of a prior credit."));
            Assert.AreEqual(ChainErrors.NoSolText, ChainErrors.Explain("Transfer: insufficient lamports 0, need 2000000"));
            Assert.AreNotEqual(ChainErrors.NoSolText, ChainErrors.Explain("custom program error: 0x1781"));
        }

        [Test]
        public void ThePlayPathsNoLongerOpenTheWalletAppDirectly()
        {
            // the transport, the bet sheet and sign out all go through PhoneWallet (no "new MwaWalletSigner()" there)
            foreach (var f in new[] { "Net/SignedRelayTransport.cs", "Net/PhoneCrowd.cs", "Core/MobileSignOut.cs" })
            {
                var src = File.ReadAllText(Path.Combine(MobileDir, f));
                StringAssert.Contains("PhoneWallet.Open(", src, f);
                Assert.IsFalse(Regex.IsMatch(src.Replace("new MwaWalletSigner().Connect()", "").Replace("new MwaWalletSigner().SignOut()", ""), @"new MwaWalletSigner\(\)"), f + " opens MWA outside PhoneWallet");
            }
            StringAssert.Contains("devnet test chips", PhoneWallet.DeviceLabel);
        }
    }
}
