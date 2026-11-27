using System;

namespace FallRush.Arena
{
    public enum ArenaLinkState : byte
    {
        /// <summary>Not connected yet.</summary>
        Idle = 0,
        Connecting,
        Live,
        /// <summary>The socket dropped; the source is backing off and will reconnect + resume by itself.</summary>
        Reconnecting,
        /// <summary><see cref="IArenaFrameSource.Close"/> was called, or the stream ended for good.</summary>
        Closed,
    }

    /// <summary>
    /// Where spectator messages come from: the WebGL source (the socket lives in <c>arena-bridge.js</c>, outside Unity's
    /// loop; the jslib copies records into the buffer), the Android source (<c>ClientWebSocket</c> on a background task),
    /// and <see cref="ReplayFrameSource"/> (recorded JSONL; tests / editor).
    /// <para><b>Bytes only, pull, main thread.</b> The view calls <see cref="Drain"/> from Update; the source copies whole
    /// records of the messages received since the last call. Pull, because the Android socket receives on a pool thread
    /// and the WebGL bridge outside the frame loop: a queue drained on the main thread is the one shape both have.
    /// Bytes, because parsing then happens once, in one place (<see cref="ArenaStream"/>), with one UTF-8 parser, and
    /// the WebGL path needs no JS-side JSON work or string marshalling.</para>
    /// <para><b>Record format</b> (little-endian, packed, see <see cref="ArenaRecords"/>):
    /// <c>[i32 len][i32 connGen][f64 recvMs][len bytes: the UTF-8 text of ONE gateway message, exactly as received]</c>.</para>
    /// <para><b>Requirements on implementations</b> (the core does none of this):</para>
    /// <list type="bullet">
    /// <item><see cref="Connect"/> opens <c>{url}/v1/watch/{world}?from_beat=b</c> (<see cref="ArenaUrls.Watch"/>; the url
    /// passed in is the full watch url without the query, or build it with that helper).</item>
    /// <item>On a drop: <see cref="ArenaLinkState.Reconnecting"/>, reconnect forever with exponential backoff
    /// (<see cref="ArenaUrls.BackoffSeconds"/>: 0.25 s doubling, capped at ~5 s, jittered), resuming with
    /// <c>from_beat = LastBeat</c>; increment <see cref="ConnGen"/> on every (re)connect. Keep received messages in the
    /// queue (the ring) until drained.</item>
    /// <item><see cref="LastBeat"/> = the last beat whose <c>verify</c> or <c>reload</c> was received
    /// (<see cref="ArenaRecords.CompleteBeatOf"/>), −1 none.</item>
    /// <item>Never pause on app background / hidden tab (doc 08 §1); keep receiving, the playback catches up.</item>
    /// <item>Read-only: nothing is sent except <c>{"t":"resume","beat":b}</c> (<see cref="Resume"/>).</item>
    /// <item>De-duplication of a resume's replayed ring is <see cref="ArenaStream"/>'s job, not the source's.</item>
    /// </list>
    /// <see cref="ArenaRecordQueue"/> implements the queue, the record format and LastBeat for every source.
    /// </summary>
    public interface IArenaFrameSource
    {
        ArenaLinkState State { get; }

        /// <summary>The last beat fully received (its <c>verify</c> / <c>reload</c> arrived), −1 none: the resume point.</summary>
        int LastBeat { get; }

        /// <summary>Connection generation, +1 on every (re)connect.</summary>
        int ConnGen { get; }

        /// <summary>Opens the stream (<paramref name="fromBeat"/> &lt; 0 = server default: its current beat − 1).</summary>
        void Connect(string url, int fromBeat);

        /// <summary>Asks the server to replay from <paramref name="beat"/> on the open socket (<c>{"t":"resume"}</c>).</summary>
        void Resume(int beat);

        /// <summary>Closes for good (<see cref="ArenaLinkState.Closed"/>); no reconnect.</summary>
        void Close();

        /// <summary>
        /// Copies whole records (oldest first) into <paramref name="buf"/>[0, <paramref name="cap"/>), at most
        /// <paramref name="maxMsgs"/>. Returns the bytes written (0 = nothing waiting). When the next record alone is larger
        /// than <paramref name="cap"/>, nothing is written and the result is −(its size): grow the buffer and call again.
        /// </summary>
        int Drain(byte[] buf, int cap, int maxMsgs);
    }

    /// <summary>
    /// Injected time, so playback is testable and not tied to Unity's Time. <b>Time base: Unix epoch milliseconds</b>,
    /// the same base as every record's recvMs — WebGL: <c>performance.timeOrigin + performance.now()</c> (the jslib's
    /// <c>ar_now()</c>, used for both); Android / editor / desktop: <see cref="SystemClock"/>
    /// (<c>DateTimeOffset.UtcNow</c>), which the ClientWebSocket source must also use to stamp recvMs. A clock in another
    /// base makes every frame look days old or in the future; <see cref="ArenaSession"/> reports that loudly
    /// (<see cref="ArenaSession.ClockBaseMismatch"/>, <see cref="ArenaSession.OnDiagnostic"/>). Tests may use any base
    /// as long as clock and recvMs share it (<see cref="ManualClock"/> with <see cref="ReplayFrameSource"/>).
    /// </summary>
    public interface IArenaClock
    {
        double NowMs { get; }
    }

    /// <summary>Unix epoch ms from <c>DateTimeOffset.UtcNow</c> (sub-ms resolution) — for every non-WebGL platform.</summary>
    public sealed class SystemClock : IArenaClock
    {
        public static readonly SystemClock Instance = new SystemClock();
        private static readonly long EpochTicks = new DateTimeOffset(1970, 1, 1, 0, 0, 0, TimeSpan.Zero).UtcTicks;

        public double NowMs => (DateTimeOffset.UtcNow.UtcTicks - EpochTicks) / (double)TimeSpan.TicksPerMillisecond;
    }

    /// <summary>A settable clock for tests and replays.</summary>
    public sealed class ManualClock : IArenaClock
    {
        public double NowMs { get; set; }
        public void Advance(double ms) => NowMs += ms;
    }

    /// <summary>
    /// Receives parsed messages from <see cref="ArenaStream"/> in wire order. <see cref="OnFrame"/>'s record is pooled
    /// (copy what you keep). <see cref="OnOther"/> takes forward-compatible types (radio, chaos) and future ones.
    /// </summary>
    public interface IArenaSink
    {
        void OnSnapshot(SnapshotMessage m);
        void OnFrame(in FrameRec f);
        void OnEvent(EventMessage m);
        void OnBeat(BeatMessage m);
        void OnVerify(VerifyMessage m);
        void OnReload(ReloadMessage m);
        void OnChain(ChainMessage m);
        void OnCaster(CasterMessage m);
        void OnMarket(MarketMessage m);
        void OnOther(ArenaMessage m);
    }

    public static class ArenaUrls
    {
        /// <summary><c>{baseUrl}/v1/watch/{world}[?from_beat=b]</c>.</summary>
        public static string Watch(string baseUrl, string world, int fromBeat)
        {
            var b = (baseUrl ?? string.Empty).TrimEnd('/');
            var u = b + "/v1/watch/" + Uri.EscapeDataString(world ?? string.Empty);
            return fromBeat >= 0 ? u + "?from_beat=" + fromBeat : u;
        }

        /// <summary>Appends / replaces <c>from_beat</c> on a watch url.</summary>
        public static string WithFromBeat(string watchUrl, int fromBeat)
        {
            var u = watchUrl ?? string.Empty;
            var q = u.IndexOf("?from_beat=", StringComparison.Ordinal);
            if (q >= 0)
                u = u.Substring(0, q);
            return fromBeat >= 0 ? u + "?from_beat=" + fromBeat : u;
        }

        /// <summary>Backoff before reconnect attempt <paramref name="attempt"/> (0-based): 0.25 s · 2^n, capped at
        /// <paramref name="capSeconds"/>; <paramref name="jitter01"/> ∈ [0, 1) adds up to 20 % (cap included).</summary>
        public static double BackoffSeconds(int attempt, double jitter01 = 0, double capSeconds = 5.0)
        {
            var s = 0.25 * Math.Pow(2, Math.Min(Math.Max(attempt, 0), 10));
            s = Math.Min(s, capSeconds / 1.2);
            return s * (1.0 + 0.2 * Math.Max(0, Math.Min(0.999, jitter01)));
        }
    }

    /// <summary>The record format of <see cref="IArenaFrameSource.Drain"/>.</summary>
    public static class ArenaRecords
    {
        public const int HeaderBytes = 16;

        public static void WriteHeader(byte[] buf, int at, int len, int connGen, double recvMs)
        {
            WriteI32(buf, at, len);
            WriteI32(buf, at + 4, connGen);
            var bits = BitConverter.DoubleToInt64Bits(recvMs);
            WriteI32(buf, at + 8, (int)bits);
            WriteI32(buf, at + 12, (int)(bits >> 32));
        }

        public static void ReadHeader(byte[] buf, int at, out int len, out int connGen, out double recvMs)
        {
            len = ReadI32(buf, at);
            connGen = ReadI32(buf, at + 4);
            var lo = (uint)ReadI32(buf, at + 8);
            var hi = (long)ReadI32(buf, at + 12);
            recvMs = BitConverter.Int64BitsToDouble((hi << 32) | lo);
        }

        public static void WriteI32(byte[] b, int at, int v)
        {
            b[at] = (byte)v;
            b[at + 1] = (byte)(v >> 8);
            b[at + 2] = (byte)(v >> 16);
            b[at + 3] = (byte)(v >> 24);
        }

        public static int ReadI32(byte[] b, int at) => b[at] | (b[at + 1] << 8) | (b[at + 2] << 16) | (b[at + 3] << 24);

        private static readonly byte[] Verify = { (byte)'v', (byte)'e', (byte)'r', (byte)'i', (byte)'f', (byte)'y' };
        private static readonly byte[] Reload = { (byte)'r', (byte)'e', (byte)'l', (byte)'o', (byte)'a', (byte)'d' };

        /// <summary>The beat of a <c>verify</c> / <c>reload</c> message, else −1 (for a source's <c>LastBeat</c>). Cheap: a
        /// byte search rules out everything else before any parsing.</summary>
        public static int CompleteBeatOf(byte[] msg, int off, int len)
        {
            if (IndexOf(msg, off, len, Verify) < 0 && IndexOf(msg, off, len, Reload) < 0)
                return -1;
            var r = new ArenaJson(msg, off, len);
            try
            {
                var isComplete = false;
                var beat = -1;
                r.BeginObject();
                while (r.NextKey(out var k))
                {
                    if (r.KeyIs(k, "t"))
                    {
                        r.ReadStringToken(out var s, out var l, out _);
                        isComplete = l == 6 && (IndexOf(msg, s, l, Verify) == s || IndexOf(msg, s, l, Reload) == s);
                    }
                    else if (r.KeyIs(k, "beat"))
                        beat = r.ReadInt(-1);
                    else
                        r.SkipValue();
                }

                return isComplete ? beat : -1;
            }
            catch (ArenaJsonException)
            {
                return -1;
            }
        }

        private static int IndexOf(byte[] h, int off, int len, byte[] n)
        {
            var end = off + len - n.Length;
            for (var i = off; i <= end; i++)
            {
                var j = 0;
                while (j < n.Length && h[i + j] == n[j])
                    j++;
                if (j == n.Length)
                    return i;
            }

            return -1;
        }
    }

    /// <summary>
    /// The receive queue every source can use: thread-safe <see cref="Enqueue"/> (socket thread / jslib callback) and
    /// <see cref="Drain"/> (main thread) in the <see cref="ArenaRecords"/> format; tracks <see cref="LastBeat"/> and
    /// <see cref="ConnGen"/>.
    /// </summary>
    public sealed class ArenaRecordQueue
    {
        private readonly object _lock = new object();
        private byte[] _buf = new byte[64 * 1024];
        private int _r, _w, _count;
        private int _lastBeat = -1;
        private int _connGen;

        public int LastBeat { get { lock (_lock) return _lastBeat; } }
        public int ConnGen { get { lock (_lock) return _connGen; } }
        public int Count { get { lock (_lock) return _count; } }
        public int BytesQueued { get { lock (_lock) return _w - _r; } }

        /// <summary>Call on every (re)connect; returns the new generation.</summary>
        public int NewConnection()
        {
            lock (_lock)
                return ++_connGen;
        }

        public void Enqueue(byte[] msg, int off, int len, double recvMs)
        {
            var cb = ArenaRecords.CompleteBeatOf(msg, off, len);
            lock (_lock)
            {
                var need = ArenaRecords.HeaderBytes + len;
                if (_w + need > _buf.Length)
                {
                    var live = _w - _r;
                    if (live + need > _buf.Length)
                    {
                        var nb = new byte[Math.Max(_buf.Length * 2, live + need)];
                        Buffer.BlockCopy(_buf, _r, nb, 0, live);
                        _buf = nb;
                    }
                    else
                    {
                        Buffer.BlockCopy(_buf, _r, _buf, 0, live);
                    }

                    _w = live;
                    _r = 0;
                }

                ArenaRecords.WriteHeader(_buf, _w, len, _connGen, recvMs);
                Buffer.BlockCopy(msg, off, _buf, _w + ArenaRecords.HeaderBytes, len);
                _w += need;
                _count++;
                if (cb > _lastBeat)
                    _lastBeat = cb;
            }
        }

        public int Drain(byte[] buf, int cap, int maxMsgs)
        {
            lock (_lock)
            {
                var written = 0;
                var n = 0;
                cap = Math.Min(cap, buf.Length);
                while (_r < _w && n < maxMsgs)
                {
                    var len = ArenaRecords.ReadI32(_buf, _r);
                    var size = ArenaRecords.HeaderBytes + len;
                    if (written + size > cap)
                    {
                        if (written == 0)
                            return -size;
                        break;
                    }

                    Buffer.BlockCopy(_buf, _r, buf, written, size);
                    written += size;
                    _r += size;
                    _count--;
                    n++;
                }

                if (_r == _w)
                    _r = _w = 0;
                return written;
            }
        }

        public void Clear()
        {
            lock (_lock)
            {
                _r = _w = _count = 0;
            }
        }
    }
}
