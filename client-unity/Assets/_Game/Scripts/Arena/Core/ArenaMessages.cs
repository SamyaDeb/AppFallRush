using System;

namespace FallRush.Arena
{
    // Typed model of the spectator stream (services/arena-gateway/schema/frames.md v1, checked against the emitters:
    // src/frames.rs, src/view.rs, src/arena.rs, src/byte.rs). Plain mutable classes: one allocation per message, no
    // reflection. Fields the gateway does not send yet (radio, chaos, crown, market) are modelled forward-compatibly.

    public enum ArenaMessageType : byte
    {
        Unknown = 0,
        Snapshot,
        Frame,
        Event,
        Beat,
        Chain,
        Verify,
        Reload,
        Caster,
        Market,
        Radio,
        Chaos,
    }

    public abstract class ArenaMessage
    {
        public abstract ArenaMessageType Type { get; }

        /// <summary>Receive time (ms, the source's clock), from the record header.</summary>
        public double RecvMs;
        /// <summary><see cref="ArenaStream"/> epoch at delivery.</summary>
        public int Epoch;
    }

    public enum SeatKind : byte
    {
        Unknown = 0,
        Byte,
        House,
        Bot,
    }

    public sealed class ArenaSeat
    {
        public int Slot;
        public string Id;
        public string Name;
        public SeatKind Kind;
        /// <summary>Colour index (today the slot).</summary>
        public int Color;
        public bool Alive;
        public bool Out;
    }

    /// <summary>
    /// The first message on connect and after a resume. NOTE: the gateway sends no <c>frames</c> field (frames.md says
    /// it does); the ring messages of beats ≥ from_beat follow the snapshot as ordinary messages.
    /// </summary>
    public sealed class SnapshotMessage : ArenaMessage
    {
        public override ArenaMessageType Type => ArenaMessageType.Snapshot;
        public int V;
        public string World;
        public string Match;
        public string Format;
        public string Rounds;
        public int Round;
        public string RoundName;
        public ArenaMode Mode;
        public int MapKey = -1;
        public int Beat;
        public int Tick;
        public ArenaSeat[] Seats = Array.Empty<ArenaSeat>();
        public byte[] WorldBytes;
    }

    /// <summary>One <c>p</c> row: <c>[slot, x_mm, y_mm, z_mm, yaw256, motor, state]</c>.</summary>
    public struct PlayerRow
    {
        public byte Slot;
        public int X, Y, Z;
        public byte Yaw;
        public byte Motor;
        public byte State;

        public bool HasMotor(byte f) => (Motor & f) != 0;
        public bool HasState(byte f) => (State & f) != 0;
    }

    /// <summary>
    /// A frame as <see cref="ArenaStream"/> delivers it to <see cref="IArenaSink.OnFrame"/>. <b>Pooled:</b> the arrays
    /// are reused for the next frame, so a sink copies what it keeps (<see cref="ArenaFrame.CopyFrom"/>).
    /// </summary>
    public struct FrameRec
    {
        public const int RowInts = 7;
        public int Epoch;
        public int Tick;
        public int Beat;
        public bool Pending;
        public double RecvMs;
        /// <summary>Rows in <see cref="P"/>.</summary>
        public int Count;
        /// <summary><c>p</c> rows, row-major, 7 ints each: slot, x_mm, y_mm, z_mm, yaw256, motor, state (12 × 7).</summary>
        public int[] P;
        /// <summary>Decoded lid states, one byte per lid (nibbles expanded, grid order).</summary>
        public byte[] Lids;
        /// <summary>Lid count in <see cref="Lids"/>; −1 when the frame has no <c>lids</c> (not Lid Flip). Always even:
        /// a grid with an odd lid count carries one padding lid (0) at the end.</summary>
        public int LidsLength;
    }

    /// <summary>A buffered frame (owned by <see cref="FrameBuffer"/>, recycled when pruned).</summary>
    public sealed class ArenaFrame
    {
        public long Seq = -1;
        public int Epoch;
        public int Tick;
        public int Beat;
        public bool Pending;
        public double RecvMs;
        public int Count;
        /// <summary>Active slots, slot order; the first <see cref="Count"/> entries are valid.</summary>
        public readonly PlayerRow[] Players = new PlayerRow[ArenaLimits.MaxPlayers];
        public byte[] Lids = Array.Empty<byte>();
        /// <summary>−1 = no lids in this frame.</summary>
        public int LidCount = -1;

        public void CopyFrom(in FrameRec r)
        {
            Epoch = r.Epoch;
            Tick = r.Tick;
            Beat = r.Beat;
            Pending = r.Pending;
            RecvMs = r.RecvMs;
            var n = Math.Min(r.Count, ArenaLimits.MaxPlayers);
            Count = n;
            for (var i = 0; i < n; i++)
            {
                var o = i * FrameRec.RowInts;
                Players[i] = new PlayerRow
                {
                    Slot = U8(r.P[o]), X = r.P[o + 1], Y = r.P[o + 2], Z = r.P[o + 3], Yaw = U8(r.P[o + 4]), Motor = U8(r.P[o + 5]), State = U8(r.P[o + 6]),
                };
            }

            LidCount = r.LidsLength;
            if (r.LidsLength > 0)
            {
                if (Lids.Length < r.LidsLength)
                    Lids = new byte[r.LidsLength];
                Array.Copy(r.Lids, Lids, r.LidsLength);
            }
        }

        /// <summary>Clamps to a byte (an out-of-range wire value saturates; slot 255 is then ignored as ≥ 12).</summary>
        private static byte U8(int v) => v < 0 ? (byte)0 : v > 255 ? (byte)255 : (byte)v;

        public bool TryGetPlayer(int slot, out PlayerRow row)
        {
            for (var i = 0; i < Count; i++)
            {
                if (Players[i].Slot == slot)
                {
                    row = Players[i];
                    return true;
                }

                if (Players[i].Slot > slot)
                    break;
            }

            row = default;
            return false;
        }

        /// <summary>Lid state, or −1 when absent.</summary>
        public int Lid(int index) => index >= 0 && index < LidCount ? Lids[index] : -1;
    }

    public enum EventKind : byte
    {
        Unknown = 0,
        Checkpoint,
        Qualify,
        Eliminate,
        Fall,
        Star,
        RoundEnd,
        Finish,
        RoundStart,
        Champion,
        Bump,
        Chaos,
        LidOpen,
        NearMiss,
    }

    public sealed class EventMessage : ArenaMessage
    {
        public override ArenaMessageType Type => ArenaMessageType.Event;
        public int Tick;
        public EventKind Kind;
        public string KindText;
        /// <summary>First actor slot, −1 when none (<c>a</c> absent, null or 255).</summary>
        public int A = -1;
        /// <summary>Second actor slot, −1 when none.</summary>
        public int B = -1;
        /// <summary><c>round_start</c> only.</summary>
        public int MapKey = -1;
        /// <summary>Forward-compatible free fields (chaos events: <c>name</c>, <c>buyer</c>).</summary>
        public string Name;
        public string Buyer;
        /// <summary>The buffer seq of the frame at <see cref="Tick"/> (−1 until it is buffered; resolved by
        /// <see cref="MatchState"/>). <c>round_start</c> is delivered with <see cref="Tick"/> = −1: "at the next frame".</summary>
        public long Seq = -1;
    }

    public sealed class ArenaThought
    {
        public int Slot;
        public string Text;
    }

    public sealed class BeatMessage : ArenaMessage
    {
        public override ArenaMessageType Type => ArenaMessageType.Beat;
        public int Beat;
        public string Phase;
        public double DeadlineS;
        public ArenaThought[] Thoughts = Array.Empty<ArenaThought>();
    }

    public enum ChainKind : byte
    {
        Unknown = 0,
        Commit,
        Reveal,
        Advance,
        Settle,
        Abort,
        Crown,
    }

    public sealed class ChainMessage : ArenaMessage
    {
        public override ArenaMessageType Type => ArenaMessageType.Chain;
        public ChainKind Kind;
        public string KindText;
        /// <summary>−1 for settle / abort (no beat).</summary>
        public int Beat = -1;
        /// <summary>commit / reveal only, else −1.</summary>
        public int Slot = -1;
        public string Tx;
    }

    public sealed class VerifyMessage : ArenaMessage
    {
        public override ArenaMessageType Type => ArenaMessageType.Verify;
        public int Beat;
        public int Tick;
        public string Hash;
        public bool Ok;
        public bool Unverified;
    }

    public sealed class ReloadMessage : ArenaMessage
    {
        public override ArenaMessageType Type => ArenaMessageType.Reload;
        public int Beat;
        public int Tick;
        public string Hash;
        public byte[] WorldBytes;
        public bool Resync;
    }

    public enum CasterAction : byte
    {
        Unknown = 0,
        Focus,
        CallHighlight,
    }

    public sealed class CasterMessage : ArenaMessage
    {
        public override ArenaMessageType Type => ArenaMessageType.Caster;
        public CasterAction Action;
        public string ActionText;
        /// <summary><c>call_highlight</c>: the gateway highlight id (<c>h17</c>).</summary>
        public string Highlight;
        /// <summary><c>focus</c>: the slot, else −1.</summary>
        public int Focus = -1;
    }

    public struct OddsEntry
    {
        public string SeatId;
        public double Odds;
    }

    /// <summary>Read-only odds by seat id (not emitted yet).</summary>
    public sealed class MarketMessage : ArenaMessage
    {
        public override ArenaMessageType Type => ArenaMessageType.Market;
        public OddsEntry[] Odds = Array.Empty<OddsEntry>();
    }

    /// <summary>A radio (<c>say</c>) line. Not emitted yet; accepted as <c>{"t":"radio"|"say","from":id,"text":…}</c>
    /// (the field names of the StateView <c>radio</c> list), <c>slot</c> optional.</summary>
    public sealed class RadioMessage : ArenaMessage
    {
        public override ArenaMessageType Type => ArenaMessageType.Radio;
        public string From;
        public int Slot = -1;
        public string Text;
    }

    /// <summary>A chaos drop. Not emitted yet; accepted as <c>{"t":"chaos","name":"Lid Frenzy","buyer":"…","tick":n}</c>
    /// (<c>kind</c> is read as the name when <c>name</c> is absent).</summary>
    public sealed class ChaosMessage : ArenaMessage
    {
        public override ArenaMessageType Type => ArenaMessageType.Chaos;
        public string Name;
        public string Buyer;
        public int Tick = -1;
    }
}
