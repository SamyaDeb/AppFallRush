using System;
using System.Collections.Generic;
using System.Text;
using System.Threading;

namespace FallRush.Mobile.Watch
{
    /// <summary>
    /// M2: the spectator messages received from the League gateway's <c>/v1/watch</c> stream, queued for the main thread
    /// in W6's record format (arena-w6 <c>Arena/Core/IArenaFrameSource.cs</c>, W6-02), so the phone's feed can back W6's
    /// <c>IArenaFrameSource</c> unchanged once that code is merged:
    /// <c>[i32 len][i32 connGen][f64 recvMs][len bytes: the UTF-8 text of ONE gateway message]</c>, little-endian.
    /// Thread-safe: the socket thread enqueues, the main thread drains. Also tracks <see cref="LastBeat"/> (the last beat
    /// whose <c>verify</c> / <c>reload</c> arrived: the resume point). Bounded: past <see cref="MaxQueued"/> messages or
    /// <see cref="MaxQueuedBytes"/> the oldest are dropped (a stalled main thread or a flooding gateway must not grow
    /// memory; the stream's own resume refills a gap). <c>recvMs</c> is Unix-epoch milliseconds (W6's clock base).
    /// </summary>
    public sealed class ArenaFeedQueue
    {
        public const int HeaderBytes = 16;
        public const int MaxQueued = 20000;
        public const int MaxMessageBytes = 1 << 20;
        public const long MaxQueuedBytes = 32L << 20;
        private long _bytes;

        private readonly object _lock = new object();
        private readonly Queue<(int gen, double at, byte[] utf8)> _q = new Queue<(int, double, byte[])>();
        private int _lastBeat = -1;
        public long Received, Dropped;
        private long _oversized;
        public long Oversized => Interlocked.Read(ref _oversized);
        public void CountOversized() => Interlocked.Increment(ref _oversized);

        public int LastBeat
        {
            get { lock (_lock) return _lastBeat; }
        }

        public int Count
        {
            get { lock (_lock) return _q.Count; }
        }

        public void Enqueue(int connGen, double recvMs, byte[] utf8, int len)
        {
            if (len <= 0)
                return;
            if (len > MaxMessageBytes)
            {
                CountOversized();
                return;
            }

            var copy = new byte[len];
            Buffer.BlockCopy(utf8, 0, copy, 0, len);
            var beat = CompleteBeatOf(copy);
            lock (_lock)
            {
                Received++;
                if (beat > _lastBeat)
                    _lastBeat = beat;
                _q.Enqueue((connGen, recvMs, copy));
                _bytes += copy.Length;
                while (_q.Count > MaxQueued || _bytes > MaxQueuedBytes)
                {
                    _bytes -= _q.Dequeue().utf8.Length;
                    Dropped++;
                }
            }
        }

        public void Enqueue(int connGen, double recvMs, string text)
        {
            var b = Encoding.UTF8.GetBytes(text);
            Enqueue(connGen, recvMs, b, b.Length);
        }

        /// <summary>Copies whole records (at most <paramref name="maxMsgs"/>) into <paramref name="buf"/>; returns the bytes
        /// written. A record that does not fit stays queued; when the FIRST record is larger than the whole buffer, the
        /// result is −(its size) and it stays queued, so the caller can grow its buffer (W6-02 contract).</summary>
        public int Drain(byte[] buf, int cap, int maxMsgs)
        {
            var o = 0;
            lock (_lock)
            {
                while (_q.Count > 0 && maxMsgs-- > 0)
                {
                    var (gen, at, utf8) = _q.Peek();
                    var need = HeaderBytes + utf8.Length;
                    if (need > cap && o == 0)
                        return -need;
                    if (o + need > cap)
                        break;
                    _q.Dequeue();
                    _bytes -= utf8.Length;
                    WriteI32(buf, o, utf8.Length);
                    WriteI32(buf, o + 4, gen);
                    var bits = BitConverter.DoubleToInt64Bits(at);
                    for (var i = 0; i < 8; i++)
                        buf[o + 8 + i] = (byte)(bits >> (8 * i));
                    Buffer.BlockCopy(utf8, 0, buf, o + HeaderBytes, utf8.Length);
                    o += need;
                }
            }

            return o;
        }

        /// <summary>Walks records written by <see cref="Drain"/>.</summary>
        public static IEnumerable<(int gen, double at, string text)> Records(byte[] buf, int len)
        {
            for (var o = 0; o + HeaderBytes <= len;)
            {
                var n = ReadI32(buf, o);
                var gen = ReadI32(buf, o + 4);
                long bits = 0;
                for (var i = 0; i < 8; i++)
                    bits |= (long)buf[o + 8 + i] << (8 * i);
                if (n < 0 || o + HeaderBytes + n > len)
                    yield break;
                yield return (gen, BitConverter.Int64BitsToDouble(bits), Encoding.UTF8.GetString(buf, o + HeaderBytes, n));
                o += HeaderBytes + n;
            }
        }

        /// <summary>The beat of a <c>verify</c> / <c>reload</c> message (the beat is then complete), else −1. A cheap
        /// scan (no JSON parse on the socket thread); the main thread parses properly.</summary>
        public static int CompleteBeatOf(byte[] utf8)
        {
            // key order is not fixed (the recordings sort keys; world_bytes can be KBs): look at the first 8 KB
            var s = Encoding.UTF8.GetString(utf8, 0, Math.Min(utf8.Length, 8192));
            if (s.IndexOf("\"t\":\"verify\"", StringComparison.Ordinal) < 0 && s.IndexOf("\"t\":\"reload\"", StringComparison.Ordinal) < 0)
                return -1;
            var i = s.IndexOf("\"beat\":", StringComparison.Ordinal);
            if (i < 0)
                return -1;
            i += 7;
            var v = 0;
            var any = false;
            while (i < s.Length && s[i] >= '0' && s[i] <= '9' && v < 100000000)
            {
                v = v * 10 + (s[i++] - '0');
                any = true;
            }
            return any ? v : -1;
        }

        private static void WriteI32(byte[] b, int o, int v)
        {
            b[o] = (byte)v;
            b[o + 1] = (byte)(v >> 8);
            b[o + 2] = (byte)(v >> 16);
            b[o + 3] = (byte)(v >> 24);
        }

        private static int ReadI32(byte[] b, int o) => b[o] | (b[o + 1] << 8) | (b[o + 2] << 16) | (b[o + 3] << 24);
    }
}
