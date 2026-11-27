using System;
using System.Collections;
using System.Text;
using System.Threading.Tasks;
using Chaos.NaCl;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Net;
using FallRush.Mobile.Wallet;
using UnityEngine;

namespace FallRush.Mobile
{
    /// <summary>
    /// M0 wallet kill test (MD-01): the Java MWA bridge against a real wallet app, devnet identity, nothing sent to any
    /// cluster. Steps: authorize ("solana:devnet") → signMessage (verified against the returned pubkey) → reauthorize with
    /// the stored auth token → signTransaction of a create_session_v2 that PhoneTx built (wallet as authority + fee
    /// payer, the session key signs first): the wallet's signature must verify over our exact message. Logcat lines
    /// <c>[m0wallet]</c>; start with <c>-e unity -m0wallet</c>. Debug builds only touch the wallet when asked.
    /// </summary>
    public sealed class MobileWalletTest : MonoBehaviour
    {
        public const string Arg = "-m0wallet";
        private readonly StringBuilder _screen = new StringBuilder();

#if UNITY_ANDROID && DEVELOPMENT_BUILD
        // S2: development players only (compiled out of release builds)
        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void Boot()
        {
            if (!MobileDebug.Has(Arg))
                return;
            var go = new GameObject("MobileWalletTest");
            DontDestroyOnLoad(go);
            go.AddComponent<MobileWalletTest>();
        }
#endif

        private void Log(string s)
        {
            Debug.Log("[m0wallet] " + s);
            _screen.AppendLine(s);
        }

        private IEnumerator Start()
        {
            var t = Run();
            while (!t.IsCompleted)
                yield return null;
            if (t.IsFaulted)
                Log("FAIL exception " + t.Exception?.GetBaseException().GetType().Name + ": " + t.Exception?.GetBaseException().Message);
        }

        private async Task Run()
        {
            var ok = 0;
            const int steps = 4;
            // 1. authorize
            var w = new MwaWalletSigner();
            var t0 = Time.realtimeSinceStartupAsDouble;
            var err = await w.Connect();
            if (err != null) { Log("FAIL authorize: " + err); return; }
            Log($"authorize OK wallet {w.Name} pubkey {Base58.Encode(w.PublicKey)} ({(Time.realtimeSinceStartupAsDouble - t0) * 1000:F0} ms)");
            ok++;

            // 2. signMessage, verified on the phone
            var msg = Encoding.UTF8.GetBytes("Fall Rush Arena M0 wallet kill test " + DateTime.UtcNow.ToString("O"));
            var token = TokenOf();
            var sm = await MwaBridge.Instance.SignMessage(token, msg);
            if (!sm.Ok) { Log("FAIL signMessage: " + sm.Error); return; }
            var sig = Convert.FromBase64String(sm.sig);
            var sigOk = sig.Length == 64 && Ed25519.Verify(sig, msg, w.PublicKey);
            Log($"signMessage {(sigOk ? "OK" : "FAIL")} sig {sig.Length} B verifies {sigOk}");
            if (!sigOk) return;
            ok++;

            // 3. reauthorize with the stored token (no new consent expected)
            var w2 = new MwaWalletSigner();
            err = await w2.Connect();
            var same = err == null && Base58.Encode(w2.PublicKey) == Base58.Encode(w.PublicKey);
            Log($"reauthorize {(same ? "OK" : "FAIL " + err)}");
            if (!same) return;
            ok++;

            // 4. signTransaction of the phone's own create_session_v2 (not sent): wallet signature over our message
            var phone = new PhoneTx(MobileChainConfig.Load("local", out var ce) ?? throw new Exception(ce));
            var session = Ed25519Key.Generate();
            phone.SetKeys(w2.PublicKey, session);
            var bh = new byte[32];
            new System.Random(7).NextBytes(bh);
            var tx = phone.CreateSessionV2(true, DateTimeOffset.UtcNow.ToUnixTimeSeconds() + 3600, phone.TopUpLamports, bh);
            var message = tx.CompileMessage();
            var signed = await w2.SignTransaction(tx, session);
            // wire = compact-u16 count | signatures | message; signer order: fee payer (wallet) first, then the session
            var n = signed[0];
            var walletSig = new byte[64];
            Buffer.BlockCopy(signed, 1, walletSig, 0, 64);
            var sessSig = new byte[64];
            Buffer.BlockCopy(signed, 65, sessSig, 0, 64);
            var vw = Ed25519.Verify(walletSig, message, w2.PublicKey);
            var vs = Ed25519.Verify(sessSig, message, session.PublicKey);
            Log($"signTransaction create_session_v2 {(vw && vs && n == 2 ? "OK" : "FAIL")} sigs {n} wallet verifies {vw} session verifies {vs} ({signed.Length} B, not sent)");
            if (!(vw && vs && n == 2)) return;
            ok++;
            Log($"PASS {ok}/{steps}");
        }

        private static string TokenOf()
        {
            var b = SessionKeyStore.LoadBlob(MwaWalletSigner.TokenFile);
            return b == null ? null : Encoding.UTF8.GetString(b);
        }

        private void OnGUI()
        {
            GUI.Label(new Rect(20, 20, Screen.width - 40, Screen.height - 40), _screen.ToString(), new GUIStyle(GUI.skin.label) { fontSize = 28 });
        }
    }
}
