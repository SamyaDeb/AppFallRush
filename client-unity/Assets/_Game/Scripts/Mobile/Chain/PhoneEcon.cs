using System;
using System.Collections.Generic;
using System.Text;
using FallRush.Mobile.Wallet;

namespace FallRush.Mobile.Chain
{
    /// <summary>
    /// M3 Bet + Chaos: the Arena program's crowd instructions as the phone signs them (arena-cp
    /// <c>docs/arena/interfaces/markets.md</c> DRAFT v0.2, from <c>econ.rs</c>): one Anchor instruction
    /// <c>econ(op: u8, a: u64, b: u64)</c> with a single declared account (<c>signer</c>) and the rest as remaining accounts,
    /// plus <c>delegate_sim(6, 0, 0)</c> for the wallet's ChipBalance. Byte-checked against Anchor's own encoding of the
    /// committed IDL (<c>tools/mobile-relay/fixtures/econ_v1.json</c>, <c>make-econ-fixture.mjs</c>).
    /// Devnet test chips only (RUSH, 6 decimals): no real-money value.
    /// </summary>
    public static class PhoneEcon
    {
        public const byte OpInitChips = 1, OpFaucet = 2, OpPlaceBet = 7, OpBuyDrop = 9;
        public const long OneRush = 1_000_000;
        /// <summary>markets.md §2: a bet is at least 1 RUSH (BetTooSmall 6032).</summary>
        public const long MinBet = OneRush;
        public const int Markets = 5;
        public const string DelegationProgram = "DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh";
        public static readonly byte[] IxEcon = IxSpec.Hex("f5f15668f07d243a");
        public static readonly byte[] IxDelegateSim = IxSpec.Hex("f1b8a5b07b37e751");

        /// <summary>Chaos Drop kinds 1..4 (rush_core::drops): name and price in RUSH (markets.md §4.2).</summary>
        public static readonly string[] DropNames = { "", "Lid Frenzy", "Bumper Rain", "Wind Gust", "Sweeper Rush" };
        public static readonly int[] DropPriceRush = { 0, 50, 40, 30, 40 };

        /// <summary>Market k: 0 Champion, 1 FinalWinner, 2..4 Qualify(round k − 1).</summary>
        public static string MarketName(int k) => k == 0 ? "Champion" : k == 1 ? "Final winner" : $"Makes round {k}";

        private static byte[] Utf8(string s) => Encoding.UTF8.GetBytes(s);

        public static byte[] Chips(byte[] program, byte[] wallet) => Pda.Find(new List<byte[]> { Utf8("chips"), wallet }, program).address;
        public static byte[] Market(byte[] program, int arenaId, int k) => Pda.Find(new List<byte[]> { Utf8("market"), new[] { (byte)arenaId }, new[] { (byte)k } }, program).address;
        public static byte[] Drops(byte[] program, byte[] arena) => Pda.Find(new List<byte[]> { Utf8("drops"), arena }, program).address;

        /// <summary><c>econ(op, a, b)</c>: data = discriminator ‖ op u8 ‖ a u64 LE ‖ b u64 LE; accounts = signer (w, s) ‖ remaining.</summary>
        public static Instruction Econ(byte[] program, byte[] signer, byte op, ulong a, ulong b, params AccountMeta[] remaining)
        {
            var d = new byte[8 + 1 + 8 + 8];
            Buffer.BlockCopy(IxEcon, 0, d, 0, 8);
            d[8] = op;
            for (var i = 0; i < 8; i++)
            {
                d[9 + i] = (byte)(a >> (8 * i));
                d[17 + i] = (byte)(b >> (8 * i));
            }

            var ix = new Instruction { ProgramId = program, Data = d };
            ix.Accounts.Add(new AccountMeta(signer, true, true));
            foreach (var m in remaining)
                ix.Accounts.Add(m);
            return ix;
        }

        /// <summary><c>delegate_sim(kind = 6, id = 0, slot = 0)</c> of the wallet's ChipBalance (IDL accounts: authority,
        /// config, buffer, delegation record, delegation metadata, pda, owner program, delegation program, system) + the
        /// validator as the remaining account.</summary>
        public static Instruction DelegateChips(byte[] program, byte[] wallet, byte[] validator)
        {
            var chips = Chips(program, wallet);
            var deleg = Base58.Decode(DelegationProgram);
            var d = new byte[8 + 3];
            Buffer.BlockCopy(IxDelegateSim, 0, d, 0, 8);
            d[8] = 6;
            var ix = new Instruction { ProgramId = program, Data = d };
            ix.Accounts.Add(new AccountMeta(wallet, true, true));
            ix.Accounts.Add(new AccountMeta(Pda.Find(new List<byte[]> { Utf8("config") }, program).address, false, false));
            ix.Accounts.Add(new AccountMeta(Pda.Find(new List<byte[]> { Utf8("buffer"), chips }, program).address, false, true));
            ix.Accounts.Add(new AccountMeta(Pda.Find(new List<byte[]> { Utf8("delegation"), chips }, deleg).address, false, true));
            ix.Accounts.Add(new AccountMeta(Pda.Find(new List<byte[]> { Utf8("delegation-metadata"), chips }, deleg).address, false, true));
            ix.Accounts.Add(new AccountMeta(chips, false, true));
            ix.Accounts.Add(new AccountMeta(program, false, false));
            ix.Accounts.Add(new AccountMeta(deleg, false, false));
            ix.Accounts.Add(new AccountMeta(Base58.Decode(PhoneTx.SystemProgram), false, false));
            ix.Accounts.Add(new AccountMeta(validator, false, false));
            return ix;
        }

        // ---------------------------------------------------------------- account readers (markets.md §3)

        public struct MarketView
        {
            public byte[] MatchAccount;
            public ulong Pool;
            public ulong[] Stake;
            public int Kind, Round, Status, Label, Bets;
            public bool Refund;
            public bool Open => Status == 1;
        }

        /// <summary>Market (3,288 B): match @8, pool u64 @72, stake [u64;12] @104, kind @203, round @204, status @205,
        /// label @206, n_bets @207, refund @209. Null when too short.</summary>
        public static MarketView? ReadMarket(byte[] d)
        {
            if (d == null || d.Length < 216)
                return null;
            var v = new MarketView { MatchAccount = Slice(d, 8, 32), Pool = U64(d, 72), Stake = new ulong[12] };
            for (var i = 0; i < 12; i++)
                v.Stake[i] = U64(d, 104 + 8 * i);
            v.Kind = d[203];
            v.Round = d[204];
            v.Status = d[205];
            v.Label = d[206];
            v.Bets = d[207];
            v.Refund = d[209] != 0;
            return v;
        }

        /// <summary>Pari-mutuel payout per RUSH staked on <paramref name="outcome"/> if it wins (pool / stake), 0 when
        /// nobody backed it yet (markets.md §6; Qualify is only an estimate before the round ends).</summary>
        public static double Payout(MarketView m, int outcome) =>
            outcome < 0 || outcome >= 12 || m.Stake[outcome] == 0 ? 0 : (double)m.Pool / m.Stake[outcome];

        /// <summary>ChipBalance (104 B): balance u64 @40.</summary>
        public static long? ChipBalance(byte[] d) => d == null || d.Length < 48 ? (long?)null : (long)U64(d, 40);

        public struct DropsView
        {
            public byte[] MatchAccount;
            public int Count;
            public uint LastTick;
            public int[] Kinds;
        }

        /// <summary>DropQueue (416 B): match @40, last_tick u32 @88, count u8 @92, buys [DropBuy;8] × 40 B @96 (kind @+36).</summary>
        public static DropsView? ReadDrops(byte[] d)
        {
            if (d == null || d.Length < 96)
                return null;
            var v = new DropsView { MatchAccount = Slice(d, 40, 32), LastTick = BitConverter.ToUInt32(d, 88), Count = d[92] };
            var n = Math.Min(v.Count, 8);
            v.Kinds = new int[n];
            for (var i = 0; i < n && 96 + 40 * i + 36 < d.Length; i++)
                v.Kinds[i] = d[96 + 40 * i + 36];
            return v;
        }

        private static byte[] Slice(byte[] d, int o, int n)
        {
            var r = new byte[n];
            Buffer.BlockCopy(d, o, r, 0, n);
            return r;
        }

        private static ulong U64(byte[] d, int o) => BitConverter.ToUInt64(d, o);
    }
}
