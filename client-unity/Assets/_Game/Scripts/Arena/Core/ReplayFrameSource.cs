using System;
using System.Collections.Generic;
using System.Text;

namespace FallRush.Arena
{
    /// <summary>
    /// An <see cref="IArenaFrameSource"/> that plays a recorded stream (tools/arena-frames/rec/*.jsonl, one
    /// <c>{"at": ms, "m": message}</c> per line) with its recorded timing, for tests and the editor. Time comes from the
    /// injected <see cref="IArenaClock"/>; each record's recvMs is its scheduled time (start + at / <see cref="Speed"/>),
    /// so results do not depend on how often Drain is called. Malformed lines are skipped (a recording that is still
    /// growing may end mid-line).
    /// <para><see cref="Connect"/>: <c>url</c> is ignored; <c>fromBeat</c> ≥ 0 skips beat-bearing messages of earlier
    /// beats, as the server's ring would. <see cref="SimulateReconnect"/> emulates a drop + resume: a new ConnGen, the
    /// snapshot again (patched to the open beat and current map, as the server's would be), then every already released message from the first one of beat ≥ <see cref="LastBeat"/> (the
    /// server replays its ring byte for byte) — <see cref="ArenaStream"/> must de-duplicate it.</para>
    /// </summary>
    public sealed class ReplayFrameSource : IArenaFrameSource
    {
        private struct Line
        {
            public double AtMs;
            public int Start, End;
            public int Beat; // −1 when the message has no beat
            public int MapKey; // round_start only, else −1
        }

        private readonly byte[] _text;
        private readonly List<Line> _lines = new List<Line>();
        private readonly IArenaClock _clock;
        private readonly ArenaRecordQueue _queue = new ArenaRecordQueue();
        private int _next;
        private double _t0;
        private int _fromBeat = -1;
        private int _snapshotLine = -1;
        private int _lastReleasedBeat = -1;
        private int _lastMap = -1;

        private static string ModeText(ArenaMode m) => m switch { ArenaMode.Race => "race", ArenaMode.Survival => "survival", ArenaMode.Skill => "skill", ArenaMode.Final => "final", _ => "none" };

        public double Speed = 1.0;
        public ArenaLinkState State { get; private set; } = ArenaLinkState.Idle;
        public int LastBeat => _queue.LastBeat;
        public int ConnGen => _queue.ConnGen;
        public int LineCount => _lines.Count;
        public int SkippedLines { get; private set; }
        /// <summary>Every line was released (and drained or still queued).</summary>
        public bool Exhausted => _next >= _lines.Count;
        public double DurationMs => _lines.Count > 0 ? _lines[_lines.Count - 1].AtMs : 0;
        public double StartMs => _t0;

        public ReplayFrameSource(string jsonl, IArenaClock clock) : this(Encoding.UTF8.GetBytes(jsonl ?? string.Empty), clock)
        {
        }

        public ReplayFrameSource(byte[] jsonlUtf8, IArenaClock clock)
        {
            _clock = clock ?? throw new ArgumentNullException(nameof(clock));
            _text = jsonlUtf8 ?? Array.Empty<byte>();
            var probe = new FrameRec();
            var parser = new ArenaParser();
            var start = 0;
            while (start < _text.Length)
            {
                var nl = Array.IndexOf(_text, (byte)'\n', start);
                var end = nl < 0 ? _text.Length : nl;
                if (end > start)
                {
                    if (ArenaParser.ParseRecordLine(_text, start, end - start, out var at, out var ms, out var me))
                    {
                        var t = parser.Parse(_text, ms, me - ms, ref probe, out var m);
                        var beat = t == ArenaMessageType.Frame ? probe.Beat : BeatOf(m);
                        if (t == ArenaMessageType.Snapshot && _snapshotLine < 0)
                            _snapshotLine = _lines.Count;
                        var mk = m is EventMessage e && e.Kind == EventKind.RoundStart ? e.MapKey : -1;
                        _lines.Add(new Line { AtMs = at, Start = ms, End = me, Beat = beat, MapKey = mk });
                    }
                    else if (!IsBlank(_text, start, end))
                        SkippedLines++;
                }

                start = end + 1;
            }
        }

        private static bool IsBlank(byte[] b, int s, int e)
        {
            for (var i = s; i < e; i++)
                if (b[i] != ' ' && b[i] != '\r' && b[i] != '\t')
                    return false;
            return true;
        }

        public void Connect(string url, int fromBeat)
        {
            _queue.Clear();
            _queue.NewConnection();
            _next = 0;
            _lastReleasedBeat = _lastMap = -1;
            _fromBeat = fromBeat;
            _t0 = _clock.NowMs;
            State = ArenaLinkState.Live;
        }

        public void Resume(int beat) => SimulateReconnect(beat, newConnection: false);

        public void Close() => State = ArenaLinkState.Closed;

        /// <summary>A drop and resume (see the class summary). <paramref name="fromBeat"/> &lt; 0 = <see cref="LastBeat"/>.</summary>
        public void SimulateReconnect(int fromBeat = -1, bool newConnection = true)
        {
            if (State != ArenaLinkState.Live)
                return;
            if (newConnection)
                _queue.NewConnection();
            var from = fromBeat >= 0 ? fromBeat : Math.Max(0, LastBeat);
            var now = _clock.NowMs;
            if (_snapshotLine >= 0)
            {
                // the server's snapshot is of NOW: the recording's first snapshot with the open beat and the map of
                // the last released round_start
                var sl = _lines[_snapshotLine];
                var snap = Encoding.UTF8.GetString(_text, sl.Start, sl.End - sl.Start);
                snap = SetValue(snap, "beat", (Math.Max(from, _lastReleasedBeat)).ToString(System.Globalization.CultureInfo.InvariantCulture));
                if (_lastMap >= 0)
                {
                    var round = MapKeys.RoundOf(_lastMap);
                    snap = SetValue(snap, "map_key", _lastMap.ToString(System.Globalization.CultureInfo.InvariantCulture));
                    snap = SetValue(snap, "round", round.ToString(System.Globalization.CultureInfo.InvariantCulture));
                    snap = SetValue(snap, "round_name", "\"" + MapKeys.RoundNames[round] + "\"");
                    snap = SetValue(snap, "mode", "\"" + ModeText(MapKeys.ModeOf(_lastMap)) + "\"");
                }

                var b = Encoding.UTF8.GetBytes(snap);
                _queue.Enqueue(b, 0, b.Length, now);
            }
            var first = -1;
            for (var i = 0; i < _next; i++)
            {
                if (_lines[i].Beat >= from)
                {
                    first = i;
                    break;
                }
            }

            if (first < 0)
                return;
            for (var i = first; i < _next; i++)
                if (i != _snapshotLine)
                    Push(_lines[i], now);
        }

        private void Push(in Line l, double recvMs) => _queue.Enqueue(_text, l.Start, l.End - l.Start, recvMs);

        /// <summary>Releases every line due by now into the queue, then drains it.</summary>
        public int Drain(byte[] buf, int cap, int maxMsgs)
        {
            if (State == ArenaLinkState.Live)
            {
                var speed = Math.Max(1e-6, Speed);
                var due = (_clock.NowMs - _t0) * speed;
                while (_next < _lines.Count && _lines[_next].AtMs <= due)
                {
                    var l = _lines[_next++];
                    if (_fromBeat >= 0 && l.Beat >= 0 && l.Beat < _fromBeat)
                        continue;
                    Push(l, _t0 + l.AtMs / speed);
                    if (l.Beat > _lastReleasedBeat)
                        _lastReleasedBeat = l.Beat;
                    if (l.MapKey >= 0)
                        _lastMap = l.MapKey;
                }
            }

            return _queue.Drain(buf, cap, maxMsgs);
        }

        /// <summary>Replaces the first <c>"key":value</c> (a number or a plain string) of a flat JSON text. (No Regex:
        /// it would add to the WebGL build.)</summary>
        internal static string SetValue(string json, string key, string raw)
        {
            var k = "\"" + key + "\":";
            var i = json.IndexOf(k, StringComparison.Ordinal);
            if (i < 0)
                return json;
            var v = i + k.Length;
            var e = v;
            if (e < json.Length && json[e] == '"')
            {
                e = json.IndexOf('"', e + 1);
                if (e < 0)
                    return json;
                e++;
            }
            else
            {
                while (e < json.Length && json[e] != ',' && json[e] != '}')
                    e++;
            }

            return json.Substring(0, v) + raw + json.Substring(e);
        }

        private static int BeatOf(ArenaMessage m)
        {
            switch (m)
            {
                case BeatMessage b: return b.Beat;
                case VerifyMessage v: return v.Beat;
                case ReloadMessage r: return r.Beat;
                case ChainMessage c: return c.Beat;
                default: return -1;
            }
        }
    }
}
