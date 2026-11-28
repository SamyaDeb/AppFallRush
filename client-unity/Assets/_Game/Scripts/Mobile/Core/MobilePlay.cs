using System;
using FallRush.Mobile.Net;
using FallRush.OnChain;
using TMPro;
using UnityEngine;
using UnityEngine.UI;

namespace FallRush.Mobile
{
    /// <summary>
    /// M1 Quick Play on the phone: the menu's PLAY (Quick Match) starts the whole 4-round on-chain match through the
    /// phone's signing relay link (MD-04) instead of the off-chain game server. CREATE / JOIN keep the menu's own handler.
    /// A status card (connecting → wallet → waiting for the lobby → joined) with Cancel covers the wait; plain-language
    /// errors when the relay or the chain cannot be reached. Mobile code only: the button is rewired at runtime.
    /// </summary>
    public sealed class MobilePlay : MonoBehaviour
    {
        private static MobilePlay _card;
        private TMP_Text _text, _button;
        private bool _offerWatch, _offerStartOver;
        private float _since;

        /// <summary>Called by the rewired PLAY button on Android. The phone plays on-chain only: any other label (the
        /// classic CREATE / JOIN modes of the off-chain server) is refused and logged, never handed to the menu.</summary>
        internal static void OnPlay(Button button)
        {
            var label = button.GetComponentInChildren<TMP_Text>(true)?.text;
            if (Route(label) == PlayRoute.OnChain)
                Begin();
            else
                Debug.LogWarning($"[mplay] refused: '{label}' is the off-chain game server (the phone plays on-chain only)");
        }

        public enum PlayRoute { OnChain, Refused }

        /// <summary>Pure (EditMode-tested): what the rewired PLAY button does for its current label.</summary>
        public static PlayRoute Route(string label) => label == "PLAY" ? PlayRoute.OnChain : PlayRoute.Refused;

        public static void Begin()
        {
            if (OnChainSession.Instance != null)
                return;
            // S1: target + pinned relay from this build's shipped chain config (MobileProfile), never from a URL
            var cfg = MobileProfile.Build();
            var s = OnChainSession.Begin(cfg);
            s.FullMatch = true; // Quick Play = the whole 4-round match on-chain
            Debug.Log("[mplay] quick play: whole on-chain match (" + cfg.target + ")");
            ShowCard();
        }

        private static void ShowCard()
        {
            if (_card != null)
                return;
            var go = new GameObject("MobilePlayCard", typeof(RectTransform), typeof(Canvas), typeof(CanvasScaler), typeof(GraphicRaycaster));
            DontDestroyOnLoad(go);
            var c = go.GetComponent<Canvas>();
            c.renderMode = RenderMode.ScreenSpaceOverlay;
            c.sortingOrder = 900;
            var sc = go.GetComponent<CanvasScaler>();
            sc.uiScaleMode = CanvasScaler.ScaleMode.ScaleWithScreenSize;
            sc.referenceResolution = new Vector2(1920, 1080);
            sc.matchWidthOrHeight = 1f;
            _card = go.AddComponent<MobilePlay>();
            _card.Build((RectTransform)go.transform);
        }

        private void Build(RectTransform root)
        {
            var panel = new GameObject("Panel", typeof(RectTransform), typeof(Image));
            var prt = (RectTransform)panel.transform;
            prt.SetParent(root, false);
            prt.anchorMin = prt.anchorMax = new Vector2(0.5f, 0.5f);
            prt.sizeDelta = new Vector2(900, 300);
            panel.GetComponent<Image>().color = new Color(0.16f, 0.08f, 0.3f, 0.92f);

            var t = new GameObject("Text", typeof(RectTransform), typeof(TextMeshProUGUI));
            var trt = (RectTransform)t.transform;
            trt.SetParent(prt, false);
            trt.anchorMin = new Vector2(0, 0.35f);
            trt.anchorMax = Vector2.one;
            trt.offsetMin = new Vector2(40, 0);
            trt.offsetMax = new Vector2(-40, -30);
            _text = t.GetComponent<TextMeshProUGUI>();
            _text.fontSize = 40;
            _text.alignment = TextAlignmentOptions.Center;
            _text.color = Color.white;
            _text.richText = false; // red team B: relay-supplied text is shown as plain text, never styled

            var b = new GameObject("Cancel", typeof(RectTransform), typeof(Image), typeof(Button));
            var brt = (RectTransform)b.transform;
            brt.SetParent(prt, false);
            brt.anchorMin = brt.anchorMax = new Vector2(0.5f, 0f);
            brt.anchoredPosition = new Vector2(0, 70);
            brt.sizeDelta = new Vector2(320, 80);
            b.GetComponent<Image>().color = new Color(1f, 0.82f, 0.2f);
            b.GetComponent<Button>().onClick.AddListener(Cancel);
            var bl = new GameObject("Label", typeof(RectTransform), typeof(TextMeshProUGUI));
            var blrt = (RectTransform)bl.transform;
            blrt.SetParent(brt, false);
            blrt.anchorMin = Vector2.zero;
            blrt.anchorMax = Vector2.one;
            blrt.offsetMin = blrt.offsetMax = Vector2.zero;
            var bt = bl.GetComponent<TextMeshProUGUI>();
            _button = bt;
            bt.text = "CANCEL";
            bt.fontSize = 36;
            bt.alignment = TextAlignmentOptions.Center;
            bt.color = new Color(0.16f, 0.08f, 0.3f);
            _since = Time.unscaledTime;
        }

        /// <summary>Pure (EditMode-tested): the player-facing line for a session status.</summary>
        public static string Describe(string status, bool joined, string transportError, float waitedS)
        {
            if (joined)
                return null; // the game takes over
            var e = transportError ?? "";
            if (e.StartsWith("refused", StringComparison.Ordinal))
                return "This build can't reach that network.\n" + e;
            if (e.Contains("chain link"))
                return waitedS < 6 ? "Connecting to the arena…" : "Can't reach the arena relay.\nIs the phone on the same network (or USB)?";
            if (e.StartsWith("wallet", StringComparison.Ordinal))
                return "Wallet: " + e.Substring(e.IndexOf(':') + 1).Trim();
            if (e.StartsWith("arena refused", StringComparison.Ordinal))
                return "The arena said no:\n" + e.Substring("arena refused the join: ".Length);
            if (e.StartsWith("session key", StringComparison.Ordinal) || e.Contains("play key"))
                return e; // S4: the key store's own plain message
            if (!string.IsNullOrEmpty(e))
                return e;
            return waitedS < 4 ? "Connecting to the arena…" : "Waiting for the next match lobby…\n(a match starts when the lobby opens)";
        }

        private void Update()
        {
            var s = OnChainSession.Instance;
            if (s == null)
            {
                Destroy(gameObject);
                return;
            }

            var tx = s.Transport;
            // B1: a gated (AI-agent) arena refuses players: offer Watch instead of an error; so does a lobby that closed
            // (or filled) before this phone's join landed: never a card left on CANCEL alone
            var gated = tx is SignedRelayTransport srt && srt.RefusedGated;
            var watch = OffersWatch(gated, tx?.Error);
            if (watch != _offerWatch)
            {
                _offerWatch = watch;
                _button.text = watch ? "WATCH" : "CANCEL";
            }

            var line = gated ? GatedLine : watch ? LateLine : Describe(s.Status, tx?.Joined != null, tx?.Error, Time.unscaledTime - _since);
            // red team A5: a saved key that can't be unlocked is never replaced without the player's choice
            var startOver = !gated && (tx?.Error ?? "").Contains("START OVER");
            if (startOver != _offerStartOver)
            {
                _offerStartOver = startOver;
                _button.text = startOver ? "START OVER" : watch ? "WATCH" : "CANCEL";
            }
            if (line == null)
            {
                Destroy(gameObject); // joined: the match HUD takes over
                return;
            }

            _text.text = line;
        }

        public const string GatedLine = "This arena is running an AI-agent match.\nYou can watch it, but not join.";

        public const string LateLine = "This match already started.\nWatch it now, or play when the next lobby opens.";

        /// <summary>Pure (EditMode-tested): the card offers WATCH (instead of CANCEL alone) for a gated arena, or for a
        /// join refused because the lobby closed (6025) or the arena is full.</summary>
        public static bool OffersWatch(bool gated, string transportError) =>
            gated || transportError != null && (transportError == ChainErrors.For(6025) ||
                                                transportError.StartsWith("The arena is full", StringComparison.Ordinal));

        private void Cancel()
        {
            var watch = _offerWatch;
            if (_offerStartOver)
            {
                FallRush.Mobile.Wallet.SessionKeyStore.AllowFreshKeyOnce(FallRush.Mobile.Wallet.SessionKeyStore.Role.Session);
                Debug.Log("[mplay] start over: a new play key (the old one stays on the phone)");
            }
            var s = OnChainSession.Instance;
            if (s != null)
                DestroyImmediate(s.gameObject);
            Destroy(gameObject);
            Debug.Log(watch ? "[mplay] no seat (gated, lobby closed or full): watching instead" : "[mplay] cancelled");
            if (watch)
                MobileDeepLinks.Watch();
            else if (_offerStartOver)
                Begin();
        }

        private void OnDestroy()
        {
            if (_card == this)
                _card = null;
        }

        /// <summary>Pure (EditMode-tested): the <c>-fallrushQuickPlay</c> hook presses PLAY on the menu, with no session
        /// open, once the phone's chain config (the pinned relay) has settled: it is read by a boot coroutine.</summary>
        public static bool AutoPlayReady(bool menuScene, bool sessionOpen, bool configSettled) => menuScene && !sessionOpen && configSettled;

        /// <summary>Scripts (local-arena.sh match-signed): <c>-fallrushQuickPlay</c> presses PLAY once the menu is up.</summary>
#if UNITY_ANDROID && DEVELOPMENT_BUILD
        // S2: development players only (compiled out of release builds)
        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void AutoPlay()
        {
            if (!MobileDebug.Has("-fallrushQuickPlay"))
                return;
            var go = new GameObject("MobileAutoPlay");
            DontDestroyOnLoad(go);
            go.AddComponent<AutoPlayer>();
        }

        /// <summary>Presses PLAY once per menu scene load, when <see cref="AutoPlayReady"/> holds: every scene load re-arms
        /// it, so a script's next Menu (after a match, or after Cancel) starts the next Quick Play.</summary>
        private sealed class AutoPlayer : MonoBehaviour
        {
            private bool _armed = true;
            private void OnEnable() => UnityEngine.SceneManagement.SceneManager.sceneLoaded += OnScene;
            private void OnDisable() => UnityEngine.SceneManagement.SceneManager.sceneLoaded -= OnScene;
            private void OnScene(UnityEngine.SceneManagement.Scene s, UnityEngine.SceneManagement.LoadSceneMode m) => _armed = true;

            private void Update()
            {
                if (!_armed)
                    return;
                var menu = UnityEngine.SceneManagement.SceneManager.GetActiveScene().name.IndexOf("Menu", StringComparison.OrdinalIgnoreCase) >= 0;
                if (!AutoPlayReady(menu, OnChainSession.Instance != null, MobileChainConfig.Settled))
                    return;
                _armed = false;
                Begin();
            }
        }
#endif
    }
}
