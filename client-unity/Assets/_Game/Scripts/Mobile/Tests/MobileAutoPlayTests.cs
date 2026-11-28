using FallRush.Mobile;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>A11 M1 (local-arena.sh quickplay on the emulator, 28 Nov: "[onchain] refused: no relay url"): the
    /// quick-play hook pressed PLAY in the frame the chain config's async read started, before the pinned relay existed.</summary>
    public sealed class MobileAutoPlayTests
    {
        [Test]
        public void WaitsForTheChainConfig() => Assert.IsFalse(MobilePlay.AutoPlayReady(true, false, false));

        [Test]
        public void PressesPlayOnTheMenuOnceSettled() => Assert.IsTrue(MobilePlay.AutoPlayReady(true, false, true));

        [Test]
        public void NotOffTheMenuOrWithASessionOpen()
        {
            Assert.IsFalse(MobilePlay.AutoPlayReady(false, false, true));
            Assert.IsFalse(MobilePlay.AutoPlayReady(true, true, true));
        }
    }
}
