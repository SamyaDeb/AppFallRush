using System.IO;
using UnityEditor;
using UnityEditor.Build;
using UnityEditor.Build.Reporting;
using UnityEditor.UnityLinker;

namespace FallRush.Mobile.Editor
{
    /// <summary>
    /// M5 / B9: what the managed linker must keep in an Android build stripped at Medium / High. Generated per build and
    /// only for Android (an Assets/link.xml would also apply to WebGL and change it: B3).
    /// <list type="bullet">
    /// <item>every FallRush assembly in full: the app reaches private members by reflection (the menu's OnPlay and mode
    /// cards from Mobile code) and Java calls into C# by name (MWA callbacks);</item>
    /// <item>the Input System in full (it builds layouts and controls by reflection).</item>
    /// </list>
    /// </summary>
    public sealed class MobileLinkerPreserve : IUnityLinkerProcessor
    {
        public int callbackOrder => 0;

        public const string Xml = @"<linker>
  <assembly fullname=""FallRush.Shared"" preserve=""all""/>
  <assembly fullname=""FallRush.Net"" preserve=""all""/>
  <assembly fullname=""FallRush.Client"" preserve=""all""/>
  <assembly fullname=""FallRush.FeelLab"" preserve=""all""/>
  <assembly fullname=""FallRush.OnChain"" preserve=""all""/>
  <assembly fullname=""FallRush.Mobile"" preserve=""all""/>
  <assembly fullname=""Unity.InputSystem"" preserve=""all""/>
</linker>
";

        public string GenerateAdditionalLinkXmlFile(BuildReport report, UnityLinkerBuildPipelineData data)
        {
            if (report.summary.platform != BuildTarget.Android)
                return null;
            var path = Path.GetFullPath("Library/FallRushMobile/link.xml");
            Directory.CreateDirectory(Path.GetDirectoryName(path));
            File.WriteAllText(path, Xml);
            return path;
        }
    }
}
