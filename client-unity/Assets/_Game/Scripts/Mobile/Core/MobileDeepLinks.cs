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

        /// <summary>The menu builds its buttons in Start: rewire for a few seconds after every scene load.</summary>
        private sealed class Rewirer : MonoBehaviour
        {
            private float _until;
            private void OnEnable() => SceneManager.sceneLoaded += OnScene;
            private void OnDisable() => SceneManager.sceneLoaded -= OnScene;
            private void OnScene(Scene s, LoadSceneMode m) => _until = Time.unscaledTime + 5f;
            private void Start() => _until = Time.unscaledTime + 5f;

            private void Update()
            {
                if (Time.unscaledTime < _until && Time.frameCount % 15 == 0)
                    RewireMenu();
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
        internal static int HideClassicRooms(Component menu)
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

        /// <summary>The menu's Watch button → in-app Watch (its web listener opens /live).</summary>
        /// <summary>The menu's buttons to rewire, inactive ones included: the hub (PLAY, Watch, the mode cards) is built
        /// in Start but stays hidden until TAP TO PLAY, after the rewire window has closed.</summary>
        public static Button[] MenuButtons() =>
            UnityEngine.Object.FindObjectsByType<Button>(FindObjectsInactive.Include, FindObjectsSortMode.None);

        private static void RewireMenu()
        {
            foreach (var b in MenuButtons())
            {
                var t = b.GetComponentInChildren<TMP_Text>(true);
                if (t != null && t.text == "PLAY" && b.GetComponent<Rewired>() == null)
                {
                    // M1: Quick Play = the on-chain match (CREATE / JOIN labels keep the menu's handler)
                    var menu = FindMenu();
                    if (menu == null)
                        continue;
                    var own = MobilePlay.MenuOnPlay(menu);
                    b.gameObject.AddComponent<Rewired>();
                    b.onClick.RemoveAllListeners();
                    var btn = b;
                    b.onClick.AddListener(() => MobilePlay.OnPlay(btn, own));
                    Debug.Log("[mlink] menu PLAY → on-chain quick play");
                    HideClassicRooms(menu);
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
        }
    }
}
