using System.Collections.Generic;
using System.Text.RegularExpressions;

namespace FallRush.Mobile.Net
{
    /// <summary>
    /// A11 B1: program errors in words a player understands (the IDL names are for developers). Covers the errors a
    /// phone can meet when joining or playing, and every gated-mode error (6100–6113): a phone should never send a
    /// gated instruction, but a relay or an arena that changed mode can still surface one. EditMode-tested against the
    /// committed IDL (ChainConfigIdlTests).
    /// </summary>
    public static class ChainErrors
    {
        private static readonly Dictionary<int, string> Text = new Dictionary<int, string>
        {
            [6000] = "This app is not allowed to act for that seat.",
            [6005] = "That seat is not in this match.",
            [6020] = "Your move reached the arena too early or too late, so it was skipped.",
            [6023] = "Someone else just took that seat.",
            [6024] = "Your wallet is already playing in this arena.",
            [6025] = "The arena is not taking players right now. Try again when the next lobby opens.",
            [6026] = "The round result is not ready yet.",
            [6027] = "Your play session ended or was revoked. Tap Play to start a new one.",
            [6029] = "Not enough test chips.",
            [6030] = "Betting is closed for this round.",
            [6006] = "That Rushling is already out.",
            [6031] = "This market is full (64 bets). Try another one.",
            [6032] = "The smallest bet is 1 test chip.",
            [6034] = "That Chaos Drop does not exist.",
            [6035] = "Chaos Drops are only on sale during the Final's rush.",
            [6036] = "No more Chaos Drops this match (3 at most).",
            [6037] = "Wait a few seconds: another Chaos Drop just landed.",
            [6100] = "This arena is not running an AI-agent match.",
            [6101] = "The match moved on before your action arrived.",
            [6102] = "That seat is for an AI agent, not a player.",
            [6103] = "That seat is out of the match.",
            [6104] = "That decision was already made.",
            [6105] = "The decision window has closed.",
            [6106] = "There is no decision to reveal for this beat.",
            [6107] = "The revealed decision does not match the one committed.",
            [6108] = "Decisions are not being revealed yet.",
            [6109] = "That decision was already revealed.",
            [6110] = "The previous part of the match is still running.",
            [6111] = "The match is waiting for a decision.",
            [6112] = "The match is over.",
            [6113] = "This arena is running an AI-agent match. You can watch it, but not join.",
        };

        /// <summary>Every code this map knows (each must be declared in the IDL).</summary>
        public static IEnumerable<int> Known => Text.Keys;

        /// <summary>Plain-language text for a program error code, or null if unknown.</summary>
        public static string For(int code) => Text.TryGetValue(code, out var t) ? t : null;

        private static readonly Regex Custom = new Regex(@"""Custom""\s*:\s*(\d+)|custom program error: 0x([0-9a-fA-F]+)|\b(6\d{3})\b");

        public const string NoSolText = "Your device wallet has no devnet test SOL yet, and the relay could not add it. Try again later.";

        private static readonly Regex NoSol = new Regex(@"insufficient (lamports|funds)|no record of a prior credit", RegexOptions.IgnoreCase);

        /// <summary>A relay / RPC error string → player text: the first program error code found, else a generic line
        /// (never the raw JSON).</summary>
        public static string Explain(string raw)
        {
            if (string.IsNullOrEmpty(raw))
                return "Something went wrong talking to the arena.";
            // A11 G4: a new device wallet with no devnet SOL yet (System: insufficient lamports / no prior credit)
            if (NoSol.IsMatch(raw))
                return NoSolText;
            var m = Custom.Match(raw);
            if (m.Success)
            {
                var code = m.Groups[1].Success ? int.Parse(m.Groups[1].Value)
                    : m.Groups[2].Success ? System.Convert.ToInt32(m.Groups[2].Value, 16)
                    : int.Parse(m.Groups[3].Value);
                var t = For(code);
                if (t != null)
                    return t;
            }

            return "Something went wrong talking to the arena.";
        }
    }
}
