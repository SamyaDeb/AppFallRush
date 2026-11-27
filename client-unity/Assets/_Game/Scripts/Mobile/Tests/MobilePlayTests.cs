using FallRush.Mobile;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    public sealed class MobilePlayTests
    {
        [Test]
        public void StatusLinesArePlainLanguage()
        {
            Assert.IsNull(MobilePlay.Describe("joined", true, null, 3));
            StringAssert.StartsWith("Connecting", MobilePlay.Describe("connecting …", false, null, 1));
            StringAssert.StartsWith("Waiting for the next match lobby", MobilePlay.Describe("connecting …", false, null, 10));
            StringAssert.StartsWith("Connecting", MobilePlay.Describe("", false, "chain link ws://127.0.0.1:8788/: refused", 2));
            StringAssert.StartsWith("Can't reach the arena relay", MobilePlay.Describe("", false, "chain link ws://127.0.0.1:8788/: refused", 9));
            StringAssert.StartsWith("This build can't reach that network", MobilePlay.Describe("", false, "refused: target 'devnet'", 1));
            Assert.AreEqual("Wallet: user declined", MobilePlay.Describe("", false, "wallet: user declined", 1));
            StringAssert.Contains("full", MobilePlay.Describe("", false, "arena refused the join: full", 1));
        }
    }
}
