using System;
using System.Collections.Generic;

namespace FallRush.Arena
{
    /// <summary>What the chain ticker says, for styling. Commit / reveal progress is NOT a chain verification of the
    /// beat; only <see cref="Verified"/> is (views must style by this, never by the text).</summary>
    public enum TickerStatus : byte
    {
        None = 0,
        Committed,
        Revealed,
        PendingCheck,
        Verified,
        NotVerifiedSeparately,
        Corrected,
        Settled,
        Aborted,
    }

    public struct AgentTag
    {
        public int Slot;
        public bool Present;
        public string Name;
        /// <summary>BYTE / HOUSE / BOT (<see cref="ArenaWording"/>).</summary>
        public string Badge;
        public int ColorIndex;
        /// <summary>The resolved intent ("hunting Bolt"), null: not in the stream yet (hook: <see cref="OverlayState.SetIntentLabel"/>).</summary>
        public string IntentLabel;
        /// <summary>Show 🔒: this agent is deciding the open beat.</summary>
        public bool Deciding;
        public bool Alive;
        public bool Out;
        public bool Qualified;
    }

    public struct OddsBarEntry
    {
        public string SeatId;
        public string Name;
        public int Slot;
        public double Odds;
        /// <summary>Implied share (1/odds, normalised over the bar), 0..1.</summary>
        public double Share;
        public string Label;
    }

    public struct RadioBubble
    {
        public int Slot;
        public string Name;
        public string Text;
    }

    /// <summary>
    /// Everything the overlays show, as plain data and final strings (all wording from <see cref="ArenaWording"/>).
    /// Rebuilt by <see cref="Build"/> each update; follows the displayed frame (no spoilers from the buffered burst).
    /// </summary>
    public sealed class OverlayState
    {
        public double ChaosBannerSeconds = 6.0;
        public double RadioSeconds = 10.0;

        public readonly AgentTag[] Agents = new AgentTag[ArenaLimits.MaxPlayers];
        public string RoundCard;
        public string BeatCounter;
        public int DisplayedBeat = -1;
        /// <summary>The chain ticker line (top strip).</summary>
        public string ChainTicker;
        public TickerStatus ChainStatus;
        /// <summary>The deciding chip, null when no decision window is open.</summary>
        public string DecidingChip;
        public double DecidingSeconds;
        public OddsBarEntry[] OddsBar = Array.Empty<OddsBarEntry>();
        /// <summary>≤ 2 radio bubbles, newest last.</summary>
        public readonly List<RadioBubble> Radio = new List<RadioBubble>(2);
        /// <summary>Thought bubbles of the decision window (previous beat's thoughts), slot + text.</summary>
        public ArenaThought[] Thoughts = Array.Empty<ArenaThought>();
        public string ChaosBanner;
        public bool ShowEndCard;
        public string EndChampion;
        /// <summary>Settle / abort line of the end card.</summary>
        public string EndChain;
        public string FinePrint = ArenaWording.FinePrint;
        /// <summary>The shown frames are pending (not yet checked against the chain).</summary>
        public bool Unverified;

        private readonly string[] _intent = new string[ArenaLimits.MaxPlayers];
        private int _chipTenths = -1;
        private OddsEntry[] _oddsSrc;

        /// <summary>Hook: the resolved intent label of a seat (not in the stream today); null clears.</summary>
        public void SetIntentLabel(int slot, string label)
        {
            if (slot >= 0 && slot < _intent.Length)
                _intent[slot] = label;
        }

        public void ClearIntentLabels() => Array.Clear(_intent, 0, _intent.Length);

        public void Build(double nowMs, MatchState st, FrameBuffer buf, PlaybackClock clock)
        {
            var frame = FrameInterpolator.FrameAt(buf, clock.Position);
            var deciding = st.Deciding(nowMs);
            for (var s = 0; s < ArenaLimits.MaxPlayers; s++)
            {
                ref readonly var seat = ref st.Seats[s];
                Agents[s] = new AgentTag
                {
                    Slot = s,
                    Present = seat.Present,
                    Name = seat.Known ? seat.Seat.Name : null,
                    Badge = seat.Known ? ArenaWording.Badge(seat.Seat.Kind) : string.Empty,
                    ColorIndex = seat.Known ? seat.Seat.Color : s,
                    IntentLabel = _intent[s],
                    Deciding = deciding && seat.Alive && seat.IsAgent,
                    Alive = seat.Alive,
                    Out = seat.Out || seat.Eliminated,
                    Qualified = seat.Qualified,
                };
            }

            RoundCard = st.MapKey < 0 ? null : ArenaWording.RoundCard(st.Round, st.RoundName); // unknown map: no card, never a wrong one
            var beat = frame?.Beat ?? -1;
            if (beat != DisplayedBeat || BeatCounter == null)
            {
                DisplayedBeat = beat;
                BeatCounter = beat >= 0 ? ArenaWording.BeatCounter(beat) : null;
            }

            ChainTicker = Ticker(st, beat, out ChainStatus);
            Unverified = frame != null && frame.Pending;

            if (deciding)
            {
                DecidingSeconds = st.DecisionSecondsLeft(nowMs);
                var tenths = (int)Math.Round(DecidingSeconds * 10);
                if (tenths != _chipTenths || DecidingChip == null)
                {
                    _chipTenths = tenths;
                    DecidingChip = ArenaWording.Deciding(tenths / 10.0);
                }

                Thoughts = st.Thoughts;
            }
            else
            {
                DecidingChip = null;
                DecidingSeconds = 0;
                _chipTenths = -1;
                Thoughts = Array.Empty<ArenaThought>();
            }

            if (!ReferenceEquals(_oddsSrc, st.Odds))
            {
                _oddsSrc = st.Odds;
                OddsBar = BuildOdds(st);
            }

            Radio.Clear();
            for (var i = Math.Max(0, st.Radio.Count - 2); i < st.Radio.Count; i++)
            {
                var r = st.Radio[i];
                if (nowMs - r.RecvMs > RadioSeconds * 1000.0)
                    continue;
                var slot = r.Slot >= 0 ? r.Slot : st.SlotOfId(r.From);
                Radio.Add(new RadioBubble { Slot = slot, Name = st.SeatName(slot) ?? r.From, Text = r.Text });
            }

            ChaosBanner = st.Chaos != null && nowMs - st.ChaosMs <= ChaosBannerSeconds * 1000.0 ? ArenaWording.ChaosBanner(st.Chaos.Buyer, st.Chaos.Name) : null;

            ShowEndCard = st.ChampionAnnounced || st.Aborted;
            EndChampion = st.ChampionAnnounced && st.Champion >= 0 ? ArenaWording.Champion(st.SeatName(st.Champion)) : null;
            EndChain = st.Aborted ? ArenaWording.MatchAborted : st.Settled ? ArenaWording.Settled(st.SettleTx) : null;
        }

        /// <summary>The ticker: the abort / settle line once known; else the commit/reveal progress of a newer beat whose
        /// frames are not shown yet; else the shown beat's check status.</summary>
        public static string Ticker(MatchState st, int shownBeat, out TickerStatus status)
        {
            status = TickerStatus.None;
            if (st.Aborted)
            {
                status = TickerStatus.Aborted;
                return ArenaWording.MatchAborted;
            }

            if (st.Settled && st.ChampionAnnounced)
            {
                status = TickerStatus.Settled;
                return ArenaWording.Settled(st.SettleTx);
            }

            for (var b = st.ReceivingBeat + 1; b > shownBeat && b >= 0; b--)
            {
                if (!st.TryGetChain(b, out var c) || c.Commits == 0)
                    continue;
                if (c.Reveals > 0)
                {
                    status = TickerStatus.Revealed;
                    return ArenaWording.Revealed(b, c.Reveals);
                }

                status = TickerStatus.Committed;
                return ArenaWording.Committed(b, c.Commits);
            }

            if (shownBeat < 0)
                return null;
            var v = st.TryGetChain(shownBeat, out var sc) ? sc.Verify : BeatVerify.None;
            switch (v)
            {
                case BeatVerify.Corrected:
                    status = TickerStatus.Corrected;
                    return ArenaWording.CorrectedFromChain(shownBeat);
                case BeatVerify.Ok:
                    status = TickerStatus.Verified;
                    return ArenaWording.Verified(shownBeat, sc.AdvanceTx);
                case BeatVerify.Unverified:
                    status = TickerStatus.NotVerifiedSeparately;
                    return ArenaWording.NotVerifiedSeparately(shownBeat);
                default:
                    status = TickerStatus.PendingCheck;
                    return ArenaWording.PendingChainCheck(shownBeat);
            }
        }

        private static OddsBarEntry[] BuildOdds(MatchState st)
        {
            var src = st.Odds;
            if (src == null || src.Length == 0)
                return Array.Empty<OddsBarEntry>();
            var o = new OddsBarEntry[src.Length];
            var sum = 0.0;
            for (var i = 0; i < src.Length; i++)
                sum += src[i].Odds > 0 ? 1.0 / src[i].Odds : 0;
            for (var i = 0; i < src.Length; i++)
            {
                var slot = st.SlotOfId(src[i].SeatId);
                o[i] = new OddsBarEntry
                {
                    SeatId = src[i].SeatId, Slot = slot, Name = st.SeatName(slot) ?? src[i].SeatId, Odds = src[i].Odds,
                    Share = sum > 0 && src[i].Odds > 0 ? 1.0 / src[i].Odds / sum : 0, Label = ArenaWording.Odds(src[i].Odds),
                };
            }

            Array.Sort(o, (a, b) => a.Odds.CompareTo(b.Odds));
            return o;
        }
    }
}
