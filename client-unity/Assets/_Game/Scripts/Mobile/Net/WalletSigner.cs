using System;
using System.Threading.Tasks;
using FallRush.Mobile.Wallet;

namespace FallRush.Mobile.Net
{
    /// <summary>
    /// MD-04: the wallet (the session's authority and fee payer for create_session_v2). On devnet: the player's wallet app
    /// over Mobile Wallet Adapter. On the local stack: a dev key in the Android Keystore that stands in for it (no
    /// wallet app knows the local cluster; like the browser's burner, it never leaves the phone).
    /// </summary>
    public interface IWalletSigner
    {
        string Name { get; }
        byte[] PublicKey { get; }
        /// <summary>Adds the wallet's signature to a wire transaction that the session key already signed; returns the
        /// fully signed wire, or throws with a short reason.</summary>
        Task<byte[]> SignTransaction(LegacyTx tx, Ed25519Key session);
    }

    /// <summary>Red team A3: the "wallet" of a Watch session: a throwaway public key for the relay hello. Signs nothing.</summary>
    public sealed class WatchOnlySigner : IWalletSigner
    {
        public WatchOnlySigner(byte[] pk) => PublicKey = pk;
        public string Name => "watch-only";
        public byte[] PublicKey { get; }
        public Task<byte[]> SignTransaction(LegacyTx tx, Ed25519Key session) => throw new InvalidOperationException("watching: signs nothing");
    }

    public sealed class DevWalletSigner : IWalletSigner
    {
        private readonly Ed25519Key _key;

        public DevWalletSigner(Ed25519Key key) => _key = key;

        public string Name => "dev-wallet (local stack)";
        public byte[] PublicKey => _key.PublicKey;

        public Task<byte[]> SignTransaction(LegacyTx tx, Ed25519Key session) => Task.FromResult(tx.SignPartial(session, _key));
    }

    public sealed class MwaWalletSigner : IWalletSigner
    {
        public const string TokenFile = "mwa-auth.v1.bin"; // the wallet-issued auth token: Keystore-wrapped, never PlayerPrefs
        private string _authToken;

        public string Name { get; private set; } = "mwa";
        public byte[] PublicKey { get; private set; }

        /// <summary>authorize (or reauthorize with the stored token): one switch to the wallet app.</summary>
        public async Task<string> Connect()
        {
            var stored = SessionKeyStore.LoadBlob(TokenFile);
            _authToken = stored == null ? null : System.Text.Encoding.UTF8.GetString(stored);
            var r = await MwaBridge.Instance.Connect(_authToken);
            if (!r.Ok)
                return r.Error;
            PublicKey = Convert.FromBase64String(r.pubkey);
            _authToken = r.authToken;
            Name = "mwa:" + r.wallet;
            if (!string.IsNullOrEmpty(_authToken))
                SessionKeyStore.SaveBlob(TokenFile, System.Text.Encoding.UTF8.GetBytes(_authToken));
            return null;
        }

        /// <summary>A11 S8 / S9: sign out: deauthorize in the wallet, then forget the stored auth token (even if the
        /// wallet could not be reached: the token is useless to anyone else, and the next Play authorizes again).</summary>
        public async Task<string> SignOut()
        {
            var stored = SessionKeyStore.LoadBlob(TokenFile);
            var token = _authToken ?? (stored == null ? null : System.Text.Encoding.UTF8.GetString(stored));
            var r = await MwaBridge.Instance.Deauthorize(token);
            SessionKeyStore.DeleteBlob(TokenFile);
            _authToken = null;
            return r.Ok ? null : r.Error;
        }

        public async Task<byte[]> SignTransaction(LegacyTx tx, Ed25519Key session)
        {
            var message = tx.CompileMessage();
            var partial = tx.SignPartial(session);
            var r = await MwaBridge.Instance.SignTransaction(_authToken, partial);
            if (!r.Ok)
                throw new Exception("wallet: " + r.Error);
            var signed = Convert.FromBase64String(r.tx);
            // the wallet must sign what we built: a wallet that rewrites the message would void the session signature
            if (!EndsWith(signed, message))
                throw new Exception("wallet changed the transaction");
            return signed;
        }

        private static bool EndsWith(byte[] a, byte[] tail)
        {
            if (a.Length < tail.Length)
                return false;
            for (var i = 0; i < tail.Length; i++)
                if (a[a.Length - tail.Length + i] != tail[i])
                    return false;
            return true;
        }
    }
}
