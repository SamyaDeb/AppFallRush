using System;
using System.Collections.Generic;

namespace FallRush.Arena
{
    /// <summary>
    /// The last <see cref="KeepBeats"/> beats of frames, as one gap-free sequence: frame k has <c>Seq</c> = k and plays
    /// at seq / 30 s, whatever its tick (ticks may reset at a round; the gateway's (beat, tick) order is the play order).
    /// <list type="bullet">
    /// <item>Dedupe: a frame whose (beat, tick) is not after the newest is ignored.</item>
    /// <item>Reload (P0, the chain wins): frames of that beat after <c>reload.tick</c> are dropped, the beat is marked
    /// corrected and the sequence continues from the last kept frame (seqs of dropped frames are reused).</item>
    /// <item>Epochs come from <see cref="ArenaStream"/> (round start, reload, snapshot, reconnect); interpolation never
    /// blends across them.</item>
    /// <item>Frames are copied from the pooled <see cref="FrameRec"/> into recycled <see cref="ArenaFrame"/>s: no
    /// allocation once the pool is warm.</item>
    /// </list>
    /// </summary>
    public sealed class FrameBuffer
    {
        public const int KeepBeats = 10;

        private readonly List<ArenaFrame> _frames = new List<ArenaFrame>(2048);
        private long _firstSeq;
        private readonly List<(int beat, long firstSeq)> _beats = new List<(int, long)>(KeepBeats + 2);
        private readonly HashSet<int> _corrected = new HashSet<int>();
        private readonly Stack<ArenaFrame> _pool = new Stack<ArenaFrame>(256);

        /// <summary>Seq of the oldest buffered frame.</summary>
        public long FirstSeq => _firstSeq;
        /// <summary>One past the newest frame's seq.</summary>
        public long EndSeq => _firstSeq + _frames.Count;
        public int Count => _frames.Count;
        public bool IsEmpty => _frames.Count == 0;
        public ArenaFrame Newest => _frames.Count > 0 ? _frames[_frames.Count - 1] : null;
        public ArenaFrame Oldest => _frames.Count > 0 ? _frames[0] : null;
        public int NewestBeat => _beats.Count > 0 ? _beats[_beats.Count - 1].beat : -1;
        /// <summary>Total frames dropped by reloads.</summary>
        public int Dropped { get; private set; }

        /// <summary>The frame at <paramref name="seq"/>, or null outside the buffer.</summary>
        public ArenaFrame Get(long seq)
        {
            var i = seq - _firstSeq;
            return i >= 0 && i < _frames.Count ? _frames[(int)i] : null;
        }

        /// <summary>Appends a copy of the frame; false when it is a duplicate / out of order.</summary>
        public bool Add(in FrameRec r)
        {
            var last = Newest;
            if (last != null && (r.Beat < last.Beat || (r.Beat == last.Beat && r.Tick <= last.Tick)))
                return false;
            var f = _pool.Count > 0 ? _pool.Pop() : new ArenaFrame();
            f.CopyFrom(in r);
            f.Seq = EndSeq;
            if (_beats.Count == 0 || _beats[_beats.Count - 1].beat != f.Beat)
                _beats.Add((f.Beat, f.Seq));
            _frames.Add(f);
            Prune();
            return true;
        }

        private void Prune()
        {
            var newest = NewestBeat;
            var cut = 0;
            while (cut < _beats.Count && _beats[cut].beat <= newest - KeepBeats)
                cut++;
            if (cut == 0)
                return;
            var firstKept = cut < _beats.Count ? _beats[cut].firstSeq : EndSeq;
            var n = (int)(firstKept - _firstSeq);
            for (var i = 0; i < n; i++)
                _pool.Push(_frames[i]);
            _frames.RemoveRange(0, n);
            _firstSeq = firstKept;
            _beats.RemoveRange(0, cut);
            _corrected.RemoveWhere(b => b <= newest - KeepBeats);
        }

        /// <summary>Applies a <c>reload</c>: drops that beat's frames after <paramref name="tick"/> (and any later frame);
        /// marks the beat corrected. Returns the number of frames dropped.</summary>
        public int ApplyReload(int beat, int tick)
        {
            _corrected.Add(beat);
            var keep = _frames.Count;
            while (keep > 0)
            {
                var f = _frames[keep - 1];
                if (f.Beat > beat || (f.Beat == beat && f.Tick > tick))
                    keep--;
                else
                    break;
            }

            var dropped = _frames.Count - keep;
            if (dropped > 0)
            {
                for (var i = keep; i < _frames.Count; i++)
                    _pool.Push(_frames[i]);
                _frames.RemoveRange(keep, dropped);
                var end = EndSeq;
                while (_beats.Count > 0 && _beats[_beats.Count - 1].firstSeq >= end)
                    _beats.RemoveAt(_beats.Count - 1);
                Dropped += dropped;
            }

            return dropped;
        }

        public bool IsCorrected(int beat) => _corrected.Contains(beat);

        /// <summary>Seq of the first frame of <paramref name="beat"/>, −1 when not buffered.</summary>
        public long BeatStartSeq(int beat)
        {
            for (var i = _beats.Count - 1; i >= 0; i--)
                if (_beats[i].beat == beat)
                    return _beats[i].firstSeq;
            return -1;
        }

        /// <summary>Seq of the last frame of <paramref name="beat"/>, −1 when not buffered.</summary>
        public long BeatEndSeq(int beat)
        {
            for (var i = _beats.Count - 1; i >= 0; i--)
                if (_beats[i].beat == beat)
                    return (i + 1 < _beats.Count ? _beats[i + 1].firstSeq : EndSeq) - 1;
            return -1;
        }

        /// <summary>Seq of the first frame of the beat that contains <paramref name="seq"/>.</summary>
        public long BeatStartOf(long seq)
        {
            for (var i = _beats.Count - 1; i >= 0; i--)
                if (_beats[i].firstSeq <= seq)
                    return _beats[i].firstSeq;
            return _firstSeq;
        }

        /// <summary>Result of <see cref="FindSeqByTick"/>: the event's frame is older than every buffered frame (pruned, or
        /// never kept); it must not resolve to the oldest kept frame.</summary>
        public const long Gone = -2;

        /// <summary>
        /// The buffer seq of an event's frame by its tick (frame ticks are global and only grow, so no epoch is needed):
        /// the first frame with Tick ≥ <paramref name="tick"/>. −1 when no such frame arrived yet; <see cref="Gone"/> when
        /// the tick is before the oldest buffered frame.
        /// </summary>
        public long FindSeqByTick(int tick)
        {
            if (_frames.Count == 0 || _frames[_frames.Count - 1].Tick < tick)
                return -1;
            if (_frames[0].Tick > tick)
                return Gone;
            var found = -1L;
            for (var i = _frames.Count - 1; i >= 0 && _frames[i].Tick >= tick; i--)
                found = _frames[i].Seq;
            return found;
        }

        public void Clear()
        {
            _firstSeq = EndSeq;
            foreach (var f in _frames)
                _pool.Push(f);
            _frames.Clear();
            _beats.Clear();
            _corrected.Clear();
        }

        /// <summary>Clamps a seq into the buffer.</summary>
        public long Clamp(long seq) => _frames.Count == 0 ? _firstSeq : Math.Max(_firstSeq, Math.Min(EndSeq - 1, seq));
    }
}
