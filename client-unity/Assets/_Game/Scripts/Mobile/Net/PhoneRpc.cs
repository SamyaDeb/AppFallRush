using System;
using System.Text;
using System.Threading.Tasks;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Wallet;
using UnityEngine.Networking;

namespace FallRush.Mobile.Net
{
    /// <summary>
    /// A11 S3 / S6 / B1: the phone's own JSON-RPC reads, straight to the RPC endpoints in its shipped chain config
    /// (never through the relay). Every URL passes LiveGuard (S7: https:// except loopback in development builds; never
    /// fallrush.fun). UnityWebRequest: call from the main thread.
    /// </summary>
    public sealed class PhoneRpc
    {
        public readonly string Url;
        public readonly string Commitment;

        public PhoneRpc(string url, string commitment)
        {
            var why = LiveGuard.CheckEndpoint(url, MobileDebug.IsDevelopment, false) ?? LiveGuard.Check(null, new[] { url });
            if (why != null)
                throw new ArgumentException(why);
            Url = url;
            Commitment = commitment ?? "confirmed";
        }

        /// <summary>The account's data, or null when the account does not exist. Throws on transport / RPC errors, so
        /// "missing" and "could not read" are never confused.</summary>
        public async Task<byte[]> AccountData(byte[] pubkey)
        {
            var body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getAccountInfo\",\"params\":[\"" + Base58.Encode(pubkey) +
                       "\",{\"encoding\":\"base64\",\"commitment\":\"" + Commitment + "\"}]}";
            var res = MiniJson.Get(await Call(body), "value");
            if (res == null)
                return null;
            var data = MiniJson.Get(res, "data") as System.Collections.Generic.List<object>;
            if (data == null || data.Count < 1 || !(data[0] is string b64))
                throw new Exception("RPC: unexpected account encoding");
            return Convert.FromBase64String(b64);
        }

        public async Task<byte[]> LatestBlockhash()
        {
            var body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getLatestBlockhash\",\"params\":[{\"commitment\":\"" + Commitment + "\"}]}";
            var bh = MiniJson.Str(MiniJson.Get(await Call(body), "value"), "blockhash");
            return bh == null ? throw new Exception("RPC: no blockhash") : Base58.Decode(bh);
        }

        /// <summary>sendTransaction (base64 wire tx, preflight on); returns the signature.</summary>
        public async Task<string> SendTransaction(byte[] wire)
        {
            var body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"sendTransaction\",\"params\":[\"" + Convert.ToBase64String(wire) +
                       "\",{\"encoding\":\"base64\",\"preflightCommitment\":\"" + Commitment + "\"}]}";
            return await Call(body) as string ?? throw new Exception("RPC: no signature");
        }

        /// <summary>null = unknown yet; "" = confirmed OK; otherwise the error JSON.</summary>
        public async Task<string> SignatureStatus(string sig)
        {
            var body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getSignatureStatuses\",\"params\":[[\"" + sig + "\"]]}";
            var v = MiniJson.Get(await Call(body), "value") as System.Collections.Generic.List<object>;
            var s = v != null && v.Count > 0 ? v[0] : null;
            if (s == null)
                return null;
            if (MiniJson.Get(s, "err") is object e)
                return e is string es ? es : "error";
            var c = MiniJson.Str(s, "confirmationStatus");
            return c == "confirmed" || c == "finalized" ? "" : null;
        }

        /// <summary>Polls until confirmed (""), failed (error) or the timeout ("timeout").</summary>
        public async Task<string> Confirm(string sig, float seconds)
        {
            var until = DateTime.UtcNow.AddSeconds(seconds);
            while (DateTime.UtcNow < until)
            {
                var s = await SignatureStatus(sig);
                if (s != null)
                    return s;
                await Task.Delay(500);
            }

            return "timeout";
        }

        public async Task<long> Balance(byte[] pubkey)
        {
            var body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getBalance\",\"params\":[\"" + Base58.Encode(pubkey) + "\",{\"commitment\":\"" + Commitment + "\"}]}";
            return MiniJson.Get(await Call(body), "value") is double d ? (long)d : 0;
        }

        private async Task<object> Call(string body)
        {
            using var req = new UnityWebRequest(Url, "POST")
            {
                uploadHandler = new UploadHandlerRaw(Encoding.UTF8.GetBytes(body)),
                downloadHandler = new DownloadHandlerBuffer(),
                timeout = 10,
                redirectLimit = 0, // red team B: an https RPC must not redirect the phone anywhere (fallrush.fun included)
            };
            req.SetRequestHeader("Content-Type", "application/json");
            var tcs = new TaskCompletionSource<bool>();
            req.SendWebRequest().completed += _ => tcs.TrySetResult(true);
            await tcs.Task;
            if (req.result != UnityWebRequest.Result.Success)
                throw new Exception("RPC: " + req.error);
            var j = MiniJson.Parse(req.downloadHandler.text);
            if (MiniJson.Get(j, "error") is object e)
                throw new Exception("RPC error: " + (MiniJson.Str(e, "message") ?? "unknown"));
            return MiniJson.Get(j, "result");
        }
    }
}
