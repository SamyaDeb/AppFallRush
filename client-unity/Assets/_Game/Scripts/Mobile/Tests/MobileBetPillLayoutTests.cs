using System.Collections.Generic;
using FallRush.Mobile;
using NUnit.Framework;
using UnityEngine;

namespace FallRush.Tests.Mobile
{
    /// <summary>A11 G4 (cosmetic): while PLAY waits for a lobby, the BET pill (overlay canvas 1920×1080, match height) sat
    /// over the hub's Watch button (MenuScreen top bar: UiKit canvas 1280×720, match 0.5, bar at (-18, -20), 560×40,
    /// right-aligned Profile · Season · Watch · Settings). The pill now moves below any visible hub-bar button.</summary>
    public sealed class MobileBetPillLayoutTests
    {
        private static float BetScale(float w, float h) => h / 1080f;
        private static float MenuScale(float w, float h) => Mathf.Sqrt(w / 1280f * (h / 720f));

        // the hub's Settings (128) and Watch (95) buttons, 8 apart, 38 tall, centred in the 40-tall bar
        private static Rect HubButton(float w, float h, float rightInset, float width)
        {
            var s = MenuScale(w, h);
            return new Rect(w - (18f + rightInset + width) * s, h - (20f + 39f) * s, width * s, 38f * s);
        }

        private static Rect Watch(float w, float h) => HubButton(w, h, 128f + 8f, 95f);
        private static Rect Settings(float w, float h) => HubButton(w, h, 0f, 128f);
        private static Rect Season(float w, float h) => HubButton(w, h, 128f + 8f + 95f + 8f, 106f);
        private static Rect WholeBar(float w, float h) { var s = MenuScale(w, h); return new Rect(w - (18f + 560f) * s, h - 60f * s, 560f * s, 40f * s); }

        private static readonly Vector2[] Screens =
        {
            new Vector2(2400, 1080), new Vector2(1920, 1080), new Vector2(2340, 1080), new Vector2(3200, 1440),
            new Vector2(1600, 720), new Vector2(2560, 1600), new Vector2(2048, 1536), new Vector2(2772, 1080),
        };

        [Test]
        public void TheOldSpotCoveredTheHubWatchButton()
        {
            // the bug as seen on the emulator (2400×1080 class screens): failing-first evidence for the move
            var r = MobileBetSheet.PillRect(2400, 1080, BetScale(2400, 1080), MobileBetSheet.PillTop);
            Assert.IsTrue(r.Overlaps(Watch(2400, 1080)));
        }

        [Test]
        public void ThePillClearsEveryHubBarButtonOnCommonScreens()
        {
            foreach (var sc in Screens)
            {
                var (w, h) = (sc.x, sc.y);
                var avoid = new List<Rect> { Season(w, h), Watch(w, h), Settings(w, h) };
                var top = MobileBetSheet.PillTopAvoiding(w, h, BetScale(w, h), avoid);
                var pill = MobileBetSheet.PillRect(w, h, BetScale(w, h), top);
                foreach (var a in avoid)
                    Assert.IsFalse(pill.Overlaps(a), $"{w}x{h}: pill {pill} over {a}");
                Assert.IsFalse(pill.Overlaps(WholeBar(w, h)), $"{w}x{h}: pill {pill} in the hub bar");
                Assert.Greater(pill.yMin, 0f, $"{w}x{h}: pill stays on screen");
                Assert.Less(pill.xMax, w, $"{w}x{h}");
            }
        }

        [Test]
        public void WithNothingToAvoidThePillKeepsItsMatchSpot()
        {
            Assert.AreEqual(MobileBetSheet.PillTop, MobileBetSheet.PillTopAvoiding(2400, 1080, 1f, new List<Rect>()));
            // a button elsewhere (bottom-left SIGN OUT) does not move it
            var signOut = new Rect(40, 40, 200, 60);
            Assert.AreEqual(MobileBetSheet.PillTop, MobileBetSheet.PillTopAvoiding(2400, 1080, 1f, new List<Rect> { signOut }));
        }

        [Test]
        public void StackedButtonsPushThePillBelowTheLowest()
        {
            var w = 2400f; var h = 1080f;
            var a = new Rect(w - 420, h - 100, 200, 80);
            var b = new Rect(w - 420, h - 200, 200, 80); // under a: the pill moved below a now covers b
            var top = MobileBetSheet.PillTopAvoiding(w, h, 1f, new List<Rect> { a, b });
            var pill = MobileBetSheet.PillRect(w, h, 1f, top);
            Assert.IsFalse(pill.Overlaps(a));
            Assert.IsFalse(pill.Overlaps(b));
            Assert.LessOrEqual(pill.yMax, b.yMin);
        }
    }
}
