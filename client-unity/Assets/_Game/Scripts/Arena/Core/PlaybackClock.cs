using System;

namespace FallRush.Arena
{
    /// <summary>
    /// Paces playback of the <see cref="FrameBuffer"/> sequence. Frames arrive as a burst per beat (all of a beat's
    /// ticks within a few ms) followed by a decision window of ~8–10 s with no frames; the clock plays each burst at
    /// 30 ticks/s and holds on the last frame until the next burst.
    /// <list type="bullet">
    /// <item><b>Buffer:</b> a frame becomes playable <see cref="BufferSeconds"/> after it arrived (absorbs a burst split
    /// across 10 Hz batches; trails a trickling stream by that much).</item>
    /// <item><b>Catch-up:</b> "behind" = unplayed content of beats older than the newest playable beat (i.e. the next burst
    /// arrived before this one finished). The rate ramps from 1× to <see cref="CatchUpMaxRate"/> as that grows to
    /// <see cref="CatchUpRampSeconds"/>.</item>
    /// <item><b>Jump:</b> more than <see cref="JumpBehindSeconds"/> behind (a background tab came back, a resume burst of
    /// several beats) → jump to the start of the newest playable beat.</item>
    /// <item><b>Hold:</b> at the newest playable frame (the decision window); <see cref="Holding"/> is true.</item>
    /// <item><b>Replay:</b> <see cref="StartReplay"/> plays a buffered range at <see cref="ReplayRate"/> (0.5×) on its own
    /// cursor (highlights in the decision window); live keeps its own position, and the replay ends at its end or as
    /// soon as live frames play again (<see cref="CancelReplayOnLive"/>).</item>
    /// </list>
    /// Engine-free: time is the injected clock's ms, passed to <see cref="Update"/> (dt is derived from it).
    /// </summary>
    public sealed class PlaybackClock
    {
        public double TicksPerSecond = ArenaLimits.TicksPerSecond;
        public double BufferSeconds = 0.3;
        public double CatchUpMaxRate = 1.5;
        public double CatchUpRampSeconds = 2.0;
        public double JumpBehindSeconds = 8.0;
        public double ReplayRate = 0.5;
        public bool CancelReplayOnLive = true;
        /// <summary>Longest step one update may advance (a stall / background hitch must not skip frames: the clock
        /// falls behind instead, then catches up at 1.5× or jumps).</summary>
        public double MaxStepSeconds = 0.1;

        private long _playEnd = long.MinValue;
        private bool _init;
        private double _lastNowMs = double.NaN;

        /// <summary>Live cursor (a fractional seq).</summary>
        public double Position { get; private set; }
        public bool Holding { get; private set; } = true;
        /// <summary>The live rate applied in the last update (1 = real time).</summary>
        public double Rate { get; private set; } = 1.0;
        /// <summary>Seconds of older beats still to play (see catch-up).</summary>
        public double BehindSeconds { get; private set; }
        public int Jumps { get; private set; }
        /// <summary>One past the newest playable seq.</summary>
        public long PlayableEnd => _playEnd == long.MinValue ? 0 : _playEnd;

        public bool InReplay { get; private set; }
        public double ReplayPosition { get; private set; }
        public long ReplayFrom { get; private set; }
        public long ReplayTo { get; private set; }
        /// <summary>Set when a replay reached its end (cleared by the next <see cref="StartReplay"/>).</summary>
        public bool ReplayFinished { get; private set; }

        /// <summary>Ticks between the live cursor and the newest buffered frame (how far behind live the view is).</summary>
        public double LagTicks { get; private set; }

        /// <summary>What to draw: the replay cursor while replaying, else the live cursor.</summary>
        public double DisplayPosition => InReplay ? ReplayPosition : Position;

        public void Reset()
        {
            _playEnd = long.MinValue;
            _init = false;
            _lastNowMs = double.NaN;
            Position = 0;
            Holding = true;
            Rate = 1;
            BehindSeconds = 0;
            InReplay = false;
            ReplayFinished = false;
        }

        /// <summary>Advances to <paramref name="nowMs"/> (the clock's time; the step since the last call is the dt).</summary>
        public void Update(double nowMs, FrameBuffer buf)
        {
            var dt = double.IsNaN(_lastNowMs) ? 0 : Math.Max(0, Math.Min(MaxStepSeconds, (nowMs - _lastNowMs) / 1000.0));
            _lastNowMs = nowMs;
            var now = nowMs / 1000.0;
            if (buf.IsEmpty)
            {
                Holding = true;
                LagTicks = 0;
                return;
            }

            if (_playEnd < buf.FirstSeq)
                _playEnd = buf.FirstSeq;
            if (_playEnd > buf.EndSeq)
                _playEnd = buf.EndSeq; // a reload dropped frames
            while (_playEnd < buf.EndSeq && buf.Get(_playEnd).RecvMs / 1000.0 + BufferSeconds <= now)
                _playEnd++;
            if (_playEnd == buf.FirstSeq)
            {
                Holding = true;
                return;
            }

            var last = _playEnd - 1;
            var newestStart = buf.BeatStartOf(last);
            if (!_init)
            {
                // join: start at the newest playable beat (not at the oldest replayed ring beat)
                Position = newestStart;
                _init = true;
            }

            if (Position < buf.FirstSeq)
                Position = buf.FirstSeq;
            if (Position > last)
                Position = last;

            var behind = Math.Max(0, (newestStart - Position) / TicksPerSecond);
            if (behind > JumpBehindSeconds)
            {
                // land on the newest beat's first frame and do not advance in this update
                Position = newestStart;
                Jumps++;
                behind = 0;
                dt = 0;
            }

            BehindSeconds = behind;
            Rate = 1.0 + (CatchUpMaxRate - 1.0) * Math.Min(1.0, behind / Math.Max(1e-6, CatchUpRampSeconds));
            Position += dt * TicksPerSecond * Rate;
            if (Position >= last)
            {
                Position = last;
                Holding = true;
            }
            else
            {
                Holding = false;
            }

            LagTicks = Math.Max(0, buf.EndSeq - 1 - Position);
            if (InReplay)
            {
                if (CancelReplayOnLive && !Holding)
                {
                    InReplay = false;
                    return;
                }

                ReplayPosition += dt * TicksPerSecond * ReplayRate;
                if (ReplayPosition < buf.FirstSeq)
                    ReplayPosition = buf.FirstSeq;
                if (ReplayPosition >= ReplayTo)
                {
                    ReplayPosition = ReplayTo;
                    InReplay = false;
                    ReplayFinished = true;
                }
            }
        }

        /// <summary>Starts a slow-motion replay of [from, to] (clamped to the buffer). Returns false when the range is
        /// not buffered.</summary>
        public bool StartReplay(FrameBuffer buf, long from, long to, double rate = -1)
        {
            if (buf.IsEmpty)
                return false;
            from = buf.Clamp(from);
            to = buf.Clamp(to);
            if (to <= from)
                return false;
            if (rate > 0)
                ReplayRate = rate;
            ReplayFrom = from;
            ReplayTo = to;
            ReplayPosition = from;
            InReplay = true;
            ReplayFinished = false;
            return true;
        }

        public void StopReplay() => InReplay = false;
    }
}
