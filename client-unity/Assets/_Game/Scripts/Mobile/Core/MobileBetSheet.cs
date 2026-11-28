using System;
using System.Collections;
using System.Collections.Generic;
using System.Threading.Tasks;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Net;
using FallRush.Mobile.Wallet;
using FallRush.OnChain;
using TMPro;
using UnityEngine;
using UnityEngine.UI;

namespace FallRush.Mobile
{
    /// <summary>
    /// M3 Bet + Chaos: a BET pill while the phone watches or plays an on-chain match; it opens a sheet with the test-chip
    /// balance (GET CHIPS = the faucet), the Champion and Final-winner markets with live pari-mutuel payouts read from
    /// the rollup (tap a Rushling to bet the chosen amount), and the four Chaos Drops, on sale only in the Final's rush.
    /// Every transaction is built and signed on the phone (<see cref="PhoneCrowd"/>). Qualify markets are not offered in
    /// v1 (in a final-only match they never open, markets.md §2). Copy: devnet test chips, no real-money value.
    /// </summary>
    public sealed class MobileBetSheet : MonoBehaviour
    {
        private static MobileBetSheet _inst;
        private PhoneCrowd _crowd;
        private RectTransform _sheet;
        private GameObject _pill;
        private TMP_Text _balance, _status, _marketTitle;
        private readonly TMP_Text[] _rows = new TMP_Text[12];
        private readonly Button[] _rowButtons = new Button[12];
        private readonly Button[] _drops = new Button[5];
        private int _market, _amount = 1, _lastDropCount = -1;
        private bool _busy, _dropsOnSale;
        private PhoneEcon.MarketView? _view;

        public const string Disclaimer = "Devnet test chips (RUSH): no real-money value. Bets cannot be cancelled; a Chaos Drop is not refunded if the match ends before it lands.";

#if UNITY_ANDROID
        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void Install()
        {
            if (_inst != null)
                return;
            var go = new GameObject("MobileBetSheet", typeof(RectTransform), typeof(Canvas), typeof(CanvasScaler), typeof(GraphicRaycaster));
            DontDestroyOnLoad(go);
            var c = go.GetComponent<Canvas>();
            c.renderMode = RenderMode.ScreenSpaceOverlay;
            c.sortingOrder = 960;
            var sc = go.GetComponent<CanvasScaler>();
            sc.uiScaleMode = CanvasScaler.ScaleMode.ScaleWithScreenSize;
            sc.referenceResolution = new Vector2(1920, 1080);
            sc.matchWidthOrHeight = 1f;
            _inst = go.AddComponent<MobileBetSheet>();
            _inst.Build((RectTransform)go.transform);
        }
#endif

        private static bool Watching => OnChainSession.Instance != null || FallRush.Mobile.Watch.ArenaBoard2D.IsOpen;

        private byte[] _match; // the arena's current match, read from the chain (never from the gateway)
        private bool _rushLock;
        private int _armed = -1; // red team M3 #13: the row (or 100 + drop kind) armed by a first tap
        private float _armedAt;
        private float _pendingUntil; // red team M3 #14: a send that timed out may still land: no second try for a while

        private void Update()
        {
            var show = Watching;
            if (_pill.activeSelf != (show && !_sheet.gameObject.activeSelf))
                _pill.SetActive(show && !_sheet.gameObject.activeSelf);
            if (!show && _sheet.gameObject.activeSelf)
                _sheet.gameObject.SetActive(false);
            if (_armed >= 0 && Time.unscaledTime - _armedAt > 4f)
                _armed = -1;
            if (show && Time.unscaledTime >= _avoidAt)
            {
                _avoidAt = Time.unscaledTime + .5f;
                AvoidHubBar();
            }
        }

        // ------------------------------------------------------------------ pill placement (A11 G4: the BET pill sat over the hub's Watch button while PLAY waited for a lobby)

        public const float PillX = -250f, PillTop = -28f, PillW = 150f, PillH = 72f, PillGap = 12f;
        private static readonly HashSet<string> HubBarLabels = new HashSet<string> { "Profile", "Season", "Watch", "Settings", "SIGN OUT" };
        private float _avoidAt;
        private readonly List<Rect> _avoid = new List<Rect>();

        /// <summary>Screen-pixel rect of the pill (anchor + pivot top-right of a full-screen overlay canvas) with its top at
        /// <paramref name="top"/> canvas units; <paramref name="scale"/> = the canvas scale factor.</summary>
        public static Rect PillRect(float screenW, float screenH, float scale, float top) =>
            new Rect(screenW + (PillX - PillW) * scale, screenH + (top - PillH) * scale, PillW * scale, PillH * scale);

        /// <summary>The pill's top (canvas units): its usual spot, moved down below every visible button it would cover.</summary>
        public static float PillTopAvoiding(float screenW, float screenH, float scale, IReadOnlyList<Rect> avoid) =>
            TopAvoiding(t => PillRect(screenW, screenH, scale, t), PillTop, screenH, scale, avoid);

        /// <summary>Pure: the top (canvas units, anchor top) of a top-anchored rect that starts at <paramref name="home"/>
        /// and moves down below every rect of <paramref name="avoid"/> it overlaps (screen pixels).</summary>
        public static float TopAvoiding(Func<float, Rect> rectAt, float home, float screenH, float scale, IReadOnlyList<Rect> avoid)
        {
            var top = home;
            for (var pass = 0; pass < 8; pass++)
            {
                var r = rectAt(top);
                var moved = false;
                foreach (var a in avoid)
                {
                    if (!r.Overlaps(a))
                        continue;
                    var below = (a.yMin - screenH) / scale - PillGap;
                    if (below < top)
                    {
                        top = below;
                        moved = true;
                    }
                }
                if (!moved)
                    break;
            }
            return top;
        }

        // A11 G5: the shared EconomyHud chips ("⬡ chips…", UiKit canvas, anchor + pivot top-right) sat over the hub's
        // Watch / Settings while PLAY waited. The phone moves them below the hub bar, then the pill avoids the chips too.
        public static readonly Vector2 ChipsHome = new Vector2(-112f, -16f), ChipsSize = new Vector2(260f, 34f);

        public static Rect ChipsRect(float screenW, float screenH, float scale, float top) =>
            new Rect(screenW + (ChipsHome.x - ChipsSize.x) * scale, screenH + (top - ChipsSize.y) * scale, ChipsSize.x * scale, ChipsSize.y * scale);

        public static float ChipsTopAvoiding(float screenW, float screenH, float scale, IReadOnlyList<Rect> avoid) =>
            TopAvoiding(t => ChipsRect(screenW, screenH, scale, t), ChipsHome.y, screenH, scale, avoid);

        /// <summary>Moves the chips below the visible hub-bar buttons (home again once the hub is gone); returns their
        /// screen rect, or null when they are not shown.</summary>
        private Rect? AvoidChips()
        {
#if UNITY_ANDROID
            var hud = FallRush.OnChain.EconomyHud.Instance;
            var rt = hud != null ? hud.PhoneChipsRect : null;
            if (rt == null || !rt.gameObject.activeInHierarchy)
                return null;
            var scale = rt.lossyScale.x; // overlay canvas: the canvas scale factor
            var top = ChipsTopAvoiding(Screen.width, Screen.height, scale, _avoid);
            if (!Mathf.Approximately(rt.anchoredPosition.y, top))
                rt.anchoredPosition = new Vector2(ChipsHome.x, top);
            return ChipsRect(Screen.width, Screen.height, scale, top);
#else
            return null;
#endif
        }

        private void AvoidHubBar()
        {
            _avoid.Clear();
            foreach (var t in FindObjectsByType<TMP_Text>(FindObjectsSortMode.None))
            {
                if (!t.isActiveAndEnabled || !HubBarLabels.Contains(t.text) || t.transform.IsChildOf(transform))
                    continue;
                var b = t.GetComponentInParent<Button>();
                if (b == null || !b.isActiveAndEnabled)
                    continue;
                var c = new Vector3[4];
                ((RectTransform)b.transform).GetWorldCorners(c); // overlay canvases: world = screen pixels
                _avoid.Add(Rect.MinMaxRect(c[0].x, c[0].y, c[2].x, c[2].y));
            }
            var chips = AvoidChips();
            if (chips.HasValue)
                _avoid.Add(chips.Value);
            if (!_pill.activeSelf)
                return;
            var rt = (RectTransform)_pill.transform;
            var top = PillTopAvoiding(Screen.width, Screen.height, transform.lossyScale.x, _avoid);
            if (!Mathf.Approximately(rt.anchoredPosition.y, top))
                rt.anchoredPosition = new Vector2(PillX, top);
        }

        private void Open()
        {
            _sheet.gameObject.SetActive(true);
            _pill.SetActive(false);
            StopAllCoroutines();
            StartCoroutine(Poll());
        }

        private IEnumerator Poll()
        {
            if (_crowd == null)
            {
                _status.text = "Connecting your wallet…";
                var open = PhoneCrowd.Open();
                yield return new WaitUntil(() => open.IsCompleted);
                if (open.IsFaulted || open.Result.error != null)
                {
                    _status.text = open.IsFaulted ? "Could not reach the chain. Close and try again." : open.Result.error;
                    yield break;
                }
                var c = open.Result.crowd;
                _status.text = "One wallet approval sets up betting: the app can then bet and buy drops with your test chips, without asking again, for 30 minutes.";
                var ready = c.EnsureReady(); // never throws
                yield return new WaitUntil(() => ready.IsCompleted);
                if (ready.Result != null)
                {
                    _status.text = ready.Result + " (close and open BET to try again)";
                    yield break;
                }
                _crowd = c; // only once set up (red team M3 #3)
                _status.text = "Tap a Rushling, then tap again to confirm. " + Disclaimer;
            }

            while (_sheet.gameObject.activeSelf)
            {
                var t = Refresh();
                yield return new WaitUntil(() => t.IsCompleted);
                yield return new WaitForSecondsRealtime(2f);
            }
        }

        private async Task Refresh()
        {
            if (_crowd == null)
                return;
            var k = _market; // red team M3 #11: a tab switch during the reads discards this result
            try
            {
                var bal = await _crowd.Balance();
                var match = await _crowd.MatchAccount();
                var m = await _crowd.Market(k);
                var (round, phase, tick) = await _crowd.RoundPhase();
                var d = await _crowd.Drops();
                if (k != _market)
                    return;
                _match = match;
                // markets.md §5: while a RUSH runs its end can be computed before the chain reaches it: Champion bets
                // are hidden then (honest users would get a worse deal than a bot), until the program locks them (§10.1)
                _rushLock = k == 0 && phase == PhoneCrowd.RushPhase;
                _balance.text = bal == null ? "chips: -" : $"{bal.Value / (double)PhoneEcon.OneRush:F0} RUSH (test chips)";
                _view = PhoneCrowd.MarketOpenFor(m, match) || (m != null && match != null && PhoneCrowd.Same(m.Value.MatchAccount, match)) ? m : null;
                var dropWhy = PhoneCrowd.DropRefusal(round, phase, tick, d, match);
                _dropsOnSale = dropWhy == null;
                for (var kind = 1; kind <= 4; kind++)
                    _drops[kind].interactable = _dropsOnSale && !_busy;
                if (d != null && match != null && PhoneCrowd.Same(d.Value.MatchAccount, match))
                {
                    if (_lastDropCount >= 0 && d.Value.Count > _lastDropCount && d.Value.Kinds.Length > 0)
                    {
                        var kind = d.Value.Kinds[d.Value.Kinds.Length - 1];
                        MobileHaptics.DropLanded();
                        _status.text = $"Someone bought a Chaos Drop ({(kind >= 1 && kind <= 4 ? PhoneEcon.DropNames[kind] : "unknown")}): it should land at the next beat.";
                    }
                    _lastDropCount = d.Value.Count;
                }
                DrawMarket();
            }
            catch (Exception e)
            {
                _status.text = ChainErrors.Explain(e.Message);
            }
        }

        /// <summary>red team M3 #1: the board shows a gateway world the phone cannot tie to this app's arena yet; bets are
        /// offered only for the arena this build plays (its chain match), never labelled with gateway names.</summary>
        private string WatchMismatch()
        {
            if (!FallRush.Mobile.Watch.ArenaBoard2D.IsOpen)
                return null;
            var shown = FallRush.Mobile.Watch.ArenaBoard2D.CurrentMatch;
            if (shown == null || _match == null)
                return "This app cannot match the game you are watching to a chain arena yet, so betting is off here.";
            try
            {
                return PhoneCrowd.Same(Base58.Decode(shown), _match) ? null : "The game you are watching is not this app's arena, so betting is off here.";
            }
            catch (Exception)
            {
                return "This app cannot match the game you are watching to a chain arena yet, so betting is off here.";
            }
        }

        private void DrawMarket()
        {
            var mismatch = WatchMismatch();
            var open = _view?.Open == true && mismatch == null && !_rushLock && Time.unscaledTime >= _pendingUntil;
            _marketTitle.text = $"{PhoneEcon.MarketName(_market).ToUpperInvariant()} · {(open ? "open" : "closed")} · pool {(_view?.Pool ?? 0) / (double)PhoneEcon.OneRush:F0} RUSH · arena #{_crowd?.Tx.ArenaId} match {Short(_match)}";
            for (var s = 0; s < 12; s++)
            {
                var payout = _view == null ? 0 : PhoneEcon.Payout(_view.Value, s);
                var stake = _view == null ? 0 : _view.Value.Stake[s] / (double)PhoneEcon.OneRush;
                var arm = _armed == s ? $"  TAP AGAIN: bet {_amount} RUSH" : "";
                _rows[s].text = $"Seat {s + 1}   {(payout > 0 ? $"pays x{payout:F1}" : "no bets yet")}   ({stake:F0} RUSH on it){arm}";
                _rowButtons[s].interactable = open && !_busy;
            }
            if (mismatch != null)
                _status.text = mismatch;
            else if (_rushLock)
                _status.text = "Champion bets pause while a rush is running; they reopen between rounds.";
        }

        private static string Short(byte[] k)
        {
            if (k == null)
                return "-";
            var b = Base58.Encode(k);
            return b.Length > 8 ? b.Substring(0, 4) + "…" + b.Substring(b.Length - 4) : b;
        }

        private bool Arm(int what, string prompt)
        {
            if (_armed == what && Time.unscaledTime - _armedAt <= 4f)
            {
                _armed = -1;
                return true;
            }
            _armed = what;
            _armedAt = Time.unscaledTime;
            _status.text = prompt;
            DrawMarket();
            return false;
        }

        private async void Bet(int slot)
        {
            if (_busy || _crowd == null || _match == null || WatchMismatch() != null || Time.unscaledTime < _pendingUntil)
                return;
            if (!Arm(slot, $"Tap Seat {slot + 1} again to bet {_amount} RUSH (bets cannot be cancelled)."))
                return;
            _busy = true;
            try
            {
                _status.text = $"Betting {_amount} RUSH on Seat {slot + 1}…";
                var err = await _crowd.PlaceBet(_market, slot, _amount * PhoneEcon.OneRush, _match);
                Result(err, $"Bet placed: {_amount} RUSH on Seat {slot + 1}.");
                if (err == null)
                    MobileHaptics.Pulse(30, 120);
            }
            catch (Exception e)
            {
                _status.text = ChainErrors.Explain(e.Message);
            }
            finally
            {
                _busy = false; // red team M3 #2
            }
            await Refresh();
        }

        private async void Drop(int kind)
        {
            if (_busy || _crowd == null || kind < 1 || kind > 4 || Time.unscaledTime < _pendingUntil)
                return;
            if (!Arm(100 + kind, $"Tap {PhoneEcon.DropNames[kind]} again to buy it for {PhoneEcon.DropPriceRush[kind]} RUSH (not refunded if the match ends first)."))
                return;
            _busy = true;
            try
            {
                _status.text = $"Buying {PhoneEcon.DropNames[kind]} ({PhoneEcon.DropPriceRush[kind]} RUSH)…";
                var err = await _crowd.BuyDrop(kind);
                Result(err, $"{PhoneEcon.DropNames[kind]} bought: it should land at the next beat (not if the match ends first).");
            }
            catch (Exception e)
            {
                _status.text = ChainErrors.Explain(e.Message);
            }
            finally
            {
                _busy = false;
            }
            await Refresh();
        }

        private async void Faucet()
        {
            if (_busy || _crowd == null)
                return;
            _busy = true;
            try
            {
                var err = await _crowd.Faucet();
                Result(err, "1,000 test chips added (once a day).");
            }
            catch (Exception e)
            {
                _status.text = ChainErrors.Explain(e.Message);
            }
            finally
            {
                _busy = false;
            }
            await Refresh();
        }

        private void Result(string err, string ok)
        {
            if (err == PhoneCrowd.Pending)
            {
                _pendingUntil = Time.unscaledTime + 60f;
                _status.text = "Sent, not confirmed yet: it may still land. Wait a minute before trying again.";
            }
            else
                _status.text = err ?? ok;
        }

        // ------------------------------------------------------------------ layout

        private void Build(RectTransform root)
        {
            _pill = Btn(root, "BET", new Color(1f, .8f, .2f), Open).gameObject;
            Place((RectTransform)_pill.transform, new Vector2(1, 1), new Vector2(PillX, PillTop), new Vector2(PillW, PillH));
            _pill.SetActive(false);

            _sheet = Panel(root, new Color(.07f, .08f, .13f, .97f));
            Place(_sheet, new Vector2(1, .5f), new Vector2(-20, 0), new Vector2(820, 1040));
            _balance = Txt(_sheet, 30, FontStyles.Bold);
            Place(_balance.rectTransform, new Vector2(0, 1), new Vector2(24, -20), new Vector2(480, 44));
            var chips = Btn(_sheet, "GET CHIPS", new Color(.45f, .9f, .45f), Faucet);
            Place((RectTransform)chips.transform, new Vector2(1, 1), new Vector2(-150, -16), new Vector2(200, 56));
            var close = Btn(_sheet, "X", new Color(.9f, .3f, .4f), () => _sheet.gameObject.SetActive(false));
            Place((RectTransform)close.transform, new Vector2(1, 1), new Vector2(-24, -16), new Vector2(64, 56));

            var tabs = new[] { (0, "CHAMPION"), (1, "FINAL WINNER") };
            for (var i = 0; i < tabs.Length; i++)
            {
                var (k, label) = tabs[i];
                var b = Btn(_sheet, label, new Color(.3f, .5f, 1f), () => { _market = k; DrawMarket(); _ = Refresh(); });
                Place((RectTransform)b.transform, new Vector2(0, 1), new Vector2(24 + i * 250, -80), new Vector2(240, 56));
            }
            for (var i = 0; i < 3; i++)
            {
                var amt = new[] { 1, 5, 10 }[i];
                var b = Btn(_sheet, amt + " RUSH", new Color(.8f, .8f, .85f), () => { _amount = amt; _status.text = $"Bet size: {amt} RUSH"; });
                Place((RectTransform)b.transform, new Vector2(0, 1), new Vector2(540 + i * 90, -80), new Vector2(84, 56));
            }

            _marketTitle = Txt(_sheet, 22, FontStyles.Bold);
            Place(_marketTitle.rectTransform, new Vector2(0, 1), new Vector2(24, -146), new Vector2(770, 32));
            for (var s = 0; s < 12; s++)
            {
                var slot = s;
                var b = Btn(_sheet, "", new Color(.16f, .18f, .26f), () => Bet(slot));
                Place((RectTransform)b.transform, new Vector2(0, 1), new Vector2(24, -186 - s * 50), new Vector2(770, 44));
                _rowButtons[s] = b;
                _rows[s] = b.GetComponentInChildren<TMP_Text>();
                _rows[s].alignment = TextAlignmentOptions.MidlineLeft;
                _rows[s].color = Color.white;
                _rows[s].fontSize = 20;
            }

            var dh = Txt(_sheet, 22, FontStyles.Bold);
            dh.text = "CHAOS DROPS (the Final's rush only)";
            Place(dh.rectTransform, new Vector2(0, 0), new Vector2(24, 196), new Vector2(770, 32));
            for (var k = 1; k <= 4; k++)
            {
                var kind = k;
                var b = Btn(_sheet, $"{PhoneEcon.DropNames[k]}\n{PhoneEcon.DropPriceRush[k]} RUSH", new Color(1f, .5f, .2f), () => Drop(kind));
                Place((RectTransform)b.transform, new Vector2(0, 0), new Vector2(24 + (k - 1) * 194, 112), new Vector2(186, 76));
                b.GetComponentInChildren<TMP_Text>().fontSize = 18;
                b.interactable = false;
                _drops[k] = b;
            }

            _status = Txt(_sheet, 18, FontStyles.Normal);
            Place(_status.rectTransform, new Vector2(0, 0), new Vector2(24, 14), new Vector2(770, 90));
            _status.text = Disclaimer;
            _sheet.gameObject.SetActive(false);
        }

        private static RectTransform Panel(Transform parent, Color c)
        {
            var go = new GameObject("Sheet", typeof(RectTransform), typeof(Image));
            go.transform.SetParent(parent, false);
            go.GetComponent<Image>().color = c;
            return (RectTransform)go.transform;
        }

        private static TMP_Text Txt(Transform parent, float size, FontStyles style)
        {
            var go = new GameObject("Text", typeof(RectTransform), typeof(TextMeshProUGUI));
            go.transform.SetParent(parent, false);
            var t = go.GetComponent<TextMeshProUGUI>();
            t.fontSize = size;
            t.fontStyle = style;
            t.color = Color.white;
            t.richText = false; // names and errors are untrusted text
            t.alignment = TextAlignmentOptions.TopLeft;
            t.raycastTarget = false;
            return t;
        }

        private static Button Btn(Transform parent, string label, Color c, UnityEngine.Events.UnityAction a)
        {
            var go = new GameObject("Button", typeof(RectTransform), typeof(Image), typeof(Button));
            go.transform.SetParent(parent, false);
            go.GetComponent<Image>().color = c;
            var b = go.GetComponent<Button>();
            b.onClick.AddListener(a);
            var t = Txt(go.transform, 24, FontStyles.Bold);
            t.text = label;
            t.color = Color.black;
            t.alignment = TextAlignmentOptions.Center;
            var rt = t.rectTransform;
            rt.anchorMin = Vector2.zero;
            rt.anchorMax = Vector2.one;
            rt.offsetMin = new Vector2(12, 0);
            rt.offsetMax = new Vector2(-12, 0);
            return b;
        }

        private static void Place(RectTransform rt, Vector2 anchor, Vector2 pos, Vector2 size)
        {
            rt.anchorMin = rt.anchorMax = rt.pivot = anchor;
            rt.anchoredPosition = pos;
            rt.sizeDelta = size;
        }
    }
}
