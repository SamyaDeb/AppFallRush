using FallRush.Mobile.Watch;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>A11 M2 (scripts/m2-android-watch.sh on the emulator: "no League gateway in this build"): the boot hook ran
    /// in the same frame as the chain config's async read, so the pinned gateway was never there yet.</summary>
    public sealed class MobileArenaWatchBootTests
    {
        [Test]
        public void WaitsForTheChainConfig()
        {
            Assert.AreEqual(MobileArenaWatchDev.BootStep.Wait, MobileArenaWatchDev.Step(false, 0f));
            Assert.AreEqual(MobileArenaWatchDev.BootStep.Wait, MobileArenaWatchDev.Step(false, MobileArenaWatchDev.ConfigWaitS - 0.1f));
        }

        [Test]
        public void OpensOnceSettledOrAfterTheWait()
        {
            Assert.AreEqual(MobileArenaWatchDev.BootStep.Open, MobileArenaWatchDev.Step(true, 0f));
            Assert.AreEqual(MobileArenaWatchDev.BootStep.Open, MobileArenaWatchDev.Step(false, MobileArenaWatchDev.ConfigWaitS));
        }
    }
}
