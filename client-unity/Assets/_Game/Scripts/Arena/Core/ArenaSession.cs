using System;

namespace FallRush.Arena
{
    /// <summary>
    /// Wires the core together for a view: source → <see cref="ArenaStream"/> → (this sink) → <see cref="FrameBuffer"/> +
    /// <see cref="MatchState"/>; then <see cref="PlaybackClock"/> → <see cref="FrameInterpolator"/> poses →
    /// <see cref="ArenaDirector"/> shot → <see cref="OverlayState"/>. A MonoBehaviour calls <see cref="Update"/> once per
    /// frame and reads <see cref="Poses"/>, <see cref="Shot"/>, <see cref="Overlay"/> and <see cref="ShownFrame"/> (lids).
    /// </summary>
    public sealed class ArenaSession : IArenaSink
    {
        public readonly IArenaFrameSource Source;
        public readonly IArenaClock Clock;
        public readonly ArenaStream Stream;
        public readonly FrameBuffer Buffer = new FrameBuffer();
        public readonly MatchState State = new MatchState();
        public readonly PlaybackClock Playback = new PlaybackClock();
        public readonly ArenaDirector Director = new ArenaDirector();
        public readonly OverlayState Overlay = new OverlayState();
        public readonly PlayerPose[] Poses = new PlayerPose[ArenaLimits.MaxPlayers];

        public Shot Shot { get; private set; }
        /// <summary>The frame shown at the display position (lids, discrete state); null before any frame.</summary>
        public ArenaFrame ShownFrame { get; private set; }
        /// <summary>Ticks the live cursor trails the newest buffered frame.</summary>
        public double LagTicks => Playback.LagTicks;
        public int ReloadDrops { get; private set; }

        /// <summary>Records arrive stamped more than a day away from <see cref="Clock"/>: the clock is in another time base
        /// than recvMs (see <see cref="IArenaClock"/>). Playback cannot work; reported once via <see cref="OnDiagnostic"/>.</summary>
        public bool ClockBaseMismatch { get; private set; }
        public string ClockBaseError { get; private set; }
        public const double ClockBaseToleranceMs = 86_400_000;

        /// <summary>Optional: problems worth logging (clock base, malformed records).</summary>
        public Action<string> OnDiagnostic;

        /// <summary>Optional observer of every delivered message (tools, logging).</summary>
        public Action<ArenaMessage> OnMessage;

        public ArenaSession(IArenaFrameSource source, IArenaClock clock)
        {
            Source = source;
            Clock = clock ?? throw new ArgumentNullException(nameof(clock));
            Stream = new ArenaStream(this);
            Stream.OnDiagnostic = d => OnDiagnostic?.Invoke(d);
        }

        public void Update()
        {
            if (Source != null)
                Stream.Pump(Source);
            Step();
        }

        /// <summary>Everything after draining (tests feed <see cref="Stream"/> directly, then call this).</summary>
        public void Step()
        {
            var now = Clock.NowMs;
            CheckClockBase(now);
            State.ResolveEvents(Buffer);
            Playback.Update(now, Buffer);
            var live = (long)Math.Floor(Playback.Position + 1e-9);
            ShownFrame = FrameInterpolator.FrameAt(Buffer, Playback.DisplayPosition);
            // per-seat state and displayed events follow the live cursor (a replay does not rewind the match)
            State.UpdateDisplay(Buffer.IsEmpty ? null : Buffer.Get(Buffer.Clamp(live)), Buffer.IsEmpty ? -1 : live);
            FrameInterpolator.Sample(Buffer, Playback.DisplayPosition, Poses);
            Shot = Director.Update(now, State, Buffer, Playback, Poses);
            if (Shot.Kind == ShotKind.Replay)
                FrameInterpolator.Sample(Buffer, Playback.DisplayPosition, Poses); // the replay may have started this update
            ShownFrame = FrameInterpolator.FrameAt(Buffer, Playback.DisplayPosition);
            Overlay.Build(now, State, Buffer, Playback);
        }

        private void CheckClockBase(double now)
        {
            var f = Buffer.Newest;
            if (f == null || ClockBaseMismatch || Math.Abs(now - f.RecvMs) <= ClockBaseToleranceMs)
                return;
            ClockBaseMismatch = true;
            ClockBaseError = "arena: clock/recvMs time base mismatch: now " + now.ToString("0", System.Globalization.CultureInfo.InvariantCulture) + " ms vs a frame received at " +
                             f.RecvMs.ToString("0", System.Globalization.CultureInfo.InvariantCulture) + " ms (both must be Unix epoch ms)";
            OnDiagnostic?.Invoke(ClockBaseError);
        }

        // ------------------------------------------------------------------ IArenaSink

        public void OnSnapshot(SnapshotMessage m)
        {
            if (State.World != null && m.World != null && m.World != State.World)
            {
                // a different world: forget everything, including the stream's dedupe (its (beat, tick) and message
                // keys belong to the old world and would drop every frame of the new one)
                Stream.ForgetDedupe();
                Buffer.Clear();
                Playback.Reset();
                Director.Reset();
                Director.Cuts.Clear();
                Overlay.ClearIntentLabels();
            }

            State.OnSnapshot(m, Buffer.EndSeq);
            OnMessage?.Invoke(m);
        }

        public void OnFrame(in FrameRec f)
        {
            if (Buffer.Add(in f))
                State.OnFrame(in f, Buffer.EndSeq - 1);
        }

        public void OnEvent(EventMessage m)
        {
            if (m.Kind == EventKind.RoundStart)
                m.Seq = Buffer.EndSeq; // "at the next frame"
            State.OnEvent(m);
            OnMessage?.Invoke(m);
        }

        public void OnBeat(BeatMessage m)
        {
            State.OnBeat(m);
            OnMessage?.Invoke(m);
        }

        public void OnVerify(VerifyMessage m)
        {
            State.OnVerify(m);
            OnMessage?.Invoke(m);
        }

        public void OnReload(ReloadMessage m)
        {
            ReloadDrops += Buffer.ApplyReload(m.Beat, m.Tick);
            State.DropPreviewEventsAfter(m.Tick);
            State.OnReload(m);
            OnMessage?.Invoke(m);
        }

        public void OnChain(ChainMessage m)
        {
            State.OnChain(m);
            OnMessage?.Invoke(m);
        }

        public void OnCaster(CasterMessage m)
        {
            State.OnCaster(m);
            OnMessage?.Invoke(m);
        }

        public void OnMarket(MarketMessage m)
        {
            State.OnMarket(m);
            OnMessage?.Invoke(m);
        }

        public void OnOther(ArenaMessage m)
        {
            State.OnOther(m);
            OnMessage?.Invoke(m);
        }
    }
}
