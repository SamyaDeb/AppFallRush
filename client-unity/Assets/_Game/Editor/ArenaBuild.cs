using System;
using System.IO;
using System.Linq;
using UnityEditor;
using UnityEditor.Build;
using UnityEditor.Build.Reporting;
using UnityEngine;

/// <summary>
/// W6 Arena Spectate WebGL build (doc 08 §2). A separate class (not Build.WebGLSpectate: <see cref="Build"/> is not
/// partial and stays untouched; Akash OK'd the name, 27 Nov). Batch, with the Editor closed:
/// <code>
/// Unity -batchmode -nographics -quit -projectPath client-unity -buildTarget WebGL -executeMethod ArenaBuild.WebGLSpectate [-fallrushRelease] [-arenaEmptyProbe]
/// </code>
/// <list type="bullet">
/// <item>Scenes: ArenaSpectate + the round maps (loaded additively by map_key). Never Boot / Menu / Lobby UI.</item>
/// <item><c>FALLRUSH_ARENA</c> comes from <see cref="BuildPlayerOptions.extraScriptingDefines"/> only, so the project's
/// defines, and with them the main game's WebGL build, never change. The Arena assemblies and ArenaBridge.jslib are
/// constrained to that define.</item>
/// <item>The template (<c>PROJECT:ArenaSpectate</c>) is set for this build and restored in <c>finally</c>, before any save.</item>
/// <item><c>-arenaEmptyProbe</c>: ArenaSpectate alone, no maps (the size probe of W6-00).</item>
/// <item>After the build, files the spectator never fetches (the chain bundle, rush_core.wasm, chain configs in
/// StreamingAssets) are deleted from the OUTPUT folder only; Assets are not touched.</item>
/// </list>
/// Exits non-zero on failure. Output: Builds/WebGLSpectate (+ size report in the log).
/// </summary>
public static class ArenaBuild
{
    public const string Out = "Builds/WebGLSpectate";
    public const string Scene = "Assets/_Game/Scenes/ArenaSpectate.unity";
    public const string Template = "PROJECT:ArenaSpectate";
    public const string Define = "FALLRUSH_ARENA";

    [MenuItem("Fall Rush/Build/WebGL Arena Spectate (release)")]
    public static void Menu() => Run(release: true, emptyProbe: false, exitWhenDone: false);

    /// <summary>Batch entry.</summary>
    public static void WebGLSpectate()
    {
        var args = Environment.GetCommandLineArgs();
        Run(args.Contains(Build.ReleaseArg), args.Contains("-arenaEmptyProbe"), exitWhenDone: true);
    }

    private static void Run(bool release, bool emptyProbe, bool exitWhenDone)
    {
        var ok = false;
        var prevTemplate = PlayerSettings.WebGL.template;
        // size (doc 08 §2: ≤ 15 MB Brotli): spectator-only settings, all restored in finally before anything can save
        var target = NamedBuildTarget.WebGL;
        var prevSplash = PlayerSettings.SplashScreen.show;
        var prevLogo = PlayerSettings.SplashScreen.showUnityLogo;
        var prevStrip = PlayerSettings.GetManagedStrippingLevel(target);
        var prevCodeGen = PlayerSettings.GetIl2CppCodeGeneration(target);
        var prevOpt = GetWasmOptimization();
        var prevHashes = PlayerSettings.WebGL.nameFilesAsHashes;
        try
        {
            PlayerSettings.SplashScreen.show = false;          // the "Made with Unity" logo texture is ~2.7 MB
            PlayerSettings.SplashScreen.showUnityLogo = false;
            PlayerSettings.SetManagedStrippingLevel(target, ManagedStrippingLevel.High);
            PlayerSettings.SetIl2CppCodeGeneration(target, Il2CppCodeGeneration.OptimizeSize);
            SetWasmOptimization("DiskSize");
            // content-hashed file names: /Build/* can be cached immutable across redeploys (fixed names + immutable
            // caching would keep an old wasm under a new loader)
            PlayerSettings.WebGL.nameFilesAsHashes = true;
            if (!File.Exists(Scene))
                throw new FileNotFoundException("missing " + Scene + " (run ArenaSceneBuilder.Generate)"); // caught below: exit 1

            PlayerSettings.WebGL.template = Template;
            // the round maps only (Map_Sandbox is never a map_key the spectator shows)
            var maps = emptyProbe ? Array.Empty<string>() : Build.MapScenes.Where(m => File.Exists(m) && !m.Contains("Sandbox")).ToArray();
            var options = new BuildPlayerOptions
            {
                scenes = new[] { Scene }.Concat(maps).ToArray(),
                locationPathName = Out,
                target = BuildTarget.WebGL,
                targetGroup = BuildTargetGroup.WebGL,
                options = release ? BuildOptions.None : BuildOptions.Development,
                extraScriptingDefines = new[] { Define },
            };
            Debug.Log($"[arena-build] scenes: {string.Join(", ", options.scenes)}; release={release}; emptyProbe={emptyProbe}");
            var report = BuildPipeline.BuildPlayer(options);
            ok = report.summary.result == BuildResult.Succeeded;
            Debug.Log($"[arena-build] {report.summary.result} in {report.summary.totalTime.TotalSeconds:F0} s, {report.summary.totalErrors} errors");
            if (ok)
            {
                Prune();
                SizeReport();
            }
        }
        catch (Exception e)
        {
            Debug.LogError($"[arena-build] FAILED: {e}");
        }
        finally
        {
            // restore before anything can save ProjectSettings (the main build's settings must stay committed as-is)
            PlayerSettings.WebGL.template = prevTemplate;
            PlayerSettings.SplashScreen.show = prevSplash;
            PlayerSettings.SplashScreen.showUnityLogo = prevLogo;
            PlayerSettings.SetManagedStrippingLevel(target, prevStrip);
            PlayerSettings.SetIl2CppCodeGeneration(target, prevCodeGen);
            PlayerSettings.WebGL.nameFilesAsHashes = prevHashes;
            if (prevOpt != null)
                SetWasmOptimization(prevOpt);
        }

        if (exitWhenDone)
            EditorApplication.Exit(ok ? 0 : 1);
    }

    // UnityEditor.WebGL.UserBuildSettings.codeOptimization lives in the WebGL editor extension: reached by reflection so
    // this file compiles whatever modules are installed.
    private static Type WebGLUserSettings() =>
        AppDomain.CurrentDomain.GetAssemblies().Select(a => a.GetType("UnityEditor.WebGL.UserBuildSettings")).FirstOrDefault(t => t != null);

    private static string GetWasmOptimization()
    {
        var p = WebGLUserSettings()?.GetProperty("codeOptimization");
        return p?.GetValue(null)?.ToString();
    }

    private static void SetWasmOptimization(string name)
    {
        var p = WebGLUserSettings()?.GetProperty("codeOptimization");
        if (p == null)
        {
            Debug.LogWarning("[arena-build] WebGL codeOptimization not available");
            return;
        }

        try
        {
            p.SetValue(null, Enum.Parse(p.PropertyType, name));
            Debug.Log("[arena-build] wasm code optimization: " + name);
        }
        catch (Exception e)
        {
            Debug.LogWarning("[arena-build] codeOptimization " + name + ": " + e.Message);
        }
    }

    /// <summary>The spectator never fetches the game's chain bundle / wasm / configs: drop them from the output.</summary>
    private static void Prune()
    {
        var sa = Path.Combine(Out, "StreamingAssets");
        if (!Directory.Exists(sa))
            return;
        foreach (var f in Directory.GetFiles(sa, "*", SearchOption.AllDirectories))
        {
            var n = Path.GetFileName(f);
            if (n.StartsWith("fallrush-", StringComparison.Ordinal) || n == "rush_core.wasm" || f.Contains(Path.DirectorySeparatorChar + "chain" + Path.DirectorySeparatorChar) || n.StartsWith("rcvectors", StringComparison.Ordinal))
                File.Delete(f);
        }
    }

    private static void SizeReport()
    {
        var build = Path.Combine(Out, "Build");
        if (!Directory.Exists(build))
            return;
        long total = 0;
        foreach (var f in Directory.GetFiles(build))
        {
            var len = new FileInfo(f).Length;
            total += len;
            Debug.Log($"[arena-build] size {Path.GetFileName(f)} {len / 1024.0 / 1024.0:F2} MB");
        }

        Debug.Log($"[arena-build] size TOTAL Build/ {total / 1024.0 / 1024.0:F2} MB (target ≤ 15 MB Brotli)");
    }
}
