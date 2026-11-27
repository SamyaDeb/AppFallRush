using System;
using System.IO;
using FallRush.Mobile.Net;
using FallRush.OnChain;
using NUnit.Framework;

namespace FallRush.Tests.Mobile
{
    /// <summary>A11 Step 2 (MOBILE-REVIEW N1–N4): the phone's input rules. The clock tests need the Android-only
    /// blocks of OnChainClock, so they run only when the editor's build target is Android (else inconclusive);
    /// docs/proof/a11/clock-stall-sim.cs runs the same scenario with UNITY_ANDROID defined.</summary>
    public sealed class MobileInputTests
    {
        private const string Session = "Assets/_Game/Scripts/OnChain/Session/OnChainSession.cs";

        [TestCase((byte)0, 8)]
        [TestCase((byte)5, 8)]
        [TestCase((byte)8, 8)]
        [TestCase((byte)13, 13)]
        [TestCase((byte)40, 13)]
        public void WindowFollowsSimRs(byte inputLead, int window) => Assert.AreEqual(window, PhoneInputPolicy.WindowOf(inputLead));

        [Test]
        public void LeadKeepsTheSessionsFullMargin()
        {
            Assert.AreEqual(OnChainSession.LeadMargin, PhoneInputPolicy.LeadMargin);
            for (var w = 8; w <= 13; w++)
                Assert.LessOrEqual(PhoneInputPolicy.LeadFor(w) + OnChainSession.LeadMargin, w, $"window {w}");
            Assert.AreEqual(5, PhoneInputPolicy.LeadFor(13), "window 13: T+5 as the web");
            Assert.AreEqual(4, PhoneInputPolicy.LeadFor(8));
        }

        [Test]
        public void SnapIsSecondsNotTicks()
        {
            Assert.AreEqual(90, PhoneInputPolicy.SnapTicksAt(30), 1e-9, "30 ticks/s: unchanged from the web");
            Assert.AreEqual(21, PhoneInputPolicy.SnapTicksAt(7), 1e-9, "7 ticks/s: 3 s, not 13 s");
        }

        /// <summary>The session's copies of the policy constants (it cannot reference the Mobile assembly) agree.</summary>
        [Test]
        public void SessionCopiesThePolicy()
        {
            var src = File.ReadAllText(Session);
            var inv = System.Globalization.CultureInfo.InvariantCulture;
            StringAssert.Contains("FallRushPhoneMaxResends = " + PhoneInputPolicy.MaxResends.ToString(inv) + ";", src);
            StringAssert.Contains("PhoneSnapSeconds = " + PhoneInputPolicy.SnapSeconds.ToString("F1", inv) + ";", src);
            StringAssert.Contains("PhoneSetWindow(" + PhoneInputPolicy.StartWindow.ToString(inv) + ");", src);
            StringAssert.Contains("Math.Min(5, Math.Max(1, Cfg.inputWindow - LeadMargin)); // = PhoneInputPolicy.LeadFor", src);
        }

        [Test]
        public void SignatureKeyIsTheFirstSignature()
        {
            var raw = new byte[1 + 64 + 10];
            raw[0] = 1;
            raw[1] = 0xab;
            raw[64] = 0xcd;
            var k = SignedRelayTransport.SignatureKey(raw);
            Assert.IsNotNull(k);
            StringAssert.StartsWith("AB-", k);
            StringAssert.EndsWith("-CD", k);
            raw[70] = 9; // the message differs, the signature does not: same key
            Assert.AreEqual(k, SignedRelayTransport.SignatureKey(raw));
            Assert.IsNull(SignedRelayTransport.SignatureKey(new byte[10]));
            Assert.IsNull(SignedRelayTransport.SignatureKey(new byte[70]), "zero signatures");
        }

        // ---------- N3: the clock after a 4 s chain stall at 7 / 15 / 30 ticks/s, through the refusal path ----------

        [TestCase(7.0, 13)]
        [TestCase(15.0, 13)]
        [TestCase(30.0, 13)]
        [TestCase(7.0, 8)]
        [TestCase(30.0, 8)]
        public void PhoneClockRecoversFromAStall(double rate, int window)
        {
#if UNITY_ANDROID
            var r = Stall(rate, window, true, false);
            var lead = PhoneInputPolicy.LeadFor(window);
            Assert.LessOrEqual(r.after5 + lead, window, $"{rate}/s window {window}: T+{lead} fits 5 s after the stall ({r.after5:F1} ahead)");
            Assert.LessOrEqual(r.refusedLast5, 2, "refusals stop once the clock is back");
            var web = Stall(rate, window, false, false);
            TestContext.WriteLine($"{rate}/s window {window}: phone {r.after5:F1} ticks after 5 s ({r.resyncs} restarts), web rule {web.after5:F1}");
#else
            Assert.Inconclusive("the editor's build target is not Android: run with TARGET=Android (scripts/m1-android-tests.sh)");
#endif
        }

        /// <summary>A relay that reports every batch refused while the phone's own chain read says the clock is right
        /// cannot restart the clock; without any own read it cannot either.</summary>
        [Test]
        public void FakeRefusalsCannotMoveTheClock()
        {
#if UNITY_ANDROID
            var c = Steady(30, out var t);
            var before = c.ChainNow(t);
            for (var i = 0; i < 50; i++, t += 0.1)
            {
                c.OnWorld((uint)(30 * t), t);
                Assert.IsFalse(c.PhoneAheadRefusal(t, 30 * t - 3, 0.1), "own read agrees: no restart");
                Assert.IsFalse(c.PhoneAheadRefusal(t, double.NaN, 0), "no own read: no restart");
            }
            Assert.AreEqual(0, c.PhoneResyncs);
            Assert.Greater(c.PhoneRefusalsUnconfirmed, 0);
            Assert.AreEqual(30 * t, c.ChainNow(t), 3.0, $"still on time (was {before:F0})");
#else
            Assert.Inconclusive("needs the Android target");
#endif
        }

        [Test]
        public void RestartsAreRateLimited()
        {
#if UNITY_ANDROID
            var c = Steady(30, out var t);
            var restarts = 0;
            for (var i = 0; i < 40; i++, t += 0.1) // 4 s of refusals while the own read says the clock is 30 ticks ahead
            {
                c.OnWorld((uint)(30 * t), t);
                if (c.PhoneAheadRefusal(t, 30 * t - 30, 0))
                    restarts++;
            }
            Assert.LessOrEqual(restarts, 2, "≤ 1 restart per 2 s");
            Assert.GreaterOrEqual(restarts, 1);
#else
            Assert.Inconclusive("needs the Android target");
#endif
        }

#if UNITY_ANDROID
        private static OnChainClock Steady(double r, out double t)
        {
            var c = new OnChainClock(30) { PhoneSnapSeconds = PhoneInputPolicy.SnapSeconds };
            t = 0;
            for (var i = 0; i < 100; i++, t += 0.1)
            {
                c.OnWorld((uint)(r * t), t);
                c.ChainNow(t);
            }
            return c;
        }

        /// <summary>
        /// 10 s steady, a 4 s chain stall (Worlds keep arriving at the stalled tick), 10 s after. A batch leaves every
        /// 0.1 s stamped clock + lead and is refused when it lands beyond truth + window (the program's rule); the
        /// refusal goes to PhoneAheadRefusal with the phone's own chain read (every 2 s, 50 ms one way). Returns the
        /// clock error (ticks) 5 s after the stall, the refusals in the last 5 s and the restarts.
        /// </summary>
        private static (double after5, int refusedLast5, long resyncs) Stall(double r, int window, bool phone, bool unused)
        {
            var c = new OnChainClock(30);
            if (phone)
                c.PhoneSnapSeconds = PhoneInputPolicy.SnapSeconds;
            var lead = PhoneInputPolicy.LeadFor(window);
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
#endif
    }
}
