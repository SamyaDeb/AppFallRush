using System;
using System.Collections.Concurrent;
using System.Threading.Tasks;
using UnityEngine;
using UnityEngine.Scripting;

namespace FallRush.Mobile.Wallet
{
    /// <summary>
    /// MD-01: C# side of the Kotlin MWA bridge (Plugins/Android/FallRushMwa.java). Each call is one switch to the wallet
    /// app. Results arrive on a Java worker thread and are completed on Unity's main thread (never touch Unity APIs on
    /// the callback thread). Devnet only. Off Android every call fails fast with "unsupported".
    /// </summary>
    public sealed class MwaBridge : MonoBehaviour
    {
        /// <summary>JSON from the wallet: pubkey (base64), authToken, wallet, + maxTx/maxMsg/features | sig | tx.</summary>
        [Serializable]
        public sealed class Result
        {
            public string pubkey, authToken, wallet, sig, tx;
            public int maxTx, maxMsg;
            public bool signAndSend;
            public string[] features;
            public string Error;
            public bool Ok => Error == null;
        }

        private static MwaBridge _instance;
        private readonly ConcurrentQueue<Action> _main = new ConcurrentQueue<Action>();

        public static MwaBridge Instance
        {
            get
            {
                if (_instance != null)
                    return _instance;
                var go = new GameObject("MwaBridge");
                DontDestroyOnLoad(go);
                _instance = go.AddComponent<MwaBridge>();
                return _instance;
            }
        }

        private void Update()
        {
            while (_main.TryDequeue(out var a))
                a();
        }

        public Task<Result> Connect(string authToken) => Call("connect", authToken, null);
        public Task<Result> SignMessage(string authToken, byte[] msg) => Call("signMessage", authToken, Convert.ToBase64String(msg));
        public Task<Result> SignTransaction(string authToken, byte[] tx) => Call("signTransaction", authToken, Convert.ToBase64String(tx));
        public Task<Result> SignAndSend(string authToken, byte[] tx) => Call("signAndSend", authToken, Convert.ToBase64String(tx));
        /// <summary>A11 S8 / S9: the wallet forgets this app's authorization.</summary>
        public Task<Result> Deauthorize(string authToken) => Call("deauthorize", authToken, null);

        /// <summary>A11 G6: an MWA wallet is installed (FallRushMwa.walletInstalled: resolves solana-wallet: VIEW). False
        /// off Android.</summary>
        public static bool WalletInstalled()
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            try
            {
                using var player = new AndroidJavaClass("com.unity3d.player.UnityPlayer");
                var activity = player.GetStatic<AndroidJavaObject>("currentActivity");
                using var mwa = new AndroidJavaClass("com.fallrusharena.mobile.FallRushMwa");
                return mwa.CallStatic<bool>("walletInstalled", activity);
            }
            catch (Exception)
            {
                return false;
            }
#else
            return false;
#endif
        }

        /// <summary>A11 G6: "manufacturer|model|brand" (Build constants), or "" off Android.</summary>
        public static string DeviceInfo()
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            try
            {
                using var mwa = new AndroidJavaClass("com.fallrusharena.mobile.FallRushMwa");
                return mwa.CallStatic<string>("deviceInfo") ?? "";
            }
            catch (Exception)
            {
                return "";
            }
#else
            return "";
#endif
        }

        private Task<Result> Call(string method, string authToken, string payloadB64)
        {
            var tcs = new TaskCompletionSource<Result>();
#if UNITY_ANDROID && !UNITY_EDITOR
            try
            {
                using var player = new AndroidJavaClass("com.unity3d.player.UnityPlayer");
                var activity = player.GetStatic<AndroidJavaObject>("currentActivity");
                using var mwa = new AndroidJavaClass("com.fallrusharena.mobile.FallRushMwa");
                var cb = new Callback(this, tcs);
                if (payloadB64 == null)
                    mwa.CallStatic(method, activity, authToken, cb);
                else
                    mwa.CallStatic(method, activity, authToken, payloadB64, cb);
            }
            catch (Exception e)
            {
                tcs.TrySetResult(new Result { Error = "bridge: " + e.GetType().Name + ": " + e.Message });
            }
#else
            tcs.TrySetResult(new Result { Error = "unsupported: MWA needs the Android player" });
#endif
            return tcs.Task;
        }

        [Preserve]
        private sealed class Callback : AndroidJavaProxy
        {
            private readonly MwaBridge _owner;
            private readonly TaskCompletionSource<Result> _tcs;

            public Callback(MwaBridge owner, TaskCompletionSource<Result> tcs) : base("com.fallrusharena.mobile.MwaCallback")
            {
                _owner = owner;
                _tcs = tcs;
            }

            [Preserve]
            // ReSharper disable once InconsistentNaming (Java interface method name)
            public void done(string ok, string err)
            {
                _owner._main.Enqueue(() =>
                {
                    if (err != null || ok == null)
                    {
                        _tcs.TrySetResult(new Result { Error = err ?? "empty result" });
                        return;
                    }

                    var r = JsonUtility.FromJson<Result>(ok);
                    _tcs.TrySetResult(r ?? new Result { Error = "bad json" });
                });
            }
        }
    }
}
