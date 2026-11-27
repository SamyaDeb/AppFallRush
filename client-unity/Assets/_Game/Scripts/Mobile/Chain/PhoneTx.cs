using System;
using System.Collections.Generic;
using System.Text;
using FallRush.Mobile.Wallet;

namespace FallRush.Mobile.Chain
{
    /// <summary>
    /// MD-04: every transaction the phone signs, built on the phone from its own chain config (never from bytes a relay
    /// sends). Mirrors packages/chain/src/rollup.ts: <c>refs()</c>, <c>buildErTx</c> (fee payer = the session key, optional
    /// compute-unit limit), <c>sendInputs</c> (toP2Batch), the join_lobby step of <c>p2Join</c> and <c>session('create')</c>
    /// (create_session_v2, fee payer = authority = the wallet). Byte-checked against the TS in Tests/PhoneTxTests.cs.
    /// </summary>
    public sealed class PhoneTx
    {
        public const string SystemProgram = "11111111111111111111111111111111";
        public const string ComputeBudgetProgram = "ComputeBudget111111111111111111111111111111";
        public const int MaxValiditySec = 60 * 60 * 24 * 7;
        private static readonly byte[] IxCreateSessionV2 = IxSpec.Hex("dfe96c0741c2eb26");
        private static readonly byte[] IxRevokeSessionV2 = IxSpec.Hex("d33b7dbc2b9b0866");

        public readonly object Config;
        public readonly byte[] Program, Arena, World, SessionProgram, TargetProgram;
        public readonly int ArenaId;
        public readonly long? ComputeUnitLimit;
        private readonly object _submitInput, _joinLobby;

        public byte[] Wallet { get; private set; }
        public Ed25519Key Session { get; private set; }
        public byte[] SessionToken { get; private set; }

        public PhoneTx(string configJson)
        {
            Config = MiniJson.Parse(configJson);
            var addresses = MiniJson.Get(Config, "addresses");
            var rollup = MiniJson.Get(Config, "rollup") ?? throw new ArgumentException("config has no rollup section");
            var p2 = MiniJson.Get(rollup, "p2") ?? throw new ArgumentException("config has no rollup.p2 section");
            Program = IxSpec.ToPubkey(MiniJson.Str(addresses, "program"));
            ArenaId = (int)(double)MiniJson.Get(p2, "arenaId");
            var a = MiniJson.Str(addresses, "arena");
            Arena = a != null ? IxSpec.ToPubkey(a) : Pda.Find(new List<byte[]> { Encoding.UTF8.GetBytes("arena"), new[] { (byte)ArenaId } }, Program).address;
            var w = MiniJson.Str(addresses, "world");
            World = w != null ? IxSpec.ToPubkey(w) : Pda.Find(new List<byte[]> { Encoding.UTF8.GetBytes("world"), Arena }, Program).address;
            var session = MiniJson.Get(Config, "session");
            SessionProgram = IxSpec.ToPubkey(MiniJson.Str(session, "programId"));
            TargetProgram = IxSpec.Pubkey(MiniJson.Str(session, "targetProgram"), BaseRefs());
            _submitInput = MiniJson.Get(rollup, "submitInput") ?? throw new ArgumentException("no rollup.submitInput");
            _joinLobby = MiniJson.Get(p2, "joinLobby") ?? throw new ArgumentException("no rollup.p2.joinLobby");
            if (MiniJson.Get(rollup, "computeUnitLimit") is double cu)
                ComputeUnitLimit = (long)cu;
        }

        public string ProgramB58 => Base58.Encode(Program);

        /// <summary>The wallet (authority) and the session signer this phone plays with.</summary>
        public void SetKeys(byte[] wallet, Ed25519Key session)
        {
            Wallet = wallet;
            Session = session;
            SessionToken = SessionTokenPda(SessionProgram, TargetProgram, session.PublicKey, wallet);
        }

        public static byte[] SessionTokenPda(byte[] sessionProgram, byte[] target, byte[] signer, byte[] authority) =>
            Pda.Find(new List<byte[]> { Encoding.UTF8.GetBytes("session_token_v2"), target, signer, authority }, sessionProgram).address;

        private Dictionary<string, object> BaseRefs()
        {
            var r = new Dictionary<string, object>
            {
                ["program"] = Program, ["arena"] = Arena, ["world"] = World, ["systemProgram"] = Base58.Decode(SystemProgram),
            };
            if (Wallet != null)
            {
                r["authority"] = Wallet;
                r["wallet"] = Wallet;
                r["burner"] = Wallet;
            }

            if (Session != null)
            {
                r["session"] = Session.PublicKey;
                r["player"] = Session.PublicKey;
                r["sessionToken"] = SessionToken;
            }

            return r;
        }

        private LegacyTx ErTx(Instruction ix, byte[] blockhash)
        {
            var tx = new LegacyTx { FeePayer = Session.PublicKey, RecentBlockhash = blockhash };
            if (ComputeUnitLimit is long units)
            {
                var d = new byte[5];
                d[0] = 2; // SetComputeUnitLimit
                for (var i = 0; i < 4; i++)
                    d[1 + i] = (byte)(units >> (8 * i));
                tx.Instructions.Add(new Instruction { ProgramId = Base58.Decode(ComputeBudgetProgram), Data = d });
            }

            tx.Instructions.Add(ix);
            return tx;
        }

        /// <summary>
        /// wire-v0 InputBatch (u8 slot, u32 first_tick, u8 count, count × {i8 mx, i8 my, u8 buttons, u16 yaw}) →
        /// submit_input(slot, start, [u8;12] = 3 × {mx, my, buttons, yaw >> 8}); fewer than 3 commands repeat the last.
        /// Returns the signed wire transaction.
        /// </summary>
        public byte[] SubmitInput(byte[] batch, int len, byte[] erBlockhash)
        {
            if (len < 6 + 5 || batch[5] == 0 || len < 6 + batch[5] * 5)
                throw new ArgumentException("bad input batch");
            var count = batch[5];
            var b12 = new byte[12];
            for (var k = 0; k < 3; k++)
            {
                var at = 6 + Math.Min(k, count - 1) * 5;
                b12[k * 4] = batch[at];
                b12[k * 4 + 1] = batch[at + 1];
                b12[k * 4 + 2] = batch[at + 2];
                b12[k * 4 + 3] = batch[at + 4]; // u16 LE yaw >> 8 = its high byte
            }

            var refs = BaseRefs();
            refs["slot"] = (long)batch[0];
            refs["start"] = (long)BitConverter.ToUInt32(batch, 1);
            refs["batch12"] = b12;
            return ErTx(IxSpec.Build(_submitInput, refs), erBlockhash).SignPartial(Session);
        }

        /// <summary>join_lobby(slot, cosmetic, wallet), signed by the session key (with its token).</summary>
        public byte[] JoinLobby(int slot, int cosmetic, byte[] erBlockhash)
        {
            var refs = BaseRefs();
            refs["slot"] = (long)slot;
            refs["cosmetic"] = (long)cosmetic;
            return ErTx(IxSpec.Build(_joinLobby, refs), erBlockhash).SignPartial(Session);
        }

        /// <summary>
        /// create_session_v2(top_up, valid_until, lamports) (session-keys 3.1.1 lib.rs:58-63, accounts lib.rs:271-297), fee
        /// payer = authority = the wallet. Returns the transaction signed by the session key only; the wallet adds its
        /// signature (MWA signTransactions, or the dev burner) at index 0.
        /// </summary>
        public LegacyTx CreateSessionV2(bool? topUp, long? validUntil, long? lamports, byte[] baseBlockhash)
        {
            var data = new List<byte>(IxCreateSessionV2);
            if (topUp == null) data.Add(0);
            else { data.Add(1); data.Add((byte)(topUp.Value ? 1 : 0)); }
            AddOpt64(data, validUntil);
            AddOpt64(data, lamports);
            var ix = new Instruction { ProgramId = SessionProgram, Data = data.ToArray() };
            ix.Accounts.Add(new AccountMeta(SessionToken, false, true));
            ix.Accounts.Add(new AccountMeta(Session.PublicKey, true, true));
            ix.Accounts.Add(new AccountMeta(Wallet, true, true));
            ix.Accounts.Add(new AccountMeta(Wallet, true, false));
            ix.Accounts.Add(new AccountMeta(TargetProgram, false, false));
            ix.Accounts.Add(new AccountMeta(Base58.Decode(SystemProgram), false, false));
            var tx = new LegacyTx { FeePayer = Wallet, RecentBlockhash = baseBlockhash };
            tx.Instructions.Add(ix);
            return tx;
        }

        /// <summary>revoke_session_v2 (lib.rs:377-401), fee payer = the wallet; the wallet signs.</summary>
        public LegacyTx RevokeSessionV2(byte[] baseBlockhash)
        {
            var ix = new Instruction { ProgramId = SessionProgram, Data = (byte[])IxRevokeSessionV2.Clone() };
            ix.Accounts.Add(new AccountMeta(SessionToken, false, true));
            ix.Accounts.Add(new AccountMeta(Wallet, false, true));
            ix.Accounts.Add(new AccountMeta(Wallet, true, false));
            ix.Accounts.Add(new AccountMeta(Base58.Decode(SystemProgram), false, false));
            var tx = new LegacyTx { FeePayer = Wallet, RecentBlockhash = baseBlockhash };
            tx.Instructions.Add(ix);
            return tx;
        }

        // ---------------------------------------------------------------- M3: crowd (markets.md v0.2 §4)

        private AccountMeta W(byte[] k) => new AccountMeta(k, false, true);
        private AccountMeta R(byte[] k) => new AccountMeta(k, false, false);

        /// <summary>The wallet's ChipBalance (<c>["chips", wallet]</c>).</summary>
        public byte[] Chips => PhoneEcon.Chips(Program, Wallet);

        /// <summary><c>place_bet</c> = econ(7, outcome, amount) on the ER, signed by the session key with its token
        /// (markets.md §4.1 / §4.3): [chips (w), market k (w), match, arena, world, token].</summary>
        public byte[] PlaceBet(int k, int outcome, long amount, byte[] matchAccount, byte[] erBlockhash)
        {
            return ErTx(PlaceBetIx(k, outcome, amount, matchAccount), erBlockhash).SignPartial(Session);
        }

        /// <summary>The place_bet instruction PlaceBet signs (EditMode compares it with Anchor's encoding).</summary>
        public Instruction PlaceBetIx(int k, int outcome, long amount, byte[] matchAccount) =>
            k < 0 || k >= PhoneEcon.Markets || outcome < 0 || outcome > 11 || amount < PhoneEcon.MinBet || matchAccount == null || matchAccount.Length != 32
                ? throw new ArgumentException("bad bet")
                : PhoneEcon.Econ(Program, Session.PublicKey, PhoneEcon.OpPlaceBet, (ulong)outcome, (ulong)amount,
                W(Chips), W(PhoneEcon.Market(Program, ArenaId, k)), R(matchAccount), R(Arena), R(World), R(SessionToken));

        /// <summary><c>buy_drop</c> = econ(9, kind, 0) on the ER (markets.md §4.2): [chips (w), drop queue (w), arena,
        /// world, token].</summary>
        public byte[] BuyDrop(int kind, byte[] erBlockhash)
        {
            return ErTx(BuyDropIx(kind), erBlockhash).SignPartial(Session);
        }

        public Instruction BuyDropIx(int kind) =>
            kind < 1 || kind > 4
                ? throw new ArgumentException("bad drop kind")
                : PhoneEcon.Econ(Program, Session.PublicKey, PhoneEcon.OpBuyDrop, (ulong)kind, 0,
                W(Chips), W(PhoneEcon.Drops(Program, Arena)), R(Arena), R(World), R(SessionToken));

        /// <summary><c>faucet</c> = econ(2, 0, 0) on the ER (1,000 devnet test RUSH per 24 h): [chips (w), token].</summary>
        public byte[] Faucet(byte[] erBlockhash)
        {
            return ErTx(FaucetIx(), erBlockhash).SignPartial(Session);
        }

        public Instruction FaucetIx() => PhoneEcon.Econ(Program, Session.PublicKey, PhoneEcon.OpFaucet, 0, 0, W(Chips), R(SessionToken));

        /// <summary>The wallet's one-time chip setup on Solana: <c>INIT_CHIPS</c> (econ op 1, signer = the wallet) then
        /// <c>delegate_sim(6, 0, 0)</c>, appended to <paramref name="tx"/> (the create_session_v2 transaction when a session
        /// is created too: one wallet approval for both).</summary>
        public void AddInitChips(LegacyTx tx, byte[] validator)
        {
            tx.Instructions.Add(PhoneEcon.Econ(Program, Wallet, PhoneEcon.OpInitChips, 0, 0, W(Chips), R(Base58.Decode(SystemProgram))));
            tx.Instructions.Add(PhoneEcon.DelegateChips(Program, Wallet, validator));
        }

        /// <summary>The rollup validator (delegation target) from the config.</summary>
        public byte[] Validator => IxSpec.ToPubkey(MiniJson.Str(MiniJson.Get(Config, "rollup"), "validator"));

        /// <summary>A11 S9: System transfer of <paramref name="lamports"/> from the session key to the wallet (sweeps the
        /// session top-up back after a revoke). Fee payer and signer = the session key.</summary>
        public byte[] SweepSessionToWallet(long lamports, byte[] baseBlockhash)
        {
            var d = new byte[12];
            d[0] = 2; // SystemInstruction::Transfer
            for (var i = 0; i < 8; i++)
                d[4 + i] = (byte)((ulong)lamports >> (8 * i));
            var ix = new Instruction { ProgramId = Base58.Decode(SystemProgram), Data = d };
            ix.Accounts.Add(new AccountMeta(Session.PublicKey, true, true));
            ix.Accounts.Add(new AccountMeta(Wallet, false, true));
            var tx = new LegacyTx { FeePayer = Session.PublicKey, RecentBlockhash = baseBlockhash };
            tx.Instructions.Add(ix);
            return tx.SignPartial(Session);
        }

        private static void AddOpt64(List<byte> o, long? v)
        {
            if (v == null) { o.Add(0); return; }
            o.Add(1);
            var u = unchecked((ulong)v.Value);
            for (var i = 0; i < 8; i++)
                o.Add((byte)(u >> (8 * i)));
        }

        /// <summary>The session validity rollup.ts uses: min(config validitySec, 7 days − 120 s).</summary>
        public long ValidUntil(long nowSec)
        {
            var v = MiniJson.Get(MiniJson.Get(Config, "session"), "validitySec") is double d ? (long)d : 3600;
            return nowSec + Math.Min(v, MaxValiditySec - 120);
        }

        /// <summary>rollup.p2.cosmetic (join_lobby's cosmetic byte), 0 when absent.</summary>
        public int Cosmetic => MiniJson.Get(MiniJson.Get(MiniJson.Get(Config, "rollup"), "p2"), "cosmetic") is double d ? (int)d : 0;

        /// <summary>The base-layer RPC the phone asks for its own create_session blockhash (skeptic MD-04 #3: a relay-supplied
        /// blockhash would choose the cluster the wallet signs for).</summary>
        public string BaseHttp => MiniJson.Str(MiniJson.Get(Config, "rollup"), "baseHttp");

        public bool TopUp => !(MiniJson.Get(MiniJson.Get(Config, "session"), "topUp") is bool b) || b;

        public long? TopUpLamports => MiniJson.Get(MiniJson.Get(Config, "session"), "topUpLamports") is double d ? (long)d : (long?)null;
    }
}
