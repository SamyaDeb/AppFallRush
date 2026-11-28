using System.Collections;
using System.Collections.Generic;
using System.IO;
using UnityEngine;
using UnityEngine.Networking;

namespace FallRush.Mobile.Net
{
    /// <summary>
    /// MD-04: the phone's own chain config, the source of everything it signs (program id, accounts, session validity
    /// and top-up). Android: StreamingAssets/mobile-chain/ (staged from Mobile/Config by MobileBuild, so the WebGL build
    /// never carries it), read once at boot by a coroutine (no blocking read on the main thread); editor: read from
    /// Mobile/Config directly. A config naming the live program or fallrush.fun is refused (LiveGuard), but the
    /// release relay <c>wss://app.fallrush.fun/relay</c> (FIN-07, exactly).
    /// </summary>
    public sealed class MobileChainConfig : MonoBehaviour
    {
        public const string Folder = "mobile-chain";
        public const string EditorDir = "Assets/_Game/Scripts/Mobile/Config";
        private static readonly string[] Targets = { "devnet", "local" };
        private static readonly Dictionary<string, string> Cache = new Dictionary<string, string>();
        private static readonly Dictionary<string, string> Errors = new Dictionary<string, string>();

        /// <summary>Config file for a ChainConfig target: local → the local stack with the Arena program (devOnly);
        /// devnet → the Arena program's devnet deployment (not shipped until it exists).</summary>
        public static string FileFor(string target) => target switch
        {
            "local" => "chain-local-arena.json",
            "devnet" => "chain-devnet-arena.json",
            _ => null,
        };

        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void Install()
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            var go = new GameObject("MobileChainConfig");
            DontDestroyOnLoad(go);
            go.AddComponent<MobileChainConfig>();
#endif
        }

        private IEnumerator Start()
        {
            foreach (var t in Targets)
            {
                using var req = UnityWebRequest.Get(Application.streamingAssetsPath + "/" + Folder + "/" + FileFor(t));
                yield return req.SendWebRequest();
                if (req.result == UnityWebRequest.Result.Success)
                    Cache[t] = req.downloadHandler.text;
                else
                    Errors[t] = "phone chain config unreadable: " + req.error;
            }
        }

        /// <summary>True once every target's config has loaded or failed to load (always in the editor). The boot read is
        /// a coroutine, so a hook that runs at scene load must wait for this before it asks for a relay or gateway.</summary>
        public static bool Settled
        {
            get
            {
#if UNITY_EDITOR
                return true;
#else
                foreach (var t in Targets)
                    if (!Cache.ContainsKey(t) && !Errors.ContainsKey(t))
                        return false;
                return true;
#endif
            }
        }

        /// <summary>The config text, or null with <paramref name="error"/> set.</summary>
        public static string Load(string target, out string error)
        {
            error = null;
            var f = FileFor(target);
            if (f == null)
            {
                error = $"no phone chain config for target '{target}' (the Arena devnet deployment is not out yet)";
                return null;
            }

            string text;
#if UNITY_EDITOR
            var path = Path.Combine(EditorDir, f);
            if (!File.Exists(path))
            {
                error = $"no phone chain config '{f}' in this build";
                return null;
            }

            text = File.ReadAllText(path);
#else
            if (!Cache.TryGetValue(target, out text))
            {
                error = Errors.TryGetValue(target, out var e) ? e : "phone chain config still loading";
                return null;
            }
#endif
            var refused = LiveGuard.CheckConfigText(text);
            if (refused != null)
            {
                error = refused;
                return null;
            }

            return text;
        }
    }
}
