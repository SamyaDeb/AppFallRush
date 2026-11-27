using System;
using System.Threading.Tasks;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Wallet;
using UnityEngine;

namespace FallRush.Mobile.Net
{
    /// <summary>
    /// M3 Bet + Chaos on the phone (arena-cp <c>docs/arena/interfaces/markets.md</c> v0.2): the phone builds and signs
    /// every crowd transaction itself and sends it to its own RPCs (never through the relay).
    /// <list type="bullet">
    /// <item><b>Setup, one wallet approval:</b> when the phone has no session token yet, <c>create_session_v2</c>,
    /// <c>INIT_CHIPS</c> and <c>delegate_sim(6,0,0)</c> go in ONE Solana transaction the wallet approves once (MWA; the
    /// local stack's dev wallet in development builds). A token that exists but has expired is renewed by the play flow
    /// (its rotation rules, S3), not here.</item>
    /// <item><b>Then the session key alone</b> signs faucet / place_bet / buy_drop on the rollup, with its token as the
    /// last account (markets.md §4.3). The token has no spending cap (§4.3): its lifetime is the play session's.</item>
    /// </list>
    /// Devnet test chips only (RUSH): no real-money value.
    /// </summary>
    public sealed class PhoneCrowd
    {
        public PhoneTx Tx { get; private set; }
        public PhoneRpc Er { get; private set; }
        public PhoneRpc Base { get; private set; }
        private IWalletSigner _wallet;
        private Ed25519Key _session;
        public string Target { get; private set; }

        /// <summary>World offsets (IDL-derived, ChainConfigIdlTests): round u8 @139, round_phase u8 @199 (3 = RUSH).</summary>
        public const int WorldRoundOffset = 139, WorldRoundPhaseOffset = 199, RushPhase = 3;
        /// <summary>Arena.match_account @40 (8 + Arena.match_account).</summary>
        public const int ArenaMatchOffset = 40;

        public static async Task<(PhoneCrowd crowd, string error)> Open()
        {
            var target = MobileProfile.DefaultTarget();
            var text = MobileChainConfig.Load(target, out var err);
            if (text == null)
                return (null, err ?? "no chain config in this build");
            var c = new PhoneCrowd { Target = target };
            try
            {
                c.Tx = new PhoneTx(text);
                var rollup = MiniJson.Get(c.Tx.Config, "rollup");
                c.Base = new PhoneRpc(c.Tx.BaseHttp, "confirmed");
                c.Er = new PhoneRpc(MiniJson.Str(rollup, "erHttp"), MiniJson.Str(rollup, "commitment") ?? "processed");
            }
            catch (Exception e)
            {
                return (null, "phone chain config: " + e.Message);
            }

            c._session = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.Session);
            if (c._session == null)
                return (null, SessionKeyStore.LastError);
            if (target == "local" && MobileDebug.IsDevelopment)
            {
                var dev = SessionKeyStore.LoadOrCreate(SessionKeyStore.Role.DevWallet);
                if (dev == null)
                    return (null, SessionKeyStore.LastError);
                c._wallet = new DevWalletSigner(dev);
            }
            else
            {
                var mwa = new MwaWalletSigner();
                var e = await mwa.Connect();
                if (e != null)
                    return (null, "wallet: " + e);
                c._wallet = mwa;
            }

            c.Tx.SetKeys(c._wallet.PublicKey, c._session);
            return (c, null);
        }

        private static long Now => DateTimeOffset.UtcNow.ToUnixTimeSeconds();

        /// <summary>red team M3 #13: a session this sheet creates lasts 30 minutes (the token has no spending cap,
        /// markets.md §4.3); the play flow's own sessions keep their config lifetime.</summary>
        public const long CrowdSessionSec = 30 * 60;

        /// <summary>Returned by the send calls when the transaction was sent but not confirmed in time: it may still land,
        /// so the sheet must not offer a second try at once (red team M3 #14).</summary>
        public const string Pending = "PENDING";

        /// <summary>Makes sure the session token and the ChipBalance exist (one wallet approval when either is missing);
        /// returns null when ready, else a plain-language reason. Never throws.</summary>
        public async Task<string> EnsureReady()
        {
            try { return await EnsureReadyInner(); }
            catch (Exception e) { return "setup: " + ChainErrors.Explain(e.Message); }
        }

        private async Task<string> EnsureReadyInner()
        {
            var tokenData = await Base.AccountData(Tx.SessionToken);
            var token = tokenData == null ? null : SessionTokenV2.Decode(tokenData);
            var needSession = token == null;
            if (token != null && !token.ValidFor(_session.PublicKey, Tx.Wallet, Tx.TargetProgram, Now, 60))
                return "Your play session has ended. Start a Quick Play once to renew it, then bet.";
            var chipsEr = await Er.AccountData(Tx.Chips);
            var chipsBase = chipsEr == null ? await Base.AccountData(Tx.Chips) : null;
            var needChips = chipsEr == null;
            if (!needSession && !needChips)
                return null;

            if (needSession)
            {
                var throttle = new CreateThrottle(System.IO.Path.Combine(Application.persistentDataPath, "session-creates.txt"));
                var why = throttle.TryTake(Now);
                if (why != null)
                    return why;
            }

            var bh = await Base.LatestBlockhash();
            LegacyTx tx;
            if (needSession)
                tx = Tx.CreateSessionV2(Tx.TopUp, Math.Min(Tx.ValidUntil(Now), Now + CrowdSessionSec), Tx.TopUpLamports, bh);
            else
                tx = new LegacyTx { FeePayer = Tx.Wallet, RecentBlockhash = bh };
            if (needChips && chipsBase == null)
                Tx.AddInitChips(tx, Tx.Validator);
            else if (needChips)
                tx.Instructions.Add(PhoneEcon.DelegateChips(Tx.Program, Tx.Wallet, Tx.Validator)); // created, not delegated yet
            Debug.Log($"[mcrowd] setup: {(needSession ? "session + " : "")}{(needChips ? "chips" : "")} (one wallet approval)");
            byte[] wire;
            try { wire = await _wallet.SignTransaction(tx, _session); }
            catch (Exception e) { return "wallet: " + e.Message; }
            var sig = await Base.SendTransaction(wire);
            var st = await Base.Confirm(sig, 40);
            if (st != "")
                return "setup failed: " + ChainErrors.Explain(st);
            for (var i = 0; i < 40 && await Er.AccountData(Tx.Chips) == null; i++)
                await Task.Delay(500); // the delegated ChipBalance appears on the rollup
            return await Er.AccountData(Tx.Chips) == null ? "your chip account has not reached the rollup yet; try again" : null;
        }

        public async Task<long?> Balance() => PhoneEcon.ChipBalance(await Er.AccountData(Tx.Chips));

        public async Task<PhoneEcon.MarketView?> Market(int k) => PhoneEcon.ReadMarket(await Er.AccountData(PhoneEcon.Market(Tx.Program, Tx.ArenaId, k)));

        public async Task<PhoneEcon.DropsView?> Drops() => PhoneEcon.ReadDrops(await Er.AccountData(PhoneEcon.Drops(Tx.Program, Tx.Arena)));

        /// <summary>The arena's current Match (Arena.match_account).</summary>
        public async Task<byte[]> MatchAccount()
        {
            var a = await Er.AccountData(Tx.Arena);
            if (a == null || a.Length < ArenaMatchOffset + 32)
                return null;
            var m = new byte[32];
            Buffer.BlockCopy(a, ArenaMatchOffset, m, 0, 32);
            return m;
        }

        /// <summary>(round, round_phase, tick) of the World, or (−1, −1, 0). World tick u32 @128.</summary>
        public async Task<(int round, int phase, uint tick)> RoundPhase()
        {
            var w = await Er.AccountData(Tx.World);
            return w == null || w.Length <= WorldRoundPhaseOffset ? (-1, -1, 0u) : (w[WorldRoundOffset], w[WorldRoundPhaseOffset], BitConverter.ToUInt32(w, 128));
        }

        /// <summary>red team M3 #12: the program's drop sale rule as far as the phone can read it (markets.md §4.2): the
        /// Final's RUSH, the DropQueue on this match, fewer than 3 this match, ≥ 150 ticks since the last one. (Sweeper
        /// Rush is also refused before 20 s into the rush: the program says so if tried.)</summary>
        public static string DropRefusal(int round, int phase, uint tick, PhoneEcon.DropsView? d, byte[] match)
        {
            if (!DropsOnSale(round, phase))
                return "Chaos Drops are only on sale during the Final's rush.";
            if (d == null || match == null || !Same(d.Value.MatchAccount, match))
                return "Chaos Drops are not open for this match.";
            if (d.Value.Count >= 3)
                return "No more Chaos Drops this match (3 at most).";
            if (d.Value.Count > 0 && tick < d.Value.LastTick + 150)
                return "Wait a few seconds: another Chaos Drop just landed.";
            return null;
        }

        /// <summary>red team M3 #10: a Market counts as open only while it points at the arena's current match.</summary>
        public static bool MarketOpenFor(PhoneEcon.MarketView? m, byte[] match) =>
            m != null && match != null && m.Value.Open && Same(m.Value.MatchAccount, match);

        public static bool Same(byte[] a, byte[] b)
        {
            if (a == null || b == null || a.Length != b.Length)
                return false;
            for (var i = 0; i < a.Length; i++)
                if (a[i] != b[i])
                    return false;
            return true;
        }

        /// <summary>Drops are on sale in the Final's RUSH only (markets.md §4.2).</summary>
        public static bool DropsOnSale(int round, int phase) => round == 4 && phase == RushPhase;

        public Task<string> Faucet() => Send(bh => Tx.Faucet(bh), "faucet");

        /// <summary>Bets on <paramref name="match"/> (the match the sheet showed); refuses if the arena moved on.</summary>
        public async Task<string> PlaceBet(int k, int outcome, long amount, byte[] match)
        {
            try
            {
                var m = await MatchAccount();
                if (m == null || !Same(m, match))
                    return "The match changed. Check the odds again before you bet.";
            }
            catch (Exception e)
            {
                return ChainErrors.Explain(e.Message);
            }
            return await Send(bh => Tx.PlaceBet(k, outcome, amount, match, bh), $"bet m{k} slot {outcome} {amount / PhoneEcon.OneRush} RUSH");
        }

        public Task<string> BuyDrop(int kind) => Send(bh => Tx.BuyDrop(kind, bh), "drop " + PhoneEcon.DropNames[Math.Max(0, Math.Min(4, kind))]);

        /// <summary>Signs with the phone's own fresh ER blockhash, sends to its own rollup RPC, waits; null = landed.</summary>
        private async Task<string> Send(Func<byte[], byte[]> build, string what)
        {
            try
            {
                var bh = await Er.LatestBlockhash();
                var sig = await Er.SendTransaction(build(bh));
                var st = await Er.Confirm(sig, 15);
                Debug.Log($"[mcrowd] {what}: {(st == "" ? "landed" : st)}");
                return st == "" ? null : st == "timeout" ? Pending : ChainErrors.Explain(st);
            }
            catch (Exception e)
            {
                Debug.LogWarning($"[mcrowd] {what}: {e.Message}");
                return ChainErrors.Explain(e.Message);
            }
        }
    }
}
