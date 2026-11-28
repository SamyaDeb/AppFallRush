using System;
using System.IO;
using System.Linq;
using UnityEditor;
using UnityEditor.Build;
using UnityEditor.Build.Reporting;
using UnityEngine;

namespace FallRush.Mobile.Editor
{
    /// <summary>
    /// W11 Android builds (batch, Editor closed; run under scripts/heavy-lock.sh):
    /// <code>
    /// Unity -batchmode -nographics -quit -projectPath client-unity -buildTarget Android -executeMethod FallRush.Mobile.Editor.MobileBuild.AndroidDev
    /// </code>
    /// Only Android PlayerSettings are touched (per-platform keys), so WebGL / server builds are unaffected.
    /// The development build stages the full golden vector files into StreamingAssets/m0vectors for the
    /// <see cref="MobileParityTest"/> and always removes them afterwards (they never reach a WebGL build).
    /// </summary>
    public static class MobileBuild
    {
        public const string ApplicationId = "com.fallrusharena.app"; // PROVISIONAL (MD-08): permanent once on a store
        public const string ProductName = "Fall Rush Arena";
        public const string DevOut = "Builds/Android/FallRushArena-dev.apk";
        private const string VectorsSrc = "../crates/rush-core/tests/vectors";
        private static readonly string VectorsDst = Path.Combine("Assets/StreamingAssets", MobileParityTest.Folder);
        private const string ConfigSrc = "Assets/_Game/Scripts/Mobile/Config";
        /// <summary>MD-04: the phone's own chain configs (what it signs against), staged for Android builds only.</summary>
        private static readonly string ConfigDst = Path.Combine("Assets/StreamingAssets", FallRush.Mobile.Net.MobileChainConfig.Folder);

        [MenuItem("Fall Rush/Mobile/Android APK (development)")]
        public static void AndroidDevMenu() => BuildDev(exit: false);

        public static void AndroidDev() => BuildDev(exit: true);

        public const string ReleaseOut = "Builds/Android/FallRushArena-release.apk";

        /// <summary>
        /// M5 signed release APK. The keystore path / alias / passwords come only from the environment
        /// (FRA_KEYSTORE, FRA_KEYSTORE_PASS, FRA_KEY_ALIAS, FRA_KEY_PASS; scripts/m5-android-release.sh sources them
        /// from ~/.config/fall-rush/android/release.env). They are set in memory for this build and cleared after, so
        /// nothing about the key is written to ProjectSettings. Non-development, no test vectors staged.
        /// </summary>
        /// <summary>M5 / S7: the network policy. Development builds keep cleartext to loopback (adb reverse); the release
        /// APK ships the same file with the loopback domain-config cut out, so cleartext is off for every host.</summary>
        public const string NetPolicy = "Assets/Plugins/Android/FallRushRes.androidlib/res/xml/network_security_config.xml";

        /// <summary>Pure (EditMode-tested): the release policy text: the dev policy without any cleartext domain-config.</summary>
        public static string ReleaseNetPolicy(string dev)
        {
            var r = System.Text.RegularExpressions.Regex.Replace(dev, @"\s*<domain-config cleartextTrafficPermitted=""true"">.*?</domain-config>", "",
                System.Text.RegularExpressions.RegexOptions.Singleline);
            if (r.Contains("cleartextTrafficPermitted=\"true\"") || !r.Contains("<base-config cleartextTrafficPermitted=\"false\">"))
                throw new BuildFailedException("release network policy: cleartext still permitted");
            return r;
        }

        /// <summary>M5: StreamingAssets entries only the WebGL player reads (the browser bundle and its chain configs, which
        /// name loopback endpoints and the live program). The release APK leaves them out: moved under Builds/ for the
        /// build and moved back after (and at the start of the next build if one crashed in between).</summary>
        public static readonly string[] WebGlOnlyStreaming = { "chain", "fallrush-chain.js", "fallrush-tee.js", "rush_core.wasm" };
        private const string HiddenStreaming = "Builds/release-hidden-streaming";

        private static void HideWebGlStreaming(bool hide)
        {
            Directory.CreateDirectory(HiddenStreaming);
            foreach (var n in WebGlOnlyStreaming)
                foreach (var name in new[] { n, n + ".meta" })
                {
                    var live = Path.Combine("Assets/StreamingAssets", name);
                    var away = Path.Combine(HiddenStreaming, name);
                    var (from, to) = hide ? (live, away) : (away, live);
                    if (Directory.Exists(from) && !Directory.Exists(to))
                        Directory.Move(from, to);
                    else if (File.Exists(from) && !File.Exists(to))
                        File.Move(from, to);
                }
        }

        public static void AndroidRelease()
        {
            HideWebGlStreaming(false); // a crashed earlier release build left them out
            var ok = false;
            var oldProduct = PlayerSettings.productName;
            string devPolicy = null;
            string Env(string k) => Environment.GetEnvironmentVariable(k);
            try
            {
                var ks = Env("FRA_KEYSTORE");
                if (string.IsNullOrEmpty(ks) || !File.Exists(ks) || string.IsNullOrEmpty(Env("FRA_KEYSTORE_PASS")))
                    throw new Exception("release keystore env not set (FRA_KEYSTORE / FRA_KEYSTORE_PASS)");
                Precheck();
                ApplyAndroidSettings();
                // M5 / B9: release builds strip managed code harder (Medium by default; FRA_STRIP=Low|Medium|High to
                // measure). The Android-only preserve list is MobileLinkerPreserve (never an Assets/link.xml: WebGL
                // would read it too). Dev builds stay Low (debugging).
                var strip = Env("FRA_STRIP") ?? "Medium";
                PlayerSettings.SetManagedStrippingLevel(NamedBuildTarget.Android,
                    strip == "High" ? ManagedStrippingLevel.High : strip == "Low" ? ManagedStrippingLevel.Low : ManagedStrippingLevel.Medium);
                Debug.Log("[mbuild] release managed stripping " + PlayerSettings.GetManagedStrippingLevel(NamedBuildTarget.Android));
                PlayerSettings.productName = ProductName;
                StageConfigs(release: true);
                HideWebGlStreaming(true);
                AssetDatabase.Refresh();
                Debug.Log("[mbuild] release leaves out the WebGL-only StreamingAssets: " + string.Join(", ", WebGlOnlyStreaming));
                devPolicy = File.ReadAllText(NetPolicy);
                File.WriteAllText(NetPolicy, ReleaseNetPolicy(devPolicy));
                Debug.Log("[mbuild] release network policy: cleartext off for every host");
                PlayerSettings.Android.useCustomKeystore = true;
                PlayerSettings.Android.keystoreName = ks;
                PlayerSettings.Android.keystorePass = Env("FRA_KEYSTORE_PASS");
                PlayerSettings.Android.keyaliasName = Env("FRA_KEY_ALIAS") ?? "fallrusharena";
                PlayerSettings.Android.keyaliasPass = Env("FRA_KEY_PASS") ?? Env("FRA_KEYSTORE_PASS");
                var scenes = global::Build.ClientScenes.Where(File.Exists).ToArray();
                Directory.CreateDirectory(Path.GetDirectoryName(ReleaseOut));
                Debug.Log($"[mbuild] start android-release scenes={scenes.Length} out={ReleaseOut}");
                var report = BuildPipeline.BuildPlayer(new BuildPlayerOptions
                {
                    scenes = scenes, locationPathName = ReleaseOut, target = BuildTarget.Android,
                    targetGroup = BuildTargetGroup.Android, options = BuildOptions.None,
                });
                foreach (var step in report.steps)
                    foreach (var m in step.messages.Where(m => m.type == LogType.Error || m.type == LogType.Exception))
                        Debug.Log($"[mbuild] report {m.type} in '{step.name}': {m.content.Split('\n')[0]}");
                var s = report.summary;
                Debug.Log($"[mbuild] result android-release {s.result} time={s.totalTime.TotalSeconds:F0}s size={s.totalSize} errors={s.totalErrors}");
                ok = s.result == BuildResult.Succeeded;
            }
            catch (Exception e)
            {
                Debug.LogError("[mbuild] FAILED: " + e.Message);
            }
            finally
            {
                if (devPolicy != null)
                    File.WriteAllText(NetPolicy, devPolicy);
                HideWebGlStreaming(false);
                PlayerSettings.Android.useCustomKeystore = false;
                PlayerSettings.Android.keystoreName = string.Empty;
                PlayerSettings.Android.keystorePass = string.Empty;
                PlayerSettings.Android.keyaliasName = string.Empty;
                PlayerSettings.Android.keyaliasPass = string.Empty;
                PlayerSettings.SetManagedStrippingLevel(NamedBuildTarget.Android, ManagedStrippingLevel.Low); // back to the committed setting
                UnstageVectors();
                PlayerSettings.productName = oldProduct;
                AssetDatabase.SaveAssets();
            }

            EditorApplication.Exit(ok ? 0 : 1);
        }

        public static void ApplyAndroidSettings()
        {
            var t = NamedBuildTarget.Android;
            PlayerSettings.SetApplicationIdentifier(t, ApplicationId);
            PlayerSettings.SetScriptingBackend(t, ScriptingImplementation.IL2CPP);
            PlayerSettings.Android.targetArchitectures = AndroidArchitecture.ARM64;
            PlayerSettings.Android.minSdkVersion = AndroidSdkVersions.AndroidApiLevel26;
            PlayerSettings.Android.targetSdkVersion = AndroidSdkVersions.AndroidApiLevelAuto;
            PlayerSettings.SetManagedStrippingLevel(t, ManagedStrippingLevel.Low);
            // disk budget (8 GB / 228 GB Mac): IL2CPP's Debug config + symbols left ~12 GB in Library/Bee for one build.
            // Release C++ keeps it to a few GB; the APK stays a Development
            // build (profiler, logs, script debugging).
            PlayerSettings.SetIl2CppCompilerConfiguration(t, Il2CppCompilerConfiguration.Release);
            // OptimizeSpeed (Unity's default): OptimizeSize + -Os crashed NDK r27c clang (signal 11, "AArch64 Pointer
            // Authentication" pass on MapInfo.BuildHazards in FallRush.Net__1.cpp), see MD-10
            PlayerSettings.SetIl2CppCodeGeneration(t, Il2CppCodeGeneration.OptimizeSpeed);
            // M1: landscape only (both ways); these are mobile-only settings, WebGL ignores them
            PlayerSettings.defaultInterfaceOrientation = UIOrientation.AutoRotation;
            PlayerSettings.allowedAutorotateToPortrait = false;
            PlayerSettings.allowedAutorotateToPortraitUpsideDown = false;
            PlayerSettings.allowedAutorotateToLandscapeLeft = true;
            PlayerSettings.allowedAutorotateToLandscapeRight = true;
        }

        private static void BuildDev(bool exit)
        {
            var ok = false;
            var oldProduct = PlayerSettings.productName;
            try
            {
                Precheck();
                ApplyAndroidSettings();
                PlayerSettings.productName = ProductName;
                StageVectors();
                var scenes = global::Build.ClientScenes.Where(File.Exists).ToArray();
                Directory.CreateDirectory(Path.GetDirectoryName(DevOut));
                var options = new BuildPlayerOptions
                {
                    scenes = scenes,
                    locationPathName = DevOut,
                    target = BuildTarget.Android,
                    targetGroup = BuildTargetGroup.Android,
                    options = BuildOptions.Development | BuildOptions.AllowDebugging,
                };
                Debug.Log($"[mbuild] start android-dev scenes={string.Join(",", scenes)} out={DevOut}");
                var report = BuildPipeline.BuildPlayer(options);
                var s = report.summary;
                foreach (var step in report.steps)
                    foreach (var m in step.messages.Where(m => m.type == LogType.Error || m.type == LogType.Exception))
                        Debug.Log($"[mbuild] report {m.type} in '{step.name}': {m.content.Split('\n')[0]}");
                Debug.Log($"[mbuild] result android-dev {s.result} time={s.totalTime.TotalSeconds:F0}s size={s.totalSize} errors={s.totalErrors}");
                ok = s.result == BuildResult.Succeeded;
            }
            catch (Exception e)
            {
                Debug.LogError("[mbuild] FAILED: " + e);
            }
            finally
            {
                UnstageVectors();
                PlayerSettings.productName = oldProduct; // the shared product name stays as it was (WebGL unchanged)
                AssetDatabase.SaveAssets();
            }

            if (exit)
                EditorApplication.Exit(ok ? 0 : 1);
            else if (!ok)
                throw new BuildFailedException("Android build failed (see [mbuild] lines).");
        }

        public const string FfiPath = "Assets/Plugins/Android/arm64-v8a/librush_core.so";

        /// <summary>FFI entry points the client and the Mobile self-tests call (B6: a build without them is refused).</summary>
        public static readonly string[] FfiExports = { "rc_init", "rc_set_world", "rc_step", "rc_step_part", "rc_world_bytes", "rc_hash", "rc_vectors", "rc_hazards" };

        /// <summary>B4 + B6: start from a clean StreamingAssets (a killed build can leave staged files behind) and refuse
        /// to build without the ARM64 rush-core (librush_core.so is gitignored: a fresh clone has none).</summary>
        private static void Precheck()
        {
            UnstageVectors();
            var why = CheckFfi(FfiPath);
            if (why != null)
                throw new BuildFailedException(why + " (build it: bash scripts/m0-build-android-ffi.sh, or use scripts/m1-android-build.sh)");
        }

        /// <summary>Null when <paramref name="path"/> is an ARM64 ELF shared library exporting <see cref="FfiExports"/>.</summary>
        public static string CheckFfi(string path)
        {
            if (!File.Exists(path))
                return $"B6: {path} is missing";
            var b = File.ReadAllBytes(path);
            // ELF magic, 64-bit (EI_CLASS 2), little endian (EI_DATA 1), ET_DYN (3), EM_AARCH64 (0xB7)
            if (b.Length < 64 || b[0] != 0x7f || b[1] != (byte)'E' || b[2] != (byte)'L' || b[3] != (byte)'F' || b[4] != 2 || b[5] != 1
                || BitConverter.ToUInt16(b, 16) != 3 || BitConverter.ToUInt16(b, 18) != 0xB7)
                return $"B6: {path} is not an ARM64 ELF shared library";
            var text = System.Text.Encoding.ASCII.GetString(b);
            var missing = FfiExports.Where(e => text.IndexOf("\0" + e + "\0", StringComparison.Ordinal) < 0).ToArray();
            return missing.Length == 0 ? null : $"B6: {path} lacks exports {string.Join(", ", missing)}";
        }

        private static void StageVectors()
        {
            Directory.CreateDirectory(VectorsDst);
            foreach (var f in MobileParityTest.VectorFiles)
                File.Copy(Path.Combine(VectorsSrc, f), Path.Combine(VectorsDst, f), true);
            StageConfigs(release: false);
        }

        /// <summary>MD-04 / S1 / S7: stage the phone chain configs. A release build never ships a <c>devOnly</c> config (the
        /// local stack over loopback) and refuses a config whose pinned relay is not wss:// or whose RPCs are not https://.</summary>
        private static void StageConfigs(bool release)
        {
            Directory.CreateDirectory(ConfigDst);
            var staged = 0;
            foreach (var f in Directory.GetFiles(ConfigSrc, "*.json"))
            {
                var text = File.ReadAllText(f);
                var why = CheckStagedConfig(text, release, out var skip);
                if (why != null)
                    throw new BuildFailedException($"{Path.GetFileName(f)}: {why}");
                if (skip)
                {
                    Debug.Log($"[mbuild] {Path.GetFileName(f)}: devOnly, not staged into a release build");
                    continue;
                }

                File.Copy(f, Path.Combine(ConfigDst, Path.GetFileName(f)), true);
                staged++;
            }

            // FRA_RELEASE_NO_CHAIN=1: a release APK with no chain target at all (the S2 release-surface test on the phone)
            if (release && staged == 0 && Environment.GetEnvironmentVariable("FRA_RELEASE_NO_CHAIN") != "1")
                throw new BuildFailedException("no release chain config (Mobile/Config/chain-devnet-arena.json with a wss:// relay) to ship: the app could not play (FRA_RELEASE_NO_CHAIN=1 builds one without on-chain play)");
            AssetDatabase.Refresh();
        }

        /// <summary>Pure (EditMode-tested): null when the config may be staged; <paramref name="skip"/> = devOnly in a release.</summary>
        public static string CheckStagedConfig(string text, bool release, out bool skip)
        {
            skip = false;
            var refused = LiveGuard.CheckConfigText(text);
            if (refused != null)
                return refused;
            object cfg;
            try { cfg = FallRush.Mobile.Chain.MiniJson.Parse(text); } catch (FormatException e) { return "bad JSON: " + e.Message; }
            var mobile = FallRush.Mobile.Chain.MiniJson.Get(cfg, "mobile");
            if (mobile == null)
                return "no \"mobile\" section (pinned relay)";
            if (FallRush.Mobile.Chain.MiniJson.Bool(mobile, "devOnly") && release)
            {
                skip = true;
                return null;
            }

            var relay = FallRush.Mobile.Chain.MiniJson.Str(mobile, "relay");
            var dev = !release;
            var r = LiveGuard.CheckEndpoint(relay, dev, true);
            if (r != null)
                return "mobile.relay " + r;
            var gw = FallRush.Mobile.Chain.MiniJson.Str(mobile, "gateway");
            if (gw != null && LiveGuard.CheckGateway(gw, dev, true) is string ge)
                return "mobile.gateway " + ge; // M2: the watch stream obeys the same rules as the relay
            var rollup = FallRush.Mobile.Chain.MiniJson.Get(cfg, "rollup");
            foreach (var k in new[] { "erHttp", "baseHttp" })
            {
                var u = FallRush.Mobile.Chain.MiniJson.Str(rollup, k);
                var e = LiveGuard.CheckEndpoint(u, dev, false);
                if (e != null)
                    return $"rollup.{k} " + e;
            }

            return null;
        }

        private static void UnstageVectors()
        {
            if (Directory.Exists(VectorsDst))
                Directory.Delete(VectorsDst, true);
            if (File.Exists(VectorsDst + ".meta"))
                File.Delete(VectorsDst + ".meta");
            if (Directory.Exists(ConfigDst))
                Directory.Delete(ConfigDst, true);
            if (File.Exists(ConfigDst + ".meta"))
                File.Delete(ConfigDst + ".meta");
            AssetDatabase.Refresh();
        }
    }
}
