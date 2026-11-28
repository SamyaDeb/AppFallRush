using System;
using System.Threading.Tasks;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Net;
using FallRush.Mobile.Wallet;
using FallRush.OnChain;
using TMPro;
using UnityEngine;
using UnityEngine.SceneManagement;
using UnityEngine.UI;

namespace FallRush.Mobile
{
    /// <summary>
    /// A11 S8 / S9: "Sign out" on the phone's menu. In order, each step reported in plain words:
    /// <list type="number">
    /// <item>revoke_session_v2, signed by the wallet (MWA; the dev wallet on the local stack) and sent by the phone to its
    /// own base RPC: the session token closes and its rent goes back to the wallet;</item>
    /// <item>the session key's remaining lamports (the top-up) are swept back to the wallet (signed by the session key);</item>
    /// <item>the session key is retired (moved aside, never deleted);</item>
    /// <item>MWA deauthorize, and the stored auth token is forgotten.</item>
    /// </list>
    /// A step that fails stops the ones after it (nothing is retired before the revoke landed), except deauthorize,
    /// which is always tried.
    /// </summary>
    public sealed class MobileSignOut : MonoBehaviour
    {
        private const long SweepFee = 5000; // one signature

        private TMP_Text _label;
        private bool _busy, _armed;

#if UNITY_ANDROID
        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void Install()
        {
#if !UNITY_EDITOR
            SceneManager.sceneLoaded += (s, m) => Place(s);
            Place(SceneManager.GetActiveScene());
#endif
        }
#endif

        private static void Place(Scene s)
        {
            if (s.name.IndexOf("Menu", StringComparison.OrdinalIgnoreCase) < 0 || FindAnyObjectByType<MobileSignOut>() != null)
                return;
            var go = new GameObject("MobileSignOut", typeof(RectTransform), typeof(Canvas), typeof(CanvasScaler), typeof(GraphicRaycaster));
            var c = go.GetComponent<Canvas>();
            c.renderMode = RenderMode.ScreenSpaceOverlay;
            c.sortingOrder = 50;
            var sc = go.GetComponent<CanvasScaler>();
            sc.uiScaleMode = CanvasScaler.ScaleMode.ScaleWithScreenSize;
            sc.referenceResolution = new Vector2(1920, 1080);
            sc.matchWidthOrHeight = 1f;
            go.AddComponent<MobileSignOut>().Build((RectTransform)go.transform);
        }

        private void Build(RectTransform root)
        {
            var b = new GameObject("Button", typeof(RectTransform), typeof(Image), typeof(Button));
            var rt = (RectTransform)b.transform;
            rt.SetParent(root, false);
            // A11 M5: bottom-left. Top-right covered the hub's Watch / Settings buttons (a tap on Watch armed sign-out)
            rt.anchorMin = rt.anchorMax = new Vector2(0, 0);
            rt.pivot = new Vector2(0, 0);
            rt.anchoredPosition = new Vector2(40, 40);
            rt.sizeDelta = new Vector2(420, 80);
            b.GetComponent<Image>().color = new Color(0.16f, 0.08f, 0.3f, 0.85f);
            b.GetComponent<Button>().onClick.AddListener(OnTap);
            var l = new GameObject("Label", typeof(RectTransform), typeof(TextMeshProUGUI));
            var lrt = (RectTransform)l.transform;
            lrt.SetParent(rt, false);
            lrt.anchorMin = Vector2.zero;
            lrt.anchorMax = Vector2.one;
            lrt.offsetMin = new Vector2(16, 4);
            lrt.offsetMax = new Vector2(-16, -4);
            _label = l.GetComponent<TextMeshProUGUI>();
            _label.fontSize = 30;
            _label.alignment = TextAlignmentOptions.Center;
            _label.color = Color.white;
            _label.text = "SIGN OUT";
        }

        private void OnTap()
        {
            if (_busy)
                return;
            if (!_armed)
            {
                _armed = true;
                _label.text = "Tap again: revoke + return deposit";
                return;
            }

            _armed = false;
            _ = Run(s => { if (_label != null) _label.text = s; });
        }

        /// <summary>The whole sign-out; <paramref name="say"/> gets each step's plain-language status.</summary>
        public async Task Run(Action<string> say)
        {
            _busy = true;
            try
            {
                if (OnChainSession.Instance != null)
                {
                    say("Leave the match first");
                    return;
                }

                var cfg = MobileProfile.Build();
                var text = MobileChainConfig.Load(cfg.target, out var err);
                if (text == null)
                {
                    say(err);
                    return;
                }

                var phone = new PhoneTx(text);
                var rpc = new PhoneRpc(phone.BaseHttp, "confirmed");
                IWalletSigner wallet;
                MwaWalletSigner mwa = null;
                if (cfg.target == "local" && MobileDebug.IsDevelopment)
                {
                    var dev = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.DevWallet);
                    if (dev == null) { say(SessionKeyStore.LastError); return; }
                    wallet = new DevWalletSigner(dev);
                }
                else
                {
                    mwa = new MwaWalletSigner();
                    say("Opening your wallet…");
                    var e = await mwa.Connect();
                    if (e != null) { say("Wallet: " + e); return; }
                    wallet = mwa;
                }

                if (!SessionKeyStore.HasSession)
                {
                    say(mwa != null ? await Deauth(mwa) : "Signed out");
                    return;
                }

                var session = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
                if (session == null) { say(SessionKeyStore.LastError); return; }
                phone.SetKeys(wallet.PublicKey, session);

                // 1. revoke (rent back to the wallet), only if the token exists
                if (await rpc.AccountData(phone.SessionToken) != null)
                {
                    say("Revoking the play session…");
                    var tx = phone.RevokeSessionV2(await rpc.LatestBlockhash());
                    var signed = await wallet.SignTransaction(tx, session);
                    var st = await rpc.Confirm(await rpc.SendTransaction(signed), 45);
                    if (st != "")
                    {
                        say("Revoke failed: " + ChainErrors.Explain(st));
                        return;
                    }
                }

                // 2. sweep the session key's top-up back to the wallet
                var bal = await rpc.Balance(session.PublicKey);
                if (bal > SweepFee)
                {
                    say("Returning the deposit…");
                    var sweep = phone.SweepSessionToWallet(bal - SweepFee, await rpc.LatestBlockhash());
                    var st = await rpc.Confirm(await rpc.SendTransaction(sweep), 45);
                    if (st != "")
                    {
                        say("Deposit not returned (" + ChainErrors.Explain(st) + "). The key is kept.");
                        return;
                    }
                }

                // 2b. red team A5: keys retired by earlier rotations may still hold a top-up: sweep them too
                foreach (var old in SessionKeyStore.RetiredSessionKeys())
                {
                    var ob = await rpc.Balance(old.PublicKey);
                    if (ob <= SweepFee)
                        continue;
                    var op = new PhoneTx(text);
                    op.SetKeys(wallet.PublicKey, old);
                    say("Returning an older deposit…");
                    var ost = await rpc.Confirm(await rpc.SendTransaction(op.SweepSessionToWallet(ob - SweepFee, await rpc.LatestBlockhash())), 45);
                    if (ost != "")
                        Debug.LogWarning("[msignout] older deposit not returned: " + ost);
                }

                // 3. retire the key (moved aside), 4. deauthorize
                var r = SessionKeyStore.RetireSession();
                if (r != null)
                {
                    say("Could not retire the key: " + r);
                    return;
                }

                Debug.Log("[msignout] session revoked, deposit returned, key retired");
                say(mwa != null ? await Deauth(mwa) : "Signed out (dev wallet)");
            }
            catch (Exception e)
            {
                say("Sign out failed: " + ChainErrors.Explain(e.Message));
            }
            finally
            {
                _busy = false;
            }
        }

        private static async Task<string> Deauth(MwaWalletSigner mwa)
        {
            var e = await mwa.SignOut();
            return e == null ? "Signed out" : "Signed out here (the wallet did not answer: " + e + ")";
        }
    }
}
