using System;
using System.Collections.Generic;

namespace FallRush.Arena
{
    public enum ShotKind : byte
    {
        None = 0,
        /// <summary>Wide on the map (the Final's lid shelf from a top angle).</summary>
        Wide,
        /// <summary>The caster's <c>focus</c> agent.</summary>
        Focus,
        /// <summary>Close-up on an eliminate / fall about to happen (or just happened).</summary>
        Knockout,
        /// <summary>Close-up on a qualify / finish about to happen.</summary>
        Qualify,
        /// <summary>Two agents within 1.5 m: target + secondary.</summary>
        Duel,
        Leader,
        /// <summary>Slow-motion replay of a buffered range (decision window).</summary>
        Replay,
        /// <summary>Orbit around the leader (decision window, nothing to replay); target −1 = the map centre.</summary>
        Orbit,
        Podium,
    }

    /// <summary>The director's output: what to look at, never how (camera math is the view's).</summary>
    public struct Shot
    {
        public ShotKind Kind;
        public int TargetSlot;
        public int SecondarySlot;
        /// <summary>Replay only: buffer seq range; else −1.</summary>
        public long ReplayFrom;
        public long ReplayTo;
        public string Reason;
        /// <summary>The shown frames are <c>pending</c> (preview from the gateway's own intents; chain not yet checked).</summary>
        public bool Unverified;
        public double StartMs;

        public static Shot Make(ShotKind k, int target, string reason, int secondary = -1) =>
            new Shot { Kind = k, TargetSlot = target, SecondarySlot = secondary, ReplayFrom = -1, ReplayTo = -1, Reason = reason };

        public bool SameAs(in Shot o) => Kind == o.Kind && TargetSlot == o.TargetSlot && SecondarySlot == o.SecondarySlot && ReplayFrom == o.ReplayFrom;

        public override string ToString() =>
            Kind + (TargetSlot >= 0 ? " " + TargetSlot : "") + (SecondarySlot >= 0 ? "/" + SecondarySlot : "") +
            (Kind == ShotKind.Replay ? " [" + ReplayFrom + ".." + ReplayTo + "]" : "") + " (" + Reason + ")" + (Unverified ? " unverified" : "");
    }

    /// <summary>
    /// Drama weights. Event weights are the gateway's fixed highlight table (arena.rs: a weight per event kind, no
    /// judgement of play quality; BOT seats never make highlights).
    /// </summary>
    public static class DramaScore
    {
        public static double EventWeight(EventKind k)
        {
            switch (k)
            {
                case EventKind.Eliminate: return 0.9;
                case EventKind.Fall: return 0.6;
                case EventKind.Qualify: return 0.5;
                case EventKind.Star: return 0.3;
                default: return 0.0;
            }
        }

        public static bool IsKnockout(EventKind k) => k == EventKind.Eliminate || k == EventKind.Fall;
        public static bool IsQualify(EventKind k) => k == EventKind.Qualify || k == EventKind.Finish;

        /// <summary>Highlight ranking for the decision-window replay: higher drama first, then the more recent.
        /// Returns &gt; 0 when <paramref name="a"/> ranks above <paramref name="b"/>.</summary>
        public static int CompareHighlights(Highlight a, Highlight b)
        {
            var c = a.Drama.CompareTo(b.Drama);
            if (c != 0)
                return c;
            return a.Event.Seq.CompareTo(b.Event.Seq);
        }
    }

    /// <summary>
    /// Shot selection (doc 08 §5; lead decision W6-04), re-evaluated every update, with LOOKAHEAD over the buffered burst
    /// (a beat's frames and events arrive before they are shown, so the director knows what is about to happen).
    /// <para><b>Live rules, first match:</b></para>
    /// <list type="number">
    /// <item>Champion shown → Podium.</item>
    /// <item>Final opening (the first <see cref="FinalOpeningSeconds"/> of the Final round as shown: from its round_start,
    /// or from the first frame after connecting) → Wide, always (decision window included).</item>
    /// <item>Caster <c>focus</c> (≤ <see cref="FocusHoldSeconds"/> old, target not fallen) → Focus.</item>
    /// <item>A scheduled knockout: an eliminate / fall of this epoch whose frame is within
    /// [−<see cref="LookbehindSeconds"/>, +<see cref="LookaheadSeconds"/>] of playback → Knockout (the cut lands ≤ 2.5 s
    /// before the tick, and the 2 s minimum shot then covers it). A knockout may break the 2 s gap once.</item>
    /// <item>A qualify / finish in the same window → Qualify.</item>
    /// <item>Two non-bot agents within <see cref="DuelMeters"/> now → Duel (tie-break: the higher drama of their next
    /// event, then the lower slot).</item>
    /// <item>The leader (Race: furthest north, Survival: highest; Skill / Final have no stream metric) → Leader.</item>
    /// <item>Wide.</item>
    /// </list>
    /// <para><b>Decision window</b> (deciding and playback holding): the caster's <c>call_highlight</c> replay (0.5×)
    /// &gt; the top auto-highlight not yet replayed (<see cref="DramaScore"/>) &gt; an orbit of the leader.</para>
    /// <para>Cuts are ≥ <see cref="MinCutSeconds"/> apart (one knockout exception, see above). Fallen players
    /// (respawning, out / eliminated / done, or 9 m below the round's lowest start) are skipped as targets. A new epoch
    /// resets the director.</para>
    /// </summary>
    public sealed class ArenaDirector
    {
        public double MinCutSeconds = 2.0;
        public double LookaheadSeconds = 2.5;
        public double LookbehindSeconds = 0.5;
        public double FocusHoldSeconds = 10.0;
        public double DuelMeters = 1.5;
        public double FinalOpeningSeconds = 6.0;
        public double FallenBelowMeters = 9.0;
        public double ReplayLeadSeconds = 2.0;
        public double ReplayTailSeconds = 1.5;
        public double TicksPerSecond = ArenaLimits.TicksPerSecond;

        public Shot Current { get; private set; } = Shot.Make(ShotKind.None, -1, "start");
        /// <summary>Every cut, in order (bounded; tests and debugging).</summary>
        public readonly List<Shot> Cuts = new List<Shot>();
        public int MaxCutLog = 4096;

        private double _lastCutMs = double.NegativeInfinity;
        private bool _brokeGap;
        private int _epoch = int.MinValue;
        private double _consumedCallMs = double.NegativeInfinity;
        private bool _replayDoneThisWindow;
        private int _windowBeat = -1;

        /// <summary>A new epoch: the next shot may cut at once (the current one stays if it is still the choice).</summary>
        public void Reset()
        {
            _lastCutMs = double.NegativeInfinity;
            _brokeGap = false;
            _replayDoneThisWindow = false;
        }

        public Shot Update(double nowMs, MatchState st, FrameBuffer buf, PlaybackClock clock, PlayerPose[] poses)
        {
            var frame = FrameInterpolator.FrameAt(buf, clock.Position);
            if (frame != null && frame.Epoch != _epoch)
            {
                Reset();
                _epoch = frame.Epoch;
            }

            var deciding = st.Deciding(nowMs) && clock.Holding;
            if (st.DecidingBeat != _windowBeat)
            {
                _windowBeat = st.DecidingBeat;
                _replayDoneThisWindow = false;
            }

            var cand = Choose(nowMs, st, buf, clock, poses, deciding, out var hl);
            if (!cand.SameAs(Current))
            {
                var gapOk = nowMs - _lastCutMs >= MinCutSeconds * 1000.0 || Current.Kind == ShotKind.None;
                var breakGap = !gapOk && cand.Kind == ShotKind.Knockout && !_brokeGap;
                if (gapOk || breakGap)
                {
                    if (cand.Kind == ShotKind.Replay)
                    {
                        if (!clock.StartReplay(buf, cand.ReplayFrom, cand.ReplayTo))
                            cand = Shot.Make(ShotKind.Orbit, LeaderSlot(st, poses), "orbit: replay range gone");
                        else if (hl != null)
                        {
                            hl.Replayed = true;
                            if (hl.Id == st.CalledHighlight)
                                _consumedCallMs = st.CalledHighlightMs;
                        }
                    }

                    _brokeGap = breakGap;
                    _lastCutMs = nowMs;
                    cand.StartMs = nowMs;
                    Current = cand;
                    if (Cuts.Count < MaxCutLog)
                        Cuts.Add(cand);
                }
            }

            var cur = Current;
            cur.Unverified = frame != null && frame.Pending;
            Current = cur;
            return cur;
        }

        private Shot Choose(double nowMs, MatchState st, FrameBuffer buf, PlaybackClock clock, PlayerPose[] poses, bool deciding, out Highlight hl)
        {
            hl = null;
            if (st.ChampionAnnounced && st.Champion >= 0)
                return Shot.Make(ShotKind.Podium, st.Champion, "champion");

            if (Current.Kind == ShotKind.Replay && clock.InReplay)
                return Current;
            if (Current.Kind == ShotKind.Replay && !clock.InReplay)
                _replayDoneThisWindow = true;

            var pos = clock.Position;
            var frame = FrameInterpolator.FrameAt(buf, pos);
            var epoch = frame?.Epoch ?? _epoch;

            // Final opening: wide, always (decision window included)
            if (st.Mode == ArenaMode.Final)
            {
                if ((pos - st.MapSinceSeq) / TicksPerSecond < FinalOpeningSeconds)
                    return Shot.Make(ShotKind.Wide, -1, "final opening");
            }

            if (deciding)
            {
                if (!_replayDoneThisWindow)
                {
                    // 1. the caster's call
                    // (only when our hN numbering is the gateway's: else the caster's id may name another moment, so
                    // we fall back to the top auto-highlight and never label it as the caster's)
                    if (st.HighlightIdsReliable && st.CalledHighlight != null && st.CalledHighlightMs > _consumedCallMs)
                    {
                        var h = st.FindHighlight(st.CalledHighlight);
                        if (h != null && !h.Void && h.Event.Seq >= buf.FirstSeq)
                        {
                            hl = h;
                            return ReplayOf(h, buf, "caster call_highlight " + h.Id);
                        }
                    }

                    // 2. the top auto-highlight of the last two beats not yet replayed
                    Highlight best = null;
                    foreach (var h in st.Highlights)
                    {
                        if (h.Replayed || h.Void || h.Event.Seq < buf.FirstSeq || h.Event.Seq > clock.Position || h.Beat < st.NewestFrameBeat - 1)
                            continue;
                        if (best == null || DramaScore.CompareHighlights(h, best) > 0)
                            best = h;
                    }

                    if (best != null)
                    {
                        hl = best;
                        return ReplayOf(best, buf, "auto highlight " + best.Id + " " + best.Kind);
                    }
                }

                return Shot.Make(ShotKind.Orbit, LeaderSlot(st, poses), "orbit leader");
            }

            if (st.CasterFocus >= 0 && nowMs - st.CasterFocusMs <= FocusHoldSeconds * 1000.0 && !IsFallen(st.CasterFocus, st, poses))
                return Shot.Make(ShotKind.Focus, st.CasterFocus, "caster focus");

            var ko = NextEvent(st, epoch, pos, true);
            if (ko != null)
                return Shot.Make(ShotKind.Knockout, ko.A, "knockout " + ko.KindText + " at tick " + ko.Tick);
            var q = NextEvent(st, epoch, pos, false);
            if (q != null)
                return Shot.Make(ShotKind.Qualify, q.A, q.KindText + " at tick " + q.Tick);

            if (TryDuel(st, poses, pos, out var a, out var b))
                return Shot.Make(ShotKind.Duel, a, "agents within " + DuelMeters.ToString("0.0", System.Globalization.CultureInfo.InvariantCulture) + " m", b);

            var leader = LeaderSlot(st, poses);
            if (leader >= 0)
                return Shot.Make(ShotKind.Leader, leader, "leader");
            return Shot.Make(ShotKind.Wide, -1, st.Mode == ArenaMode.Final ? "final shelf" : "wide");
        }

        private Shot ReplayOf(Highlight h, FrameBuffer buf, string reason)
        {
            var s = h.Event.Seq;
            var from = buf.Clamp(s - (long)(ReplayLeadSeconds * TicksPerSecond));
            var to = buf.Clamp(s + (long)(ReplayTailSeconds * TicksPerSecond));
            var shot = Shot.Make(ShotKind.Replay, h.Slot, reason);
            shot.ReplayFrom = from;
            shot.ReplayTo = to;
            return shot;
        }

        /// <summary>The earliest knockout (or qualify / finish) event of this epoch within the lookahead window.</summary>
        private EventMessage NextEvent(MatchState st, int epoch, double pos, bool knockout)
        {
            EventMessage best = null;
            var tl = st.Timeline;
            for (var i = tl.Count - 1; i >= 0; i--)
            {
                var e = tl[i];
                if (e.Seq < 0)
                    continue;
                var ahead = (e.Seq - pos) / TicksPerSecond;
                if (ahead < -LookbehindSeconds - 5)
                    break;
                if (e.Epoch != epoch || e.A < 0 || ahead < -LookbehindSeconds || ahead > LookaheadSeconds)
                    continue;
                if (knockout ? !DramaScore.IsKnockout(e.Kind) : !DramaScore.IsQualify(e.Kind))
                    continue;
                if (best == null || e.Seq < best.Seq || (e.Seq == best.Seq && e.A < best.A))
                    best = e;
            }

            return best;
        }

        private bool TryDuel(MatchState st, PlayerPose[] poses, double pos, out int target, out int secondary)
        {
            target = secondary = -1;
            var bestDrama = -1.0;
            var n = Math.Min(poses.Length, ArenaLimits.MaxPlayers);
            for (var i = 0; i < n; i++)
            {
                if (!Agent(i, st, poses))
                    continue;
                for (var j = i + 1; j < n; j++)
                {
                    if (!Agent(j, st, poses))
                        continue;
                    if (ArenaVec3.HorizontalDistance(poses[i].Position, poses[j].Position) > DuelMeters)
                        continue;
                    var d = Math.Max(NextDrama(st, i, pos), NextDrama(st, j, pos));
                    // pairs are visited lower slot first, so '>' keeps the lower slot on ties
                    if (d > bestDrama)
                    {
                        bestDrama = d;
                        target = i;
                        secondary = j;
                    }
                }
            }

            return target >= 0;
        }

        private bool Agent(int s, MatchState st, PlayerPose[] poses) =>
            poses[s].Present && !st.Seats[s].IsBot && !IsFallen(s, st, poses); // seat kind, not the motor BOT bit (house agents carry it)

        /// <summary>The drama weight of this slot's next upcoming event (0 none).</summary>
        private static double NextDrama(MatchState st, int slot, double pos)
        {
            EventMessage next = null;
            foreach (var e in st.Timeline)
                if (e.A == slot && e.Seq >= pos && (next == null || e.Seq < next.Seq))
                    next = e;
            return next == null ? 0 : DramaScore.EventWeight(next.Kind);
        }

        /// <summary>Rank among non-bot seats: alive, then qualified, then the round metric (Race +Z, Survival +Y), then slot;
        /// fallen skipped.
        /// −1 when the round has no metric (Skill, Final, lobby) or nobody is watchable.</summary>
        public int LeaderSlot(MatchState st, PlayerPose[] poses)
        {
            if (st.Mode != ArenaMode.Race && st.Mode != ArenaMode.Survival)
                return -1;
            var best = -1;
            var bestQ = false;
            var bestM = double.NegativeInfinity;
            var n = Math.Min(poses.Length, ArenaLimits.MaxPlayers);
            for (var s = 0; s < n; s++)
            {
                if (IsFallen(s, st, poses) || st.Seats[s].IsBot)
                    continue;
                var q = (poses[s].State & StateFlags.Qualified) != 0;
                var m = st.Mode == ArenaMode.Race ? poses[s].Position.Z : poses[s].Position.Y;
                if (best < 0 || (q && !bestQ) || (q == bestQ && m > bestM))
                {
                    best = s;
                    bestQ = q;
                    bestM = m;
                }
            }

            return best;
        }

        /// <summary>P7's skip rule: absent, respawning, out / eliminated / done, or far below the round's lowest start.</summary>
        public bool IsFallen(int slot, MatchState st, PlayerPose[] poses)
        {
            if (slot < 0 || slot >= poses.Length || !poses[slot].Present)
                return true;
            ref readonly var p = ref poses[slot];
            // the seat's sticky state too: an agent knocked out in an earlier round can still be in the frames with this
            // round's flags clear (seen on Goo Tower in the smoke test: the orbit framed an eliminated agent the view hides)
            if (slot < st.Seats.Length && (st.Seats[slot].Out || st.Seats[slot].Eliminated))
                return true;
            if ((p.Motor & MotorFlags.Respawning) != 0)
                return true;
            if ((p.State & (StateFlags.Out | StateFlags.Eliminated | StateFlags.Done)) != 0)
                return true;
            var low = st.LowestStartY;
            return !double.IsNaN(low) && p.Position.Y < low - FallenBelowMeters;
        }
    }
}
