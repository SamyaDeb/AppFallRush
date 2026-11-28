using FallRush.Mobile.Chain;
using FallRush.OnChain;

namespace FallRush.Mobile.Net
{
    /// <summary>
    /// A11 S1: the phone's chain settings. On Android players <c>ChainConfig.FromArgs</c> returns <see cref="Build"/>, so
    /// the chain target, the relay URL and the input parameters never come from a deep link or a URL. They come from
    /// the phone chain configs shipped in this build (<c>Mobile/Config/*.json</c>, staged by MobileBuild):
    /// <code>"mobile": { "relay": "wss://relay.example/", "devOnly": false }</code>
    /// <list type="bullet">
    /// <item><c>relay</c> is the only relay the app connects to for that target (LiveGuard.CheckConnect pins it);</item>
    /// <item><c>devOnly</c> configs (the local stack over adb reverse) are used by development builds only, and
    /// MobileBuild refuses to stage them into a release build.</item>
    /// </list>
    /// Development players may also pick the target and the input lead / window / smoothing with launch arguments
    /// (<see cref="MobileDebug"/>: always empty in release). The relay URL has no override at all.
    /// </summary>
    public static class MobileProfile
    {
        /// <summary>Targets in order of preference; the first one shipped in this build is the default.</summary>
        public static readonly string[] Targets = { "devnet", "local" };

        /// <summary>The chain config for this build and launch (the S1 replacement of ChainConfig.FromArgs).</summary>
        public static ChainConfig Build()
        {
            var c = new ChainConfig { target = PickTarget(DefaultTarget(), MobileDebug.Value("-fallrushOnchain"), MobileDebug.Value(PhoneTargetArg)) };
            c.bundleConfig = c.target == "emu" ? "emulator.json" : "local.json"; // unused on the phone (WebGL bundle only)
            c.url = c.target == "emu" ? "ws://127.0.0.1:8797/" : PinnedRelay(c.target) ?? "";
            if (int.TryParse(MobileDebug.Value("-fallrushOnchainLead"), out var l) && l >= 0 && l <= 8)
            {
                c.inputLead = l;
                c.leadSet = true;
            }

            if (int.TryParse(MobileDebug.Value("-fallrushOnchainWindow"), out var w) && w >= 8 && w <= 13)
            {
                c.inputWindow = w;
                c.windowSet = true;
            }

            if (int.TryParse(MobileDebug.Value("-fallrushSmooth"), out var sm) && sm >= 0 && sm <= 2)
            {
                c.smoothRemotes = sm >= 1;
                c.predictBots = sm >= 1;
                c.predictHumans = sm >= 2;
            }

            return c;
        }

        /// <summary>Development players only (MobileDebug): the phone's chain target WITHOUT <c>-fallrushOnchain</c>, which
        /// also starts the shared auto-play session (OnChainSession). The local quick play needs it since a development
        /// build ships the devnet config too (devnet is first in <see cref="Targets"/>; A11 G4: the lead13 arm went to
        /// devnet without it).</summary>
        public const string PhoneTargetArg = "-fallrushPhoneTarget";

        /// <summary>Pure: <c>-fallrushOnchain</c> wins, then <see cref="PhoneTargetArg"/>, then the build's default.</summary>
        public static string PickTarget(string defaultTarget, string onchainArg, string phoneTargetArg)
        {
            if (!string.IsNullOrWhiteSpace(onchainArg))
                return onchainArg.Trim().ToLowerInvariant();
            if (!string.IsNullOrWhiteSpace(phoneTargetArg))
                return phoneTargetArg.Trim().ToLowerInvariant();
            return defaultTarget;
        }

        /// <summary>The first target whose config this build ships (and may use); "local" in development players when
        /// nothing has loaded yet.</summary>
        public static string DefaultTarget()
        {
            foreach (var t in Targets)
                if (PinnedRelay(t) != null)
                    return t;
            return MobileDebug.IsDevelopment ? "local" : Targets[0];
        }

        /// <summary>The relay pinned by the target's shipped config, or null (no config, not loaded yet, a devOnly
        /// config in a release build, or no relay in it).</summary>
        public static string PinnedRelay(string target)
        {
            var text = MobileChainConfig.Load(target, out _);
            return text == null ? null : RelayOf(text, MobileDebug.IsDevelopment);
        }

        /// <summary>M2: the League gateway pinned by the target's shipped config (<c>mobile.gateway</c>: the base of
        /// <c>/v1/watch</c>), or null. Same rules as the relay: devOnly configs only in development builds.</summary>
        public static string PinnedGateway(string target)
        {
            var text = MobileChainConfig.Load(target, out _);
            return text == null ? null : GatewayOf(text, MobileDebug.IsDevelopment);
        }

        /// <summary>The first target whose shipped config pins a gateway (devnet first), with its gateway.</summary>
        public static (string target, string gateway) DefaultGateway()
        {
            foreach (var t in Targets)
            {
                var g = PinnedGateway(t);
                if (g != null)
                    return (t, g);
            }
            return (null, null);
        }

        /// <summary>Pure: the <c>mobile.gateway</c> of a config text, or null when missing or devOnly in release.</summary>
        public static string GatewayOf(string configJson, bool development)
        {
            object cfg;
            try { cfg = MiniJson.Parse(configJson); } catch (System.FormatException) { return null; }
            var m = MiniJson.Get(cfg, "mobile");
            if (m == null || (MiniJson.Bool(m, "devOnly") && !development))
                return null;
            var g = MiniJson.Str(m, "gateway");
            return string.IsNullOrWhiteSpace(g) ? null : g.Trim();
        }

        /// <summary>Pure (EditMode-tested): the <c>mobile.relay</c> of a config text, or null when missing or devOnly in a
        /// release build.</summary>
        public static string RelayOf(string configJson, bool development)
        {
            object cfg;
            try { cfg = MiniJson.Parse(configJson); } catch (System.FormatException) { return null; }
            var m = MiniJson.Get(cfg, "mobile");
            if (m == null || (MiniJson.Bool(m, "devOnly") && !development))
                return null;
            var r = MiniJson.Str(m, "relay");
            return string.IsNullOrWhiteSpace(r) ? null : r.Trim();
        }
    }
}
