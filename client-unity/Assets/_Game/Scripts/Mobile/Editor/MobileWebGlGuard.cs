using System.IO;
using UnityEditor.Build;
using UnityEditor.Build.Reporting;

namespace FallRush.Mobile.Editor
{
    /// <summary>A11 B4: a WebGL (or any non-Android) player build fails if an Android build left its staged files in
    /// StreamingAssets (the phone chain configs, the full vector files): they would ship on the web.</summary>
    public sealed class MobileWebGlGuard : IPreprocessBuildWithReport
    {
        public int callbackOrder => -1000;

        public static readonly string[] Staged =
        {
            "Assets/StreamingAssets/" + FallRush.Mobile.Net.MobileChainConfig.Folder,
            "Assets/StreamingAssets/" + MobileParityTest.Folder,
        };

        public void OnPreprocessBuild(BuildReport report)
        {
            if (report.summary.platform == UnityEditor.BuildTarget.Android)
                return;
            foreach (var d in Staged)
                if (Directory.Exists(d) || File.Exists(d + ".meta"))
                    throw new BuildFailedException($"A11 B4: {d} is left over from an Android build and would ship in this " +
                                                   $"{report.summary.platform} build. Delete it (and its .meta), then build again.");
        }
    }
}
