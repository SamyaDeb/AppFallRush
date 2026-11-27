using System;

namespace FallRush.Arena
{
    /// <summary>A plain double vector in metres (rush-core axes: X east, Y up, Z north). Views convert to Vector3.</summary>
    public struct ArenaVec3
    {
        public double X, Y, Z;

        public ArenaVec3(double x, double y, double z)
        {
            X = x;
            Y = y;
            Z = z;
        }

        public static ArenaVec3 FromMm(int x, int y, int z) => new ArenaVec3(x * 0.001, y * 0.001, z * 0.001);
        public static ArenaVec3 operator +(ArenaVec3 a, ArenaVec3 b) => new ArenaVec3(a.X + b.X, a.Y + b.Y, a.Z + b.Z);
        public static ArenaVec3 operator -(ArenaVec3 a, ArenaVec3 b) => new ArenaVec3(a.X - b.X, a.Y - b.Y, a.Z - b.Z);
        public static ArenaVec3 operator *(ArenaVec3 a, double k) => new ArenaVec3(a.X * k, a.Y * k, a.Z * k);
        public static ArenaVec3 Lerp(ArenaVec3 a, ArenaVec3 b, double t) => new ArenaVec3(a.X + (b.X - a.X) * t, a.Y + (b.Y - a.Y) * t, a.Z + (b.Z - a.Z) * t);
        public double Length => Math.Sqrt(X * X + Y * Y + Z * Z);
        public double HorizontalLength => Math.Sqrt(X * X + Z * Z);
        public static double HorizontalDistance(ArenaVec3 a, ArenaVec3 b) => (a - b).HorizontalLength;
        public override string ToString() =>
            "(" + X.ToString("0.###", System.Globalization.CultureInfo.InvariantCulture) + ", " + Y.ToString("0.###", System.Globalization.CultureInfo.InvariantCulture) + ", " +
            Z.ToString("0.###", System.Globalization.CultureInfo.InvariantCulture) + ")";
    }

    /// <summary>Animation flags a view maps to Rushling poses (several may be set).</summary>
    [Flags]
    public enum AnimFlags : ushort
    {
        None = 0,
        Idle = 1 << 0,
        Run = 1 << 1,
        /// <summary>Not GROUNDED (jump / fall / air).</summary>
        Air = 1 << 2,
        Dive = 1 << 3,
        DiveLanding = 1 << 4,
        Stumble = 1 << 5,
        Respawning = 1 << 6,
        Out = 1 << 7,
        Eliminated = 1 << 8,
        Qualified = 1 << 9,
        Done = 1 << 10,
        Bot = 1 << 11,
    }

    /// <summary>One player at the display position.</summary>
    public struct PlayerPose
    {
        public bool Present;
        public int Slot;
        /// <summary>Feet position, metres.</summary>
        public ArenaVec3 Position;
        /// <summary>m/s, from the two frames around the display position (0 across a snap).</summary>
        public ArenaVec3 Velocity;
        /// <summary>yaw256 interpolated on the shortest arc, in [0, 256).</summary>
        public double Yaw256;
        /// <summary>Degrees (yaw256 · 360 / 256), RushlingVisuals' convention.</summary>
        public double YawDegrees => Yaw256 * (360.0 / 256.0);
        public byte Motor;
        public byte State;
        public AnimFlags Anim;
        /// <summary>True when this sample did not blend (respawn edge, teleport, epoch boundary, one-sided).</summary>
        public bool Snapped;
        public int Epoch;
    }

    /// <summary>
    /// Positions between buffered frames. Linear in mm → m; yaw on the shortest arc of the u8 circle; no blending
    /// (hold the earlier frame, then show the later one) across a RESPAWNING edge, a jump over <see cref="SnapMeters"/>
    /// between consecutive frames, or an epoch boundary.
    /// </summary>
    public static class FrameInterpolator
    {
        /// <summary>Consecutive frames (1/30 s apart) further apart than this are a teleport. Running is ≈ 0.2 m/tick and
        /// a dive ≈ 0.4 m/tick, so 2 m is never real motion.</summary>
        public const double SnapMeters = 2.0;
        /// <summary>Horizontal speed above which a grounded player is running (RushlingVisuals walks above 0.25 m/s).</summary>
        public const double RunSpeed = 0.25;

        /// <summary>Shortest-arc interpolation on the 256-step circle; result in [0, 256).</summary>
        public static double LerpYaw256(byte a, byte b, double t)
        {
            var d = (sbyte)(byte)(b - a); // −128..127
            var y = a + d * t;
            y %= 256.0;
            if (y < 0)
                y += 256.0;
            return y;
        }

        public static AnimFlags Anim(byte motor, byte state, ArenaVec3 velocity)
        {
            var f = AnimFlags.None;
            var grounded = (motor & MotorFlags.Grounded) != 0;
            if ((motor & MotorFlags.Respawning) != 0) f |= AnimFlags.Respawning;
            if ((motor & MotorFlags.Diving) != 0) f |= AnimFlags.Dive;
            if ((motor & MotorFlags.DiveLanding) != 0) f |= AnimFlags.DiveLanding;
            if ((motor & MotorFlags.Stumbling) != 0) f |= AnimFlags.Stumble;
            if ((motor & MotorFlags.Bot) != 0) f |= AnimFlags.Bot;
            if (!grounded && (motor & MotorFlags.Respawning) == 0) f |= AnimFlags.Air;
            if (grounded && (f & (AnimFlags.Dive | AnimFlags.DiveLanding | AnimFlags.Respawning)) == 0)
                f |= velocity.HorizontalLength > RunSpeed ? AnimFlags.Run : AnimFlags.Idle;
            if ((state & StateFlags.Out) != 0) f |= AnimFlags.Out;
            if ((state & StateFlags.Eliminated) != 0) f |= AnimFlags.Eliminated;
            if ((state & StateFlags.Qualified) != 0) f |= AnimFlags.Qualified;
            if ((state & StateFlags.Done) != 0) f |= AnimFlags.Done;
            return f;
        }

        /// <summary>True when a and b must not be blended.</summary>
        public static bool IsSnap(in PlayerRow a, in PlayerRow b)
        {
            if (((a.Motor ^ b.Motor) & MotorFlags.Respawning) != 0)
                return true;
            double dx = b.X - a.X, dy = b.Y - a.Y, dz = b.Z - a.Z;
            return dx * dx + dy * dy + dz * dz > SnapMeters * 1000.0 * SnapMeters * 1000.0;
        }

        /// <summary>Blends two rows of the same slot.</summary>
        public static PlayerPose Blend(in PlayerRow a, in PlayerRow b, double t, double tickSeconds = 1.0 / 30.0, bool forceSnap = false)
        {
            var pa = ArenaVec3.FromMm(a.X, a.Y, a.Z);
            var pb = ArenaVec3.FromMm(b.X, b.Y, b.Z);
            var snap = forceSnap || IsSnap(a, b);
            var p = new PlayerPose { Present = true, Slot = a.Slot, Snapped = snap };
            if (snap)
            {
                // hold the earlier frame until the later one is reached
                var useB = t >= 1.0;
                var r = useB ? b : a;
                p.Position = useB ? pb : pa;
                p.Yaw256 = r.Yaw;
                p.Motor = r.Motor;
                p.State = r.State;
                p.Velocity = default;
            }
            else
            {
                p.Position = ArenaVec3.Lerp(pa, pb, t);
                p.Yaw256 = LerpYaw256(a.Yaw, b.Yaw, t);
                // discrete fields switch at the midpoint
                var r = t < 0.5 ? a : b;
                p.Motor = r.Motor;
                p.State = r.State;
                p.Velocity = (pb - pa) * (1.0 / tickSeconds);
            }

            p.Anim = Anim(p.Motor, p.State, p.Velocity);
            return p;
        }

        /// <summary>
        /// Samples every slot at a fractional buffer seq into <paramref name="into"/> (length ≥ 12, indexed by slot).
        /// Returns the number of present players. A slot present in only one of the two frames shows that frame
        /// (snapped). At the newest frame the velocity comes from the previous frame.
        /// </summary>
        public static int Sample(FrameBuffer buf, double seq, PlayerPose[] into, double tickSeconds = 1.0 / 30.0)
        {
            for (var i = 0; i < into.Length; i++)
                into[i] = new PlayerPose { Slot = i };
            if (buf.IsEmpty)
                return 0;
            seq = Math.Max(buf.FirstSeq, Math.Min(buf.EndSeq - 1, seq));
            var s0 = (long)Math.Floor(seq);
            var t = seq - s0;
            var a = buf.Get(s0);
            var b = buf.Get(s0 + 1);
            var atEnd = b == null;
            if (atEnd)
            {
                // hold the last frame; velocity from (prev → last)
                b = a;
                a = buf.Get(s0 - 1) ?? b;
                t = 1.0;
            }

            var crossEpoch = a.Epoch != b.Epoch;
            var n = 0;
            for (var i = 0; i < b.Count; i++)
            {
                ref readonly var rb = ref b.Players[i];
                if (rb.Slot >= into.Length)
                    continue;
                PlayerPose pose;
                if (a.TryGetPlayer(rb.Slot, out var ra))
                {
                    pose = Blend(ra, rb, t, tickSeconds, crossEpoch);
                    if (atEnd && pose.Snapped)
                        pose.Velocity = default;
                }
                else
                {
                    pose = t >= 0.5 ? Blend(rb, rb, 1, tickSeconds, true) : default;
                }

                if (!pose.Present)
                    continue;
                pose.Epoch = pose.Snapped && t < 1.0 && a.TryGetPlayer(rb.Slot, out _) ? a.Epoch : b.Epoch;
                into[rb.Slot] = pose;
                n++;
            }

            if (!atEnd && t < 0.5)
            {
                // players present in a but gone in b stay visible until the midpoint
                for (var i = 0; i < a.Count; i++)
                {
                    ref readonly var ra = ref a.Players[i];
                    if (ra.Slot >= into.Length || into[ra.Slot].Present)
                        continue;
                    var pose = Blend(ra, ra, 0, tickSeconds, true);
                    pose.Epoch = a.Epoch;
                    into[ra.Slot] = pose;
                    n++;
                }
            }

            return n;
        }

        /// <summary>The frame whose lids / discrete state are shown at <paramref name="seq"/> (nearest, ties to later).</summary>
        public static ArenaFrame FrameAt(FrameBuffer buf, double seq)
        {
            if (buf.IsEmpty)
                return null;
            var s = (long)Math.Floor(seq + 0.5);
            return buf.Get(buf.Clamp(s));
        }
    }
}
