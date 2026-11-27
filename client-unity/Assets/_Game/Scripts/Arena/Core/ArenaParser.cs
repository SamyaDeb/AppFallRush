using System;
using System.Collections.Generic;
using System.Text;

namespace FallRush.Arena
{
    /// <summary>
    /// Parses one gateway message (UTF-8 JSON bytes, as received) into a pooled <see cref="FrameRec"/> (frames: no
    /// allocation) or a message object (everything else: rare). Key order does not matter (serde_json sorts keys, so
    /// <c>"t"</c> usually comes last): the object is read once into a scratch record, then built. Unknown <c>t</c> values
    /// and unknown keys are skipped (forward compatible). Not thread-safe: one instance per thread.
    /// </summary>
    public sealed class ArenaParser
    {
        /// <summary>Messages that failed to parse (malformed) since construction.</summary>
        public int Errors;
        /// <summary>Well-formed messages with an unknown <c>t</c> (ignored) since construction.</summary>
        public int Ignored;

        private static readonly string[] Types = { "snapshot", "frame", "event", "beat", "chain", "verify", "reload", "caster", "market", "radio", "say", "chaos" };
        private static readonly ArenaMessageType[] TypeOf =
        {
            ArenaMessageType.Snapshot, ArenaMessageType.Frame, ArenaMessageType.Event, ArenaMessageType.Beat, ArenaMessageType.Chain, ArenaMessageType.Verify,
            ArenaMessageType.Reload, ArenaMessageType.Caster, ArenaMessageType.Market, ArenaMessageType.Radio, ArenaMessageType.Radio, ArenaMessageType.Chaos,
        };

        private static readonly string[] EventKinds = { "checkpoint", "qualify", "eliminate", "fall", "star", "round_end", "finish", "round_start", "champion", "bump", "chaos", "lid_open", "near_miss" };
        private static readonly EventKind[] EventKindOf =
        {
            EventKind.Checkpoint, EventKind.Qualify, EventKind.Eliminate, EventKind.Fall, EventKind.Star, EventKind.RoundEnd, EventKind.Finish, EventKind.RoundStart,
            EventKind.Champion, EventKind.Bump, EventKind.Chaos, EventKind.LidOpen, EventKind.NearMiss,
        };

        private static readonly string[] ChainKinds = { "commit", "reveal", "advance", "settle", "abort", "crown" };
        private static readonly string[] CasterActions = { "focus", "call_highlight" };
        private static readonly string[] SeatKinds = { "BYTE", "HOUSE", "BOT" };
        private static readonly string[] AllKinds = Concat(EventKinds, ChainKinds);
        private static readonly string[] Common = { "decide", "league", "full", "final_only", "none", "race", "survival", "skill", "final", "Lobby" };

        private static string[] Concat(string[] a, string[] b)
        {
            var o = new string[a.Length + b.Length];
            a.CopyTo(o, 0);
            b.CopyTo(o, a.Length);
            return o;
        }

        // ---- scratch record (reset per message)
        private int _t;
        private bool _hasTick, _hasBeat, _hasA, _hasB, _hasSlot, _hasMapKey, _hasFocus, _hasRound;
        private int _tick, _beat, _a, _b, _slot, _mapKey, _focus, _round, _v;
        private bool _pending, _ok, _unverified, _resync;
        private double _deadline;
        private string _kind, _tx, _hash, _phase, _action, _highlight, _world, _match, _format, _rounds, _roundName, _mode, _from, _text, _name, _buyer;
        private byte[] _worldBytes;
        private ArenaSeat[] _seats;
        private ArenaThought[] _thoughts;
        private OddsEntry[] _odds;

        private void Reset()
        {
            _t = -1;
            _frameOut = false;
            _rec.Count = 0;
            _rec.LidsLength = -1;
            _hasTick = _hasBeat = _hasA = _hasB = _hasSlot = _hasMapKey = _hasFocus = _hasRound = false;
            _tick = _beat = _a = _b = _slot = _mapKey = _focus = _round = _v = 0;
            _pending = _ok = _unverified = _resync = false;
            _deadline = 0;
            _kind = _tx = _hash = _phase = _action = _highlight = _world = _match = _format = _rounds = _roundName = _mode = _from = _text = _name = _buyer = null;
            _worldBytes = null;
            _seats = null;
            _thoughts = null;
            _odds = null;
        }

        private bool _frameOut;
        private FrameRec _rec;

        /// <summary>
        /// Parses one message. Frames fill <paramref name="frame"/> (its arrays are allocated on first use and reused:
        /// P = 12 × 7 ints, Lids grows to the largest grid) and return <see cref="ArenaMessageType.Frame"/> with
        /// <paramref name="message"/> null. Other known types return a new message. Unknown / malformed return
        /// <see cref="ArenaMessageType.Unknown"/> (counted in <see cref="Ignored"/> / <see cref="Errors"/>).
        /// </summary>
        public ArenaMessageType Parse(byte[] utf8, int offset, int length, ref FrameRec frame, out ArenaMessage message)
        {
            message = null;
            if (frame.P == null || frame.P.Length < ArenaLimits.MaxPlayers * FrameRec.RowInts)
                frame.P = new int[ArenaLimits.MaxPlayers * FrameRec.RowInts];
            _rec = frame;
            var r = new ArenaJson(utf8, offset, length);
            try
            {
                message = ReadMessage(ref r);
            }
            catch (ArenaJsonException)
            {
                Errors++;
                frame.Lids = _rec.Lids; // keep a grown pool array
                return ArenaMessageType.Unknown;
            }

            if (_frameOut)
            {
                frame = _rec;
                return ArenaMessageType.Frame;
            }

            frame.Lids = _rec.Lids;
            return message?.Type ?? ArenaMessageType.Unknown;
        }

        /// <summary>Convenience for tests / tools: parses a message given as text.</summary>
        public ArenaMessageType Parse(string json, ref FrameRec frame, out ArenaMessage message)
        {
            var b = Encoding.UTF8.GetBytes(json ?? string.Empty);
            return Parse(b, 0, b.Length, ref frame, out message);
        }

        /// <summary>A recorded JSONL line <c>{"at": ms, "m": message}</c>: the receive time and the byte span of the
        /// message. False when the line is malformed.</summary>
        public static bool ParseRecordLine(byte[] utf8, int offset, int length, out double atMs, out int msgStart, out int msgEnd)
        {
            atMs = 0;
            msgStart = msgEnd = 0;
            var r = new ArenaJson(utf8, offset, length);
            var found = false;
            try
            {
                r.BeginObject();
                while (r.NextKey(out var k))
                {
                    if (r.KeyIs(k, "at"))
                        atMs = r.ReadDouble();
                    else if (r.KeyIs(k, "m"))
                    {
                        r.SkipValue(out msgStart, out msgEnd);
                        found = true;
                    }
                    else
                        r.SkipValue();
                }
            }
            catch (ArenaJsonException)
            {
                return false;
            }

            return found && msgEnd > msgStart;
        }

        private ArenaMessage ReadMessage(ref ArenaJson r)
        {
            Reset();
            r.BeginObject();
            while (r.NextKey(out var k))
                ReadField(ref r, k);
            if (_t < 0)
            {
                Ignored++;
                return null;
            }

            if (TypeOf[_t] == ArenaMessageType.Frame)
            {
                _rec.Tick = _tick;
                _rec.Beat = _beat;
                _rec.Pending = _pending;
                _frameOut = true;
                return null;
            }

            return Build(TypeOf[_t]);
        }

        private void ReadField(ref ArenaJson r, in ArenaJson.Key k)
        {
            // ordered roughly by frequency (frame keys first)
            switch (k.Length)
            {
                case 1:
                    if (r.KeyIs(k, "p")) { ReadPlayers(ref r); return; }
                    if (r.KeyIs(k, "t")) { r.ReadStringKnown(Types, out _t); return; }
                    if (r.KeyIs(k, "a")) { ReadActor(ref r, ref _a, ref _hasA); return; }
                    if (r.KeyIs(k, "b")) { ReadActor(ref r, ref _b, ref _hasB); return; }
                    if (r.KeyIs(k, "v")) { _v = r.ReadInt(); return; }
                    break;
                case 2:
                    if (r.KeyIs(k, "tx")) { _tx = r.ReadString(); return; }
                    if (r.KeyIs(k, "ok")) { _ok = r.ReadBool(); return; }
                    break;
                case 4:
                    if (r.KeyIs(k, "tick")) { _tick = r.ReadInt(); _hasTick = true; return; }
                    if (r.KeyIs(k, "beat")) { _hasBeat = !r.TryReadNull(); if (_hasBeat) _beat = r.ReadInt(); return; }
                    if (r.KeyIs(k, "lids")) { _rec.LidsLength = r.ReadLidNibbles(ref _rec.Lids); return; }
                    if (r.KeyIs(k, "kind")) { _kind = r.ReadStringKnown(AllKinds, out _); return; }
                    if (r.KeyIs(k, "slot")) { _hasSlot = !r.TryReadNull(); if (_hasSlot) _slot = r.ReadInt(); return; }
                    if (r.KeyIs(k, "hash")) { _hash = r.ReadString(); return; }
                    if (r.KeyIs(k, "odds")) { ReadOdds(ref r); return; }
                    if (r.KeyIs(k, "from")) { _from = r.ReadString(); return; }
                    if (r.KeyIs(k, "text")) { _text = r.ReadString(); return; }
                    if (r.KeyIs(k, "name")) { _name = r.ReadString(); return; }
                    if (r.KeyIs(k, "mode")) { _mode = r.ReadStringKnown(Common, out _); return; }
                    break;
                case 5:
                    if (r.KeyIs(k, "phase")) { _phase = r.ReadStringKnown(Common, out _); return; }
                    if (r.KeyIs(k, "seats")) { ReadSeats(ref r); return; }
                    if (r.KeyIs(k, "focus")) { _hasFocus = !r.TryReadNull(); if (_hasFocus) _focus = r.ReadInt(); return; }
                    if (r.KeyIs(k, "world")) { _world = r.ReadString(); return; }
                    if (r.KeyIs(k, "match")) { _match = r.ReadString(); return; }
                    if (r.KeyIs(k, "round")) { _hasRound = !r.TryReadNull(); if (_hasRound) _round = r.ReadInt(); return; }
                    if (r.KeyIs(k, "buyer")) { _buyer = r.ReadString(); return; }
                    break;
                case 6:
                    if (r.KeyIs(k, "action")) { _action = r.ReadStringKnown(CasterActions, out _); return; }
                    if (r.KeyIs(k, "format")) { _format = r.ReadStringKnown(Common, out _); return; }
                    if (r.KeyIs(k, "rounds")) { _rounds = r.ReadStringKnown(Common, out _); return; }
                    if (r.KeyIs(k, "resync")) { _resync = r.ReadBool(); return; }
                    break;
                case 7:
                    if (r.KeyIs(k, "pending")) { _pending = r.ReadBool(); return; }
                    if (r.KeyIs(k, "map_key")) { _hasMapKey = !r.TryReadNull(); if (_hasMapKey) _mapKey = r.ReadInt(); return; }
                    break;
                default:
                    if (r.KeyIs(k, "deadline_s")) { _deadline = r.ReadDouble(); return; }
                    if (r.KeyIs(k, "thoughts")) { ReadThoughts(ref r); return; }
                    if (r.KeyIs(k, "world_bytes")) { _worldBytes = r.ReadBase64(); return; }
                    if (r.KeyIs(k, "unverified")) { _unverified = r.ReadBool(); return; }
                    if (r.KeyIs(k, "highlight")) { _highlight = r.ReadString(); return; }
                    if (r.KeyIs(k, "round_name")) { _roundName = r.ReadStringKnown(MapKeys.RoundNames, out _); return; }
                    break;
            }

            r.SkipValue();
        }

        private static void ReadActor(ref ArenaJson r, ref int v, ref bool has)
        {
            if (r.TryReadNull())
            {
                v = -1;
                has = false;
                return;
            }

            v = r.ReadInt();
            has = true;
            if (v == ArenaLimits.NoActor || v < 0)
                v = -1;
        }

        private void ReadPlayers(ref ArenaJson r)
        {
            var p = _rec.P;
            var n = 0;
            r.BeginArray();
            while (r.NextElement())
            {
                r.BeginArray();
                var col = 0;
                var o = n * FrameRec.RowInts;
                var keep = n < ArenaLimits.MaxPlayers;
                while (r.NextElement())
                {
                    var v = r.ReadInt();
                    if (keep && col < FrameRec.RowInts)
                        p[o + col] = v;
                    col++;
                }

                if (col < FrameRec.RowInts)
                    throw r.Error("short p row");
                if (keep)
                    n++;
            }

            _rec.Count = n;
        }

        private void ReadSeats(ref ArenaJson r)
        {
            var list = new List<ArenaSeat>(ArenaLimits.MaxPlayers);
            r.BeginArray();
            while (r.NextElement())
            {
                var s = new ArenaSeat();
                var hasColor = false;
                r.BeginObject();
                while (r.NextKey(out var k))
                {
                    if (r.KeyIs(k, "slot")) s.Slot = r.ReadInt();
                    else if (r.KeyIs(k, "id")) s.Id = r.ReadString();
                    else if (r.KeyIs(k, "name")) s.Name = r.ReadString();
                    else if (r.KeyIs(k, "kind"))
                    {
                        r.ReadStringKnown(SeatKinds, out var ki);
                        s.Kind = ki switch { 0 => SeatKind.Byte, 1 => SeatKind.House, 2 => SeatKind.Bot, _ => SeatKind.Unknown };
                    }
                    else if (r.KeyIs(k, "color")) { s.Color = r.ReadInt(); hasColor = true; }
                    else if (r.KeyIs(k, "alive")) s.Alive = r.ReadBool();
                    else if (r.KeyIs(k, "out")) s.Out = r.ReadBool();
                    else r.SkipValue();
                }

                if (!hasColor)
                    s.Color = s.Slot;
                list.Add(s);
            }

            _seats = list.ToArray();
        }

        private void ReadThoughts(ref ArenaJson r)
        {
            if (r.TryReadNull())
                return;
            var list = new List<ArenaThought>();
            r.BeginArray();
            while (r.NextElement())
            {
                var t = new ArenaThought { Slot = -1 };
                r.BeginObject();
                while (r.NextKey(out var k))
                {
                    if (r.KeyIs(k, "slot")) t.Slot = r.ReadInt(-1);
                    else if (r.KeyIs(k, "text")) t.Text = r.ReadString();
                    else r.SkipValue();
                }

                list.Add(t);
            }

            _thoughts = list.ToArray();
        }

        private void ReadOdds(ref ArenaJson r)
        {
            if (r.TryReadNull())
                return;
            var list = new List<OddsEntry>();
            r.BeginObject();
            while (r.NextKey(out var k))
            {
                var id = r.KeyString(k);
                var v = r.ReadDouble();
                list.Add(new OddsEntry { SeatId = id, Odds = v });
            }

            _odds = list.ToArray();
        }

        /// <summary>Longest decision window the overlays believe (a non-finite / huge value is capped, negative → 0).</summary>
        public const double MaxDeadlineSeconds = 60.0;

        public static double CapDeadline(double s) => double.IsNaN(s) || s < 0 ? 0 : s > MaxDeadlineSeconds ? MaxDeadlineSeconds : s;

        private ArenaMessage Build(ArenaMessageType t)
        {
            switch (t)
            {
                case ArenaMessageType.Snapshot:
                    return new SnapshotMessage
                    {
                        V = _v, World = _world, Match = _match, Format = _format, Rounds = _rounds, Round = _round, RoundName = _roundName,
                        Mode = MapKeys.ParseMode(_mode), MapKey = _hasMapKey ? _mapKey : -1, Beat = _beat, Tick = _tick,
                        Seats = _seats ?? Array.Empty<ArenaSeat>(), WorldBytes = _worldBytes,
                    };
                case ArenaMessageType.Event:
                {
                    var e = new EventMessage { Tick = _tick, KindText = _kind, A = _hasA ? _a : -1, B = _hasB ? _b : -1, MapKey = _hasMapKey ? _mapKey : -1, Name = _name, Buyer = _buyer };
                    var i = _kind == null ? -1 : Array.IndexOf(EventKinds, _kind);
                    e.Kind = i >= 0 ? EventKindOf[i] : EventKind.Unknown;
                    if (e.KindText != null && i >= 0)
                        e.KindText = EventKinds[i];
                    return e;
                }
                case ArenaMessageType.Beat:
                    return new BeatMessage { Beat = _beat, Phase = _phase, DeadlineS = CapDeadline(_deadline), Thoughts = _thoughts ?? Array.Empty<ArenaThought>() };
                case ArenaMessageType.Chain:
                {
                    var i = _kind == null ? -1 : Array.IndexOf(ChainKinds, _kind);
                    return new ChainMessage
                    {
                        Kind = i < 0 ? ChainKind.Unknown : (ChainKind)(i + 1), KindText = i >= 0 ? ChainKinds[i] : _kind,
                        Beat = _hasBeat ? _beat : -1, Slot = _hasSlot ? _slot : -1, Tx = _tx,
                    };
                }
                case ArenaMessageType.Verify:
                    return new VerifyMessage { Beat = _beat, Tick = _tick, Hash = _hash, Ok = _ok, Unverified = _unverified };
                case ArenaMessageType.Reload:
                    return new ReloadMessage { Beat = _beat, Tick = _tick, Hash = _hash, WorldBytes = _worldBytes, Resync = _resync };
                case ArenaMessageType.Caster:
                    return new CasterMessage
                    {
                        ActionText = _action, Action = _action == "focus" ? CasterAction.Focus : _action == "call_highlight" ? CasterAction.CallHighlight : CasterAction.Unknown,
                        Highlight = _highlight, Focus = _hasFocus ? _focus : -1,
                    };
                case ArenaMessageType.Market:
                    return new MarketMessage { Odds = _odds ?? Array.Empty<OddsEntry>() };
                case ArenaMessageType.Radio:
                    return new RadioMessage { From = _from, Slot = _hasSlot ? _slot : -1, Text = _text };
                case ArenaMessageType.Chaos:
                    return new ChaosMessage { Name = _name ?? _kind, Buyer = _buyer, Tick = _hasTick ? _tick : -1 };
                default:
                    Ignored++;
                    return null;
            }
        }
    }
}
