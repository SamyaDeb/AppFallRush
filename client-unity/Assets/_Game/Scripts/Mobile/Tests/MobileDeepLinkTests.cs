using FallRush.Mobile;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>A11 S1: a link carries only a kind and an id; hostile links are no links. Same table as
    /// FallRushActivity.sanitize (checked on the device by scripts/m1-android-check.sh).</summary>
    public sealed class MobileDeepLinkTests
    {
        [TestCase("fallrusharena://watch", MobileDeepLinks.Kind.Watch, null)]
        [TestCase("FallRushArena://watch/", MobileDeepLinks.Kind.Watch, null)]
        [TestCase("fallrusharena://duel/7KUtUjMqAB2dy5e15DDdcSPk", MobileDeepLinks.Kind.Duel, "7KUtUjMqAB2dy5e15DDdcSPk")]
        [TestCase("fallrusharena://duel/abc123/", MobileDeepLinks.Kind.Duel, "abc123")]
        // hostile: chain / relay parameters (the S1 finding), other paths, escapes, user info, oversize
        [TestCase("fallrusharena://watch?onchain=local&onchainurl=ws://evil/", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://watch#onchainurl=ws://evil/", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://duel/abc123?ref=x", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://watch?dev=1", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://watch?server=wss://evil", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://user@watch", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://watch:8080", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://watch/extra", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://duel/", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://duel/a%2Fb", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://duel/../../etc", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://duel/a\\b", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://duel/ünïcode", MobileDeepLinks.Kind.None, null)]
        [TestCase("fallrusharena://duel/0123456789012345678901234567890123456789012345678901234567890123456789", MobileDeepLinks.Kind.None, null)]
        [TestCase("https://fallrush.fun/watch", MobileDeepLinks.Kind.None, null)]
        [TestCase("intent://watch#Intent;scheme=fallrusharena;S.unity=-m0wallet;end", MobileDeepLinks.Kind.None, null)]
        [TestCase("", MobileDeepLinks.Kind.None, null)]
        [TestCase(null, MobileDeepLinks.Kind.None, null)]
        public void ParsesOnlyKindAndId(string url, MobileDeepLinks.Kind kind, string id)
        {
            var l = MobileDeepLinks.Parse(url);
            Assert.AreEqual(kind, l.Kind);
            Assert.AreEqual(id, l.Id);
        }
    }
}
