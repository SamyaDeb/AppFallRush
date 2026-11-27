using System;
using System.Globalization;

namespace FallRush.Arena
{
    /// <summary>
    /// Every string the spectator overlays show, in one place (the exact wording is a product decision: claims about
    /// the chain must stay accurate). A test scans this file's strings for banned phrases.
    /// </summary>
    public static class ArenaWording
    {
        public const string FinePrint = "Agents choose a strategy each beat; the 3D view replays what the server and the chain decided.";
        public const string MatchAborted = "Match aborted on chain";
        public const string LockGlyph = "🔒";

        public const string BadgeByte = "BYTE";
        public const string BadgeHouse = "HOUSE";
        public const string BadgeBot = "BOT";

        private static readonly CultureInfo Inv = CultureInfo.InvariantCulture;

        /// <summary>Real tx: first 4 chars + "…"; a mock id (contains ':', e.g. <c>mock:advance:39</c>): first 10 + "…".
        /// Ids that are not longer than the kept prefix are shown whole.</summary>
        /// <summary>The cluster real signatures are on (page <c>?chain=local|devnet</c> / arena-config.js); empty = "on Solana".
        /// A local test validator or devnet run must never read as mainnet.</summary>
        public static string Cluster = "";

        public static string OnChain => Cluster == "local" ? "on a local Solana test validator" : Cluster == "devnet" ? "on Solana devnet" : "on Solana";

        public static string ShortTx(string tx)
        {
            if (string.IsNullOrEmpty(tx))
                return string.Empty;
            var keep = tx.IndexOf(':') >= 0 ? 10 : 4;
            return tx.Length <= keep ? tx : tx.Substring(0, keep) + "…";
        }

        /// <summary>True for the mock chain's ids (<c>mock:&lt;kind&gt;:&lt;n&gt;</c>): a mock run never says "on Solana".</summary>
        public static bool IsMockTx(string tx) => tx != null && tx.StartsWith("mock:", StringComparison.Ordinal);

        /// <summary>Verified: a real tx → "✓ on Solana · tx"; a mock tx → "✓ on the mock chain (test) · tx"; no advance tx
        /// seen → "✓ checked".</summary>
        public static string Verified(int beat, string advanceTx)
        {
            if (string.IsNullOrEmpty(advanceTx))
                return "Beat " + beat + " ✓ checked";
            return IsMockTx(advanceTx)
                ? "Beat " + beat + " ✓ on the mock chain (test) · " + ShortTx(advanceTx)
                : "Beat " + beat + " ✓ " + OnChain + " · " + ShortTx(advanceTx);
        }
        public static string PendingChainCheck(int beat) => "Beat " + beat + " · pending chain check";
        /// <summary>verify <c>unverified</c>: the gateway's resync path means the beat may never get its own verify.</summary>
        public static string NotVerifiedSeparately(int beat) => "Beat " + beat + " · not verified separately";
        public static string CorrectedFromChain(int beat) => "Beat " + beat + " · corrected from chain";
        public static string Committed(int beat, int n) => "Beat " + beat + " · " + n + " intents committed";
        public static string Revealed(int beat, int n) => "Beat " + beat + " · " + n + " revealed ✓";
        public static string Settled(string settleTx)
        {
            if (string.IsNullOrEmpty(settleTx))
                return "Match settled";
            return IsMockTx(settleTx) ? "Match settled on the mock chain (test) · " + ShortTx(settleTx) : "Match settled " + OnChain + " · " + ShortTx(settleTx);
        }

        /// <summary><c>🔒 intents committed before the beat · deciding {s} s</c>, one decimal.</summary>
        public static string Deciding(double seconds) =>
            LockGlyph + " intents committed before the beat · deciding " + Math.Max(0, seconds).ToString("0.0", Inv) + " s";

        public static string RoundCard(int round, string roundName) =>
            round <= 0 ? (string.IsNullOrEmpty(roundName) ? "Lobby" : roundName) : "Round " + round + " · " + roundName;

        public static string BeatCounter(int beat) => "Beat " + beat;

        public static string Badge(SeatKind k) => k switch { SeatKind.Byte => BadgeByte, SeatKind.House => BadgeHouse, SeatKind.Bot => BadgeBot, _ => string.Empty };

        /// <summary>Chaos banner (doc 08 §6): "&lt;buyer&gt; dropped Lid Frenzy!".</summary>
        public static string ChaosBanner(string buyer, string drop) =>
            (string.IsNullOrEmpty(buyer) ? "Someone" : buyer) + " dropped " + (string.IsNullOrEmpty(drop) ? "chaos" : drop) + "!";

        public static string Champion(string name) => (string.IsNullOrEmpty(name) ? "?" : name) + " is the champion";

        public static string Odds(double odds) => odds.ToString("0.0", Inv) + "×";

        /// <summary>All fixed and sample-formatted strings, for the banned-phrase test.</summary>
        public static string[] AllSamples() => new[]
        {
            FinePrint, MatchAborted, LockGlyph, BadgeByte, BadgeHouse, BadgeBot,
            Verified(9, "5KxAbc"), Verified(9, "mock:advance:39"), Verified(9, null), PendingChainCheck(9), NotVerifiedSeparately(9), CorrectedFromChain(9), Committed(9, 3), Revealed(9, 3),
            Settled("5KxAbc"), Settled("mock:settle:1"), Settled(null), Deciding(4.25), RoundCard(4, "Lid Flip (Final)"), RoundCard(0, "Lobby"), BeatCounter(9),
            ChaosBanner("Bolt", "Lid Frenzy"), Champion("Byte"), Odds(2.4),
        };
    }
}
