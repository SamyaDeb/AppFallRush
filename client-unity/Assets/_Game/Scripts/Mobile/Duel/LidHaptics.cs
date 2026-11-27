using System;

namespace FallRush.Mobile.Duel
{
    /// <summary>
    /// M4: haptic lid warnings in a Duel (MOBILE-REMAINING-PROMPT §10): a light pulse when the lid under you lights, a
    /// strong one 0.3 s (9 ticks) before it opens. Pure: the lid under the feet from the grid geometry (rush-core
    /// <c>hazards::defs::LidGridDef</c>: origin_x / origin_z, n, lid, gap, all mm; lids in row-major order, z rows) and the
    /// lid's state + ticks into its lit window (Lit lasts <c>lit_ticks</c>, 30 in the shipped defs, then Flipped).
    /// Wired into the Duel run once rush-core ghost bodies land (R10); EditMode-tested now.
    /// </summary>
    public static class LidHaptics
    {
        public const int StrongTicksBeforeOpen = 9; // 0.3 s at 30 Hz

        public enum Cue : byte { None, Lit, AboutToOpen }

        /// <summary>The lid index under (x, z) in mm, or −1 outside the grid or in a gap.</summary>
        public static int LidUnder(int x, int z, int originX, int originZ, int n, int lid, int gap)
        {
            var pitch = lid + gap;
            if (n <= 0 || pitch <= 0)
                return -1;
            long dx = (long)x - originX, dz = (long)z - originZ;
            if (dx < 0 || dz < 0)
                return -1;
            long col = dx / pitch, row = dz / pitch;
            if (col >= n || row >= n || dx % pitch >= lid || dz % pitch >= lid)
                return -1;
            return (int)(row * n + col);
        }

        /// <summary>The cue for one tick, given the lid under you: <paramref name="state"/> (rush-core LidState: 1 = Lit) and
        /// how long it has been lit. Fires once per edge: Lit at the first lit tick, AboutToOpen when
        /// <c>litTicks − ticksLit == StrongTicksBeforeOpen</c>.</summary>
        public static Cue Decide(int state, int ticksLit, int litTicks)
        {
            if (state != 1)
                return Cue.None;
            if (ticksLit == 0)
                return Cue.Lit;
            return litTicks - ticksLit == StrongTicksBeforeOpen ? Cue.AboutToOpen : Cue.None;
        }

        /// <summary>Plays a cue (MobileHaptics: Warning for lit, Big for about to open).</summary>
        public static void Play(Cue c)
        {
            if (c == Cue.Lit)
                MobileHaptics.Warning();
            else if (c == Cue.AboutToOpen)
                MobileHaptics.Big();
        }
    }
}
