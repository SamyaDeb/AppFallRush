// A11 N3 (MOBILE-REVIEW, MD-19): OnChainClock after a 4 s chain stall, web rule vs phone rule, at 7 / 15 / 30 ticks/s
// and windows 13 / 8. The same scenario as MobileInputTests.PhoneClockRecoversFromAStall (refusals by the program's
// window rule, restarts only through PhoneAheadRefusal with the phone's own chain read), runnable without Unity:
//   M=/Applications/Unity/Hub/Editor/6000.3.28f1/Unity.app/Contents/Resources/Scripting/MonoBleedingEdge
//   $M/bin/mono $M/lib/mono/4.5/csc.exe -nologo -d:UNITY_ANDROID -out:/tmp/cs.exe docs/proof/a11/clock-stall-sim.cs \
//     client-unity/Assets/_Game/Scripts/OnChain/Session/OnChainClock.cs && $M/bin/mono /tmp/cs.exe
using System;
using FallRush.OnChain;

static class ClockStallSim
{
    static void Main()
    {
        foreach (var w in new[] { 13, 8 })
            foreach (var r in new[] { 7.0, 15.0, 30.0 })
                foreach (var phone in new[] { false, true })
                {
                    var x = Stall(r, w, phone, false);
                    Console.WriteLine($"window {w,2} rate {r,2}/s {(phone ? "phone rule" : "web rule  ")}: clock {x.after5,6:F1} ticks ahead 5 s after the stall, refusals in the last 5 s {x.refusedLast5,3}, restarts {x.resyncs}");
                }
    }

        private static (double after5, int refusedLast5, long resyncs) Stall(double r, int window, bool phone, bool unused)
        {
            var c = new OnChainClock(30);
            if (phone)
                c.PhoneSnapSeconds = 3.0;
            var lead = Math.Min(5, Math.Max(1, window - 4));
            const double dt = 0.05;
            double ownTick = double.NaN, ownSentAt = 0, after5 = 0, stallTick = 0, resume = 0;
            var refusedLast5 = 0;
            for (var step = 0; step < 480; step++)
            {
                var t = step * dt;
                double truth = step < 200 ? r * t : step < 280 ? stallTick : stallTick + r * (t - resume);
                if (step == 199)
                    stallTick = r * t;
                if (step == 279)
                    resume = t;
                if (step % 2 == 0)
                    c.OnWorld((uint)truth, t);
                if (step % 40 == 0)
                {
                    ownTick = Math.Floor(truth); // read ~50 ms after the request left (the age counts from then)
                    ownSentAt = t - 0.05;
                }

                var now = c.ChainNow(t);
                if (step % 2 == 0 && now + lead > truth + window)
                {
                    if (phone)
                        c.PhoneAheadRefusal(t, ownTick, t - ownSentAt);
                    if (step >= 380)
                        refusedLast5++;
                }
                if (step == 380)
                    after5 = now - (stallTick + r * (t - resume));
            }

            return (after5, refusedLast5, c.PhoneResyncs);
        }
}
