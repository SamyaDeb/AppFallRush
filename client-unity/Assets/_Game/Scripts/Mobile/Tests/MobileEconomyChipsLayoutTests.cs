using System.Collections.Generic;
using System.IO;
using FallRush.Mobile;
using NUnit.Framework;
using UnityEngine;

namespace FallRush.Tests.Mobile
{
    /// <summary>A11 G5: while PLAY waits for a lobby, the shared EconomyHud chips ("⬡ chips…": UiKit canvas 1280×720,
    /// match 0.5, anchor + pivot top-right at (-112, -16), 260×34) sat over the hub's Watch / Settings (the same canvas
    /// scale: MenuScreen bar at (-18, -20), 560×40). On the phone the chips now move below the hub bar, and the BET pill
    /// avoids the chips as well. WebGL / desktop are unchanged (EconomyHud's accessor is UNITY_ANDROID only).</summary>
    public sealed class MobileEconomyChipsLayoutTests
    {
        private static float UiScale(float w, float h) => Mathf.Sqrt(w / 1280f * (h / 720f));
        private static float BetScale(float w, float h) => h / 1080f;

        private static Rect HubButton(float w, float h, float rightInset, float width)
        {
            var s = UiScale(w, h);
            return new Rect(w - (18f + rightInset + width) * s, h - (20f + 39f) * s, width * s, 38f * s);
        }

        private static List<Rect> HubBar(float w, float h) => new List<Rect>
        {
            HubButton(w, h, 128f + 8f + 95f + 8f + 106f + 8f, 117f), // Profile
            HubButton(w, h, 128f + 8f + 95f + 8f, 106f), // Season
            HubButton(w, h, 128f + 8f, 95f), // Watch
            HubButton(w, h, 0f, 128f), // Settings
        };

        private static readonly Vector2[] Screens =
        {
            new Vector2(2400, 1080), new Vector2(1920, 1080), new Vector2(2340, 1080), new Vector2(3200, 1440),
            new Vector2(1600, 720), new Vector2(2560, 1600), new Vector2(2048, 1536), new Vector2(2772, 1080),
        };

        [Test]
        public void TheChipsHomeSpotCoversTheHubBarOnEveryScreen()
        {
            // the bug (seen on the emulator, a11/g4-release-play-devnet-emulator.png): failing-first evidence for the move
            foreach (var sc in Screens)
            {
                var r = MobileBetSheet.ChipsRect(sc.x, sc.y, UiScale(sc.x, sc.y), MobileBetSheet.ChipsHome.y);
                Assert.IsTrue(HubBar(sc.x, sc.y)[2].Overlaps(r) || HubBar(sc.x, sc.y)[3].Overlaps(r), $"{sc}: chips over Watch / Settings");
            }
        }

        [Test]
        public void ChipsAndPillClearTheHubBarAndEachOther()
        {
            foreach (var sc in Screens)
            {
                var (w, h) = (sc.x, sc.y);
                var avoid = HubBar(w, h);
                var s = UiScale(w, h);
                var chips = MobileBetSheet.ChipsRect(w, h, s, MobileBetSheet.ChipsTopAvoiding(w, h, s, avoid));
                foreach (var a in avoid)
                    Assert.IsFalse(chips.Overlaps(a), $"{w}x{h}: chips {chips} over {a}");
                avoid.Add(chips); // what MobileBetSheet.AvoidHubBar does
                var pill = MobileBetSheet.PillRect(w, h, BetScale(w, h), MobileBetSheet.PillTopAvoiding(w, h, BetScale(w, h), avoid));
                foreach (var a in avoid)
                    Assert.IsFalse(pill.Overlaps(a), $"{w}x{h}: pill {pill} over {a}");
                Assert.Greater(pill.yMin, h * 0.5f, $"{w}x{h}: the pill stays in the top half");
                Assert.Greater(chips.yMin, h * 0.5f, $"{w}x{h}: the chips stay in the top half");
            }
        }

        [Test]
        public void InAMatchTheChipsStayHome()
        {
            Assert.AreEqual(MobileBetSheet.ChipsHome.y, MobileBetSheet.ChipsTopAvoiding(2400, 1080, 1.6f, new List<Rect>()));
        }

        [Test]
        public void ThePhoneUsesTheHudsOwnSpotAndSize()
        {
            // drift guard: the phone's copy equals EconomyHud's (Android accessor) and the literal Awake uses
            Assert.AreEqual(FallRush.OnChain.EconomyHud.PhoneChipsHome, MobileBetSheet.ChipsHome);
            Assert.AreEqual(FallRush.OnChain.EconomyHud.PhoneChipsSize, MobileBetSheet.ChipsSize);
            StringAssert.Contains("_chipsPill = Bare(_canvas, new Vector2(1f, 1f), new Vector2(-112f, -16f), new Vector2(260f, 34f)",
                File.ReadAllText("Assets/_Game/Scripts/OnChain/Economy/EconomyHud.cs"));
        }
    }
}
