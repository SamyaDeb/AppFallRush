using System;
using System.Collections;
using System.Diagnostics;
using System.Text;
using FallRush.OnChain;
using UnityEngine;
using UnityEngine.Networking;
using Debug = UnityEngine.Debug;

namespace FallRush.Mobile
{
    /// <summary>
    /// M0 ARM64 parity: runs ALL golden vector files in full (not the 40-case subset of <see cref="RcSelfTest"/>) on this
    /// platform's native rush-core and compares each digest with the one stored in the file header (written by native,
    /// proven equal to WASM and sBPF: docs/proof/A1-intents.md). Logcat-readable lines prefixed <c>[m0parity]</c>.
    /// Start: <c>adb shell am start -n &lt;pkg&gt;/com.unity3d.player.UnityPlayerGameActivity -e unity -m0parity</c>
    /// (Unity passes the <c>unity</c> extra as command-line arguments). The vector files are staged into
    /// <c>StreamingAssets/m0vectors/</c> only by the Android self-test build (Mobile/Editor), never in WebGL.
    /// File header (rush-core vectors.rs; tools/p3/rc-subset.mjs): [4] kind u8 · [5] seed u64 · [13] count u32 ·
    /// [17] digest u64 · [25] map_len u32 · [29] map bytes.
    /// </summary>
    public sealed class MobileParityTest : MonoBehaviour
    {
        public const string Arg = "-m0parity";
        public const string Folder = "m0vectors";

        public static readonly string[] VectorFiles =
        {
            "collide_v1.bin", "drops_v1.bin", "fx_v1.bin", "hazard_v2.bin", "motor_v1.bin", "world_v1.bin",
            "intents_race_v1.bin", "intents_survival_v1.bin", "intents_skill_v1.bin", "intents_final_v1.bin",
        };

        private readonly StringBuilder _screen = new StringBuilder();
        private bool _pass;

        public static bool Requested => MobileDebug.Has(Arg);

#if UNITY_ANDROID && DEVELOPMENT_BUILD
        // S2: development players only (compiled out of release builds)
        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void Boot()
        {
            if (!Requested)
                return;
            var go = new GameObject("MobileParityTest");
            DontDestroyOnLoad(go);
            go.AddComponent<MobileParityTest>();
        }
#endif

        /// <summary>Parses a vector file header; false if it is too short.</summary>
        public static bool ParseHeader(byte[] b, out uint kind, out ulong seed, out uint count, out ulong digest, out byte[] map)
        {
            kind = 0; seed = 0; count = 0; digest = 0; map = null;
            if (b == null || b.Length < 29)
                return false;
            kind = b[4];
            seed = BitConverter.ToUInt64(b, 5);
            count = BitConverter.ToUInt32(b, 13);
            digest = BitConverter.ToUInt64(b, 17);
            var ml = (int)BitConverter.ToUInt32(b, 25);
            if (ml < 0 || 29 + ml > b.Length)
                return false;
            if (ml > 0)
            {
                map = new byte[ml];
                Buffer.BlockCopy(b, 29, map, 0, ml);
            }

            return true;
        }

        private void Log(string line)
        {
            Debug.Log(line);
            _screen.AppendLine(line);
        }

        private IEnumerator Start()
        {
            yield return null;
            IRushCore core;
            try
            {
                core = IRushCoreFactory();
            }
            catch (Exception e)
            {
                Log("[m0parity] FAIL: core load: " + e.GetType().Name + ": " + e.Message);
                yield break;
            }

            Log($"[m0parity] device {SystemInfo.deviceModel} · {SystemInfo.operatingSystem} · {SystemInfo.processorType} · " +
                $"{IntPtr.Size * 8}-bit · core 0x{core.Version:x}");
            var ok = 0;
            var total = Stopwatch.StartNew();
            foreach (var f in VectorFiles)
            {
                using var req = UnityWebRequest.Get(Application.streamingAssetsPath + "/" + Folder + "/" + f);
                yield return req.SendWebRequest();
                if (req.result != UnityWebRequest.Result.Success)
                {
                    Log($"[m0parity] {f} FAIL read: {req.error}");
                    continue;
                }

                if (!ParseHeader(req.downloadHandler.data, out var kind, out var seed, out var count, out var want, out var map))
                {
                    Log($"[m0parity] {f} FAIL bad header");
                    continue;
                }

                var sw = Stopwatch.StartNew();
                var got = core.Vectors(kind, seed, count, map);
                var pass = got == want;
                if (pass)
                    ok++;
                Log($"[m0parity] {f} kind {kind} cases {count} digest {got:x16} {(pass ? "PASS" : "FAIL want " + want.ToString("x16"))} {sw.ElapsedMilliseconds} ms");
                yield return null;
            }

            _pass = ok == VectorFiles.Length;
            Log($"[m0parity] {(_pass ? "PASS" : "FAIL")} {ok}/{VectorFiles.Length} files in full, {total.ElapsedMilliseconds} ms");
        }

        private static IRushCore IRushCoreFactory() => RushCoreAbi.Create();

        private void OnGUI()
        {
            GUI.color = _pass ? Color.green : Color.yellow;
            GUI.Label(new Rect(24, 24, Screen.width - 48, Screen.height - 48), _screen.ToString());
        }
    }
}
