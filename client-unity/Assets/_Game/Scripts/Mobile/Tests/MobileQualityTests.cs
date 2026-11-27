using FallRush.Mobile.Quality;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    public sealed class MobileQualityTests
    {
        [TestCase(12000, 4000, 8, MobileQuality.Tier.High)] // flagship
        [TestCase(8000, 1500, 8, MobileQuality.Tier.Mid)]   // big RAM, small GPU budget
        [TestCase(6000, 2000, 8, MobileQuality.Tier.Mid)]
        [TestCase(4000, 1000, 8, MobileQuality.Tier.Mid)]
        [TestCase(3000, 1000, 8, MobileQuality.Tier.Low)]
        [TestCase(6000, 2000, 4, MobileQuality.Tier.Low)]   // quad-core
        public void Classify(int ram, int gpu, int cores, MobileQuality.Tier want) => Assert.AreEqual(want, MobileQuality.Classify(ram, gpu, cores));

        [TestCase(1920, 1080, 1.0f)]
        [TestCase(1280, 800, 1.0f)]
        [TestCase(2400, 1080, 1.25f)]
        [TestCase(1080, 2400, 1.25f)]
        [TestCase(2960, 1440, 1.15625f)]
        [TestCase(3120, 1440, 1.21875f)]
        [TestCase(2800, 1080, 1.3f)]
        [TestCase(0, 0, 1.0f)]
        public void UiBoostIsTheWidthSurplusOver16By9(int w, int h, float expected)
        {
            Assert.AreEqual(expected, FallRush.Mobile.Quality.MobileUiScale.Boost(w, h), 1e-4f);
        }
    }
}
