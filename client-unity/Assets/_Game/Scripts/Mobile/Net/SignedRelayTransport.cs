using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Net.WebSockets;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Wallet;
using FallRush.OnChain;
using UnityEngine;

namespace FallRush.Mobile.Net
{
    /// <summary>
    /// MD-04: the phone's chain link to tools/mobile-relay/relay.mjs, a relay that holds no player keys. wire-v0 §4
    /// (join / joined, 0x83 confirms, 0x90/0x91 World frames, ping / pong, get) plus: <c>hello</c> (the wallet + session
    /// public keys), <c>bh</c> (blockhashes), <c>sign</c> / <c>signed</c> (create_session_v2 and join_lobby, built here
    /// from the phone's own config; the relay supplies only the slot and the blockhash) and 0x05 frames (a submit_input
    /// transaction signed here by the session key). Same threading as WsChainTransport: socket I/O on background tasks,
    /// signing and the queues drained on the main thread.
    /// </summary>
    public sealed class SignedRelayTransport : IChainTransport
    {
        public const byte OpSignedInput = 0x05;

        private ChainConfig _cfg;
        private PhoneTx _phone;
        private IWalletSigner _wallet;
        private Ed25519Key _session;
        private ClientWebSocket _ws;
        private CancellationTokenSource _cts;
        private readonly ConcurrentQueue<WorldMsg> _worlds = new ConcurrentQueue<WorldMsg>();
        private readonly ConcurrentQueue<InputConfirm> _confirms = new ConcurrentQueue<InputConfirm>();
        private readonly ConcurrentQueue<(string text, double at)> _texts = new ConcurrentQueue<(string text, double at)>();
        private readonly ConcurrentQueue<(byte[] data, bool text)> _out = new ConcurrentQueue<(byte[] data, bool text)>();
        private readonly SemaphoreSlim _outSignal = new SemaphoreSlim(0);
        private readonly Dictionary<uint, double> _sentAt = new Dictionary<uint, double>();
        private readonly object _sentLock = new object();
        private readonly float[] _rtt = new float[16];
        private int _rttN;
        private volatile bool _connected;
        private uint _txid, _lastSeq;
        private double _lastWorldAt, _lastPollAt, _lastPingAt;
        private string _joinJson;
        private volatile bool _helloSent;
        private bool _spectate, _watchOnly; // red team A3: a Watch session signs nothing and never opens the wallet
        private byte[] _nonce;
        private double _lastErBhAt = -10;
        private bool _erBhBusy;
        private Ed25519Key _pending; // S3: a rotation candidate, promoted only after its token is read on the phone's own RPC
        private CreateThrottle _throttle;
        private byte[] _erBh;
        private bool _disposed;
        private static readonly System.Diagnostics.Stopwatch Clock = System.Diagnostics.Stopwatch.StartNew();

        public string Name => "mobile-signed-relay";
        public string Error { get; private set; }
        public bool Connected => _connected && _helloSent;
        /// <summary>B1: the relay refused the join because the arena runs a gated AI-agent match (offer Watch).</summary>
        public bool RefusedGated { get; private set; }
        /// <summary>The phone's own RPC reads (S3 / S6 / B1): base layer and the rollup.</summary>
        public PhoneRpc BaseRpc { get; private set; }
        public PhoneRpc ErRpc { get; private set; }
        public PhoneTx Phone => _phone;

        // ---- S6: the relay's World stream, cross-checked against the phone's own rollup RPC ----
        /// <summary>N1: the arena's real forward input window, read from the World account (input_lead @198; 0 = the
        /// program default 8) on the phone's own RPC. Null until the first read.</summary>
        public int? ChainInputWindow { get; private set; }
        public long CrossChecks { get; private set; }
        public long CrossMatches { get; private set; }
        public long CrossMismatches { get; private set; }
        /// <summary>Chain reads whose tick the relay had not (or no longer) streamed: lag, not proof of a lie.</summary>
        public long CrossUnseen { get; private set; }
        /// <summary>Chain tick minus the newest relay tick at the last read (how far behind the relay stream is).</summary>
        public long RelayBehindTicks { get; private set; }
        public string LastMismatch { get; private set; }
        private readonly Dictionary<uint, ulong> _relayHashes = new Dictionary<uint, ulong>();
        private readonly Queue<uint> _relayTicks = new Queue<uint>();
        private uint _relayNewest;
        private double _lastCrossAt;
        private bool _crossBusy;
        public const double CrossEverySec = 2.0;
        /// <summary>A1: the phone's own ER blockhash refresh (ER blockhashes age fast: ~150 slots at ~50 ms).</summary>
        public const double ErBlockhashEverySec = 1.0;
        /// <summary>A4: a relay World this far ahead of the chain's own tick cannot be real.</summary>
        public const long MaxRelayAheadTicks = 30;

        private async Task RefreshErBlockhash()
        {
            _erBhBusy = true;
            try { _erBh = await ErRpc.LatestBlockhash(); }
            catch (Exception e) { Debug.LogWarning("[mobile-tx] er blockhash: " + e.Message); }
            finally { _erBhBusy = false; }
        }
        public JoinInfo Joined { get; private set; }
        public float RttMs { get; private set; } = float.NaN;
        public long Gaps { get; private set; }
        public long Polls { get; private set; }
        public long Reconnects { get; private set; }
        /// <summary>For the HUD / proof: the wallet in use and the session key (public parts only).</summary>
        public string WalletName => _wallet?.Name;
        public string SessionAddress => _session?.Address;
        public long SignedInputs { get; private set; }
        public double SignMsTotal { get; private set; }

        private static double NowS => Clock.Elapsed.TotalSeconds;

        public void Connect(ChainConfig cfg)
        {
            _cfg = cfg;
            _cts = new CancellationTokenSource();
            _ = Start(_cts.Token); // main thread: config, keys, wallet (MWA needs the activity); then the socket off-thread
        }

        private async Task Start(CancellationToken ct)
        {
            await Task.Yield(); // OnChainSession calls Join (spectate or play) right after Connect: let it land first
            string text = null, err = null;
            for (var i = 0; i < 50 && text == null && !ct.IsCancellationRequested; i++)
            {
                text = MobileChainConfig.Load(_cfg.target, out err);
                if (text == null && err != null && err.EndsWith("still loading", StringComparison.Ordinal))
                    await Task.Delay(100);
                else
                    break;
            }

            if (text == null)
            {
                Error = err;
                return;
            }

            try
            {
                _phoneText = text;
                _phone = new PhoneTx(text);
                var rollup = MiniJson.Get(_phone.Config, "rollup");
                // S7: the phone's own RPCs must be https (loopback only in development builds); refused = no connect
                BaseRpc = new PhoneRpc(_phone.BaseHttp, "confirmed");
                ErRpc = new PhoneRpc(MiniJson.Str(rollup, "erHttp"), MiniJson.Str(rollup, "commitment") ?? "processed");
            }
            catch (Exception e)
            {
                Error = "phone chain config: " + e.Message;
                return;
            }

            if (_spectate)
            {
                // red team A3: Watch = throwaway in-memory keys (the relay hello needs a key pair; nothing is stored, no
                // wallet app is opened, and every sign request is refused)
                _watchOnly = true;
                _session = Ed25519Key.Generate();
                _wallet = new WatchOnlySigner(Ed25519Key.Generate().PublicKey);
                _phone.SetKeys(_wallet.PublicKey, _session);
                Debug.Log("[mobile-tx] watch-only link (no wallet, no stored key)");
                _ = Task.Run(() => Run(ct), ct);
                return;
            }

            _throttle = new CreateThrottle(System.IO.Path.Combine(Application.persistentDataPath, "session-creates.txt"));
            // S4: a stored key that does not decrypt is set aside, never replaced silently: fail closed with the reason
            _session = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
            if (_session == null)
            {
                Error = SessionKeyStore.LastError;
                return;
            }

            if (_cfg.target == "local" && MobileDebug.IsDevelopment)
            {
                // MD-04: the local stack's dev wallet (development builds only; a release build uses MWA)
                var dev = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.DevWallet);
                if (dev == null)
                {
                    Error = SessionKeyStore.LastError;
                    return;
                }

                _wallet = new DevWalletSigner(dev);
            }
            else
            {
                var mwa = new MwaWalletSigner();
                var e = await mwa.Connect();
                if (e != null)
                {
                    Error = "wallet: " + e;
                    return;
                }

                _wallet = mwa;
            }

            _phone.SetKeys(_wallet.PublicKey, _session);
            await PromotePendingIfLanded(); // S3: a rotation from an earlier run whose token did land
            Debug.Log($"[mobile-tx] wallet {_wallet.Name} {Short(_wallet.PublicKey)} session {Short(_session.PublicKey)}");
            _ = Task.Run(() => Run(ct), ct); // socket loops on the thread pool: they keep running while Unity is paused
        }

        /// <summary>S10: release logs carry no full addresses.</summary>
        private static string Short(byte[] pk)
        {
            var a = Base58.Encode(pk);
            return MobileDebug.IsDevelopment || a.Length < 10 ? a : a.Substring(0, 4) + "…" + a.Substring(a.Length - 4);
        }

        public const string HelloDomain = "fallrush-arena/relay-hello/v2";

        /// <summary>S5: the relay-hello proof message: 0xFF ‖ ascii(domain) ‖ 0x00 ‖ nonce[32] ‖ wallet[32] ‖ session[32],
        /// signed by the session key. The 0xFF first byte can never start a Solana transaction message.
        /// Byte-equal to tools/mobile-relay/fixtures/hello_v2.json (EditMode test).</summary>
        public static byte[] HelloMessage(byte[] nonce, byte[] wallet, byte[] session)
        {
            if (nonce == null || nonce.Length != 32 || wallet == null || wallet.Length != 32 || session == null || session.Length != 32)
                throw new ArgumentException("hello needs a 32-byte nonce, wallet and session");
            var d = Encoding.ASCII.GetBytes(HelloDomain);
            var m = new byte[1 + d.Length + 1 + 96];
            m[0] = 0xFF;
            d.CopyTo(m, 1);
            m[1 + d.Length] = 0;
            nonce.CopyTo(m, 2 + d.Length);
            wallet.CopyTo(m, 2 + d.Length + 32);
            session.CopyTo(m, 2 + d.Length + 64);
            return m;
        }

        public static string HelloJson(byte[] nonce, byte[] wallet, Ed25519Key session) =>
            $"{{\"t\":\"hello\",\"v\":2,\"wallet\":\"{Base58.Encode(wallet)}\",\"session\":\"{session.Address}\"," +
            $"\"sig\":\"{Base58.Encode(session.Sign(HelloMessage(nonce, wallet, session.PublicKey)))}\"}}";

        /// <summary>S1: the guard's verdict for a socket: null = allowed, else why not. No guard installed = refused.</summary>
        public static string GuardVerdict(Func<ChainConfig, string> guard, ChainConfig cfg) =>
            guard == null ? "refused: no live guard" : guard(cfg); // null from the guard = allowed (never "no guard")

        private async Task Run(CancellationToken ct)
        {
            var backoff = 250;
            while (!ct.IsCancellationRequested)
            {
                try
                {
                    // S1: re-checked before every socket, whatever set the URL (the pin comes from the shipped config)
                    var refused = GuardVerdict(ChainConfig.ConnectGuard, _cfg);
                    if (refused != null)
                    {
                        Error = refused;
                        return;
                    }

                    _ws = new ClientWebSocket();
                    _helloSent = false;
                    await _ws.ConnectAsync(new Uri(_cfg.url), ct);
                    _connected = true;
                    Error = null;
                    backoff = 250;
                    while (_out.TryDequeue(out _)) { } // nothing from the old socket (stale inputs / sign replies) goes to the new one
                    // S5: the hello (and then the join) goes out once the relay's nonce arrives (OnText "nonce")
                    var send = SendLoop(_ws, ct);
                    await ReceiveLoop(_ws, ct);
                    await send;
                }
                catch (Exception e) when (!ct.IsCancellationRequested)
                {
                    Error = $"chain link {_cfg.url}: {e.Message}";
                }

                _connected = false;
                if (ct.IsCancellationRequested)
                    break;
                Reconnects++;
                try { await Task.Delay(backoff, ct); } catch (TaskCanceledException) { break; }
                backoff = Math.Min(backoff * 2, 4000);
            }
        }

        private async Task SendLoop(ClientWebSocket ws, CancellationToken ct)
        {
            while (ws.State == WebSocketState.Open && !ct.IsCancellationRequested)
            {
                try { await _outSignal.WaitAsync(250, ct); } catch (OperationCanceledException) { return; }
                while (_out.TryDequeue(out var m))
                {
                    if (ws.State != WebSocketState.Open)
                        return;
                    await ws.SendAsync(new ArraySegment<byte>(m.data), m.text ? WebSocketMessageType.Text : WebSocketMessageType.Binary, true, ct);
                }
            }
        }

        private async Task ReceiveLoop(ClientWebSocket ws, CancellationToken ct)
        {
            var buf = new byte[64 * 1024];
            while (ws.State == WebSocketState.Open && !ct.IsCancellationRequested)
            {
                var n = 0;
                WebSocketReceiveResult r;
                do
                {
                    r = await ws.ReceiveAsync(new ArraySegment<byte>(buf, n, buf.Length - n), ct);
                    n += r.Count;
                } while (!r.EndOfMessage && n < buf.Length);

                if (r.MessageType == WebSocketMessageType.Close)
                    return;
                if (!r.EndOfMessage)
                {
                    // red team B: an oversized relay message is dropped whole (it was split and re-parsed as new frames)
                    do r = await ws.ReceiveAsync(new ArraySegment<byte>(buf), ct);
                    while (!r.EndOfMessage && r.MessageType != WebSocketMessageType.Close);
                    continue;
                }
                if (r.MessageType == WebSocketMessageType.Text)
                {
                    _texts.Enqueue((Encoding.UTF8.GetString(buf, 0, n), NowS));
                    continue;
                }

                if (n < 1)
                    continue;
                var at = NowS;
                switch (buf[0])
                {
                    case 0x90 when n > 5:
                    case 0x91 when n > 5:
                        var acc = new byte[n - 5];
                        Buffer.BlockCopy(buf, 5, acc, 0, n - 5);
                        _worlds.Enqueue(new WorldMsg { Acc = acc, Len = acc.Length, Seq = BitConverter.ToUInt32(buf, 1), RecvAt = at, FromPoll = buf[0] == 0x91 });
                        break;
                    case 0x83 when n >= 10:
                        var id = BitConverter.ToUInt32(buf, 1);
                        double sent;
                        lock (_sentLock)
                        {
                            if (!_sentAt.TryGetValue(id, out sent))
                                sent = at;
                            _sentAt.Remove(id);
                        }

                        _confirms.Enqueue(new InputConfirm { TxId = id, Status = buf[5], ChainTick = BitConverter.ToUInt32(buf, 6), LatencyMs = (float)((at - sent) * 1000.0) });
                        break;
                }
            }
        }

        private void Enqueue(byte[] data, bool text)
        {
            _out.Enqueue((data, text));
            _outSignal.Release();
        }

        private void SendJson(string s) => Enqueue(Encoding.UTF8.GetBytes(s), true);

        public void Join(string name, int slot, bool spectate, string match = null, bool full = false)
        {
            if (_watchOnly && !spectate)
            {
                Error = "This link was opened to watch. Tap Play to join a match.";
                return;
            }

            _spectate = spectate;
            var n = ChainJson.JoinName(name);
            _joinJson = $"{{\"t\":\"join\",\"name\":\"{n}\",\"spectate\":{(spectate ? "true" : "false")}{(slot >= 0 ? ",\"slot\":" + slot : "")}{(string.IsNullOrEmpty(match) ? "" : ",\"match\":\"" + match + "\"")}{(full ? ",\"full\":true" : "")}}}";
            Error = null;
            RefusedGated = false;
            if (_connected && _helloSent)
                SendJson(_joinJson);
        }

        public void Econ(int id, string action, string argsJson) { } // M3 (Bet + Chaos): not on this link yet

        public string EconResult(int id) => null;

        /// <summary>A11 N2: never send a byte-identical input transaction (Ed25519 is deterministic: a resend under the
        /// same blockhash has the same signature and the rollup drops it as a duplicate). Such a send waits for the next
        /// own ER blockhash instead (≤ <see cref="DupWaitSec"/>, else it is reported failed).</summary>
        public static bool NoDuplicateSends = true;
        public const double DupWaitSec = 1.0;
        public long DuplicatesAvoided, DuplicatesExpired;
        private double _ownTick = double.NaN, _ownTickSentAt;

        /// <summary>N3: the World tick from the phone's own last CrossCheck read and its age (from the request's send
        /// time), or null when there is none in the last 6 s.</summary>
        public (double tick, double age)? OwnChainTick
        {
            get
            {
                var age = NowS - _ownTickSentAt;
                return double.IsNaN(_ownTick) || age > 6.0 ? ((double, double)?)null : (_ownTick, age);
            }
        }

        /// <summary>N4: this transport's counters for the session's input log line.</summary>
        public string InputStats() =>
            $"tx dup-avoided {DuplicatesAvoided} dup-expired {DuplicatesExpired} signed {SignedInputs} cross {CrossChecks}";
        private readonly HashSet<string> _recentSigs = new HashSet<string>();
        private readonly Queue<string> _recentSigOrder = new Queue<string>();
        private readonly List<(uint id, byte[] batch, int len, byte[] bh, double at)> _dupWait = new List<(uint, byte[], int, byte[], double)>();

        public uint SendInputs(byte[] batch, int len)
        {
            var id = ++_txid;
            SignAndSend(id, batch, len, -1);
            return id;
        }

        /// <param name="queuedAt">when this send first waited for a new blockhash (−1: a new send); a re-wait keeps it,
        /// so the <see cref="DupWaitSec"/> limit cannot restart</param>
        private void SignAndSend(uint id, byte[] batch, int len, double queuedAt)
        {
            if (_erBh == null || _phone == null || _session == null || _wallet == null)
            {
                _confirms.Enqueue(new InputConfirm { TxId = id, Status = 255 });
                return;
            }

            byte[] raw;
            var t0 = NowS;
            try { raw = _phone.SubmitInput(batch, len, _erBh); }
            catch (Exception e)
            {
                Debug.LogWarning("[mobile-tx] submit_input: " + e.Message);
                _confirms.Enqueue(new InputConfirm { TxId = id, Status = 255 });
                return;
            }

            SignMsTotal += (NowS - t0) * 1000.0;
            if (NoDuplicateSends && !RememberSignature(raw))
            {
                var copy = new byte[len];
                Buffer.BlockCopy(batch, 0, copy, 0, len);
                _dupWait.Add((id, copy, len, _erBh, queuedAt >= 0 ? queuedAt : NowS));
                _lastErBhAt = -10; // fetch a fresh blockhash now
                if (queuedAt < 0)
                    DuplicatesAvoided++;
                return;
            }

            SignedInputs++;
            var f = new byte[5 + raw.Length];
            f[0] = OpSignedInput;
            BitConverter.GetBytes(id).CopyTo(f, 1);
            Buffer.BlockCopy(raw, 0, f, 5, raw.Length);
            lock (_sentLock)
            {
                _sentAt[id] = NowS;
                if (_sentAt.Count > 512)
                    _sentAt.Clear();
            }

            Enqueue(f, false);
        }

        /// <summary>False when this signature was sent recently (a byte-identical transaction). Pure apart from the set.</summary>
        private bool RememberSignature(byte[] raw)
        {
            var sig = SignatureKey(raw);
            if (sig == null)
                return true;
            if (!_recentSigs.Add(sig))
                return false;
            _recentSigOrder.Enqueue(sig);
            while (_recentSigOrder.Count > 1024)
                _recentSigs.Remove(_recentSigOrder.Dequeue());
            return true;
        }

        /// <summary>The first signature of a serialized transaction (shortvec count, then 64-byte signatures), as hex.</summary>
        public static string SignatureKey(byte[] raw) =>
            raw == null || raw.Length < 65 || raw[0] == 0 ? null : BitConverter.ToString(raw, 1, 64);

        /// <summary>Sends the inputs that waited for a new blockhash (N2); fails those that waited too long.</summary>
        private void FlushDupWait(double t)
        {
            for (var i = _dupWait.Count - 1; i >= 0; i--)
            {
                var w = _dupWait[i];
                if (t - w.at > DupWaitSec)
                {
                    _dupWait.RemoveAt(i);
                    DuplicatesExpired++;
                    _confirms.Enqueue(new InputConfirm { TxId = w.id, Status = 255 });
                }
                else if (_erBh != null && !SameBytes(_erBh, w.bh))
                {
                    _dupWait.RemoveAt(i);
                    SignAndSend(w.id, w.batch, w.len, w.at);
                }
            }
        }

        private static bool SameBytes(byte[] a, byte[] b)
        {
            if (a.Length != b.Length)
                return false;
            for (var i = 0; i < a.Length; i++)
                if (a[i] != b[i])
                    return false;
            return true;
        }

        public void Pump(double now)
        {
            var t = NowS;
            while (_texts.TryDequeue(out var s))
                OnText(s.text, s.at);
            if (_dupWait.Count > 0)
                FlushDupWait(t); // N2: expires even while disconnected (never flushes stale inputs after a reconnect)
            if (!_connected)
                return;
            if (t - _lastPingAt >= 1.0)
            {
                _lastPingAt = t;
                SendJson($"{{\"t\":\"ping\",\"c\":{(long)(t * 1000.0)}}}");
            }

            if (ErRpc != null && !_watchOnly && !_erBhBusy && t - _lastErBhAt >= ErBlockhashEverySec)
            {
                _lastErBhAt = t;
                _ = RefreshErBlockhash();
            }

            if (Joined != null && ErRpc != null && !_crossBusy && t - _lastCrossAt >= CrossEverySec)
            {
                _lastCrossAt = t;
                _ = CrossCheck();
            }

            if (Joined != null && t - _lastWorldAt >= _cfg.pollSeconds && t - _lastPollAt >= _cfg.pollSeconds)
            {
                _lastPollAt = t;
                Polls++;
                SendJson("{\"t\":\"get\"}");
            }
        }

        private void OnText(string s, double t)
        {
            object m;
            try { m = MiniJson.Parse(s); } catch (FormatException) { return; }
            switch (MiniJson.Str(m, "t"))
            {
                case "pong":
                    if (MiniJson.Get(m, "c") is double c)
                    {
                        var er = MiniJson.Get(m, "er") is double e ? e : 0;
                        _rtt[_rttN++ % _rtt.Length] = (float)(t * 1000.0 - c + er);
                        var n = Math.Min(_rttN, _rtt.Length);
                        var a = new float[n];
                        Array.Copy(_rtt, a, n);
                        Array.Sort(a);
                        RttMs = a[n / 2];
                    }

                    return;
                case "bh":
                    // red team A1: never sign with a relay-supplied blockhash. A base-layer blockhash passed off as the
                    // ER's would make every input a valid devnet tx paying a fee from the session key. Both blockhashes
                    // come from the phone's own RPCs (RefreshErBlockhash / BaseBlockhash).
                    return;
                case "nonce":
                    // S5: prove the session key to this connection's nonce, then (re)send the join
                    try
                    {
                        var nonce = Base58.Decode(MiniJson.Str(m, "n") ?? "");
                        _nonce = nonce;
                        SendJson(HelloJson(nonce, _wallet.PublicKey, _session));
                        _helloSent = true;
                        if (_joinJson != null)
                            SendJson(_joinJson);
                    }
                    catch (Exception e)
                    {
                        Error = "relay hello: " + e.Message;
                    }

                    return;
                case "session":
                    _ = OnSession(m);
                    return;
                case "sign":
                    _ = OnSign(m);
                    return;
                case "chain":
                    var ev = MiniJson.Get(m, "ev");
                    Debug.Log($"[mobile-tx] join: {MiniJson.Str(ev, "stage")}{(MiniJson.Get(ev, "state") is string st ? " " + st : "")}");
                    return;
                case "joined":
                    Joined = JsonUtility.FromJson<JoinInfo>(s);
                    return;
                case "err":
                case "full":
                {
                    // B1: plain language; a gated arena offers Watch instead of an error
                    var code = MiniJson.Get(m, "code");
                    var why = MiniJson.Str(m, "why");
                    if (code is string cs && cs == "gated")
                    {
                        RefusedGated = true;
                        Error = ChainErrors.For(6113);
                    }
                    else if (code is double num && ChainErrors.For((int)num) is string plain)
                        Error = plain;
                    else
                        Error = why != null && why.Length < 160 && why.IndexOf('{') < 0 ? why : ChainErrors.Explain(why ?? MiniJson.Str(m, "t"));
                    return;
                }
            }
        }

        /// <summary>A relay sign request: the phone builds the transaction from its config; the relay chose only the slot
        /// and the blockhash. Anything else is refused.</summary>
        private async Task OnSign(object m)
        {
            var id = (long)(MiniJson.Get(m, "id") is double d ? d : 0);
            var kind = MiniJson.Str(m, "kind");
            try
            {
                if (_watchOnly || _spectate)
                    throw new Exception("watching: this phone signs nothing"); // red team A3
                byte[] wire;
                if (kind == "join_lobby")
                {
                    var slot = MiniJson.Get(m, "slot") is double sd ? (int)sd : -1;
                    if (slot < 0 || slot > 11)
                        throw new Exception("bad slot");
                    // B1: the phone itself reads gate_mode on its own RPC and never signs a join into a gated arena
                    if (await ArenaIsGated())
                    {
                        RefusedGated = true;
                        throw new Exception("gated arena");
                    }

                    var bh = await ErRpc.LatestBlockhash(); // A1: own rollup RPC, never the relay's "er"
                    wire = _phone.JoinLobby(slot, _phone.Cosmetic, bh);
                }
                else if (kind == "create_session")
                {
                    var now0 = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
                    // S3: the phone decides, from the token PDA read on its OWN base RPC (never a relay flag)
                    var signer = await ChooseSessionSigner(now0);
                    // skeptic MD-04 #4 / S3: at most one create per 60 s and 5 per hour, persisted across restarts
                    var thr = _throttle.TryTake(now0);
                    if (thr != null)
                        throw new Exception(thr);

                    // skeptic #3: the blockhash comes from the phone's own base RPC (its config), never the relay: a
                    // relay-chosen blockhash would choose the cluster the wallet's signature is valid on
                    var bh = await BaseBlockhash();
                    var now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
                    var signTx = new PhoneTx(_phoneText);
                    signTx.SetKeys(_wallet.PublicKey, signer);
                    var tx = signTx.CreateSessionV2(signTx.TopUp, signTx.ValidUntil(now), signTx.TopUpLamports, bh);
                    wire = await _wallet.SignTransaction(tx, signer);
                    // red team A6: a new signer also proves itself to this connection's nonce (the relay switches only then)
                    var proof = signer != _session && _nonce != null
                        ? $",\"sessionSig\":\"{Base58.Encode(signer.Sign(HelloMessage(_nonce, _wallet.PublicKey, signer.PublicKey)))}\""
                        : "";
                    SendJson($"{{\"t\":\"signed\",\"id\":{id},\"tx\":\"{Convert.ToBase64String(wire)}\",\"session\":\"{signer.Address}\"{proof}}}");
                    Debug.Log($"[mobile-tx] signed {kind} ({wire.Length} B)");
                    return;
                }
                else
                {
                    throw new Exception("unknown sign kind " + kind);
                }

                SendJson($"{{\"t\":\"signed\",\"id\":{id},\"tx\":\"{Convert.ToBase64String(wire)}\"}}");
                Debug.Log($"[mobile-tx] signed {kind} ({wire.Length} B)");
            }
            catch (Exception e)
            {
                SendJson($"{{\"t\":\"signed\",\"id\":{id},\"err\":\"{ChainJson.Escape(e.Message)}\"}}");
                Debug.LogWarning($"[mobile-tx] refused to sign {kind}: {e.Message}");
            }
        }

        private string _phoneText;

        /// <summary>S3: which key signs a create_session. Current token valid → refuse (nothing to create). Token PDA
        /// exists but expired / unusable → the pending key (a create for the same PDA would fail "already in use"); no
        /// token → the current key. An RPC error refuses (fail closed): a wrong guess could strand a funded key.</summary>
        private async Task<Ed25519Key> ChooseSessionSigner(long nowSec)
        {
            await PromotePendingIfLanded(); // a pending key whose token already landed: no new create (no wasted prompt)
            var tokenPk = PhoneTx.SessionTokenPda(_phone.SessionProgram, _phone.TargetProgram, _session.PublicKey, _wallet.PublicKey);
            byte[] data;
            try { data = await BaseRpc.AccountData(tokenPk); }
            catch (Exception e) { throw new Exception("could not check the session on the chain: " + e.Message); }
            if (data == null)
                return _session;
            var t = SessionTokenV2.Decode(data);
            if (t != null && t.ValidFor(_session.PublicKey, _wallet.PublicKey, _phone.TargetProgram, nowSec, 300))
                throw new Exception("the current session is still valid");
            _pending ??= SessionKeyStore.LoadOrCreatePending() ?? throw new Exception(SessionKeyStore.LastError ?? "no pending key");
            Debug.Log("[mobile-tx] session rotation: new signer " + Short(_pending.PublicKey) + " (pending until its token is read on the chain)");
            return _pending;
        }

        /// <summary>S3: the relay says a create landed. Promote the pending key only once the phone's own RPC shows its token.</summary>
        private async Task OnSession(object m)
        {
            var who = MiniJson.Str(m, "session");
            if (_pending == null || who != _pending.Address)
                return; // the current key's token: nothing to promote
            await PromotePendingIfLanded();
        }

        private async Task PromotePendingIfLanded()
        {
            _pending ??= SessionKeyStore.HasPending ? SessionKeyStore.LoadOrCreatePending() : null;
            if (_pending == null)
                return;
            try
            {
                var pk = PhoneTx.SessionTokenPda(_phone.SessionProgram, _phone.TargetProgram, _pending.PublicKey, _wallet.PublicKey);
                var t = SessionTokenV2.Decode(await BaseRpc.AccountData(pk));
                if (t == null || !t.ValidFor(_pending.PublicKey, _wallet.PublicKey, _phone.TargetProgram, DateTimeOffset.UtcNow.ToUnixTimeSeconds(), 0))
                    return; // not landed (yet): keep both keys
                var err = SessionKeyStore.PromotePending();
                if (err != null)
                {
                    Error = "session key: " + err;
                    return;
                }

                _session = _pending;
                _pending = null;
                _phone.SetKeys(_wallet.PublicKey, _session);
                Debug.Log("[mobile-tx] session rotated, token read on the phone's RPC: " + Short(_session.PublicKey));
            }
            catch (Exception e)
            {
                Debug.LogWarning("[mobile-tx] rotation check: " + e.Message); // keep both keys; retried on the next start
            }
        }

        /// <summary>B1: gate_mode (Arena account, program-gated.md §2.1) read on the phone's own rollup RPC. A read error
        /// counts as gated (fail closed: no join is signed blind).</summary>
        private async Task<bool> ArenaIsGated()
        {
            var off = MiniJson.Get(MiniJson.Get(MiniJson.Get(MiniJson.Get(_phone.Config, "rollup"), "p2"), "arenaLayout"), "gateModeOffset") is double d ? (int)d : 1432;
            try
            {
                var a = await ErRpc.AccountData(_phone.Arena);
                return GateModeOf(a, off) != 0;
            }
            catch (Exception e)
            {
                Debug.LogWarning("[mobile-tx] arena gate read failed: " + e.Message);
                return true;
            }
        }

        /// <summary>Pure: 0 REALTIME / 1 GATED; an account without the gated tail is REALTIME; no account = GATED (refuse).</summary>
        public static int GateModeOf(byte[] arena, int offset) => arena == null ? 1 : arena.Length > offset ? arena[offset] : 0;

        /// <summary>getLatestBlockhash (confirmed) from the base RPC in the phone's config (skeptic MD-04 #3; S7-checked).</summary>
        private Task<byte[]> BaseBlockhash() => BaseRpc.LatestBlockhash();

        public int DrainWorlds(List<WorldMsg> into)
        {
            var n = 0;
            while (_worlds.TryDequeue(out var w))
            {
                w.RecvAt = Time.realtimeSinceStartupAsDouble - (NowS - w.RecvAt);
                if (!w.FromPoll)
                {
                    if (_lastSeq != 0 && w.Seq > _lastSeq + 1)
                        Gaps += w.Seq - _lastSeq - 1;
                    if (w.Seq > _lastSeq)
                        _lastSeq = w.Seq;
                }

                _lastWorldAt = NowS;
                NoteRelayWorld(w.Acc, w.Len);
                into.Add(w);
                n++;
            }

            return n;
        }

        /// <summary>wire-v0 WorldAcc frame (tools/p3/chain-relay.mjs viewToWorldAcc): tick u32 @12, len u16 @68, world @72.</summary>
        private void NoteRelayWorld(byte[] acc, int n)
        {
            if (acc == null || n < 72)
                return;
            var tick = BitConverter.ToUInt32(acc, 12);
            int len = BitConverter.ToUInt16(acc, 68);
            if (72 + len > n)
                return;
            var h = WorldHash(acc, 72, len);
            if (_relayHashes.TryGetValue(tick, out var seen))
            {
                if (seen != h)
                    FlagMismatch($"relay sent two different Worlds for tick {tick}"); // red team A4
            }
            else
            {
                _relayHashes[tick] = h;
                _relayTicks.Enqueue(tick);
                while (_relayTicks.Count > 256)
                    _relayHashes.Remove(_relayTicks.Dequeue());
            }

            if (tick > _relayNewest)
                _relayNewest = tick;
        }

        /// <summary>FNV-1a 64 of the rush-core World bytes (equality check only).</summary>
        public static ulong WorldHash(byte[] b, int at, int len)
        {
            var h = 14695981039346656037UL;
            for (var i = 0; i < len; i++)
                h = (h ^ b[at + i]) * 1099511628211UL;
            return h;
        }

        /// <summary>The World account (WorldAcc, IDL): tick u32 @128, len u32 @132, input_lead u8 @198, world @208.</summary>
        public static bool ParseWorldAccount(byte[] d, out uint tick, out int inputWindow, out ulong hash)
        {
            tick = 0; inputWindow = 8; hash = 0;
            if (d == null || d.Length < 208)
                return false;
            tick = BitConverter.ToUInt32(d, 128);
            var len = (int)BitConverter.ToUInt32(d, 132);
            if (len < 0 || 208 + len > d.Length)
                return false;
            var lead = d[198];
            inputWindow = lead == 0 ? 8 : Math.Max(8, Math.Min(13, (int)lead)); // sim.rs input_window(): clamp(8, 13)
            hash = WorldHash(d, 208, len);
            return true;
        }

        private async Task CrossCheck()
        {
            _crossBusy = true;
            try
            {
                var sentAt = NowS;
                var d = await ErRpc.AccountData(_phone.World);
                if (!ParseWorldAccount(d, out var tick, out var window, out var hash))
                    return;
                ChainInputWindow = window;
                _ownTick = tick; // N3: the phone's own read of the chain's tick (the relay cannot fake it)
                _ownTickSentAt = sentAt;
                CrossChecks++;
                RelayBehindTicks = (long)tick - _relayNewest;
                if (-RelayBehindTicks > MaxRelayAheadTicks)
                {
                    FlagMismatch($"relay World at tick {_relayNewest} is ahead of the chain's {tick}"); // A4
                    return;
                }
                if (!_relayHashes.TryGetValue(tick, out var relay))
                {
                    CrossUnseen++;
                    return;
                }

                if (relay == hash)
                {
                    CrossMatches++;
                    return;
                }

                FlagMismatch($"tick {tick}: relay {relay:x16} chain {hash:x16}");
            }
            catch (Exception e)
            {
                Debug.LogWarning("[mxcheck] chain read failed: " + e.Message);
            }
            finally
            {
                _crossBusy = false;
            }
        }

        private void FlagMismatch(string what)
        {
            CrossMismatches++;
            LastMismatch = what;
            Error = "The relay's view of the match differs from the chain. Results are shown from the chain only.";
            Debug.LogError("[mxcheck] MISMATCH " + what);
        }

        /// <summary>S6: the match result read on the phone's own RPC (never the relay): the Match account's champion slot
        /// (@294, IDL borsh) and status (@26). Null on any read error.</summary>
        public async Task<(int champion, int status)?> ChainMatchResult(byte[] matchPda)
        {
            try
            {
                var d = await ErRpc.AccountData(matchPda);
                if (d == null || d.Length < 295)
                    return null;
                return (d[294], d[26]);
            }
            catch (Exception)
            {
                return null;
            }
        }

        public int DrainConfirms(List<InputConfirm> into)
        {
            var n = 0;
            while (_confirms.TryDequeue(out var c))
            {
                into.Add(c);
                n++;
            }

            return n;
        }

        public void Dispose()
        {
            if (_disposed)
                return;
            _disposed = true;
            _cts?.Cancel();
            try { _ws?.Abort(); } catch { /* closing */ }
            _ws?.Dispose();
        }
    }
}
