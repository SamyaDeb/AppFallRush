using System.IO;
using System.Threading.Tasks;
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
        public void ThePickPrefersAnInstalledWalletAppAndFallsBackToTheDeviceWallet()
        {
            const PhoneWallet.Choice none = PhoneWallet.Choice.None, dev = PhoneWallet.Choice.Device, app = PhoneWallet.Choice.WalletApp;
            // A11 G6: installed + not chosen → the wallet app (on a Seeker: Seed Vault)
            Assert.AreEqual(PhoneWallet.Kind.WalletApp, PhoneWallet.Pick("devnet", false, false, false, true, none));
            // installed + the player chose the device wallet → device
            Assert.AreEqual(PhoneWallet.Kind.Device, PhoneWallet.Pick("devnet", false, false, false, true, dev));
            Assert.AreEqual(PhoneWallet.Kind.Device, PhoneWallet.Pick("devnet", false, true, false, true, dev), "the choice beats a stored token");
            // none installed → device (even if the player once chose a wallet app)
            Assert.AreEqual(PhoneWallet.Kind.Device, PhoneWallet.Pick("devnet", false, false, false, false, none));
            Assert.AreEqual(PhoneWallet.Kind.Device, PhoneWallet.Pick("devnet", false, false, false, false, app));
            // linked → wallet app
            Assert.AreEqual(PhoneWallet.Kind.WalletApp, PhoneWallet.Pick("devnet", false, true, false, false, none));
            // the local stack keeps its dev wallet in development builds, unless the release pick is asked for
            Assert.AreEqual(PhoneWallet.Kind.Dev, PhoneWallet.Pick("local", true, false, false, true, none));
            Assert.AreEqual(PhoneWallet.Kind.WalletApp, PhoneWallet.Pick("local", true, false, true, true, none));
            Assert.AreEqual(PhoneWallet.Kind.Device, PhoneWallet.Pick("local", false, false, false, false, none), "release never uses the dev wallet");
        }

        [Test]
        public void ADeclineFallsBackToTheDeviceWalletWithOneLineAndIsRemembered()
        {
            Fresh();
            SessionKeyStore.DeleteBlob(MwaWalletSigner.TokenFile);
            PhoneWallet.SaveChoice(PhoneWallet.Choice.None);
            var probe = PhoneWallet.InstalledProbe;
            var connect = PhoneWallet.ConnectWalletApp;
            try
            {
                PhoneWallet.InstalledProbe = () => true;
                var asked = 0;
                PhoneWallet.ConnectWalletApp = () => { asked++; return Task.FromResult(((IWalletSigner)null, "failure: AuthorizationFailedException: user declined")); };
                Assert.AreEqual(PhoneWallet.Kind.WalletApp, PhoneWallet.For("devnet"), "installed, nothing chosen: the wallet app first");
                var (w, err) = PhoneWallet.Open("devnet").Result;
                Assert.IsNull(err);
                Assert.IsInstanceOf<DeviceWalletSigner>(w, "declined → the device wallet");
                Assert.AreEqual("Wallet app declined — playing with the device wallet", PhoneWallet.Notice);
                Assert.AreEqual(PhoneWallet.Choice.Device, PhoneWallet.SavedChoice, "a decline is remembered");
                Assert.AreEqual(PhoneWallet.Kind.Device, PhoneWallet.For("devnet"), "the next PLAY does not ask again");
                PhoneWallet.Open("devnet").Wait();
                Assert.AreEqual(1, asked);

                // the player switches back on the menu line: the wallet app is asked again, and it signs
                PhoneWallet.SaveChoice(PhoneWallet.Choice.WalletApp);
                var key = Ed25519Key.Generate();
                PhoneWallet.ConnectWalletApp = () => Task.FromResult(((IWalletSigner)new DevWalletSigner(key), (string)null));
                var (w2, _) = PhoneWallet.Open("devnet").Result;
                CollectionAssert.AreEqual(key.PublicKey, w2.PublicKey, "the wallet app's key plays");
            }
            finally
            {
                PhoneWallet.InstalledProbe = probe;
                PhoneWallet.ConnectWalletApp = connect;
                PhoneWallet.SaveChoice(PhoneWallet.Choice.None);
            }
        }

        [Test]
        public void TheChoiceSurvivesARestartAndNotFoundIsNotAChoice()
        {
            PhoneWallet.SaveChoice(PhoneWallet.Choice.Device);
            Assert.AreEqual(PhoneWallet.Choice.Device, PhoneWallet.SavedChoice, "stored (Keystore-wrapped blob on Android)");
            PhoneWallet.SaveChoice(PhoneWallet.Choice.WalletApp);
            Assert.AreEqual(PhoneWallet.Choice.WalletApp, PhoneWallet.SavedChoice);
            PhoneWallet.SaveChoice(PhoneWallet.Choice.None);
            Assert.AreEqual(PhoneWallet.Choice.None, PhoneWallet.SavedChoice);
            Assert.AreEqual("No wallet app found — playing with the device wallet", PhoneWallet.FallbackLine("no_wallet", "wallet app"));
            Assert.IsFalse(PhoneWallet.IsDecline("no_wallet"));
            Assert.IsFalse(PhoneWallet.IsDecline("timeout"));
            StringAssert.StartsWith("Seed Vault wallet did not answer", PhoneWallet.FallbackLine("timeout", "Seed Vault wallet"));
        }

        [Test]
        public void SeekerWordingOnlyOnASeeker()
        {
            // docs.solanamobile.com "Detecting Seeker users": Model "Seeker", Manufacturer "Solana Mobile Inc.", Brand "solanamobile"
            Assert.IsTrue(PhoneWallet.IsSeeker("Solana Mobile Inc.|Seeker|solanamobile"));
            Assert.IsTrue(PhoneWallet.IsSeeker("unknown|Seeker|solanamobile"));
            Assert.IsFalse(PhoneWallet.IsSeeker("Google|sdk_gphone64_arm64|google"), "the emulator");
            Assert.IsFalse(PhoneWallet.IsSeeker("Samsung|Seeker|samsung"), "a model name alone is not enough");
            Assert.IsFalse(PhoneWallet.IsSeeker(""));
            StringAssert.Contains("Seed Vault wallet", PhoneWallet.Describe(PhoneWallet.Kind.WalletApp, null, true));
            StringAssert.Contains("Wallet app", PhoneWallet.Describe(PhoneWallet.Kind.WalletApp, null, false));
            StringAssert.Contains("the Seed Vault wallet", PhoneWallet.Describe(PhoneWallet.Kind.Device, "E77C6rCDPchrTZFmEo4QJTv3VdCD5JVRFakqAkqaiYhG", true));
            StringAssert.Contains("no wallet app found", PhoneWallet.Describe(PhoneWallet.Kind.Device, null, false, false));
        }

        [Test]
        public void MwaAsksForDevnetAsFallRushArena()
        {
            var java = File.ReadAllText("Assets/Plugins/Android/FallRushMwa.java");
            StringAssert.Contains("ProtocolContract.CHAIN_SOLANA_DEVNET", java, "Seed Vault signs for devnet");
            StringAssert.Contains("Uri.parse(\"https://app.fallrush.fun\")", java);
            StringAssert.Contains("NAME = \"Fall Rush Arena\"", java);
            StringAssert.Contains("walletInstalled", java);
            var manifest = File.ReadAllText("Assets/Plugins/Android/AndroidManifest.xml");
            StringAssert.Contains("<queries>", manifest);
            StringAssert.Contains("android:scheme=\"solana-wallet\"", manifest);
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
