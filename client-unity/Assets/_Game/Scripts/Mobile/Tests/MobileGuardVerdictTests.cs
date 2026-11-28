using FallRush.Mobile.Net;
using FallRush.OnChain;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>A11 S1 (local-arena.sh quickplay on the emulator, 28 Nov: "refused: no live guard" on every connect): the
    /// live guard returns null to allow a socket, so the transport must not read that null as "no guard".</summary>
    public sealed class MobileGuardVerdictTests
    {
        private static readonly ChainConfig Local = new ChainConfig { target = "local", url = "ws://127.0.0.1:8788/" };

        [Test]
        public void AnAllowingGuardAllows() =>
            Assert.IsNull(SignedRelayTransport.GuardVerdict(_ => null, Local));

        [Test]
        public void ARefusingGuardRefuses() =>
            Assert.AreEqual("refused: live", SignedRelayTransport.GuardVerdict(_ => "refused: live", Local));

        [Test]
        public void NoGuardRefuses() =>
            Assert.AreEqual("refused: no live guard", SignedRelayTransport.GuardVerdict(null, Local));
    }
}
