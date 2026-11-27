using FallRush.Arena;
using FallRush.Client;
using TMPro;
using UnityEngine;
using UnityEngine.UI;

namespace FallRush.Arena.Views
{
    /// <summary>
    /// The 720p overlays (doc 08 §6), drawn from <see cref="OverlayState"/> only (every claim string comes from
    /// <see cref="ArenaWording"/>). Agent-written text (names, thoughts, radio) is drawn with rich text OFF, so an agent
    /// cannot inject TMP tags into the broadcast. The bottom-right 25 % × 30 % box (Byte's avatar + ticker) is never drawn
    /// in: the right column stops above it and name tags that would land in it are hidden.
    /// </summary>
    public sealed class ArenaOverlays
    {
        public const float SafeW = 0.25f, SafeH = 0.30f;
        // the 2D board's palette (web/app/src/lib/board.ts SHELL), so both views colour a seat the same
        public static readonly Color[] Shell =
        {
            UiKit.Hex(0xFF3EA5), UiKit.Hex(0x3FA9F5), UiKit.Hex(0xFFD21F), UiKit.Hex(0x5BE3B5), UiKit.Hex(0x7B2FF7), UiKit.Hex(0xFF8A3D),
            UiKit.Hex(0x2EC4B6), UiKit.Hex(0xE84855), UiKit.Hex(0xFF9BD2), UiKit.Hex(0x3A2E8C), UiKit.Hex(0xFFE45C), UiKit.Hex(0xB79CFF),
        };

        private readonly RectTransform _root;
        private readonly TMP_Text _round, _beat, _ticker, _fine, _chip, _banner, _endTitle, _endWho, _endChain, _replay;
        private readonly Image _chipRing, _chipBox, _bannerBox, _endBox, _replayBox;
        private readonly RectTransform _chipRt;
        private readonly TMP_Text[] _tags = new TMP_Text[ArenaLimits.MaxPlayers];
        private readonly Image[] _tagBg = new Image[ArenaLimits.MaxPlayers]; // the tag's root (a pill), the text is its child
        private readonly TMP_Text[] _bubbles = new TMP_Text[6];
        private readonly Image[] _bubbleBox = new Image[6];
        private readonly Image[] _bars = new Image[ArenaLimits.MaxPlayers];
        private readonly TMP_Text _oddsLabel;
        private string _chipSrc;
        private readonly string[] _tagKey = new string[ArenaLimits.MaxPlayers];
        private readonly string[] _bubbleKey = new string[6];
        private readonly Image[] _bubbleBar = new Image[6];

        public RectTransform Root => _root;

        public ArenaOverlays()
        {
            _root = UiKit.CreateCanvas("ArenaOverlays", 10);
            // ---- top strip (top-left)
            var strip = Box("Strip", new Vector2(0, 1), new Vector2(0, 1), new Vector2(16, -12), new Vector2(760, 84), UiKit.Hex(0xFFFBEE), 0.92f);
            _round = Text(strip, "", 28, UiKit.Ink, display: true, rich: false);
            Place(_round.rectTransform, new Vector2(14, -6), new Vector2(460, 36));
            _round.alignment = TextAlignmentOptions.MidlineLeft;
            _beat = Text(strip, "", 20, UiKit.Grape, display: true, rich: false);
            Place(_beat.rectTransform, new Vector2(600, -8), new Vector2(150, 30));
            _beat.alignment = TextAlignmentOptions.MidlineRight;
            _ticker = Text(strip, "", 17, UiKit.Ink, rich: false);
            Place(_ticker.rectTransform, new Vector2(14, -42), new Vector2(730, 22));
            _ticker.alignment = TextAlignmentOptions.MidlineLeft;
            _fine = Text(strip, ArenaWording.FinePrint, 12, UiKit.Grey, rich: false);
            Place(_fine.rectTransform, new Vector2(14, -64), new Vector2(730, 18));
            _fine.alignment = TextAlignmentOptions.MidlineLeft;
            // one line, never wrapped: the ✓ glyph comes from a taller fallback font, and a wrap at it hid the rest of the
            // line ("Beat 4" alone in the first WebGL build)
            foreach (var t in new[] { _round, _beat, _ticker, _fine })
                t.textWrappingMode = TextWrappingModes.NoWrap;
            // ---- deciding chip (top-right)
            _chipRt = Box("Chip", new Vector2(1, 1), new Vector2(1, 1), new Vector2(-16, -12), new Vector2(330, 56), UiKit.Ink, 0.9f, pivot: new Vector2(1, 1));
            _chipBox = _chipRt.GetComponent<Image>();
            _chipRing = UiKit.Shape(_chipRt, "Ring", UiKit.SunYellow, UiKit.Circle);
            _chipRing.type = Image.Type.Filled;
            _chipRing.fillMethod = Image.FillMethod.Radial360;
            _chipRing.fillOrigin = (int)Image.Origin360.Top;
            Place(_chipRing.rectTransform, new Vector2(10, -10), new Vector2(36, 36));
            // a drawn square inside the ring stands for the lock (no game font has the glyph; a fallback glyph would make TMP
            // write into the shared LiberationSans fallback asset during editor runs)
            var lockIcon = UiKit.Shape(_chipRt, "Lock", UiKit.Ink);
            Place(lockIcon.rectTransform, new Vector2(22, -22), new Vector2(12, 12));
            _chip = Text(_chipRt, "", 15, Color.white, rich: false);
            _chip.alignment = TextAlignmentOptions.MidlineLeft;
            Place(_chip.rectTransform, new Vector2(54, -6), new Vector2(268, 44));
            // ---- bubbles (right column, above the safe zone): thoughts then radio
            for (var i = 0; i < _bubbles.Length; i++)
            {
                var b = Box("Bubble" + i, new Vector2(1, 1), new Vector2(1, 1), new Vector2(-16, -78 - i * 62), new Vector2(330, 56), Color.white, 0.95f, pivot: new Vector2(1, 1));
                _bubbleBox[i] = b.GetComponent<Image>();
                _bubbles[i] = Text(b, "", 14, UiKit.Ink, rich: false);
                _bubbles[i].alignment = TextAlignmentOptions.TopLeft;
                Place(_bubbles[i].rectTransform, new Vector2(10, -6), new Vector2(312, 46));
            }

            // ---- odds mini-bar (under the strip, only with market data)
            _oddsLabel = Text(_root, "", 12, UiKit.Ink, rich: false);
            Place(_oddsLabel.rectTransform, new Vector2(16, -100), new Vector2(60, 18), anchor: new Vector2(0, 1));
            for (var i = 0; i < _bars.Length; i++)
            {
                _bars[i] = UiKit.Shape(_root, "Odds" + i, Shell[i]);
                Place(_bars[i].rectTransform, new Vector2(70, -100), new Vector2(0, 14), anchor: new Vector2(0, 1));
            }

            // ---- chaos banner (top centre), replay tag, end card
            var banner = Box("Banner", new Vector2(0.5f, 1), new Vector2(0.5f, 1), new Vector2(0, -112), new Vector2(520, 54), UiKit.Magenta, 0.95f, pivot: new Vector2(0.5f, 1));
            _bannerBox = banner.GetComponent<Image>();
            _banner = Text(banner, "", 24, Color.white, display: true, rich: false);
            UiKit.Stretch(_banner.rectTransform);
            var rep = Box("Replay", new Vector2(0, 1), new Vector2(0, 1), new Vector2(16, -104), new Vector2(190, 30), UiKit.Grape, 0.95f);
            _replayBox = rep.GetComponent<Image>();
            _replay = Text(rep, "", 15, Color.white, display: true, rich: false);
            UiKit.Stretch(_replay.rectTransform);
            var end = Box("End", new Vector2(0.5f, 0.5f), new Vector2(0.5f, 0.5f), new Vector2(0, 60), new Vector2(520, 150), UiKit.Hex(0xFFFBEE), 0.96f, pivot: new Vector2(0.5f, 0.5f));
            _endBox = end.GetComponent<Image>();
            _endTitle = Text(end, "", 22, UiKit.Grape, display: true, rich: false);
            Place(_endTitle.rectTransform, new Vector2(0, -10), new Vector2(520, 30));
            _endWho = Text(end, "", 34, UiKit.Ink, display: true, rich: false);
            Place(_endWho.rectTransform, new Vector2(0, -46), new Vector2(520, 48));
            _endChain = Text(end, "", 15, UiKit.Ink, rich: false);
            Place(_endChain.rectTransform, new Vector2(0, -102), new Vector2(520, 40));
            // ---- name tags: a pill (root) with the text as its child, so the pill draws under the text
            for (var i = 0; i < _tags.Length; i++)
            {
                var bg = UiKit.Shape(_root, "Tag" + i, Color.white, UiKit.Round);
                bg.rectTransform.sizeDelta = new Vector2(180, 24);
                bg.rectTransform.pivot = new Vector2(0.5f, 0f);
                _tagBg[i] = bg;
                _tags[i] = Text(bg.transform, "", 14, UiKit.Ink, rich: false);
                _tags[i].alignment = TextAlignmentOptions.Center;
                UiKit.Stretch(_tags[i].rectTransform, 2f);
                bg.gameObject.SetActive(false);
            }
        }

        public void Update(OverlayState o, ArenaSession s, Camera cam, PlayerPose[] poses)
        {
            Set(_round, o.RoundCard);
            Set(_beat, o.BeatCounter);
            Set(_ticker, o.ChainTicker);
            _ticker.color = o.ChainStatus switch
            {
                TickerStatus.Verified or TickerStatus.Settled => UiKit.Hex(0x0E9F6E),
                TickerStatus.Corrected or TickerStatus.Aborted => UiKit.Magenta,
                TickerStatus.PendingCheck or TickerStatus.NotVerifiedSeparately => UiKit.Amber,
                _ => UiKit.Ink, // committed / revealed are progress, not a chain verification
            };
            // chip: the core's string without the emoji (no glyph in the game fonts); the ring + square stand in for it
            var deciding = !string.IsNullOrEmpty(o.DecidingChip);
            _chipRt.gameObject.SetActive(deciding);
            if (deciding)
            {
                if (!ReferenceEquals(o.DecidingChip, _chipSrc))
                {
                    _chipSrc = o.DecidingChip;
                    _chip.text = o.DecidingChip.Replace("\U0001F512", "").Trim();
                }
                _chipRing.fillAmount = Mathf.Clamp01((float)(o.DecidingSeconds / 10.0));
            }

            var n = 0;
            if (o.Thoughts != null)
                for (var i = 0; i < o.Thoughts.Length && n < 4; i++)
                    Bubble(n++, o.Thoughts[i].Slot, s.State.SeatName(o.Thoughts[i].Slot) ?? "", o.Thoughts[i].Text, false);
            for (var i = 0; i < o.Radio.Count && i < 2; i++)
                Bubble(n++, o.Radio[i].Slot, o.Radio[i].Name ?? "", o.Radio[i].Text, true);
            for (; n < _bubbles.Length; n++)
            {
                _bubbleBox[n].gameObject.SetActive(false);
                _bubbleKey[n] = null;
            }

            _bannerBox.gameObject.SetActive(!string.IsNullOrEmpty(o.ChaosBanner));
            Set(_banner, o.ChaosBanner);
            var replay = s.Shot.Kind == ShotKind.Replay;
            _replayBox.gameObject.SetActive(replay);
            if (replay)
                _replay.text = s.Shot.Unverified ? "REPLAY 0.5x · pending" : "REPLAY 0.5x";
            _endBox.gameObject.SetActive(o.ShowEndCard);
            if (o.ShowEndCard)
            {
                _endTitle.text = "CHAMPION";
                Set(_endWho, o.EndChampion);
                Set(_endChain, o.EndChain);
            }

            // odds bar
            var odds = o.OddsBar ?? System.Array.Empty<OddsBarEntry>();
            _oddsLabel.text = odds.Length > 0 ? "odds" : "";
            float x = 70f;
            for (var i = 0; i < _bars.Length; i++)
            {
                var show = i < odds.Length && odds[i].Slot >= 0 && odds[i].Slot < Shell.Length;
                _bars[i].gameObject.SetActive(show);
                if (!show)
                    continue;
                var w = Mathf.Max(4f, (float)odds[i].Share * 420f);
                _bars[i].color = Shell[odds[i].Slot];
                Place(_bars[i].rectTransform, new Vector2(x, -102), new Vector2(w, 12), anchor: new Vector2(0, 1));
                x += w + 2f;
            }

            Tags(o, cam, poses);
        }

        private void Bubble(int i, int slot, string who, string text, bool radio)
        {
            _bubbleBox[i].gameObject.SetActive(true);
            var key = (radio ? "r" : "t") + slot + "\u0001" + who + "\u0001" + text;
            if (key == _bubbleKey[i])
                return; // unchanged: no string building / lookups this frame
            _bubbleKey[i] = key;
            _bubbleBox[i].color = radio ? UiKit.Hex(0xE9F5FF) : Color.white;
            var c = slot >= 0 && slot < Shell.Length ? Shell[slot] : UiKit.Grey;
            _bubbles[i].color = UiKit.Ink;
            // rich text is off: the name colour comes from a coloured bar instead of a tag
            _bubbles[i].text = who + ": " + (text != null && text.Length > 160 ? text.Substring(0, 160) : text);
            if (_bubbleBar[i] == null)
            {
                _bubbleBar[i] = UiKit.Shape(_bubbleBox[i].transform, "Bar", c);
                var bar = _bubbleBar[i].rectTransform;
                bar.anchorMin = new Vector2(0, 0);
                bar.anchorMax = new Vector2(0, 1);
                bar.pivot = new Vector2(0, 0.5f);
                bar.sizeDelta = new Vector2(5, 0);
                bar.anchoredPosition = Vector2.zero;
            }

            _bubbleBar[i].color = c;
        }

        private void Tags(OverlayState o, Camera cam, PlayerPose[] poses)
        {
            var w = (float)Screen.width;
            var h = (float)Screen.height;
            var scale = _root.localScale.x <= 0 ? 1f : _root.localScale.x;
            var deciding = !string.IsNullOrEmpty(o.DecidingChip);
            for (var i = 0; i < _tags.Length; i++)
            {
                var a = o.Agents[i];
                var show = a.Present && !a.Out && poses != null && poses[i].Present && cam != null;
                Vector3 sp = default;
                if (show)
                {
                    var p = poses[i].Position;
                    sp = cam.WorldToScreenPoint(new Vector3((float)p.X, (float)p.Y + 1.7f, (float)p.Z));
                    show = sp.z > 0 && sp.x > 0 && sp.x < w && sp.y > 0 && sp.y < h;
                }

                if (show)
                {
                    var key = a.Badge + "\u0001" + a.Name + "\u0001" + (deciding ? "d" : "") + "\u0001" + a.IntentLabel;
                    if (key != _tagKey[i])
                    {
                        _tagKey[i] = key;
                        // "· deciding" marks the lock state in words (no lock glyph in the game fonts)
                        Set(_tags[i], (string.IsNullOrEmpty(a.Badge) ? "" : a.Badge + "  ") + a.Name + (deciding ? "  \u00b7 deciding" : "") +
                                      (string.IsNullOrEmpty(a.IntentLabel) ? "" : "\n" + a.IntentLabel));
                        _tagBg[i].color = Color.Lerp(Color.white, Shell[i % Shell.Length], 0.45f);
                        _tagBg[i].rectTransform.sizeDelta = new Vector2(Mathf.Clamp(_tags[i].preferredWidth + 16f, 60f, 260f),
                            string.IsNullOrEmpty(a.IntentLabel) ? 24f : 42f);
                    }

                    // the WHOLE pill (pivot bottom-centre, screen pixels) must stay out of Byte's bottom-right box
                    var size = _tagBg[i].rectTransform.sizeDelta * scale;
                    var right = sp.x + size.x * 0.5f;
                    var top = sp.y + size.y;
                    var inBox = right > w * (1 - SafeW) && sp.y < h * SafeH;
                    show = !inBox && top < h;
                }

                _tagBg[i].gameObject.SetActive(show);
                if (!show)
                    continue;
                var rt = _tagBg[i].rectTransform;
                rt.anchorMin = rt.anchorMax = Vector2.zero;
                rt.anchoredPosition = new Vector2(sp.x, sp.y) / scale;
            }
        }

        // ------------------------------------------------------------------ helpers

        private static void Set(TMP_Text t, string s)
        {
            s ??= "";
            if (t.text != s)
                t.text = s;
        }

        private TMP_Text Text(Transform parent, string s, int size, Color c, bool display = false, bool rich = true)
        {
            var t = UiKit.Label(parent, s, size, c, display ? FontStyle.Bold : FontStyle.Normal);
            if (display && UiKit.Display != null)
                t.font = UiKit.Display;
            t.richText = rich;
            t.textWrappingMode = TextWrappingModes.Normal;
            t.overflowMode = TextOverflowModes.Truncate; // FR_Display has no ellipsis glyph
            var le = t.GetComponent<LayoutElement>();
            if (le != null)
                le.ignoreLayout = true;
            return t;
        }

        private RectTransform Box(string name, Vector2 anchor, Vector2 _, Vector2 pos, Vector2 size, Color c, float alpha, Vector2? pivot = null)
        {
            var img = UiKit.Shape(_root, name, new Color(c.r, c.g, c.b, alpha), UiKit.Round);
            var rt = img.rectTransform;
            rt.anchorMin = rt.anchorMax = anchor;
            rt.pivot = pivot ?? new Vector2(0, 1);
            rt.sizeDelta = size;
            rt.anchoredPosition = pos;
            return rt;
        }

        private static void Place(RectTransform rt, Vector2 pos, Vector2 size, Vector2? anchor = null)
        {
            rt.anchorMin = rt.anchorMax = anchor ?? new Vector2(0, 1);
            rt.pivot = new Vector2(0, 1);
            rt.sizeDelta = size;
            rt.anchoredPosition = pos;
        }
    }
}
