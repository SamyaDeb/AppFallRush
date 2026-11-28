using System.Threading.Tasks;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Wallet;
using UnityEngine;

namespace FallRush.Mobile.Net
{
    /// <summary>
    /// A11 G4 (Akash: "the app says it has no wallet"): which wallet signs for the player.
    /// <list type="bullet">
    /// <item><b>Device wallet</b> (the default): an Ed25519 key made on the phone at first launch, wrapped by the Android
    /// Keystore like the session key (<see cref="SessionKeyStore"/>, role DeviceWallet). It never leaves the phone and is
    /// never logged. It is the player's identity and the session's authority for Quick Match on devnet, so a player with
    /// no wallet app can play. Copy: "a device wallet for devnet test chips"; it is not a custody product and holds no
    /// real money. Its SOL for the session (rent + top-up) comes from the relay's devnet gas tank (relay.mjs
    /// <c>--fund-from</c>), never from an airdrop.</item>
    /// <item><b>Wallet app</b> (optional upgrade): Mobile Wallet Adapter (Phantom, Solflare…), used only after the player
    /// linked one (CONNECT WALLET APP stores the MWA auth token). Sign out forgets it: back to the device wallet.</item>
    /// <item><b>Dev wallet</b>: the local stack in development builds (unchanged), unless <c>-fallrushDeviceWallet</c>
    /// makes a development run use the device-wallet path end to end.</item>
    /// </list>
    /// </summary>
    public static class PhoneWallet
    {
        public enum Kind { Dev, WalletApp, Device }

        public const string DeviceWalletArg = "-fallrushDeviceWallet";
        public const string DeviceLabel = "Device wallet (devnet test chips)";

        /// <summary>Pure: the wallet for a target. The local stack in a development build keeps its dev wallet (unless
        /// forced to the device path); otherwise a linked wallet app, else the device wallet. Never "no wallet".</summary>
        public static Kind Pick(string target, bool development, bool walletAppLinked, bool forceDevice)
        {
            if (target == "local" && development && !forceDevice)
                return Kind.Dev;
            return walletAppLinked ? Kind.WalletApp : Kind.Device;
        }

        /// <summary>True once the player linked a wallet app (its MWA auth token is stored).</summary>
        public static bool WalletAppLinked => SessionKeyStore.LoadBlob(MwaWalletSigner.TokenFile) != null;

        public static bool ForceDevice => MobileDebug.IsDevelopment && MobileDebug.Has(DeviceWalletArg);

        public static Kind For(string target) => Pick(target, MobileDebug.IsDevelopment, WalletAppLinked, ForceDevice);

        /// <summary>The device wallet: the stored key, or a new one on first use (null + SessionKeyStore.LastError when a
        /// stored key cannot be unlocked: never silently replaced, S4).</summary>
        public static Ed25519Key DeviceKey() => SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.DeviceWallet);

        /// <summary>First launch: make the device wallet now, so PLAY needs no setup step. Returns its address or null.</summary>
        public static string EnsureOnLaunch()
        {
            var k = DeviceKey();
            if (k == null)
            {
                Debug.LogWarning("[mwallet] device wallet unavailable: " + SessionKeyStore.LastError);
                return null;
            }

            var a = Base58.Encode(k.PublicKey);
            Debug.Log("[mwallet] device wallet ready " + Short(a));
            return a;
        }

        /// <summary>The signer for a target (null + an error in plain words). A wallet app is opened only when linked.</summary>
        public static async Task<(IWalletSigner wallet, string error)> Open(string target)
        {
            switch (For(target))
            {
                case Kind.Dev:
                {
                    var dev = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.DevWallet);
                    return dev == null ? (null, SessionKeyStore.LastError) : (new DevWalletSigner(dev), null);
                }
                case Kind.WalletApp:
                {
                    var mwa = new MwaWalletSigner();
                    var e = await mwa.Connect();
                    return e == null ? (mwa, null) : (null, "wallet app: " + e + " (sign out to play with the device wallet)");
                }
                default:
                {
                    var k = DeviceKey();
                    return k == null ? (null, SessionKeyStore.LastError) : (new DeviceWalletSigner(k), null);
                }
            }
        }

#if UNITY_ANDROID && !UNITY_EDITOR
        /// <summary>First launch: the device wallet exists before the menu's PLAY (no setup step).</summary>
        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void OnLaunch()
        {
            if (!WalletAppLinked)
                EnsureOnLaunch();
        }
#endif

        /// <summary>The menu's wallet line: which wallet plays, in plain words (no full address).</summary>
        public static string Describe(Kind k, string address) => k switch
        {
            Kind.WalletApp => "Wallet app linked · tap to switch back to the device wallet",
            Kind.Dev => "Dev wallet (local stack)",
            _ => DeviceLabel + (address == null ? "" : " " + Short(address)) + " · tap to use a wallet app instead",
        };

        public static string Short(string a) => a == null || a.Length < 10 ? a : a.Substring(0, 4) + "…" + a.Substring(a.Length - 4);
    }

    /// <summary>The device wallet's signer: signs on the phone with its Keystore-held key (like the dev wallet).</summary>
    public sealed class DeviceWalletSigner : IWalletSigner
    {
        private readonly Ed25519Key _key;

        public DeviceWalletSigner(Ed25519Key key) => _key = key;

        public string Name => "device-wallet";
        public byte[] PublicKey => _key.PublicKey;

        public Task<byte[]> SignTransaction(LegacyTx tx, Ed25519Key session) => Task.FromResult(tx.SignPartial(session, _key));
    }
}
