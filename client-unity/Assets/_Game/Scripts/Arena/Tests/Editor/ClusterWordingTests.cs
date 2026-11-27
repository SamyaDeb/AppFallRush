using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    /// <summary>A local-validator or devnet run names its cluster; a mock tx always says "mock chain (test)".</summary>
    public sealed class ClusterWordingTests
    {
        [TearDown]
        public void Reset() => ArenaWording.Cluster = "";

        [Test]
        public void Cluster_NamesLocalAndDevnet_MockWins()
        {
            ArenaWording.Cluster = "";
            Assert.AreEqual("on Solana", ArenaWording.OnChain);
            ArenaWording.Cluster = "local";
            Assert.AreEqual("on a local Solana test validator", ArenaWording.OnChain);
            StringAssert.Contains("on a local Solana test validator", ArenaWording.Verified(9, "5TiThojB6Tug"));
            StringAssert.Contains("mock chain (test)", ArenaWording.Verified(9, "mock:advance:3"));
            ArenaWording.Cluster = "devnet";
            StringAssert.Contains("on Solana devnet", ArenaWording.Settled("Zz9qwe"));
        }
    }
}
