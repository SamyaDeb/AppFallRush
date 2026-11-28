using System;
using System.Collections;
using System.Collections.Generic;
using System.Text;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Net;
using TMPro;
using UnityEngine;
using UnityEngine.Networking;
using UnityEngine.UI;

namespace FallRush.Mobile.Watch
{
    /// <summary>
    /// M2 Watch on the phone: a live League match from the gateway's frame stream (<see cref="ArenaFrameFeed"/> →
    /// <see cref="ArenaWatchModel"/>), drawn as a top-down 2D board: every Rushling as a coloured dot with its name, the
    /// lid grid (Lid Flip), the beat / phase, the agents' thoughts, the event ticker and a "✓ on Solana" count of beats
    /// whose preview the chain confirmed. This is the plan's 2D live-board fallback; the 3D Arena Spectate scene is W6's
    /// (not merged yet) and will take the same feed. The gateway URL comes only from this build's shipped config
    /// (<c>mobile.gateway</c>, pinned like the relay: S1); it never comes from a link.
    /// </summary>
    public sealed class ArenaBoard2D : MonoBehaviour
    {
        private static readonly Color[] SeatColors =
        {
            new Color(1f, .27f, .45f), new Color(.25f, .65f, 1f), new Color(1f, .78f, .2f), new Color(.45f, .9f, .45f),
            new Color(.75f, .45f, 1f), new Color(1f, .55f, .2f), new Color(.2f, .9f, .85f), new Color(1f, .5f, .8f),
            new Color(.6f, .8f, .2f), new Color(.55f, .6f, 1f), new Color(.95f, .95f, .95f), new Color(.6f, .45f, .3f),
        };
        private static readonly Color[] LidColors =
        {
            new Color(.35f, .38f, .45f), new Color(1f, .8f, .15f), new Color(.08f, .08f, .1f), new Color(.2f, .2f, .22f), new Color(1f, .45f, .2f),
        };

        private static ArenaBoard2D _open;
        private ArenaFrameFeed _feed;
        private readonly ArenaWatchModel _model = new ArenaWatchModel();
        private byte[] _buf = new byte[1 << 20];
        private readonly List<ArenaPlayer> _players = new List<ArenaPlayer>();
        private RectTransform _map, _lidPanel;
        private TMP_Text _head, _status, _side, _ticker;
        private readonly Dictionary<int, (RectTransform dot, TMP_Text label)> _dots = new Dictionary<int, (RectTransform, TMP_Text)>();
        private readonly List<Image> _lids = new List<Image>();
        private readonly StringBuilder _sb = new StringBuilder();
        private string _world, _note, _replayTitle;
        private readonly List<string> _log = new List<string>(); // this match's messages (capped): the champion's ghost
        public const int MaxLog = 20000;
        private GameObject _ghostButton;
        private string _savedGhost;

        public static bool IsOpen => _open != null;

        /// <summary>The match the board's gateway says it shows (snapshot <c>match</c>, base58), or null. The bet sheet only
        /// offers bets when this equals the chain's Arena.match_account of the app's arena (red team M3 #1).</summary>
        public static string CurrentMatch => _open != null && _open._replayTitle == null ? _open._model.Match : null;

        /// <summary>Opens the board on the first live world of the pinned gateway; returns why not, or null.</summary>
        public static string Open()
        {
            if (_open != null)
                return null;
            var (target, gateway) = MobileProfile.DefaultGateway();
            if (gateway == null)
                return "no League gateway in this build";
            var refused = LiveGuard.CheckGateway(gateway, MobileDebug.IsDevelopment, true);
            if (refused != null)
                return refused;
            Create();
            _open.StartCoroutine(_open.Connect(gateway));
            Debug.Log($"[mwatch] arena board: gateway of '{target}' ({(MobileDebug.IsDevelopment ? gateway : LiveGuard.HostOf(gateway))})");
            return null;
        }

        /// <summary>M4: replays saved frames (a ghost) offline on the board, every tick, no gateway.</summary>
        public static string OpenReplay(IEnumerable<string> messages, string title)
        {
            if (_open != null)
                CloseBoard();
            Create();
            _open._replayTitle = title;
            _open._model.NoCatchUp = true;
            foreach (var m in messages)
                _open._model.Apply(m);
            Debug.Log($"[mwatch] replay {title}: {_open._model.FrameCount} frames");
            return null;
        }

        private static void Create()
        {
            var go = new GameObject("ArenaBoard2D", typeof(RectTransform), typeof(Canvas), typeof(CanvasScaler), typeof(GraphicRaycaster));
            DontDestroyOnLoad(go);
            var c = go.GetComponent<Canvas>();
            c.renderMode = RenderMode.ScreenSpaceOverlay;
            c.sortingOrder = 950;
            var sc = go.GetComponent<CanvasScaler>();
            sc.uiScaleMode = CanvasScaler.ScaleMode.ScaleWithScreenSize;
            sc.referenceResolution = new Vector2(1920, 1080);
            sc.matchWidthOrHeight = 1f;
            _open = go.AddComponent<ArenaBoard2D>();
            _open.Build((RectTransform)go.transform);
        }

        public static void CloseBoard()
        {
            if (_open != null)
                Destroy(_open.gameObject);
        }

        private void OnDestroy()
        {
            _feed?.Dispose();
            if (_open == this)
                _open = null;
        }

        /// <summary>ws(s)://host/ → http(s)://host (for GET /v1/worlds).</summary>
        public static string HttpBase(string gateway)
        {
            var g = gateway.TrimEnd('/');
            return g.StartsWith("wss://", StringComparison.OrdinalIgnoreCase) ? "https://" + g.Substring(6)
                : g.StartsWith("ws://", StringComparison.OrdinalIgnoreCase) ? "http://" + g.Substring(5) : g;
        }

        /// <summary>The world to watch from a <c>GET /v1/worlds</c> body: the first whose phase is not "done", else the first.</summary>
        public static string PickWorld(string worldsJson)
        {
            object w;
            try { w = MiniJson.Parse(worldsJson); } catch (FormatException) { return null; }
            if (!(w is List<object> list) || list.Count == 0)
                return null;
            foreach (var x in list)
                if (MiniJson.Str(x, "phase") != "done" && MiniJson.Str(x, "id") is string id)
                    return id;
            return MiniJson.Str(list[0], "id");
        }

        private IEnumerator Connect(string gateway)
        {
            _note = "finding a live match…";
            var url = HttpBase(gateway) + "/v1/worlds";
            if (LiveGuard.CheckGateway(url, MobileDebug.IsDevelopment, false) == null)
                using (var req = UnityWebRequest.Get(url))
                {
                    req.redirectLimit = 0;
                    req.timeout = 8;
                    yield return req.SendWebRequest();
                    if (req.result == UnityWebRequest.Result.Success)
                        _world = PickWorld(req.downloadHandler.text);
                }

            // a recorded match (tools/arena-frames/serve.mjs) accepts any world id; a real gateway lists its worlds
            _world ??= "live";
            _feed = new ArenaFrameFeed(MobileDebug.IsDevelopment);
            var err = _feed.Connect(ArenaFrameFeed.WatchUrl(gateway, _world, -1), -1);
            _note = err == null ? null : "cannot watch: " + err;
            Debug.Log($"[mwatch] watching world {_world}{(err == null ? "" : ": " + err)}");
        }

        private void Update()
        {
            if (_feed != null)
            {
                var n = _feed.Drain(_buf, _buf.Length, 4096);
                if (n < 0)
                {
                    _buf = new byte[-n]; // W6-02: the next record is bigger than the buffer
                    n = _feed.Drain(_buf, _buf.Length, 4096);
                }
                foreach (var (_, _, text) in ArenaFeedQueue.Records(_buf, Math.Max(0, n)))
                {
                    _model.Apply(text);
                    if (_log.Count < MaxLog)
                        _log.Add(text);
                }
            }

            _model.Advance(Time.unscaledDeltaTime);
            var frame = _model.Sample(_players);
            DrawPlayers();
            DrawLids(frame?.Lids);
            if (Time.frameCount % 10 == 0)
                DrawText();
            var ghostReady = _replayTitle == null && _model.Champion >= 0 && _savedGhost == null;
            if (_ghostButton.activeSelf != ghostReady)
                _ghostButton.SetActive(ghostReady);
            if (Time.frameCount % 300 == 0 && _model.Messages > 0)
                Debug.Log($"[mwatch] beat {_model.Beat} {_model.Phase} tick {_model.NewestTick} play {_model.Playhead:F0} msgs {_model.Messages} verified {_model.VerifiedBeats} unverified {_model.UnverifiedBeats} reloads {_model.Reloads} dup {_model.Duplicates} skips {_model.Skips} link {_feed?.State} gen {_feed?.ConnGen} lastBeat {_feed?.LastBeat}");
        }

        // ------------------------------------------------------------------ drawing

        private void DrawPlayers()
        {
            var w = _map.rect.width;
            var h = _map.rect.height;
            float minX = _model.MinX, maxX = _model.MaxX, minZ = _model.MinZ, maxZ = _model.MaxZ;
            if (minX > maxX)
                return;
            var span = Math.Max(4f, Math.Max(maxX - minX, maxZ - minZ)) * 1.1f;
            var cx = (minX + maxX) * .5f;
            var cz = (minZ + maxZ) * .5f;
            var scale = Math.Min(w, h) / span;
            var seen = new HashSet<int>();
            foreach (var p in _players)
            {
                seen.Add(p.Slot);
                if (!_dots.TryGetValue(p.Slot, out var d))
                {
                    d = MakeDot(p.Slot);
                    _dots[p.Slot] = d;
                }

                d.dot.gameObject.SetActive(true);
                d.dot.anchoredPosition = new Vector2((p.X - cx) * scale, (p.Z - cz) * scale);
                var col = SeatColors[((ColorOf(p.Slot) % SeatColors.Length) + SeatColors.Length) % SeatColors.Length];
                d.dot.GetComponent<Image>().color = p.Out ? new Color(col.r, col.g, col.b, .25f) : col;
                d.dot.localScale = Vector3.one * (1f + Mathf.Clamp(p.Y, -2f, 6f) * .06f); // a little bigger when high
                d.label.text = (p.Slot == _model.Champion ? "* " : "") + _model.NameOf(p.Slot) + (p.Qualified ? " (Q)" : ""); // plain text
                d.label.alpha = p.Out ? .35f : 1f;
            }

            foreach (var kv in _dots)
                if (!seen.Contains(kv.Key))
                    kv.Value.dot.gameObject.SetActive(false);
        }

        private int ColorOf(int slot) => _model.Seats.TryGetValue(slot, out var s) ? s.Color : slot;

        private void DrawLids(byte[] lids)
        {
            var n = ArenaWatchModel.LidCount(lids);
            _lidPanel.gameObject.SetActive(n > 0);
            if (n == 0)
                return;
            var side = Mathf.CeilToInt(Mathf.Sqrt(n));
            var cell = Mathf.Min(_lidPanel.rect.width, _lidPanel.rect.height) / side;
            while (_lids.Count < n)
            {
                var go = new GameObject("Lid", typeof(RectTransform), typeof(Image));
                go.transform.SetParent(_lidPanel, false);
                _lids.Add(go.GetComponent<Image>());
            }

            for (var i = 0; i < _lids.Count; i++)
            {
                var img = _lids[i];
                img.gameObject.SetActive(i < n);
                if (i >= n)
                    continue;
                var rt = img.rectTransform;
                rt.anchorMin = rt.anchorMax = rt.pivot = new Vector2(0, 1);
                rt.sizeDelta = new Vector2(cell - 2, cell - 2);
                rt.anchoredPosition = new Vector2(i % side * cell, -(i / side) * cell);
                img.color = LidColors[Math.Min(ArenaWatchModel.LidState(lids, i), LidColors.Length - 1)];
            }
        }

        private void DrawText()
        {
            _head.text = _replayTitle != null ? $"{_replayTitle} · a replay of a recorded run" : $"LIVE ARENA · {(_model.RoundName ?? "waiting for the match")}";
            var link = _feed == null ? "connecting" : _feed.State switch
            {
                ArenaFeedState.Live => "live",
                ArenaFeedState.Reconnecting => "reconnecting…",
                ArenaFeedState.Connecting => "connecting…",
                ArenaFeedState.Closed => "closed",
                _ => "-",
            };
            if (_replayTitle != null)
            {
                _status.text = $"tick {_model.Playhead:F0} of {_model.NewestTick}";
                return;
            }
            // red team M2 #15: the count is the gateway's own claim (the phone cannot check a League world's chain yet)
            _status.text = _note ?? $"beat {Math.Max(0, _model.Beat)} · {_model.Phase} · the gateway reports {_model.VerifiedBeats} beats verified on Solana" +
                (_model.Reloads > 0 ? $" · {_model.Reloads} corrected by the chain" : "") + (_model.Aborted ? " · match aborted" : "") + $" · {link}";
            _sb.Clear();
            foreach (var s in _model.Seats.Values)
                if (s.Kind != "BOT")
                    _sb.Append(s.Out ? "<alpha=#66>" : "").Append(Esc(s.Name)).Append(s.Out ? " (out)<alpha=#FF>" : "").Append('\n');
            if (_model.Thoughts.Count > 0)
            {
                _sb.Append("\n<b>THINKING</b>\n");
                foreach (var (slot, text) in _model.Thoughts)
                    _sb.Append(Esc(_model.NameOf(slot))).Append(": ").Append(Esc(Trim(text, 70))).Append('\n');
            }
            _side.text = _sb.ToString();
            _sb.Clear();
            for (var i = Math.Max(0, _model.Events.Count - 5); i < _model.Events.Count; i++)
                _sb.Append(_model.Events[i]).Append("   ");
            _ticker.text = _sb.ToString();
        }

        /// <summary>Names and thoughts are agent-written (untrusted): no TMP markup may pass (only the side panel uses
        /// rich text, for our own fading of players who are out).</summary>
        public static string Esc(string s) => (s ?? "").Replace('<', '‹').Replace('>', '›').Replace('\\', '/');

        private static string Trim(string s, int n) => s.Length <= n ? s : s.Substring(0, n - 1) + "…";

        // ------------------------------------------------------------------ layout

        private void Build(RectTransform root)
        {
            var bg = Panel(root, "Bg", new Color(.06f, .07f, .11f, .97f));
            Stretch(bg, 0, 0, 0, 0);
            _head = Text(root, 40, FontStyles.Bold, TextAlignmentOptions.TopLeft);
            Place(_head.rectTransform, new Vector2(0, 1), new Vector2(40, -24), new Vector2(1300, 56));
            _status = Text(root, 22, FontStyles.Normal, TextAlignmentOptions.TopLeft);
            Place(_status.rectTransform, new Vector2(0, 1), new Vector2(40, -84), new Vector2(1500, 34));

            var mapBg = Panel(root, "Map", new Color(.12f, .14f, .2f, 1f));
            Place(mapBg, new Vector2(0, 0), new Vector2(40, 110), new Vector2(1060, 820));
            _map = new GameObject("Dots", typeof(RectTransform)).GetComponent<RectTransform>();
            _map.SetParent(mapBg, false);
            Stretch(_map, 30, 30, 30, 30);

            _lidPanel = new GameObject("Lids", typeof(RectTransform)).GetComponent<RectTransform>();
            _lidPanel.SetParent(root, false);
            Place(_lidPanel, new Vector2(0, 0), new Vector2(1130, 520), new Vector2(400, 400));

            _side = Text(root, 22, FontStyles.Normal, TextAlignmentOptions.TopLeft);
            _side.richText = true; // our markup only; every untrusted string goes through Esc
            _side.parseCtrlCharacters = false; // red team M2 #15: no \u003c-style escapes decoded after Esc
            Place(_side.rectTransform, new Vector2(1, 1), new Vector2(-40, -140), new Vector2(360, 800));
            _side.rectTransform.pivot = new Vector2(1, 1);
            _ticker = Text(root, 22, FontStyles.Italic, TextAlignmentOptions.BottomLeft);
            Place(_ticker.rectTransform, new Vector2(0, 0), new Vector2(40, 40), new Vector2(1500, 50));

            var close = new GameObject("Close", typeof(RectTransform), typeof(Image), typeof(Button));
            close.transform.SetParent(root, false);
            close.GetComponent<Image>().color = new Color(1f, .8f, .2f);
            var crt = (RectTransform)close.transform;
            crt.anchorMin = crt.anchorMax = crt.pivot = new Vector2(1, 1);
            crt.anchoredPosition = new Vector2(-40, -28);
            crt.sizeDelta = new Vector2(200, 72);
            close.GetComponent<Button>().onClick.AddListener(CloseBoard);

            // M4: once a champion is crowned, save their run as a ghost on this phone and share "Beat my ghost"
            _ghostButton = new GameObject("Ghost", typeof(RectTransform), typeof(Image), typeof(Button));
            _ghostButton.transform.SetParent(root, false);
            _ghostButton.GetComponent<Image>().color = new Color(.75f, .45f, 1f);
            var grt = (RectTransform)_ghostButton.transform;
            grt.anchorMin = grt.anchorMax = grt.pivot = new Vector2(1, 0);
            grt.anchoredPosition = new Vector2(-40, 40);
            grt.sizeDelta = new Vector2(420, 72);
            _ghostButton.GetComponent<Button>().onClick.AddListener(SaveChampionGhost);
            var gt = Text(grt, 24, FontStyles.Bold, TextAlignmentOptions.Center);
            gt.text = "SAVE & SHARE CHAMPION GHOST";
            gt.color = Color.black;
            Stretch(gt.rectTransform, 0, 0, 0, 0);
            _ghostButton.SetActive(false);
            var ct = Text(crt, 30, FontStyles.Bold, TextAlignmentOptions.Center);
            ct.text = "CLOSE";
            ct.color = Color.black;
            Stretch(ct.rectTransform, 0, 0, 0, 0);
        }

        private void SaveChampionGhost()
        {
            var g = FallRush.Mobile.Duel.GhostTrack.FromMessages(_log, _model.Champion);
            if (g == null)
            {
                _note = "No frames of the champion to save.";
                return;
            }
            _savedGhost = g.Save(Application.persistentDataPath);
            _note = $"Ghost saved ({g.Samples.Length} ticks; {FallRush.Mobile.Duel.DuelScreen.PracticeLabel.ToLowerInvariant()}). Share it: {FallRush.Mobile.Duel.DuelScreen.Link(_savedGhost)}";
            Debug.Log($"[mduel] saved champion ghost {_savedGhost} slot {g.Slot} ticks {g.Samples.Length}");
            FallRush.Mobile.Duel.DuelScreen.Share(_savedGhost);
        }

        private (RectTransform, TMP_Text) MakeDot(int slot)
        {
            var go = new GameObject("Dot" + slot, typeof(RectTransform), typeof(Image));
            var rt = (RectTransform)go.transform;
            rt.SetParent(_map, false);
            rt.anchorMin = rt.anchorMax = rt.pivot = new Vector2(.5f, .5f);
            rt.sizeDelta = new Vector2(26, 26);
            var label = Text(rt, 18, FontStyles.Bold, TextAlignmentOptions.Bottom);
            Place(label.rectTransform, new Vector2(.5f, 1f), new Vector2(0, 26), new Vector2(240, 26));
            label.rectTransform.pivot = new Vector2(.5f, 0f);
            return (rt, label);
        }

        private static RectTransform Panel(Transform parent, string name, Color c)
        {
            var go = new GameObject(name, typeof(RectTransform), typeof(Image));
            go.transform.SetParent(parent, false);
            go.GetComponent<Image>().color = c;
            return (RectTransform)go.transform;
        }

        private static TMP_Text Text(Transform parent, float size, FontStyles style, TextAlignmentOptions align)
        {
            var go = new GameObject("Text", typeof(RectTransform), typeof(TextMeshProUGUI));
            go.transform.SetParent(parent, false);
            var t = go.GetComponent<TextMeshProUGUI>();
            t.fontSize = size;
            t.fontStyle = style;
            t.alignment = align;
            t.color = Color.white;
            t.richText = false; // plain text: names, thoughts and events come from the gateway (untrusted)
            t.raycastTarget = false;
            return t;
        }

        private static void Place(RectTransform rt, Vector2 anchor, Vector2 pos, Vector2 size)
        {
            rt.anchorMin = rt.anchorMax = rt.pivot = anchor;
            rt.anchoredPosition = pos;
            rt.sizeDelta = size;
        }

        private static void Stretch(RectTransform rt, float l, float r, float t, float b)
        {
            rt.anchorMin = Vector2.zero;
            rt.anchorMax = Vector2.one;
            rt.offsetMin = new Vector2(l, b);
            rt.offsetMax = new Vector2(-r, -t);
        }
    }
}
