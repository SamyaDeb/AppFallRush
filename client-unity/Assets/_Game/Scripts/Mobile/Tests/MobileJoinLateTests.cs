using FallRush.Mobile;
using FallRush.Mobile.Net;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>
    /// A11 M1 (emulator, 28 Nov): a cold first launch stalled past the 5 s rewire window, so PLAY was never rewired and
    /// CREATE / JOIN stayed; and a join that landed after the lobby closed (6025) left the card on CANCEL alone.
    /// </summary>
    public sealed class MobileJoinLateTests
    {
        [Test]
        public void RewireStillRunsAfterASlowFirstLoad()
        {
            var w = new MobileDeepLinks.RewireWindow();
            w.Arm(0f);
            var dueAfterHub = false;
            for (var f = 1; f <= 120; f++) // 2 fps: shader compiles on a cold first launch
            {
                var now = f * 0.5f;
                if (w.Due(now) && f >= 40) // the hub exists from frame 40 (t = 20 s)
                    dueAfterHub = true;
            }

            Assert.IsTrue(dueAfterHub, "a rewire pass must still run once the hub exists, however slow the load");
        }

        [Test]
        public void RewireStopsOncePlayIsRewired()
        {
            var w = new MobileDeepLinks.RewireWindow();
            w.Arm(0f);
            var f = 0;
            while (!w.Due(++f / 60f)) { }
            w.Rewired(true);
            for (var g = f + 1; g < f + 600; g++)
                Assert.IsFalse(w.Due(g / 60f), "no more passes after PLAY is rewired");
        }

        [Test]
        public void RewireEndsAfterMaxFrames()
        {
            var w = new MobileDeepLinks.RewireWindow();
            w.Arm(0f);
            for (var f = 1; f <= MobileDeepLinks.RewireWindow.MaxFrames; f++)
                w.Due(0f);
            for (var f = 0; f < 100; f++)
                Assert.IsFalse(w.Due(0f));
        }

        /// <summary>local-arena.sh lead13 arm (28 Nov): the shared -fallrushOnchain auto-start began before the phone's
        /// config was read: "[onchain] refused: no relay url".</summary>
        [Test]
        public void DevAutoStartWaitsForThePhoneConfig()
        {
            Assert.IsTrue(FallRush.OnChain.ChainConfig.AutoStartDeferred(() => false));
            Assert.IsFalse(FallRush.OnChain.ChainConfig.AutoStartDeferred(() => true));
            Assert.IsFalse(FallRush.OnChain.ChainConfig.AutoStartDeferred(null));
        }

        [Test]
        public void ALobbyThatClosedOffersWatch() => Assert.IsTrue(MobilePlay.OffersWatch(false, ChainErrors.For(6025)));

        [Test]
        public void AFullArenaOffersWatch() => Assert.IsTrue(MobilePlay.OffersWatch(false, "The arena is full. You can watch this match."));

        [Test]
        public void GatedOffersWatchOtherErrorsDoNot()
        {
            Assert.IsTrue(MobilePlay.OffersWatch(true, null));
            Assert.IsFalse(MobilePlay.OffersWatch(false, null));
            Assert.IsFalse(MobilePlay.OffersWatch(false, ChainErrors.For(6024)));
        }
    }
}
