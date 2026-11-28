using System;
using System.Threading.Tasks;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Wallet;
using UnityEngine;

namespace FallRush.Mobile.Net
{
    /// <summary>
    /// A11 G4 / G6: which wallet signs for the player (MD-24, MD-25).
    /// <list type="bullet">
    /// <item><b>Wallet app</b> (the default when one is installed, G6, Akash: "on a Seeker, use the Seeker's own
    /// wallet"): Mobile Wallet Adapter, authorized for devnet (solana:devnet) with the identity "Fall Rush Arena" /
    /// https://app.fallrush.fun. On a Seeker this is the Seed Vault wallet (one double-tap); elsewhere Phantom,
    /// Solflare… Detected by resolving solana-wallet: (manifest &lt;queries&gt;).</item>
    /// <item><b>Device wallet</b> (the fallback): an Ed25519 key made on the phone at first launch, wrapped by the Android
    /// Keystore like the session key (role DeviceWallet), never logged, never leaves the phone. Used when no wallet app
    /// is installed, when the wallet app declines or fails (one plain line says why), or when the player chose it on the
    /// menu wallet line (kept across restarts). Copy: "Device wallet (devnet test chips)"; not a custody product.</item>
    /// <item>Either wallet's session SOL (rent + top-up) comes from the relay's devnet gas tank (relay.mjs
    /// <c>--fund-from</c>, any new wallet below 0.0048 SOL, once), never from an airdrop.</item>
    /// <item><b>Dev wallet</b>: the local stack in development builds, unless <c>-fallrushReleaseWallet</c> makes a
    /// development run use the release pick end to end.</item>
    /// </list>
    /// </summary>
    public static class PhoneWallet
    {
        public enum Kind { Dev, WalletApp, Device }

        /// <summary>Development builds: the release wallet logic on the local stack (wallet app if installed, else the
        /// device wallet) instead of the local dev wallet.</summary>
        public const string ReleaseWalletArg = "-fallrushReleaseWallet";
        public const string DeviceLabel = "Device wallet (devnet test chips)";

        /// <summary>The player's explicit choice, kept across restarts (menu wallet line; a declined authorize).</summary>
        public enum Choice { None, Device, WalletApp }

        public const string ChoiceFile = "wallet-choice.v1.bin";

        /// <summary>Pure (A11 G6, Akash: "use the Seeker's own wallet"): the local stack in a development build keeps its
        /// dev wallet (unless <paramref name="releasePick"/>). Otherwise: the player chose the device wallet → device;
        /// a wallet app linked or installed → the wallet app (MWA; on a Seeker the Seed Vault wallet); else the device
        /// wallet. Never "no wallet".</summary>
        public static Kind Pick(string target, bool development, bool linked, bool releasePick, bool installed, Choice choice)
        {
            if (target == "local" && development && !releasePick)
                return Kind.Dev;
            if (choice == Choice.Device)
                return Kind.Device;
            return linked || installed ? Kind.WalletApp : Kind.Device;
        }

        /// <summary>True once the player linked a wallet app (its MWA auth token is stored).</summary>
        public static bool WalletAppLinked => SessionKeyStore.LoadBlob(MwaWalletSigner.TokenFile) != null;

        public static bool ReleasePick => MobileDebug.IsDevelopment && MobileDebug.Has(ReleaseWalletArg);

        /// <summary>Is an MWA wallet installed? Replaceable for tests (Android: FallRushMwa.walletInstalled).</summary>
        public static Func<bool> InstalledProbe = MwaBridge.WalletInstalled;

        /// <summary>The wallet app's connect; replaceable for tests. Returns (signer, null) or (null, the MWA error).</summary>
        public static Func<Task<(IWalletSigner, string)>> ConnectWalletApp = async () =>
        {
            var mwa = new MwaWalletSigner();
            var e = await mwa.Connect();
            return e == null ? (mwa, null) : ((IWalletSigner)null, e);
        };

        public static Choice SavedChoice
        {
            get
            {
                var b = SessionKeyStore.LoadBlob(ChoiceFile);
                return b == null || b.Length != 1 ? Choice.None : b[0] == 1 ? Choice.Device : b[0] == 2 ? Choice.WalletApp : Choice.None;
            }
        }

        public static void SaveChoice(Choice c)
        {
            SessionKeyStore.DeleteBlob(ChoiceFile);
            if (c != Choice.None)
                SessionKeyStore.SaveBlob(ChoiceFile, new[] { (byte)(c == Choice.Device ? 1 : 2) });
        }

        public static Kind For(string target) => Pick(target, MobileDebug.IsDevelopment, WalletAppLinked, ReleasePick, InstalledProbe(), SavedChoice);

        /// <summary>The last fallback, in one plain line (shown on the menu wallet line), or null.</summary>
        public static string Notice { get; private set; }

        /// <summary>Pure: why the device wallet plays instead of the wallet app (MWA error → one plain line).</summary>
        public static string FallbackLine(string mwaError, string appName)
        {
            var e = (mwaError ?? "").ToLowerInvariant();
            if (e.Contains("no_wallet"))
                return "No wallet app found — playing with the device wallet";
            if (e.Contains("declin") || e.Contains("notauthorized") || e.Contains("authorizationfailed") || e.Contains("cancel") || e.Contains("reject"))
                return Cap(appName) + " declined — playing with the device wallet";
            return Cap(appName) + " did not answer — playing with the device wallet";
        }

        /// <summary>Pure: a declined authorize is an explicit choice (remembered); "not found" and time-outs are not.</summary>
        public static bool IsDecline(string mwaError) => FallbackLine(mwaError, "x").Contains("declined");

        private static string Cap(string s) => string.IsNullOrEmpty(s) ? s : char.ToUpperInvariant(s[0]) + s.Substring(1);

        /// <summary>Pure (A11 G6): a Solana Mobile Seeker, from Build constants (docs.solanamobile.com "Detecting Seeker
        /// users": Model "Seeker", Manufacturer "Solana Mobile Inc.", Brand "solanamobile"). Wording only: it can be
        /// spoofed, so nothing security-relevant depends on it.</summary>
        public static bool IsSeeker(string deviceInfo)
        {
            var p = (deviceInfo ?? "").Split('|');
            if (p.Length < 2 || p[1].Trim() != "Seeker")
                return false;
            return p[0].Trim().StartsWith("Solana Mobile", StringComparison.OrdinalIgnoreCase) || (p.Length > 2 && p[2].Trim() == "solanamobile");
        }

        private static bool? _seeker;
        public static bool OnSeeker => _seeker ??= IsSeeker(MwaBridge.DeviceInfo());

        /// <summary>"Seed Vault wallet" on a Seeker, else "wallet app".</summary>
        public static string AppName(bool seeker) => seeker ? "Seed Vault wallet" : "wallet app";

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
                    var (w, e) = await ConnectWalletApp();
                    if (w != null)
                    {
                        Notice = null;
                        Debug.Log("[mwallet] playing with the " + AppName(OnSeeker));
                        return (w, null);
                    }

                    // A11 G6: decline / failure / none installed → the device wallet, with one plain line
                    Notice = FallbackLine(e, AppName(OnSeeker));
                    if (IsDecline(e))
                        SaveChoice(Choice.Device);
                    Debug.Log("[mwallet] " + Notice + " (" + e + ")");
                    var k = DeviceKey();
                    return k == null ? (null, SessionKeyStore.LastError) : (new DeviceWalletSigner(k), null);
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
            // the device wallet always exists (the fallback); the wallet app, when installed, is the default at PLAY
            EnsureOnLaunch();
            Debug.Log($"[mwallet] wallet app installed: {(InstalledProbe() ? "yes" : "no")} · seeker: {(OnSeeker ? "yes" : "no")} · choice: {SavedChoice}");
        }
#endif

        /// <summary>The menu's wallet line: which wallet plays, in plain words (no full address).</summary>
        public static string Describe(Kind k, string address, bool seeker = false, bool installed = true) => k switch
        {
            Kind.WalletApp => (seeker ? "Seed Vault wallet" : "Wallet app") + " · tap to use the device wallet instead",
            Kind.Dev => "Dev wallet (local stack)",
            _ => DeviceLabel + (address == null ? "" : " " + Short(address)) +
                 (installed ? " · tap to use " + (seeker ? "the Seed Vault wallet" : "a wallet app") : " · no wallet app found"),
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
