using System;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using Chaos.NaCl;
using FallRush.Mobile;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Net;
using FallRush.Mobile.Wallet;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>A11 Step 0 / Step 1 (docs/arena/reviews/MOBILE-REVIEW.md): B2, B4–B6, S1–S5, S10, S11.</summary>
    public sealed class MobileSecurityTests
    {
        private const string MobileDir = "Assets/_Game/Scripts/Mobile";

        private static string Hex(byte[] b) => string.Concat(b.Select(x => x.ToString("x2")));

        private static byte[] Unhex(string h) => Enumerable.Range(0, h.Length / 2).Select(i => Convert.ToByte(h.Substring(i * 2, 2), 16)).ToArray();

        private static string[] Sources() =>
            Directory.GetFiles(MobileDir, "*.cs", SearchOption.AllDirectories)
                .Where(p => !p.Replace('\\', '/').Contains("/Tests/") && !p.Replace('\\', '/').Contains("/ThirdParty/") && !p.Replace('\\', '/').Contains("/Editor/"))
                .ToArray();

        // ---------- S2: no debug trigger reachable in a release build ----------

        [Test]
        public void OnlyMobileDebugReadsLaunchArgumentsOrTheIntent()
        {
            var bad = Sources().Where(p => !p.EndsWith("MobileDebug.cs", StringComparison.Ordinal))
                .Where(p => Regex.IsMatch(File.ReadAllText(p), @"GetCommandLineArgs|getStringExtra|getIntent|IntentArgs\("))
                .ToArray();
            CollectionAssert.IsEmpty(bad, "launch arguments / Intent extras read outside MobileDebug");
            var url = Sources().Where(p => !p.EndsWith("MobileDeepLinks.cs", StringComparison.Ordinal))
                .Where(p => File.ReadAllText(p).Contains("absoluteURL")).ToArray();
            CollectionAssert.IsEmpty(url, "only MobileDeepLinks reads the link, and only through Parse (kind + id)");
        }

        [Test]
        public void MobileDebugIsEmptyOutsideDevelopmentBuilds()
        {
            var src = File.ReadAllText(Path.Combine(MobileDir, "Core/MobileDebug.cs")).Replace("\r", "");
            var block = src.IndexOf("#if DEVELOPMENT_BUILD || UNITY_EDITOR\n        private static string[] _all;", StringComparison.Ordinal);
            Assert.Greater(block, 0, "the argument readers sit in one DEVELOPMENT_BUILD block");
            foreach (Match m in Regex.Matches(src, @"GetCommandLineArgs|getStringExtra"))
                Assert.Greater(m.Index, block, "argument read outside the DEVELOPMENT_BUILD block");
            StringAssert.Contains("#else\n            false;", src, "IsDevelopment must be false in release");
            StringAssert.Contains("#endif\n            return null;", src, "Value() is null in release");
        }

        /// <summary>Each debug trigger's boot hook is compiled only into Android development players.</summary>
        [TestCase("Core/MobileParityTest.cs", "Boot")]
        [TestCase("Core/MobileWalletTest.cs", "Boot")]
        [TestCase("Core/MobileNotify.cs", "SelfTest")]
        [TestCase("Core/MobilePlay.cs", "AutoPlay")]
        [TestCase("Watch/MobileArenaWatchDev.cs", "AutoWatch")]
        [TestCase("Core/MobileCrowdTest.cs", "Hook")]
        public void DebugHooksAreDevelopmentOnly(string file, string hook)
        {
            var src = File.ReadAllText(Path.Combine(MobileDir, file)).Replace("\r", "");
            var at = src.IndexOf("private static void " + hook + "()", StringComparison.Ordinal);
            Assert.Greater(at, 0, hook);
            var guard = src.LastIndexOf("#if UNITY_ANDROID && DEVELOPMENT_BUILD", at, StringComparison.Ordinal);
            var end = src.LastIndexOf("#endif", at, StringComparison.Ordinal);
            Assert.Greater(guard, end, $"{file}: {hook} must sit inside #if UNITY_ANDROID && DEVELOPMENT_BUILD");
        }

        [Test]
        public void RelayKeysPathNeedsADevelopmentBuild()
        {
            StringAssert.Contains("MobileDebug.IsDevelopment && MobileDebug.Has(RelayKeysArg)", File.ReadAllText(Path.Combine(MobileDir, "Core/MobileBoot.cs")));
        }

        // ---------- B2: boot hooks only for Android targets ----------

        [Test]
        public void EveryBootHookIsAndroidOnly()
        {
            foreach (var p in Sources())
            {
                var src = File.ReadAllText(p).Replace("\r", "");
                foreach (Match m in Regex.Matches(src, @"\[RuntimeInitializeOnLoadMethod[^\]]*\]\s*private static void (\w+)\(\)\s*\{"))
                {
                    // either the attribute sits inside an #if UNITY_ANDROID… block, or the body starts with one
                    var guard = src.LastIndexOf("#if UNITY_ANDROID", m.Index, StringComparison.Ordinal);
                    var end = src.LastIndexOf("#endif", m.Index, StringComparison.Ordinal);
                    var body = src.Substring(m.Index + m.Length, Math.Min(200, src.Length - m.Index - m.Length)).TrimStart();
                    Assert.IsTrue(guard > end || body.StartsWith("#if UNITY_ANDROID", StringComparison.Ordinal),
                        $"{Path.GetFileName(p)}: {m.Groups[1].Value} runs outside Android");
                }
            }
        }

        // ---------- S1: the relay pin comes from the shipped config ----------

        [Test]
        public void RelayPinComesFromTheConfigAndDevOnlyIsDevOnly()
        {
            var local = File.ReadAllText(Path.Combine(MobileDir, "Config/chain-local-arena.json"));
            Assert.AreEqual("ws://127.0.0.1:8788/", MobileProfile.RelayOf(local, true));
            Assert.IsNull(MobileProfile.RelayOf(local, false), "a devOnly config gives no relay in a release build");
            Assert.AreEqual("wss://r.example/", MobileProfile.RelayOf("{\"mobile\":{\"relay\":\"wss://r.example/\"}}", false));
            Assert.IsNull(MobileProfile.RelayOf("{\"rollup\":{}}", true));
            Assert.IsNull(MobileProfile.RelayOf("not json", true));
        }

        [Test]
        public void PhoneTargetArgPicksTheLocalStackWithoutTheSharedSession()
        {
            // A11 G4: a development build ships devnet + local; devnet is the default, so the local quick play pins local
            Assert.AreEqual("devnet", MobileProfile.PickTarget("devnet", null, null));
            Assert.AreEqual("local", MobileProfile.PickTarget("devnet", null, " Local "));
            Assert.AreEqual("local", MobileProfile.PickTarget("devnet", "local", "devnet"), "-fallrushOnchain wins");
            Assert.AreEqual("devnet", MobileProfile.PickTarget("devnet", "", "  "));
            Assert.AreEqual("-fallrushPhoneTarget", MobileProfile.PhoneTargetArg);
        }

        [Test]
        public void ReleaseBuildsStageNoDevOnlyOrCleartextConfig()
        {
            var local = File.ReadAllText(Path.Combine(MobileDir, "Config/chain-local-arena.json"));
            Assert.IsNull(FallRush.Mobile.Editor.MobileBuild.CheckStagedConfig(local, true, out var skip));
            Assert.IsTrue(skip, "devOnly is not staged into a release");
            Assert.IsNull(FallRush.Mobile.Editor.MobileBuild.CheckStagedConfig(local, false, out skip));
            Assert.IsFalse(skip);
            const string ok = "{\"mobile\":{\"relay\":\"wss://r.example/\"},\"rollup\":{\"erHttp\":\"https://er.example\",\"baseHttp\":\"https://api.devnet.solana.com\"}}";
            Assert.IsNull(FallRush.Mobile.Editor.MobileBuild.CheckStagedConfig(ok, true, out _));
            Assert.IsNotNull(FallRush.Mobile.Editor.MobileBuild.CheckStagedConfig(ok.Replace("wss://", "ws://"), true, out _));
            Assert.IsNotNull(FallRush.Mobile.Editor.MobileBuild.CheckStagedConfig(ok.Replace("https://er.", "http://er."), true, out _));
            Assert.IsNotNull(FallRush.Mobile.Editor.MobileBuild.CheckStagedConfig(ok.Replace("r.example", "relay.fallrush.fun"), true, out _));
            Assert.IsNull(FallRush.Mobile.Editor.MobileBuild.CheckStagedConfig(ok.Replace("wss://r.example/", "wss://app.fallrush.fun/relay"), true, out _), "FIN-07 release relay");
            Assert.IsNotNull(FallRush.Mobile.Editor.MobileBuild.CheckStagedConfig("{\"rollup\":{}}", true, out _), "no mobile section");
        }

        [Test]
        public void TheDevnetReleaseConfigStagesWithTheAppRelayAndGateway()
        {
            var devnet = File.ReadAllText(Path.Combine(MobileDir, "Config/chain-devnet-arena.json"));
            Assert.IsNull(FallRush.Mobile.Editor.MobileBuild.CheckStagedConfig(devnet, true, out var skip));
            Assert.IsFalse(skip, "the devnet config ships in a release");
            Assert.AreEqual(LiveGuard.AppRelay, MobileProfile.RelayOf(devnet, false));
            Assert.AreEqual(LiveGuard.AppGateway, MobileProfile.GatewayOf(devnet, false));
            StringAssert.DoesNotContain("localhost", devnet);
            StringAssert.DoesNotContain("127.0.0.1", devnet);
            StringAssert.DoesNotContain("http://", devnet);
            StringAssert.DoesNotContain("ws://", devnet.Replace("wss://", ""));
        }

        [Test]
        public void TheReleaseNetworkPolicyHasNoCleartext()
        {
            var dev = File.ReadAllText(FallRush.Mobile.Editor.MobileBuild.NetPolicy);
            StringAssert.Contains("cleartextTrafficPermitted=\"true\"", dev, "dev keeps loopback for adb reverse");
            var rel = FallRush.Mobile.Editor.MobileBuild.ReleaseNetPolicy(dev);
            StringAssert.DoesNotContain("cleartextTrafficPermitted=\"true\"", rel);
            StringAssert.DoesNotContain("<domain>", rel);
            StringAssert.Contains("<base-config cleartextTrafficPermitted=\"false\">", rel);
            StringAssert.Contains("<certificates src=\"system\" />", rel);
        }

        // ---------- B6 ----------

        [Test]
        public void FfiPrecheckRefusesMissingOrForeignLibraries()
        {
            StringAssert.Contains("missing", FallRush.Mobile.Editor.MobileBuild.CheckFfi("Assets/nope/librush_core.so"));
            var tmp = Path.GetTempFileName();
            try
            {
                File.WriteAllBytes(tmp, new byte[128]);
                StringAssert.Contains("not an ARM64 ELF", FallRush.Mobile.Editor.MobileBuild.CheckFfi(tmp));
            }
            finally { File.Delete(tmp); }

            if (File.Exists(FallRush.Mobile.Editor.MobileBuild.FfiPath)) // gitignored: present after scripts/m0-build-android-ffi.sh
                Assert.IsNull(FallRush.Mobile.Editor.MobileBuild.CheckFfi(FallRush.Mobile.Editor.MobileBuild.FfiPath));
        }

        // ---------- S4 / S3: the key store ----------

        private static SessionKeyStore.MemoryFiles Fresh()
        {
            var f = new SessionKeyStore.MemoryFiles();
            SessionKeyStore.Files = f;
            return f;
        }

        [Test]
        public void MissingKeyIsCreatedAndThenReused()
        {
            Fresh();
            var a = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
            var b = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
            Assert.IsNotNull(a);
            CollectionAssert.AreEqual(a.PublicKey, b.PublicKey);
        }

        [Test]
        public void UndecryptableKeyIsSetAsideNeverOverwritten()
        {
            var f = Fresh();
            var a = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
            var name = SessionKeyStore.FileOf(SessionKeyStore.Role.Session);
            f.FailNext.Add(name); // a transient Keystore error
            Assert.IsNull(SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session), "fail closed");
            StringAssert.Contains("could not be unlocked", SessionKeyStore.LastError);
            Assert.IsFalse(f.Exists(name), "moved aside");
            Assert.AreEqual(1, f.List(name + ".aside-").Length, "kept, not deleted");
            // next attempt: the aside copy decrypts again → the SAME key comes back (no new key, no lost funds)
            var c = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
            CollectionAssert.AreEqual(a.PublicKey, c.PublicKey);
            Assert.AreEqual(0, f.List(name + ".aside-").Length);
        }

        [Test]
        public void PermanentlyBrokenKeyBlocksANewKeyUntilStartOver()
        {
            var f = Fresh();
            var name = SessionKeyStore.FileOf(SessionKeyStore.Role.Session);
            f.Map[name] = (new byte[32], "wrong-role", 1); // a blob bound to another role (AAD): never decrypts
            Assert.IsNull(SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session));
            Assert.IsNull(SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session), "red team A5: no quiet replacement");
            StringAssert.Contains("START OVER", SessionKeyStore.LastError);
            SessionKeyStore.AllowFreshKeyOnce(SessionKeyStore.Role.Session);
            var k = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
            Assert.IsNotNull(k, "after the player chose start over");
            Assert.AreEqual(1, f.List(name + ".aside-").Length, "the broken blob is still there");
        }

        [Test]
        public void InterruptedRotationIsFinishedNotReplaced()
        {
            var f = Fresh();
            SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
            var p = SessionKeyStore.LoadOrCreatePending();
            Assert.IsNull(SessionKeyStore.PromotePending());
            // simulate a crash after "cur.next" was written and the old key retired, before the rename
            var cur = SessionKeyStore.FileOf(SessionKeyStore.Role.Session);
            Assert.IsNull(f.Move(cur, cur + ".next"));
            var k = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
            CollectionAssert.AreEqual(p.PublicKey, k.PublicKey, "the promoted key, not a fresh one");
        }

        [Test]
        public void ErBlockhashNeverComesFromTheRelay()
        {
            var src = File.ReadAllText(Path.Combine(MobileDir, "Net/SignedRelayTransport.cs"));
            var bh = src.Substring(src.IndexOf("case \"bh\":", StringComparison.Ordinal), 600);
            StringAssert.DoesNotContain("_erBh =", bh.Substring(0, bh.IndexOf("return;", StringComparison.Ordinal)), "red team A1");
            StringAssert.Contains("_erBh = await ErRpc.LatestBlockhash()", src);
            StringAssert.DoesNotContain("MiniJson.Str(m, \"er\")", src);
        }

        [Test]
        public void SaveNeverOverwritesAnExistingKeyFile()
        {
            var f = Fresh();
            Assert.IsNull(f.SaveNew("k", new byte[32], "a"));
            Assert.AreEqual("exists", f.SaveNew("k", new byte[32], "a"));
        }

        [Test]
        public void RotationPromotesOnlyThePendingKeyAndKeepsTheOld()
        {
            var f = Fresh();
            var old = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
            var p1 = SessionKeyStore.LoadOrCreatePending();
            var p2 = SessionKeyStore.LoadOrCreatePending();
            CollectionAssert.AreEqual(p1.PublicKey, p2.PublicKey, "an unconfirmed rotation reuses its candidate");
            CollectionAssert.AreNotEqual(old.PublicKey, p1.PublicKey);
            Assert.IsNull(SessionKeyStore.PromotePending());
            var now = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
            CollectionAssert.AreEqual(p1.PublicKey, now.PublicKey);
            Assert.IsFalse(SessionKeyStore.HasPending);
            Assert.AreEqual(1, f.List(SessionKeyStore.FileOf(SessionKeyStore.Role.Session) + ".replaced-").Length, "the old seed is kept");
        }

        [Test]
        public void CreateThrottleSurvivesARestart()
        {
            var path = Path.GetTempFileName();
            try
            {
                File.WriteAllText(path, "");
                Assert.IsNull(new CreateThrottle(path).TryTake(1000));
                Assert.IsNotNull(new CreateThrottle(path).TryTake(1030), "a new throttle (restart) still sees the last create");
                var t = new CreateThrottle(path);
                for (var i = 1; i < CreateThrottle.PerHour; i++)
                    Assert.IsNull(t.TryTake(1000 + 61 * i));
                Assert.IsNotNull(new CreateThrottle(path).TryTake(1000 + 61 * 10), "5 per hour");
                Assert.IsNull(new CreateThrottle(path).TryTake(1000 + 3600 + 61 * 5));
                Assert.IsNotNull(new CreateThrottle(path).TryTake(10), "clock moved backwards = just now");
            }
            finally { File.Delete(path); }
        }

        [Test]
        public void SessionTokenDecodesAndChecksSignerWalletTargetAndExpiry()
        {
            var d = new byte[SessionTokenV2.Length];
            SessionTokenV2.Discriminator.CopyTo(d, 0);
            var wallet = Enumerable.Repeat((byte)1, 32).ToArray();
            var target = Enumerable.Repeat((byte)2, 32).ToArray();
            var signer = Enumerable.Repeat((byte)3, 32).ToArray();
            wallet.CopyTo(d, 8);
            target.CopyTo(d, 40);
            signer.CopyTo(d, 72);
            BitConverter.GetBytes(5000L).CopyTo(d, 136);
            var t = SessionTokenV2.Decode(d);
            Assert.IsTrue(t.ValidFor(signer, wallet, target, 4000, 300));
            Assert.IsFalse(t.ValidFor(signer, wallet, target, 4800, 300), "margin");
            Assert.IsFalse(t.ValidFor(signer, wallet, target, 5000, 0), "expired when now >= valid_until");
            Assert.IsFalse(t.ValidFor(wallet, wallet, target, 0, 0), "signer");
            Assert.IsFalse(t.ValidFor(signer, signer, target, 0, 0), "wallet");
            d[0] ^= 1;
            Assert.IsNull(SessionTokenV2.Decode(d));
        }

        // ---------- S5: the relay-hello proof matches the relay's fixture ----------

        [Test]
        public void HelloProofIsByteEqualToTheRelayFixture()
        {
            var f = MiniJson.Parse(File.ReadAllText("../tools/mobile-relay/fixtures/hello_v2.json"));
            var session = new Ed25519Key(Unhex(MiniJson.Str(MiniJson.Get(f, "session"), "seed")));
            var wallet = new Ed25519Key(Unhex(MiniJson.Str(MiniJson.Get(f, "wallet"), "seed")));
            Assert.AreEqual(MiniJson.Str(MiniJson.Get(f, "session"), "pubkey"), session.Address);
            var nonce = Unhex(MiniJson.Str(MiniJson.Get(f, "nonce"), "hex"));
            var msg = SignedRelayTransport.HelloMessage(nonce, wallet.PublicKey, session.PublicKey);
            Assert.AreEqual(MiniJson.Str(f, "message"), Hex(msg));
            Assert.AreEqual(MiniJson.Str(MiniJson.Get(f, "sig"), "hex"), Hex(session.Sign(msg)));
            Assert.AreEqual(0xFF, msg[0], "never a transaction message");
            var hello = MiniJson.Parse(SignedRelayTransport.HelloJson(nonce, wallet.PublicKey, session));
            Assert.AreEqual(2.0, MiniJson.Get(hello, "v"));
            Assert.AreEqual(MiniJson.Str(MiniJson.Get(f, "sig"), "b58"), MiniJson.Str(hello, "sig"));
        }

        // ---------- B1 ----------

        [Test]
        public void GateModeReadFromTheArenaTail()
        {
            var a = new byte[1624];
            Assert.AreEqual(0, SignedRelayTransport.GateModeOf(a, 1432));
            a[1432] = 1;
            Assert.AreEqual(1, SignedRelayTransport.GateModeOf(a, 1432));
            Assert.AreEqual(0, SignedRelayTransport.GateModeOf(new byte[1432], 1432), "no gated tail = REALTIME");
            Assert.AreEqual(1, SignedRelayTransport.GateModeOf(null, 1432), "no account = refuse");
        }

        [TestCase("{\"InstructionError\":[0,{\"Custom\":6113}]}", "AI-agent match")]
        [TestCase("custom program error: 0x17e1", "AI-agent match")] // 0x17e1 = 6113
        [TestCase("join_lobby failed: {\"Custom\":6023}", "took that seat")]
        [TestCase("{\"weird\":true}", "Something went wrong")]
        public void ProgramErrorsInPlainLanguage(string raw, string want) => StringAssert.Contains(want, ChainErrors.Explain(raw));

        // ---------- S11: the vendored Ed25519 against RFC 8032 §7.1 ----------

        [TestCase("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60", "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a", "",
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b")]
        [TestCase("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb", "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c", "72",
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00")]
        [TestCase("c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7", "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025", "af82",
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a")]
        public void Ed25519MatchesRfc8032(string sk, string pk, string msg, string sig)
        {
            var k = new Ed25519Key(Unhex(sk));
            Assert.AreEqual(pk, Hex(k.PublicKey));
            var s = k.Sign(Unhex(msg));
            Assert.AreEqual(sig, Hex(s));
            Assert.IsTrue(Ed25519.Verify(s, Unhex(msg), k.PublicKey));
            s[0] ^= 1;
            Assert.IsFalse(Ed25519.Verify(s, Unhex(msg), k.PublicKey));
        }

        [Test]
        public void VendoredVerifyIsNotUsedByAppCode()
        {
            // Chaos.NaCl's Verify lacks canonical-S / small-order checks: the phone only signs; verification is the relay's
            // (node:crypto) and the chain's. Keep it that way.
            // Allowed: MobileWalletTest (the M0 wallet kill test checks the wallet's signMessage result; its boot hook only
            // exists in development builds, DebugHooksAreDevelopmentOnly).
            var users = Sources().Where(p => !p.EndsWith("MobileWalletTest.cs", StringComparison.Ordinal))
                .Where(p => Regex.IsMatch(File.ReadAllText(p), @"Ed25519\.Verify\(")).ToArray();
            CollectionAssert.IsEmpty(users);
            Assert.IsFalse(File.Exists(Path.Combine(MobileDir, "ThirdParty/ChaosNaCl/Internal/Salsa/replace regex.txt")), "stray vendored file");
        }
    }
}
