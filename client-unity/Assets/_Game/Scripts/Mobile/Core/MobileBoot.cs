using FallRush.Mobile.Net;
using FallRush.OnChain;
using UnityEngine;

namespace FallRush.Mobile
{
    /// <summary>A11: installs, before any scene loads, the mobile live guard (OnChainSession refuses to connect on
    /// Android without it), the phone's signing transport (MD-04) and the phone's own chain settings (S1: never from a
    /// deep link or URL). Android only (B2): a desktop editor whose build target is not Android runs none of it.</summary>
    public static class MobileBoot
    {
        /// <summary>M0 only, development builds only (S2): talk to the key-holding relay (tools/p3/chain-relay.mjs)
        /// instead of signing on the phone.</summary>
        public const string RelayKeysArg = "-fallrushRelayKeys";

        /// <summary>Development builds only: the A/B's "as is" arm (A11 N1–N3 phone input fixes off; MD-19).</summary>
        public const string InputAsIsArg = "-fallrushInputAsIs";

#if UNITY_ANDROID
        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.SubsystemRegistration)]
        private static void Install()
        {
            ChainConfig.ConnectGuard = c => LiveGuard.CheckConnect(c.target, c.url, MobileProfile.PinnedRelay(c.target), MobileDebug.IsDevelopment);
            ChainConfig.TransportFactory = c => c.target == "emu" || UseRelayKeys() ? null : new SignedRelayTransport();
            ChainConfig.PhoneConfig = MobileProfile.Build;
            ChainConfig.PhoneConfigReady = () => MobileChainConfig.Settled; // the dev auto-start waits for the relay pin
            ChainConfig.PhoneInputWindow = tx => (tx as SignedRelayTransport)?.ChainInputWindow; // N1
            ChainConfig.PhoneChainTick = tx => (tx as SignedRelayTransport)?.OwnChainTick; // N3
            ChainConfig.PhoneTxStats = tx => (tx as SignedRelayTransport)?.InputStats(); // N4
            var asIs = MobileDebug.IsDevelopment && MobileDebug.Has(InputAsIsArg);
            ChainConfig.PhoneInputFixes = !asIs; // N2 / N3
            SignedRelayTransport.NoDuplicateSends = !asIs; // N2
            if (asIs)
                ChainConfig.PhoneInputWindow = null; // "as is": the old assumption (window 13 / T+5 via the launch args)
        }
#endif

        /// <summary>False in release builds whatever the launch arguments say (MobileDebug is empty there).</summary>
        public static bool UseRelayKeys() => MobileDebug.IsDevelopment && MobileDebug.Has(RelayKeysArg);
    }
}
