using System;
using System.Collections.Generic;

namespace FallRush.Arena
{
    public enum BeatVerify : byte
    {
        None = 0,
        Ok,
        /// <summary>The chain had moved past the gate (<c>unverified</c>): not verified separately.</summary>
        Unverified,
        /// <summary>A reload: the chain disagreed and won.</summary>
        Corrected,
    }

    /// <summary>Chain progress of one beat (for the ticker).</summary>
    public sealed class BeatChain
    {
        public int Beat;
        public int Commits;
        public int Reveals;
        public string AdvanceTx;
        public BeatVerify Verify;
        /// <summary>Any of its frames came from the gateway's own intents (advance not landed in 3 s).</summary>
        public bool Pending;
        public int Frames;
        /// <summary>A <c>reload</c> with <c>resync</c> (not a P0).</summary>
        public bool Resync;
    }

    public struct SeatState
    {
        public bool Known;
        public ArenaSeat Seat;
        /// <summary>In the displayed frame.</summary>
        public bool Present;
        public byte Motor;
        public byte State;
        /// <summary>Alive in the match: not OUT / ELIMINATED (from the displayed frame; the snapshot before any frame).</summary>
        public bool Alive;
        public bool Out;
        public bool Qualified;
        public bool Eliminated;
        public bool Done;
        public bool IsAgent => Known ? Seat.Kind != SeatKind.Bot : (State & StateFlags.Agent) != 0;
        /// <summary>From the seat kind; the motor BOT bit is display-only and set on house agents too, so it is used only
        /// when the seat is unknown and the state has no AGENT bit.</summary>
        public bool IsBot => Known ? Seat.Kind == SeatKind.Bot : (Motor & MotorFlags.Bot) != 0 && (State & StateFlags.Agent) == 0;
    }

    /// <summary>A highlight candidate, numbered like the gateway's (<c>h{n}</c>, arena.rs: one per eliminate / fall /
    /// qualify / star event of a non-BOT seat, in stream order).</summary>
    public sealed class Highlight
    {
        public string Id;
        public EventKind Kind;
        public int Slot;
        public double Drama;
        public int Beat;
        public EventMessage Event;
        public bool Replayed;
        /// <summary>A reload removed its event (the chain said it did not happen): never replayed.</summary>
        public bool Void;
    }

    /// <summary>
    /// What the stream says about the match, for the director and overlays. Two clocks: messages update it as they arrive
    /// (chain status, decision window, caster, odds, highlights), while per-seat state, the round card and the champion
    /// follow the <b>displayed</b> frame (<see cref="UpdateDisplay"/>) so the overlays never spoil the buffered burst.
    /// </summary>
    public sealed class MatchState
    {
        public const int KeepBeats = 24;
        public const int KeepEvents = 256;

        public string World;
        public string Match;
        public string Format;
        public string RoundsFormat;
        public int SnapshotBeat = -1;
        public byte[] WorldBytes;

        // displayed round
        public int Round;
        public string RoundName;
        public ArenaMode Mode;
        public int MapKey = -1;
        /// <summary>Seq of the displayed round's <c>round_start</c> frame (−1 unknown).</summary>
        public long RoundStartSeq = -1;
        /// <summary>Seq from which the displayed map applies (its round_start, or the first frame after a connect).</summary>
        public long MapSinceSeq = -1;

        public readonly SeatState[] Seats = new SeatState[ArenaLimits.MaxPlayers];
        public readonly List<EventMessage> Timeline = new List<EventMessage>(KeepEvents);
        private readonly Dictionary<int, BeatChain> _chain = new Dictionary<int, BeatChain>();
        public readonly List<Highlight> Highlights = new List<Highlight>();
        private int _hlSeq;
        /// <summary>True when the stream was received from beat 0, so local highlight ids match the gateway's.</summary>
        public bool HighlightIdsReliable { get; private set; }
        private bool _sawFrame;

        // decision window
        public int DecidingBeat = -1;
        public double DeadlineMs;
        public ArenaThought[] Thoughts = Array.Empty<ArenaThought>();
        public int NewestFrameBeat = -1;
        private int _rxBeat;

        // caster
        public int CasterFocus = -1;
        public double CasterFocusMs;
        public string CalledHighlight;
        public double CalledHighlightMs;

        public OddsEntry[] Odds = Array.Empty<OddsEntry>();
        public readonly List<RadioMessage> Radio = new List<RadioMessage>(4);
        public ChaosMessage Chaos;
        public double ChaosMs;

        /// <summary>Champion slot once its event was displayed (−1 none).</summary>
        public int Champion = -1;
        public bool ChampionAnnounced;
        public string SettleTx;
        public bool Settled;
        public bool Aborted;
        public string AbortTx;

        private int _appliedUpTo; // Timeline index up to which display effects were applied

        public BeatChain Chain(int beat)
        {
            if (!_chain.TryGetValue(beat, out var c))
            {
                c = new BeatChain { Beat = beat };
                _chain[beat] = c;
                if (_chain.Count > KeepBeats)
                {
                    var min = int.MaxValue;
                    foreach (var k in _chain.Keys)
                        min = Math.Min(min, k);
                    _chain.Remove(min);
                }
            }

            return c;
        }

        public bool TryGetChain(int beat, out BeatChain c) => _chain.TryGetValue(beat, out c);

        // ------------------------------------------------------------------ messages

        private struct MapSeg
        {
            public long FromSeq;
            public int MapKey;
            public bool FromRoundStart;
        }

        private readonly List<MapSeg> _segs = new List<MapSeg>();
        private int _pendingMap = int.MinValue;
        private int _pendingBeat;

        /// <summary><paramref name="endSeq"/>: the buffer seq the next frame will get.</summary>
        public void OnSnapshot(SnapshotMessage s, long endSeq = 0)
        {
            if (World != null && s.World != null && s.World != World)
                ResetMatch();
            World = s.World;
            Match = s.Match;
            Format = s.Format;
            RoundsFormat = s.Rounds;
            SnapshotBeat = s.Beat;
            WorldBytes = s.WorldBytes;
            // the snapshot's map is the OPEN beat's: the ring frames that follow may still be the previous round's (a
            // connect in a new round's first decision window). Fresh connect: those frames are "no map" until a live
            // frame confirms the snapshot's map (no round_start came first) or a round_start labels the new round.
            if (!_sawFrame || _segs.Count == 0)
            {
                _segs.Clear();
                _segs.Add(new MapSeg { FromSeq = endSeq, MapKey = -1 });
            }

            _pendingMap = s.MapKey;
            _pendingBeat = s.Beat;

            foreach (var seat in s.Seats)
            {
                if (seat.Slot < 0 || seat.Slot >= ArenaLimits.MaxPlayers)
                    continue;
                ref var st = ref Seats[seat.Slot];
                st.Known = true;
                st.Seat = seat;
                if (!_sawFrame)
                {
                    st.Alive = seat.Alive && !seat.Out;
                    st.Out = seat.Out;
                }
            }

            _rxBeat = Math.Max(_rxBeat, s.Beat);
        }

        /// <summary>A buffered frame (<paramref name="seq"/> = its buffer seq).</summary>
        public void OnFrame(in FrameRec f, long seq = 0)
        {
            if (_pendingMap != int.MinValue && f.Beat >= _pendingBeat)
            {
                // a live frame with no round_start before it: the snapshot's map is this round's
                if (_segs.Count == 0)
                    _segs.Add(new MapSeg { FromSeq = seq, MapKey = _pendingMap });
                else
                {
                    var last = _segs[_segs.Count - 1];
                    if (last.MapKey < 0)
                    {
                        last.MapKey = _pendingMap;
                        _segs[_segs.Count - 1] = last;
                    }
                    else if (last.MapKey != _pendingMap)
                        _segs.Add(new MapSeg { FromSeq = seq, MapKey = _pendingMap }); // a round_start was missed
                }

                _pendingMap = int.MinValue;
            }

            if (!_sawFrame)
            {
                _sawFrame = true;
                HighlightIdsReliable = f.Beat == 0;
            }

            NewestFrameBeat = f.Beat;
            _rxBeat = f.Beat;
            var c = Chain(f.Beat);
            c.Frames++;
            if (f.Pending)
                c.Pending = true;
            if (DecidingBeat >= 0 && f.Beat >= DecidingBeat)
                DecidingBeat = -1; // the window closed: its frames are here
            if (_needStartY && f.Count > 0)
            {
                var min = double.MaxValue;
                for (var i = 0; i < f.Count; i++)
                    min = Math.Min(min, f.P[i * FrameRec.RowInts + 2] * 0.001);
                LowestStartY = min;
                _needStartY = false;
            }
        }

        /// <summary>The lowest feet Y (m) in the first frame of the round (≈ the lowest spawn; the first frame seen when
        /// joining mid-round), NaN unknown. A player 9 m below it has fallen out (MatchHud's P7 rule).</summary>
        public double LowestStartY { get; private set; } = double.NaN;
        private bool _needStartY = true;

        public void OnEvent(EventMessage e, int beatHint = -1)
        {
            Timeline.Add(e);
            if (Timeline.Count > KeepEvents)
            {
                Timeline.RemoveAt(0);
                _appliedUpTo = Math.Max(0, _appliedUpTo - 1);
            }

            if (e.Kind == EventKind.RoundStart)
            {
                _needStartY = true;
                if (e.MapKey >= 0)
                {
                    _segs.Add(new MapSeg { FromSeq = e.Seq, MapKey = e.MapKey, FromRoundStart = true });
                    _pendingMap = int.MinValue;
                }
            }
            var w = DramaScore.EventWeight(e.Kind);
            if (w > 0 && e.A >= 0 && e.A < ArenaLimits.MaxPlayers && !(Seats[e.A].Known && Seats[e.A].Seat.Kind == SeatKind.Bot))
            {
                _hlSeq++;
                Highlights.Add(new Highlight { Id = "h" + _hlSeq, Kind = e.Kind, Slot = e.A, Drama = w, Beat = beatHint >= 0 ? beatHint : _rxBeat, Event = e });
                while (Highlights.Count > 20)
                    Highlights.RemoveAt(0);
            }

            if (e.Kind == EventKind.Chaos)
            {
                Chaos = new ChaosMessage { Name = e.Name, Buyer = e.Buyer ?? SeatName(e.A), Tick = e.Tick };
                ChaosMs = e.RecvMs;
            }
        }

        /// <summary>The beat an arriving event belongs to (events precede their beat's frames).</summary>
        public int ReceivingBeat => _rxBeat;

        public void OnBeat(BeatMessage b)
        {
            DecidingBeat = b.Phase == null || b.Phase == "decide" ? b.Beat : -1;
            DeadlineMs = b.RecvMs + b.DeadlineS * 1000.0;
            Thoughts = b.Thoughts ?? Array.Empty<ArenaThought>();
            _rxBeat = Math.Max(_rxBeat, b.Beat);
        }

        public void OnVerify(VerifyMessage v)
        {
            var c = Chain(v.Beat);
            if (c.Verify != BeatVerify.Corrected)
                c.Verify = v.Ok ? BeatVerify.Ok : BeatVerify.Unverified;
            // G3: an unverified beat stays "not verified separately" even when a later verify covers it (never upgraded)
            _rxBeat = Math.Max(_rxBeat, v.Beat + 1);
        }

        public void OnReload(ReloadMessage r)
        {
            var c = Chain(r.Beat);
            c.Verify = BeatVerify.Corrected;
            c.Resync = r.Resync;
            WorldBytes = r.WorldBytes ?? WorldBytes;
            _rxBeat = Math.Max(_rxBeat, r.Beat + 1);
        }

        public void OnChain(ChainMessage m)
        {
            switch (m.Kind)
            {
                case ChainKind.Commit:
                    if (m.Beat >= 0) Chain(m.Beat).Commits++;
                    break;
                case ChainKind.Reveal:
                    if (m.Beat >= 0) Chain(m.Beat).Reveals++;
                    break;
                case ChainKind.Advance:
                    if (m.Beat >= 0) Chain(m.Beat).AdvanceTx = m.Tx;
                    break;
                case ChainKind.Settle:
                    Settled = true;
                    SettleTx = m.Tx;
                    break;
                case ChainKind.Abort:
                    Aborted = true;
                    AbortTx = m.Tx;
                    DecidingBeat = -1;
                    break;
            }
        }

        public void OnCaster(CasterMessage c)
        {
            if (c.Action == CasterAction.Focus && c.Focus >= 0)
            {
                CasterFocus = c.Focus;
                CasterFocusMs = c.RecvMs;
            }
            else if (c.Action == CasterAction.CallHighlight && c.Highlight != null)
            {
                CalledHighlight = c.Highlight;
                CalledHighlightMs = c.RecvMs;
            }
        }

        public void OnMarket(MarketMessage m) => Odds = m.Odds ?? Array.Empty<OddsEntry>();

        public void OnOther(ArenaMessage m)
        {
            if (m is RadioMessage r)
            {
                Radio.Add(r);
                while (Radio.Count > 2)
                    Radio.RemoveAt(0);
            }
            else if (m is ChaosMessage ch)
            {
                Chaos = ch;
                ChaosMs = ch.RecvMs;
            }
        }

        // ------------------------------------------------------------------ display

        /// <summary>Resolves events to buffer seqs by their global tick (an event arrives just before its frame, and
        /// may land in an earlier epoch than its frame after a drop). An event whose frame is older than the buffer gets
        /// <see cref="FrameBuffer.Gone"/>: it is past, never replayed.</summary>
        public void ResolveEvents(FrameBuffer buf)
        {
            for (var i = Timeline.Count - 1; i >= 0; i--)
            {
                var e = Timeline[i];
                if (e.Seq >= 0)
                {
                    if (e.Seq < buf.FirstSeq)
                        break;
                    continue;
                }

                if (e.Seq == -1 && e.Tick >= 0)
                    e.Seq = buf.FindSeqByTick(e.Tick);
            }
        }

        /// <summary>A reload of <paramref name="beat"/> at <paramref name="tick"/>: the preview's events after that tick did
        /// not happen (the chain said so). They leave the timeline (no display effect, no knockout lookahead); their
        /// highlights stay numbered (the gateway counted them) but are void (never replayed).</summary>
        public void DropPreviewEventsAfter(int tick)
        {
            for (var i = Timeline.Count - 1; i >= 0; i--)
            {
                var e = Timeline[i];
                if (e.Tick < 0 || e.Tick <= tick)
                    continue;
                Timeline.RemoveAt(i);
                if (i < _appliedUpTo)
                    _appliedUpTo--;
                foreach (var h in Highlights)
                    if (h.Event == e)
                        h.Void = true;
            }
        }

        /// <summary>Per-seat state, round card and champion as of the displayed frame (and the events it passed).</summary>
        public void UpdateDisplay(ArenaFrame shown, long shownSeq)
        {
            // events whose frame was reached; an event that never resolves (its frame was lost) applies once the shown
            // tick has passed it, so it can never block the queue (champion included)
            while (_appliedUpTo < Timeline.Count)
            {
                var e = Timeline[_appliedUpTo];
                var due = e.Seq == FrameBuffer.Gone || (e.Seq >= 0 && e.Seq <= shownSeq) || (e.Seq == -1 && e.Tick >= 0 && shown != null && shown.Tick >= e.Tick);
                if (!due)
                    break;
                ApplyDisplayed(e);
                _appliedUpTo++;
            }

            ApplyMap(shownSeq);
            if (shown == null)
                return;
            for (var s = 0; s < ArenaLimits.MaxPlayers; s++)
                Seats[s].Present = false;
            for (var i = 0; i < shown.Count; i++)
            {
                ref readonly var r = ref shown.Players[i];
                if (r.Slot >= ArenaLimits.MaxPlayers)
                    continue;
                ref var st = ref Seats[r.Slot];
                st.Present = true;
                st.Motor = r.Motor;
                st.State = r.State;
                st.Out = (r.State & StateFlags.Out) != 0;
                st.Eliminated |= (r.State & StateFlags.Eliminated) != 0; // sticky: an eliminate event or flag is final
                st.Qualified = (r.State & StateFlags.Qualified) != 0;
                st.Done = (r.State & StateFlags.Done) != 0;
                st.Alive = !st.Out && !st.Eliminated;
            }
        }

        /// <summary>The round labels of the segment holding <paramref name="seq"/> (unknown map → none, never a wrong one).</summary>
        private void ApplyMap(long seq)
        {
            var i = _segs.Count - 1;
            while (i >= 0 && _segs[i].FromSeq > seq)
                i--;
            // drop segments wholly before this one (the live cursor only moves forward)
            if (i > 0)
            {
                _segs.RemoveRange(0, i);
                i = 0;
            }

            var mk = i >= 0 ? _segs[i].MapKey : -1;
            MapKey = mk;
            Mode = mk < 0 ? ArenaMode.None : MapKeys.ModeOf(mk);
            Round = mk < 0 ? 0 : MapKeys.RoundOf(mk);
            RoundName = mk < 0 ? null : MapKeys.RoundNames[Round];
            RoundStartSeq = i >= 0 && mk >= 0 && _segs[i].FromRoundStart ? _segs[i].FromSeq : -1;
            MapSinceSeq = i >= 0 && mk >= 0 ? _segs[i].FromSeq : -1;
        }

        private void ApplyDisplayed(EventMessage e)
        {
            switch (e.Kind)
            {
                case EventKind.Eliminate:
                    if (e.A >= 0 && e.A < ArenaLimits.MaxPlayers)
                    {
                        Seats[e.A].Eliminated = true;
                        Seats[e.A].Alive = false;
                    }

                    break;
                case EventKind.Champion:
                    Champion = e.A;
                    ChampionAnnounced = true;
                    break;
            }
        }

        /// <summary>Timeline events already applied to the display (tests / debugging).</summary>
        public int DisplayedEvents => _appliedUpTo;

        /// <summary>Seconds left in the decision window (≤ 0 when closed).</summary>
        public double DecisionSecondsLeft(double nowMs) => DecidingBeat < 0 ? 0 : Math.Max(0, (DeadlineMs - nowMs) / 1000.0);

        public bool Deciding(double nowMs) => DecidingBeat >= 0 && nowMs < DeadlineMs;

        public string SeatName(int slot) => slot >= 0 && slot < ArenaLimits.MaxPlayers && Seats[slot].Known ? Seats[slot].Seat.Name : null;

        public int SlotOfId(string id)
        {
            for (var s = 0; s < ArenaLimits.MaxPlayers; s++)
                if (Seats[s].Known && Seats[s].Seat.Id == id)
                    return s;
            return -1;
        }

        public Highlight FindHighlight(string id)
        {
            if (id == null)
                return null;
            for (var i = Highlights.Count - 1; i >= 0; i--)
                if (Highlights[i].Id == id)
                    return Highlights[i];
            return null;
        }

        private void ResetMatch()
        {
            for (var i = 0; i < Seats.Length; i++)
                Seats[i] = default;
            Timeline.Clear();
            _chain.Clear();
            Highlights.Clear();
            _hlSeq = 0;
            _sawFrame = false;
            _appliedUpTo = 0;
            LowestStartY = double.NaN;
            _needStartY = true;
            DecidingBeat = -1;
            CasterFocus = -1;
            CalledHighlight = null;
            Champion = -1;
            ChampionAnnounced = false;
            RoundStartSeq = -1;
            _segs.Clear();
            _pendingMap = int.MinValue;
            Settled = Aborted = false;
            SettleTx = AbortTx = null;
            Radio.Clear();
            Chaos = null;
            Odds = Array.Empty<OddsEntry>();
            _rxBeat = 0;
        }
    }
}
