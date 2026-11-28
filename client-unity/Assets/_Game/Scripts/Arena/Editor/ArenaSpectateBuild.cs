using System;
using System.IO;
using System.Linq;
using System.Reflection;
using UnityEditor;
using UnityEngine;

namespace FallRush.Arena.EditorTools
{
    /// <summary>
    /// D3 (3D spectator crash fix): the WebGL Arena Spectate build with C# exceptions that can be CAUGHT. The project's
    /// WebGL setting is <c>webGLExceptionSupport: 0</c> (None): in such a player every throw, even one a try/catch would
    /// handle, halts the whole Unity instance ("Uncaught undefined", A6-spectator §7a). For the spectator only, this sets
    /// <see cref="WebGLExceptionSupport.ExplicitlyThrownExceptionsOnly"/> (release) or FullWithStacktrace
    /// (<c>-arenaDebug</c>: development build, managed stack traces in the console), runs <c>ArenaBuild</c>'s build
    /// unchanged (by reflection: ArenaBuild lives in Assembly-CSharp-Editor, which an asmdef cannot reference), and restores
    /// the setting before anything can save ProjectSettings, so the main game's build never changes.
    /// <code>
    /// Unity -batchmode -nographics -quit -projectPath client-unity -buildTarget WebGL
    ///   -executeMethod FallRush.Arena.EditorTools.ArenaSpectateBuild.WebGLSpectate [-fallrushRelease] [-arenaDebug]
    /// </code>
    /// Output: Builds/WebGLSpectate (ArenaBuild.Out). Exits 0 when the build wrote a new index.html, else 1.
    /// </summary>
    public static class ArenaSpectateBuild
    {
        public static void WebGLSpectate()
        {
            var args = Environment.GetCommandLineArgs();
            var debug = args.Contains("-arenaDebug");
            var release = args.Contains("-fallrushRelease") && !debug;
            var ok = Run(release, debug);
            EditorApplication.Exit(ok ? 0 : 1);
        }

        public static bool Run(bool release, bool debug)
        {
            var type = AppDomain.CurrentDomain.GetAssemblies().Select(a => a.GetType("ArenaBuild")).FirstOrDefault(t => t != null);
            var run = type?.GetMethod("Run", BindingFlags.NonPublic | BindingFlags.Static);
            if (run == null)
            {
                Debug.LogError("[arena-build] ArenaBuild.Run not found");
                return false;
            }

            var outDir = (string)type.GetField("Out").GetValue(null);
            var index = Path.Combine(outDir, "index.html");
            var before = File.Exists(index) ? File.GetLastWriteTimeUtc(index) : DateTime.MinValue;
            var prev = PlayerSettings.WebGL.exceptionSupport;
            var prevSymbols = PlayerSettings.WebGL.debugSymbolMode;
            try
            {
                PlayerSettings.WebGL.exceptionSupport = debug ? WebGLExceptionSupport.FullWithStacktrace : WebGLExceptionSupport.ExplicitlyThrownExceptionsOnly;
                if (debug)
                    PlayerSettings.WebGL.debugSymbolMode = WebGLDebugSymbolMode.Embedded;
                Debug.Log($"[arena-build] exception support {PlayerSettings.WebGL.exceptionSupport} (project: {prev}); release={release}");
                run.Invoke(null, new object[] { release, false, false });
            }
            catch (Exception e)
            {
                Debug.LogError("[arena-build] FAILED: " + e);
            }
            finally
            {
                PlayerSettings.WebGL.exceptionSupport = prev;
                PlayerSettings.WebGL.debugSymbolMode = prevSymbols;
            }

            var ok = File.Exists(index) && File.GetLastWriteTimeUtc(index) > before;
            Debug.Log("[arena-build] spectator build " + (ok ? "written" : "NOT written") + ": " + outDir);
            return ok;
        }
    }
}
