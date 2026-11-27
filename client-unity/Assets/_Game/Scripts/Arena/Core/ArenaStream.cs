using System;
using System.Collections.Generic;

namespace FallRush.Arena
{
    /// <summary>
    /// The shared consumer half of every <see cref="IArenaFrameSource"/>: drains records in chunks, parses each message
    /// once (one UTF-8 byte-span parser; frames into a pooled <see cref="FrameRec"/>, no allocation), stamps an epoch,
    /// drops stale / duplicate messages and delivers the rest in wire order to an <see cref="IArenaSink"/>.
    /// <list type="bullet">
    /// <item><b>Epoch</b> +1 on: a new ConnGen, a <c>snapshot</c>, a <c>reload</c>. Everything delivered carries the epoch
    /// current at delivery; interpolation and the director never span epochs. (Frame ticks do not reset per round.)</item>
    /// <item><b>Frames</b> are dropped when their (beat, tick) is not after the last delivered frame's (duplicates within
    /// an epoch, and a resume's replayed ring across epochs), or when they belong to a reloaded beat and come after its
    /// <c>reload.tick</c> (stale preview).</item>
    /// <item><b>Other messages</b> (except <c>snapshot</c>) are dropped when already delivered (a resume replays the
    /// ring): events by kind:tick:a:b (<c>round_start</c> by map_key), a <c>reload</c> by beat:tick:hash (so a replayed
    /// reload is a no-op: no epoch, no frame drop), the rest by their exact bytes. A bounded FIFO of 64-bit keys.</item>
    /// <item><b>round_start</b> (sent with a hardcoded tick 0) means "at the next frame": it is delivered with Tick = −1;
    /// the next delivered frame is its frame.</item>
    /// </list>
    /// </summary>
    public sealed class ArenaStream
    {
        public const int DedupeMemory = 8192;

        private readonly IArenaSink _sink;
        private readonly ArenaParser _parser = new ArenaParser();
        private byte[] _buf = new byte[256 * 1024];
        private FrameRec _rec;
        private readonly HashSet<ulong> _seen = new HashSet<ulong>();
        private readonly Queue<ulong> _seenOrder = new Queue<ulong>();
        private int _connGen = int.MinValue;
        private int _lastBeat = -1, _lastTick = -1;
        private int _reloadBeat = -1, _reloadTick = -1;

        public int Epoch { get; private set; }
        public int Delivered { get; private set; }
        public int DuplicateFrames { get; private set; }
        public int StaleFrames { get; private set; }
        public int DuplicateMessages { get; private set; }
        public int ParseErrors => _parser.Errors;
        public int Ignored => _parser.Ignored;
        /// <summary>(beat, tick) of the last delivered frame.</summary>
        public int LastFrameBeat => _lastBeat;
        public int LastFrameTick => _lastTick;

        public ArenaStream(IArenaSink sink)
        {
            _sink = sink ?? throw new ArgumentNullException(nameof(sink));
            _rec.P = new int[ArenaLimits.MaxPlayers * FrameRec.RowInts];
            _rec.Lids = new byte[256];
        }

        /// <summary>Drains <paramref name="src"/> in chunks (≤ <paramref name="maxMsgsPerChunk"/> messages each, at most
        /// <paramref name="maxChunks"/> chunks per call) and delivers everything. Returns messages delivered.</summary>
        public int Pump(IArenaFrameSource src, int maxMsgsPerChunk = 512, int maxChunks = 64)
        {
            var before = Delivered;
            for (var c = 0; c < maxChunks; c++)
            {
                var n = src.Drain(_buf, _buf.Length, maxMsgsPerChunk);
                if (n < 0)
                {
                    _buf = new byte[Math.Max(_buf.Length * 2, -n)];
                    c--;
                    continue;
                }

                if (n == 0)
                    break;
                FeedRecords(_buf, n);
            }

            return Delivered - before;
        }

        /// <summary>Records skipped as unreadable (bad length / header); see <see cref="OnDiagnostic"/>.</summary>
        public int BadRecords { get; private set; }

        /// <summary>Optional: a one-line description of anything dropped as malformed (log it).</summary>
        public Action<string> OnDiagnostic;

        /// <summary>Walks <see cref="ArenaRecords"/> records in <paramref name="buf"/>[0, <paramref name="len"/>). A record
        /// with an impossible header is reported and the walk resynchronises on the next plausible header (a length that
        /// fits, a finite recvMs, a body starting with '{') instead of dropping the rest silently.</summary>
        public void FeedRecords(byte[] buf, int len)
        {
            var at = 0;
            while (at + ArenaRecords.HeaderBytes <= len)
            {
                if (!Plausible(buf, at, len, out var ml, out var gen, out var recv))
                {
                    BadRecords++;
                    var from = at;
                    at++;
                    while (at + ArenaRecords.HeaderBytes <= len && !Plausible(buf, at, len, out _, out _, out _))
                        at++;
                    OnDiagnostic?.Invoke("arena stream: bad record header at byte " + from + " of " + len + "; skipped " + (at - from) + " bytes");
                    continue;
                }

                var body = at + ArenaRecords.HeaderBytes;
                FeedMessage(buf, body, ml, gen, recv);
                at = body + ml;
            }

            if (at < len)
            {
                BadRecords++;
                OnDiagnostic?.Invoke("arena stream: " + (len - at) + " trailing bytes are not a whole record");
            }
        }

        private static bool Plausible(byte[] buf, int at, int len, out int ml, out int gen, out double recv)
        {
            ArenaRecords.ReadHeader(buf, at, out ml, out gen, out recv);
            var body = at + ArenaRecords.HeaderBytes;
            return ml > 0 && ml <= len - body && !double.IsNaN(recv) && !double.IsInfinity(recv) && buf[body] == (byte)'{';
        }

        /// <summary>Parses and delivers one message. False when it was dropped (duplicate, stale, unknown, malformed).</summary>
        public bool FeedMessage(byte[] msg, int off, int len, int connGen, double recvMs)
        {
            if (connGen != _connGen)
            {
                if (_connGen != int.MinValue)
                    Epoch++;
                _connGen = connGen;
            }

            var t = _parser.Parse(msg, off, len, ref _rec, out var m);
            if (t == ArenaMessageType.Unknown)
                return false;
            if (t == ArenaMessageType.Frame)
            {
                if (_rec.Beat < _lastBeat || (_rec.Beat == _lastBeat && _rec.Tick <= _lastTick))
                {
                    DuplicateFrames++;
                    return false;
                }

                if (_rec.Beat == _reloadBeat && _rec.Tick > _reloadTick)
                {
                    StaleFrames++;
                    return false;
                }

                _lastBeat = _rec.Beat;
                _lastTick = _rec.Tick;
                _rec.Epoch = Epoch;
                _rec.RecvMs = recvMs;
                Delivered++;
                _sink.OnFrame(in _rec);
                return true;
            }

            if (t != ArenaMessageType.Snapshot)
            {
                var h = DedupeKey(m, msg, off, len);
                if (_seen.Contains(h))
                {
                    DuplicateMessages++;
                    return false;
                }

                _seen.Add(h);
                _seenOrder.Enqueue(h);
                while (_seenOrder.Count > DedupeMemory)
                    _seen.Remove(_seenOrder.Dequeue());
            }

            switch (m)
            {
                case SnapshotMessage _:
                    Epoch++;
                    break;
                case ReloadMessage rl:
                    Epoch++;
                    _reloadBeat = rl.Beat;
                    _reloadTick = rl.Tick;
                    break;
                case EventMessage e when e.Kind == EventKind.RoundStart:
                    e.Tick = -1; // sent with a hardcoded tick 0: it is "at the next frame"
                    break;
            }

            m.Epoch = Epoch;
            m.RecvMs = recvMs;
            Delivered++;
            switch (m)
            {
                case SnapshotMessage s: _sink.OnSnapshot(s); break;
                case EventMessage e: _sink.OnEvent(e); break;
                case BeatMessage b: _sink.OnBeat(b); break;
                case VerifyMessage v: _sink.OnVerify(v); break;
                case ReloadMessage rl: _sink.OnReload(rl); break;
                case ChainMessage c: _sink.OnChain(c); break;
                case CasterMessage c: _sink.OnCaster(c); break;
                case MarketMessage mk: _sink.OnMarket(mk); break;
                default: _sink.OnOther(m); break;
            }

            return true;
        }

        /// <summary>Forgets dedupe state and starts a new epoch.</summary>
        public void Reset()
        {
            ForgetDedupe();
            Epoch++;
        }

        /// <summary>Forgets dedupe state (a different world: <see cref="ArenaSession"/> calls this on a snapshot whose
        /// <c>world</c> differs; safe inside a sink callback — the current message is already delivered).</summary>
        public void ForgetDedupe()
        {
            _seen.Clear();
            _seenOrder.Clear();
            _lastBeat = _lastTick = -1;
            _reloadBeat = _reloadTick = -1;
        }

        /// <summary>
        /// The dedupe key: events by an epoch-independent identity (kind:tick:a:b, frame ticks are global;
        /// <c>round_start</c> by its map_key), a reload by beat:tick:hash (a resume that replays an applied reload is a
        /// no-op), everything else by its exact bytes.
        /// </summary>
        public static ulong DedupeKey(ArenaMessage m, byte[] msg, int off, int len)
        {
            switch (m)
            {
                case EventMessage e when e.Kind == EventKind.RoundStart:
                    return Mix(Mix(0x5253UL, e.MapKey), 0);
                case EventMessage e:
                    return Mix(Mix(Mix(Mix(Str(0x4556UL, e.KindText), e.Tick), e.A), e.B), 1);
                case ReloadMessage r:
                    return Mix(Mix(Str(0x524CUL, r.Hash), r.Beat), r.Tick);
                default:
                    return Fnv(msg, off, len);
            }
        }

        private static ulong Mix(ulong h, long v)
        {
            for (var i = 0; i < 8; i++)
            {
                h ^= (byte)(v >> (8 * i));
                h *= 1099511628211UL;
            }

            return h;
        }

        private static ulong Str(ulong h, string s)
        {
            h ^= 14695981039346656037UL;
            if (s != null)
                foreach (var c in s)
                {
                    h ^= c;
                    h *= 1099511628211UL;
                }

            return h * 1099511628211UL;
        }

        private static ulong Fnv(byte[] s, int off, int len)
        {
            var h = 14695981039346656037UL;
            for (var i = off; i < off + len; i++)
            {
                h ^= s[i];
                h *= 1099511628211UL;
            }

            return h;
        }
    }
}
