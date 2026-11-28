using FallRush.Mobile;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>MD-09: the phone app refuses the live Fall Rush deployment (hard rule 1).</summary>
    public sealed class LiveGuardTests
    {
        private const string Live = LiveGuard.LiveProgramId;
        private const string Arena = "7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4";

        [TestCase("https://fallrush.fun")]
        [TestCase("wss://gs1.fallrush.fun/ws")]
        [TestCase("https://ARENA.FallRush.Fun.")]
        [TestCase("fallrush.fun:443")]
        public void RefusesLiveDomainForAnyProgram(string url)
        {
            Assert.IsNotNull(LiveGuard.Check(Arena, new[] { url }));
            Assert.IsNotNull(LiveGuard.Check(Live, new[] { "http://127.0.0.1:7799", url }));
        }

        [TestCase("https://devnet-as.magicblock.app")]
        [TestCase("https://api.devnet.solana.com")]
        [TestCase("https://api.mainnet-beta.solana.com")]
        [TestCase("ws://192.168.1.20:8788/")]
        public void RefusesLiveProgramOnNonLoopback(string url) =>
            Assert.IsNotNull(LiveGuard.Check(Live, new[] { "http://localhost:8899", url }));

        [Test]
        public void RefusesLiveProgramWithNoEndpoints() => Assert.IsNotNull(LiveGuard.Check(Live, null));

        [Test]
        public void AllowsLiveProgramIdOnLocalStackOnly() =>
            Assert.IsNull(LiveGuard.Check(Live, new[] { "http://localhost:7799", "ws://127.0.0.1:8788/", "http://10.0.2.2:8899" }));

        [Test]
        public void AllowsArenaProgramOnDevnet() =>
            Assert.IsNull(LiveGuard.Check(Arena, new[] { "https://devnet-as.magicblock.app", "https://api.devnet.solana.com" }));

        [TestCase("notfallrush.fun", false)]
        [TestCase("fallrush.fun.evil.com", false)]
        [TestCase("x.fallrush.fun", true)]
        public void DomainMatchIsExact(string host, bool live) => Assert.AreEqual(live, LiveGuard.IsLiveDomain(host));

        [Test]
        public void RefusesUnparseable() => Assert.IsNotNull(LiveGuard.Check(Arena, new[] { "::::" }));

        private const string Pin = "ws://127.0.0.1:8788/";

        // A11 S1 / S7: the relay must be the shipped config's pin; loopback only in development builds; wss elsewhere
        [TestCase("local", "ws://127.0.0.1:8788/", Pin, true, true)]
        [TestCase("local", "ws://127.0.0.1:8788", Pin, true, true)]          // trailing slash ignored
        [TestCase("local", "ws://127.0.0.1:8788/", Pin, false, false)]        // loopback refused in release
        [TestCase("local", "ws://127.0.0.1:9999/", Pin, true, false)]         // not the pin
        [TestCase("local", "ws://evil.example/", Pin, true, false)]           // deep-link relay (S1 finding)
        [TestCase("local", "ws://127.0.0.1:8788/?x=1", Pin, true, false)]
        [TestCase("local", "ws://user@127.0.0.1:8788/", Pin, true, false)]
        [TestCase("devnet", "wss://relay.example/", "wss://relay.example/", false, true)]
        [TestCase("devnet", "ws://relay.example/", "ws://relay.example/", false, false)] // S7: no cleartext off loopback
        [TestCase("devnet", "wss://relay.fallrush.fun/", "wss://relay.fallrush.fun/", false, false)]
        [TestCase("devnet", "wss://relay.example/", null, false, false)]      // no shipped config for the target
        [TestCase("emu", "ws://127.0.0.1:8797/", null, true, true)]
        [TestCase("emu", "ws://127.0.0.1:8797/", null, false, false)]         // the emulator is a dev tool
        [TestCase("emu", "ws://10.1.2.3:8797/", null, true, false)]
        [TestCase("local", "", Pin, true, false)]
        [TestCase(null, "ws://127.0.0.1:8788/", Pin, true, false)]
        public void ConnectNeedsThePinnedRelay(string target, string url, string pin, bool dev, bool allowed) =>
            Assert.AreEqual(allowed, LiveGuard.CheckConnect(target, url, pin, dev) == null, LiveGuard.CheckConnect(target, url, pin, dev));

        [TestCase("https://api.devnet.solana.com", false, false, true)]
        [TestCase("http://api.devnet.solana.com", false, false, false)]
        [TestCase("http://localhost:8899", true, false, true)]
        [TestCase("http://localhost:8899", false, false, false)]
        [TestCase("wss://x.example/", false, true, true)]
        [TestCase("https://x.example/", false, true, false)]                  // not a WebSocket scheme
        [TestCase("ftp://x.example/", false, false, false)]
        [TestCase("https://er.fallrush.fun", false, false, false)]
        public void EndpointsNeedTls(string url, bool dev, bool ws, bool allowed) =>
            Assert.AreEqual(allowed, LiveGuard.CheckEndpoint(url, dev, ws) == null, LiveGuard.CheckEndpoint(url, dev, ws));

        // FIN-07: exactly wss://app.fallrush.fun/relay is ours (the release relay); every other fallrush.fun URL is refused
        [TestCase("wss://app.fallrush.fun/relay", true)]
        [TestCase("wss://APP.FallRush.Fun/relay", true)]
        [TestCase("wss://app.fallrush.fun/relay/", true)]                    // trailing slash ignored (SameEndpoint)
        [TestCase("ws://app.fallrush.fun/relay", false)]
        [TestCase("https://app.fallrush.fun/relay", false)]
        [TestCase("wss://app.fallrush.fun/", false)]
        [TestCase("wss://app.fallrush.fun/relay?x=1", false)]
        [TestCase("wss://app.fallrush.fun:8443/relay", false)]
        [TestCase("wss://u@app.fallrush.fun/relay", false)]
        [TestCase("wss://x.app.fallrush.fun/relay", false)]
        [TestCase("wss://www.fallrush.fun/relay", false)]
        [TestCase("wss://fallrush.fun/relay", false)]
        public void OnlyTheAppRelayIsAllowedOnFallrushFun(string url, bool allowed)
        {
            Assert.AreEqual(allowed, LiveGuard.IsAppRelay(url), url);
            Assert.AreEqual(allowed, LiveGuard.Check(Arena, new[] { url }) == null, url);
            Assert.AreEqual(allowed, LiveGuard.CheckConnect("devnet", url, url, false) == null, url);
            // config text: only the exact string (lower case, no trailing slash) passes
            Assert.AreEqual(url == LiveGuard.AppRelay, LiveGuard.CheckConfigText("{\"mobile\":{\"relay\":\"" + url + "\"}}") == null, url);
        }

        [Test]
        public void AppRelayDoesNotOpenTheRestOfFallrushFun()
        {
            Assert.IsNotNull(LiveGuard.Check(Live, new[] { LiveGuard.AppRelay }), "the live program still needs loopback");
            Assert.IsNotNull(LiveGuard.CheckEndpoint("https://app.fallrush.fun/relay", false, false), "never an RPC");
            Assert.IsNotNull(LiveGuard.CheckConnect("devnet", LiveGuard.AppRelay, "wss://relay.example/", false), "still the pin");
            Assert.IsNotNull(LiveGuard.CheckConfigText("{\"mobile\":{\"relay\":\"wss://app.fallrush.fun/relay\"},\"rollup\":{\"erHttp\":\"https://er.fallrush.fun\"}}"));
            Assert.IsNotNull(LiveGuard.CheckConfigText("{\"mobile\":{\"relay\":\"wss://app.fallrush.fun/relay.evil\"}}"));
        }

        // FIN-07: the League gateway on app.fallrush.fun (/v1/*), for the Watch board only
        [TestCase("wss://app.fallrush.fun", true, true)]
        [TestCase("wss://app.fallrush.fun/", true, true)]
        [TestCase("wss://app.fallrush.fun/v1/watch/live", true, true)]
        [TestCase("wss://app.fallrush.fun/v1/watch/Ab9_x-Z?from_beat=12", true, true)]
        [TestCase("https://app.fallrush.fun/v1/worlds", false, true)]
        [TestCase("https://app.fallrush.fun/v1/worlds?x=1", false, false)]
        [TestCase("https://app.fallrush.fun/", false, false)]                 // the base is a WebSocket base only
        [TestCase("wss://app.fallrush.fun/v1/worlds", true, false)]
        [TestCase("wss://app.fallrush.fun/relay", true, false)]               // the relay is not the gateway
        [TestCase("wss://app.fallrush.fun/v1/watch/", true, false)]
        [TestCase("wss://app.fallrush.fun/v1/watch/a%2Fb", true, false)]
        [TestCase("wss://app.fallrush.fun/v1/watch/a/b", true, false)]
        [TestCase("wss://app.fallrush.fun/v1/watch/live?from_beat=x", true, false)]
        [TestCase("wss://app.fallrush.fun/v1/watch/live?other=1", true, false)]
        [TestCase("wss://app.fallrush.fun/v1/../relay", true, false)]
        [TestCase("ws://app.fallrush.fun/v1/watch/live", true, false)]
        [TestCase("http://app.fallrush.fun/v1/worlds", false, false)]
        [TestCase("wss://app.fallrush.fun:8443/v1/watch/live", true, false)]
        [TestCase("wss://u@app.fallrush.fun/v1/watch/live", true, false)]
        [TestCase("wss://x.app.fallrush.fun/v1/watch/live", true, false)]
        [TestCase("wss://fallrush.fun/v1/watch/live", true, false)]
        public void OnlyTheAppGatewayPathsPassTheWatchCheck(string url, bool ws, bool allowed)
        {
            Assert.AreEqual(allowed, LiveGuard.IsAppGateway(url, ws), url);
            Assert.AreEqual(allowed, LiveGuard.CheckGateway(url, false, ws) == null, url);
        }

        [Test]
        public void AppGatewayDoesNotOpenRelayOrRpcPaths()
        {
            // the relay / RPC checks are unchanged: the gateway base is never a relay or an RPC
            Assert.IsNotNull(LiveGuard.Check(Arena, new[] { LiveGuard.AppGateway }));
            Assert.IsNotNull(LiveGuard.CheckEndpoint(LiveGuard.AppGateway, false, true));
            Assert.IsNotNull(LiveGuard.CheckEndpoint("https://app.fallrush.fun/v1/worlds", false, false));
            Assert.IsNotNull(LiveGuard.CheckConnect("devnet", LiveGuard.AppGateway, LiveGuard.AppGateway, false));
            // config text: the exact base string only
            Assert.IsNull(LiveGuard.CheckConfigText("{\"mobile\":{\"relay\":\"wss://app.fallrush.fun/relay\",\"gateway\":\"wss://app.fallrush.fun\"}}"));
            Assert.IsNotNull(LiveGuard.CheckConfigText("{\"mobile\":{\"gateway\":\"wss://app.fallrush.fun/\"}}"));
            Assert.IsNotNull(LiveGuard.CheckConfigText("{\"mobile\":{\"gateway\":\"wss://app.fallrush.fun.evil\"}}"));
            // other gateways keep the ordinary rules
            Assert.IsNull(LiveGuard.CheckGateway("wss://gw.example/v1/watch/live", false, true));
            Assert.IsNotNull(LiveGuard.CheckGateway("ws://127.0.0.1:8790/", false, true), "loopback in a release");
            Assert.IsNull(LiveGuard.CheckGateway("ws://127.0.0.1:8790/", true, true));
        }

        [Test]
        public void ConfigTextNamingTheLiveProgramOrDomainIsRefused()
        {
            Assert.IsNull(LiveGuard.CheckConfigText("{\"addresses\":{\"program\":\"7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4\"}}"));
            Assert.IsNotNull(LiveGuard.CheckConfigText("{\"addresses\":{\"program\":\"4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4\"}}"));
            Assert.IsNotNull(LiveGuard.CheckConfigText("{\"rollup\":{\"erHttp\":\"https://er.FallRush.fun\"}}"));
            Assert.IsNotNull(LiveGuard.CheckConfigText(""));
            Assert.IsNull(LiveGuard.CheckConfigText(System.IO.File.ReadAllText("Assets/_Game/Scripts/Mobile/Config/chain-local-arena.json")));
        }
    }
}
