using System;
using FallRush.Client;
using FallRush.OnChain;
using TMPro;
using UnityEngine;
using UnityEngine.SceneManagement;
using UnityEngine.UI;

namespace FallRush.Mobile
{
    /// <summary>
    /// M2 / M5 on the phone, without touching shared menu code:
    /// <list type="bullet">
    /// <item>the menu's <b>Watch</b> button (on the web it opens <c>/live</c>, which means nothing in an app) starts an
    /// in-app on-chain spectate session instead (the relay's World stream, the game's spectate camera);</item>
    /// <item>share links <c>fallrusharena://watch</c> and <c>fallrusharena://duel/&lt;id&gt;</c> (AndroidManifest intent
    /// filter) route to Watch, and keep a Duel id for M4.</item>
    /// </list>
    /// The chain target stays what LiveGuard allows (local until the Arena devnet deployment).
    /// </summary>
    public static class MobileDeepLinks
    {
        private sealed class Rewired : MonoBehaviour { }

        public enum Kind { None, Watch, Duel }

        public readonly struct Link
        {
            public readonly Kind Kind;
            public readonly string Id;
            public Link(Kind k, string id) { Kind = k; Id = id; }
        }

        /// <summary>A Duel id from a link, waiting for M4 (Ghost Duels) to pick it up.</summary>
        public static string PendingDuel { get; private set; }

        /// <summary>Pure (EditMode-tested), A11 S1: a link carries only a kind and an id, exactly
        /// <c>fallrusharena://watch</c> or <c>fallrusharena://duel/&lt;id&gt;</c> (id = 1..64 ASCII letters / digits).
        /// Anything else (a query, a fragment, user info, a port, percent-escapes, extra path segments) is no link at all.
        /// Same rules as FallRushActivity.sanitize (Java), which cleans the Intent before Unity reads it.</summary>
        public static Link Parse(string url)
        {
            if (string.IsNullOrWhiteSpace(url))
                return default;
            var u = url.Trim();
            const string scheme = "fallrusharena://";
            if (u.Length > 128 || !u.StartsWith(scheme, StringComparison.OrdinalIgnoreCase))
                return default;
            var rest = u.Substring(scheme.Length);
            if (rest.IndexOfAny(new[] { '?', '#', '@', ':', '%', '\\' }) >= 0)
                return default;
            rest = rest.TrimEnd('/');
            var parts = rest.Split('/');
            if (parts.Length == 1 && parts[0].Equals("watch", StringComparison.OrdinalIgnoreCase))
                return new Link(Kind.Watch, null);
            if (parts.Length == 2 && parts[0].Equals("duel", StringComparison.OrdinalIgnoreCase) && IsId(parts[1]))
                return new Link(Kind.Duel, parts[1]);
            return default;
        }

        private static bool IsId(string s)
        {
            if (s.Length == 0 || s.Length > 64)
                return false;
            foreach (var c in s)
                if (!((c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')))
                    return false;
            return true;
        }

        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void Install()
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            Application.deepLinkActivated += Handle;
            if (!string.IsNullOrEmpty(Application.absoluteURL))
                Handle(Application.absoluteURL);
            var go = new GameObject("MobileMenuRewire");
            UnityEngine.Object.DontDestroyOnLoad(go);
            go.AddComponent<Rewirer>();
#endif
        }

        private static void Handle(string url)
        {
            var l = Parse(url);
            Debug.Log($"[mlink] link → {l.Kind}{(l.Id != null ? " " + l.Id : "")}"); // S10: the raw URL is not logged
            if (l.Kind == Kind.Watch)
                ConfirmWatch(); // red team A3: a link (any web page can open one) never starts anything without a tap
            else if (l.Kind == Kind.Duel)
            {
                PendingDuel = l.Id;
                Debug.Log("[mduel] duel link: " + FallRush.Mobile.Duel.DuelScreen.Open(l.Id)); // M4 stub: a ghost on this phone replays
            }
        }

        /// <summary>A3: "Watch the live match?" with a WATCH button; nothing connects until it is tapped.</summary>
        private static void ConfirmWatch()
        {
            if (OnChainSession.Instance != null || UnityEngine.Object.FindAnyObjectByType<WatchPrompt>() != null)
                return;
            var go = new GameObject("MobileWatchPrompt", typeof(RectTransform), typeof(Canvas), typeof(CanvasScaler), typeof(GraphicRaycaster));
            UnityEngine.Object.DontDestroyOnLoad(go);
            var c = go.GetComponent<Canvas>();
            c.renderMode = RenderMode.ScreenSpaceOverlay;
            c.sortingOrder = 60;
            var sc = go.GetComponent<CanvasScaler>();
            sc.uiScaleMode = CanvasScaler.ScaleMode.ScaleWithScreenSize;
            sc.referenceResolution = new Vector2(1920, 1080);
            sc.matchWidthOrHeight = 1f;
            go.AddComponent<WatchPrompt>().Build((RectTransform)go.transform);
        }

        private sealed class WatchPrompt : MonoBehaviour
        {
            public void Build(RectTransform root)
            {
                Button(root, "WATCH THE LIVE MATCH", new Vector2(-230, 0), () => { Destroy(gameObject); Watch(); });
                Button(root, "NOT NOW", new Vector2(230, 0), () => Destroy(gameObject));
            }

            private static void Button(RectTransform root, string label, Vector2 at, UnityEngine.Events.UnityAction onTap)
            {
                var b = new GameObject(label, typeof(RectTransform), typeof(Image), typeof(Button));
                var rt = (RectTransform)b.transform;
                rt.SetParent(root, false);
                rt.anchorMin = rt.anchorMax = new Vector2(0.5f, 0.5f);
                rt.anchoredPosition = at;
                rt.sizeDelta = new Vector2(420, 110);
                b.GetComponent<Image>().color = new Color(1f, 0.82f, 0.2f);
                b.GetComponent<Button>().onClick.AddListener(onTap);
                var l = new GameObject("Label", typeof(RectTransform), typeof(TextMeshProUGUI));
                var lrt = (RectTransform)l.transform;
                lrt.SetParent(rt, false);
                lrt.anchorMin = Vector2.zero;
                lrt.anchorMax = Vector2.one;
                lrt.offsetMin = lrt.offsetMax = Vector2.zero;
                var t = l.GetComponent<TextMeshProUGUI>();
                t.text = label;
                t.richText = false;
                t.fontSize = 34;
                t.alignment = TextAlignmentOptions.Center;
                t.color = new Color(0.16f, 0.08f, 0.3f);
            }
        }

        /// <summary>Spectate the arena's live on-chain match in the app.</summary>
        public static void Watch()
        {
            if (OnChainSession.Instance != null || FallRush.Mobile.Watch.ArenaBoard2D.IsOpen)
                return;
            // M2: a League match from the pinned gateway when this build ships one; else the relay's on-chain spectate
            if (FallRush.Mobile.Net.MobileProfile.DefaultGateway().gateway != null)
            {
                var why = FallRush.Mobile.Watch.ArenaBoard2D.Open();
                Debug.Log("[mlink] watch: league board" + (why == null ? "" : " refused: " + why));
                if (why == null)
                    return;
            }
            // S1: the target and the pinned relay come from this build's shipped chain config, never from the link
            var cfg = FallRush.Mobile.Net.MobileProfile.Build();
            var s = OnChainSession.Begin(cfg);
            s.Spectate = true;
            Debug.Log("[mlink] watch: on-chain spectate (" + cfg.target + ")");
        }

        /// <summary>
        /// Pure (EditMode-tested): when the menu rewire runs after a scene load. The menu builds its hub in Start, and a
        /// cold first launch can stall for seconds before it exists, so the window counts frames, not seconds, and ends
        /// once PLAY is rewired (or after <see cref="MaxFrames"/>).
        /// </summary>
        public sealed class RewireWindow
        {
            public const int EveryFrames = 15, MaxFrames = 3600;
            private int _frames;
            private bool _done = true;

            /// <summary>A scene load (or the boot): rewire again. <paramref name="now"/> is unused (frames, not time).</summary>
            public void Arm(float now)
            {
                _frames = 0;
                _done = false;
            }

            /// <summary>Called once per frame: true when a rewire pass is due this frame (every 15 frames).</summary>
            public bool Due(float now)
            {
                if (_done)
                    return false;
                if (++_frames > MaxFrames)
                {
                    _done = true;
                    return false;
                }

                return _frames % EveryFrames == 0;
            }

            /// <summary>The result of a pass: PLAY is rewired (now or before) ends the window.</summary>
            public void Rewired(bool playRewired)
            {
                if (playRewired)
                    _done = true;
            }
        }

        private sealed class Rewirer : MonoBehaviour
        {
            private readonly RewireWindow _w = new RewireWindow();
            private void OnEnable() => SceneManager.sceneLoaded += OnScene;
            private void OnDisable() => SceneManager.sceneLoaded -= OnScene;
            private void OnScene(Scene s, LoadSceneMode m) => _w.Arm(Time.unscaledTime);
            private void Start() => _w.Arm(Time.unscaledTime);

            private void Update()
            {
                if (_w.Due(Time.unscaledTime))
                    _w.Rewired(RewireMenu());
            }
        }

        private static Component FindMenu()
        {
            foreach (var mb in UnityEngine.Object.FindObjectsByType<MonoBehaviour>(FindObjectsSortMode.None))
                if (mb.GetType().Name == "MenuScreen")
                    return mb;
            return null;
        }

        /// <summary>
        /// The phone plays on-chain only: CREATE ROOM / JOIN ROOM start the classic off-chain game server (on a phone that
        /// resolves to a loopback address that cannot exist), so their mode cards are hidden and the menu stays on Quick
        /// Match. Mobile code only (the menu's private mode cards, by reflection); the WebGL menu is unchanged.
        /// </summary>
        public static int HideClassicRooms(Component menu)
        {
            var f = menu.GetType().GetField("_modeCards", System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.NonPublic);
            if (!(f?.GetValue(menu) is UiKit.Card[] cards))
                return 0;
            var hidden = 0;
            for (var i = 1; i < cards.Length; i++) // 0 = QUICK MATCH, 1 = CREATE ROOM, 2 = JOIN ROOM
            {
                var slot = cards[i]?.Root != null ? cards[i].Root.parent : null; // the layout slot that holds the card
                if (slot == null || !slot.gameObject.activeSelf)
                    continue;
                slot.gameObject.SetActive(false);
                hidden++;
            }
            if (hidden > 0)
                Debug.Log($"[mlink] classic rooms hidden ({hidden} mode cards): the phone plays on-chain only");
            return hidden;
        }

        /// <summary>The menu's buttons to rewire, inactive ones included: the hub (PLAY, Watch, the mode cards) is built
        /// in Start but stays hidden until TAP TO PLAY, after the rewire window has closed.</summary>
        public static Button[] MenuButtons() =>
            UnityEngine.Object.FindObjectsByType<Button>(FindObjectsInactive.Include, FindObjectsSortMode.None);

        /// <summary>The menu's PLAY → on-chain Quick Play, its Watch button → in-app Watch (its web listener opens /live),
        /// and the classic CREATE / JOIN mode cards hidden.</summary>
        private static bool RewireMenu()
        {
            Rewire(FindMenu(), MenuButtons(), out var play);
            return play;
        }

        /// <summary>One rewire pass over <paramref name="buttons"/> of <paramref name="menu"/> (null when not found);
        /// returns how many classic mode cards it hid.</summary>
        public static int Rewire(Component menu, System.Collections.Generic.IEnumerable<Button> buttons) => Rewire(menu, buttons, out _);

        /// <summary>As above; <paramref name="playRewired"/> = a PLAY button is rewired after this pass.</summary>
        public static int Rewire(Component menu, System.Collections.Generic.IEnumerable<Button> buttons, out bool playRewired)
        {
            playRewired = false;
            // the classic cards go whatever the PLAY label says right now (the player may have picked CREATE first)
            var hidden = menu != null ? HideClassicRooms(menu) : 0;
            foreach (var b in buttons)
            {
                var t = b.GetComponentInChildren<TMP_Text>(true);
                if (t != null && t.text == "PLAY" && b.GetComponent<Rewired>() != null)
                    playRewired = true;
                if (t != null && t.text == "PLAY" && b.GetComponent<Rewired>() == null)
                {
                    // M1: Quick Play = the on-chain match; no label ever reaches the menu's off-chain handler
                    if (menu == null)
                        continue;
                    b.gameObject.AddComponent<Rewired>();
                    b.onClick.RemoveAllListeners();
                    var btn = b;
                    b.onClick.AddListener(() => MobilePlay.OnPlay(btn));
                    playRewired = true;
                    Debug.Log("[mlink] menu PLAY → on-chain quick play");
                    continue;
                }

                if (t == null || t.text != "Watch")
                    continue;
                if (b.GetComponent<Rewired>() != null)
                    continue;
                b.gameObject.AddComponent<Rewired>();
                b.onClick.RemoveAllListeners();
                b.onClick.AddListener(Watch);
                Debug.Log("[mlink] menu Watch → in-app spectate");
            }

            return hidden;
        }
    }
}
