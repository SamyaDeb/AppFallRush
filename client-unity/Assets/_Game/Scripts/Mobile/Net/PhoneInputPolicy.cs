using System;

namespace FallRush.Mobile.Net
{
    /// <summary>
    /// A11 N1–N3 (MOBILE-REVIEW): the phone's input rules, kept pure so EditMode can test them. OnChainSession applies
    /// them inside <c>#if UNITY_ANDROID</c> blocks; the WebGL build keeps its own behaviour.
    /// <list type="bullet">
    /// <item>N1: the input window comes from the arena (<c>World.input_lead</c>: 0 → 8, else clamped to 8..13, as in
    /// <c>sim.rs</c>), not from an assumption. Until the phone has read it, it plays at the program default 8.</item>
    /// <item>N2: a refused batch is resent at most <see cref="MaxResends"/> times, so the loop ends. The transport also never sends a byte-identical copy (see SignedRelayTransport).</item>
    /// <item>N3: the clock's snap threshold is <see cref="SnapSeconds"/> of chain time at the current rate, not a fixed
    /// 90 ticks (13 s at 7 ticks/s); an ahead refusal restarts the clock only when the phone's own chain read agrees
    /// (OnChainClock.PhoneAheadRefusal).</item>
    /// </list>
    /// </summary>
    public static class PhoneInputPolicy
    {
        /// <summary>The program's default window (sim.rs INPUT_WINDOW), used until the World account was read.</summary>
        public const int StartWindow = 8;
        public const int MaxResends = 1;
        public const double SnapSeconds = 3.0;

        /// <summary>sim.rs input_window(): input_lead 0 = 8, else clamp(8, 13).</summary>
        public static int WindowOf(byte inputLead) => inputLead == 0 ? 8 : Math.Max(8, Math.Min(13, (int)inputLead));

        /// <summary>OnChainSession.LeadMargin: ticks kept free below the window edge for clock error.</summary>
        public const int LeadMargin = 4;

        /// <summary>The first stamp's lead for a window, with the session's full margin below the edge (13 → T+5 as
        /// the web; 8 → T+4, not T+5: that left only 3 ticks).</summary>
        public static int LeadFor(int window) => Math.Min(5, Math.Max(1, window - LeadMargin));

        /// <summary>The snap threshold in ticks at a tick rate.</summary>
        public static double SnapTicksAt(double rate) => SnapSeconds * Math.Max(1.0, rate);
    }
}
