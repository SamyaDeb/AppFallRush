using System.Collections.Generic;
using System.Globalization;
using FallRush.Arena.Views;
using NUnit.Framework;

namespace FallRush.Arena.PlayTests
{
    /// <summary>
    /// GFX (A6-spectator §7d): the spectator's quality ladder. Broadcast renders a ≈ 1080p drawing height with 4× MSAA and,
    /// on sustained slow frames, steps down one notch per 3 s (MSAA 4 → 2 → 1, render scale × 0.85 to 0.5 of the target,
    /// shadows off last), never back up. Pure logic: no player, no URP asset (the asset is only written in a player).
    /// (Batch: <c>-runTests -testPlatform EditMode -testFilter ArenaQualityLadderTests</c>.)
    /// </summary>
    public sealed class ArenaQualityLadderTests
    {
        private const float Eps = 1e-4f;

        [TestCase(720, 1f)]     // 1280×720 at DPR 1 (Byte's capture): native
        [TestCase(1080, 1f)]
        [TestCase(1440, 0.75f)] // 1280×720 CSS at DPR 2: 2560×1440 buffer → 1080 drawn
        [TestCase(2160, 0.5f)]
        [TestCase(4000, 0.5f)]  // floor
        [TestCase(400, 1f)]     // never above native
        public void Broadcast_TargetsA1080DrawingHeight(int screenHeight, float expected)
        {
            Assert.AreEqual(expected, ArenaQualityLadder.TargetScale(ArenaQuality.Preset.Broadcast, screenHeight), Eps);
        }

        [Test]
        public void Presets_StartAtTheirFullQuality()
        {
            var b = ArenaQualityLadder.Initial(ArenaQuality.Preset.Broadcast);
            Assert.AreEqual(4, b.Msaa);
            Assert.AreEqual(1f, b.ScaleFactor, Eps);
            Assert.IsTrue(b.Shadows);
            Assert.AreEqual(22f, ArenaQualityLadder.ShadowDistance(ArenaQuality.Preset.Broadcast, b), Eps);

            var h = ArenaQualityLadder.Initial(ArenaQuality.Preset.High);
            Assert.AreEqual(4, h.Msaa);
            Assert.AreEqual(1f, ArenaQualityLadder.RenderScale(ArenaQuality.Preset.High, 1440, h), Eps);
            Assert.AreEqual(60f, ArenaQualityLadder.ShadowDistance(ArenaQuality.Preset.High, h), Eps);

            var l = ArenaQualityLadder.Initial(ArenaQuality.Preset.Low);
            Assert.AreEqual(1, l.Msaa);
            Assert.IsFalse(l.Shadows);
            Assert.AreEqual(0.75f, ArenaQualityLadder.RenderScale(ArenaQuality.Preset.Low, 720, l), Eps);
            Assert.AreEqual(0.375f, ArenaQualityLadder.RenderScale(ArenaQuality.Preset.Low, 1440, l), Eps);
        }

        [Test]
        public void Ladder_DropsMsaaFirst_ThenScale_ThenShadowsLast()
        {
            var l = ArenaQualityLadder.Initial(ArenaQuality.Preset.Broadcast);
            var seen = new List<string>();
            while (ArenaQualityLadder.TryStepDown(ref l))
                seen.Add(l.Msaa + "/" + l.ScaleFactor.ToString("0.0000", CultureInfo.InvariantCulture) + "/" + (l.Shadows ? 1 : 0));
            CollectionAssert.AreEqual(new[]
            {
                "2/1.0000/1", "1/1.0000/1",                                       // MSAA 4 → 2 → 1
                "1/0.8500/1", "1/0.7225/1", "1/0.6141/1", "1/0.5220/1", "1/0.5000/1", // × 0.85, floor 0.5
                "1/0.5000/0",                                                      // shadows off last
            }, seen);
            Assert.AreEqual(8, l.Steps);
            Assert.IsTrue(ArenaQualityLadder.AtBottom(l));
            Assert.IsFalse(ArenaQualityLadder.TryStepDown(ref l), "no step below the bottom");
            Assert.AreEqual(8, l.Steps);
            // at 2560×1440 the floor is 0.375 = a 540p drawing height
            Assert.AreEqual(0.375f, ArenaQualityLadder.RenderScale(ArenaQuality.Preset.Broadcast, 1440, l), Eps);
        }

        [Test]
        public void Ladder_EveryStepIsCheaper_NeverBackUp()
        {
            var l = ArenaQualityLadder.Initial(ArenaQuality.Preset.Broadcast);
            var prev = l;
            while (ArenaQualityLadder.TryStepDown(ref l))
            {
                Assert.LessOrEqual(l.Msaa, prev.Msaa);
                Assert.LessOrEqual(l.ScaleFactor, prev.ScaleFactor + Eps);
                Assert.IsFalse(l.Shadows && !prev.Shadows, "shadows never come back");
                Assert.IsTrue(l.Msaa < prev.Msaa || l.ScaleFactor < prev.ScaleFactor - Eps || (prev.Shadows && !l.Shadows), "a step changes something");
                prev = l;
            }
        }

        [Test]
        public void SlowFrames_SustainedUnder25ForThreeSeconds_IsOneStep_ThenRestarts()
        {
            var s = new ArenaQualityLadder.SlowFrames();
            var fires = new List<float>();
            var t = 0f;
            for (var i = 0; i < 200; i++) // 20 fps for 10 s
            {
                t += 0.05f;
                if (s.Feed(0.05f, 20f))
                    fires.Add(t);
            }

            Assert.AreEqual(3, fires.Count, string.Join(", ", fires));
            Assert.AreEqual(3f, fires[0], 0.15f);
            Assert.AreEqual(6f, fires[1], 0.2f);
            Assert.AreEqual(9f, fires[2], 0.25f);
        }

        [Test]
        public void SlowFrames_FastWindowResets_StallsNeitherCountNorReset()
        {
            var s = new ArenaQualityLadder.SlowFrames();
            for (var i = 0; i < 300; i++) // 30 fps for 10 s
                Assert.IsFalse(s.Feed(1f / 30f, 30f));
            for (var i = 0; i < 50; i++) // 2.5 s slow
                Assert.IsFalse(s.Feed(0.05f, 20f));
            Assert.IsFalse(s.Feed(1f / 30f, 30f), "a fast window");
            Assert.AreEqual(0f, s.SlowFor, Eps, "…resets the count");
            for (var i = 0; i < 50; i++)
                Assert.IsFalse(s.Feed(0.05f, 20f));
            Assert.IsFalse(s.Feed(5f, 0.2f), "a 5 s background stall is ignored");
            Assert.IsFalse(s.Feed(0f, 0f));
            Assert.AreEqual(2.5f, s.SlowFor, 0.01f, "…and does not reset either");
            var fired = false;
            for (var i = 0; i < 11 && !fired; i++)
                fired = s.Feed(0.05f, 20f);
            Assert.IsTrue(fired);
        }

        [Test]
        public void ArenaQuality_Broadcast_StepsDownOncePerThreeSlowSeconds_ToTheBottom()
        {
            var q = new ArenaQuality(null);
            q.Apply("");
            Assert.IsFalse(q.Forced);
            Assert.AreEqual(0, q.Downgrades);
            var stepAt = new List<float>();
            var t = 0f;
            for (var i = 0; i < 20 * 60; i++) // 20 fps for 60 s
            {
                var before = q.Downgrades;
                q.Update(0.05f);
                t += 0.05f;
                if (q.Downgrades != before)
                    stepAt.Add(t);
            }

            Assert.AreEqual(8, q.Downgrades);
            Assert.IsTrue(ArenaQualityLadder.AtBottom(q.Level));
            Assert.AreEqual(ArenaQuality.Preset.Broadcast, q.Current, "the ladder stays inside Broadcast (no jump to Low)");
            Assert.AreEqual(1, q.Level.Msaa);
            Assert.IsFalse(q.Level.Shadows);
            for (var i = 1; i < stepAt.Count; i++)
                Assert.GreaterOrEqual(stepAt[i] - stepAt[i - 1], 2.99f, "one step per 3 s of slow frames");

            // fast again: never back up mid-stream
            for (var i = 0; i < 30 * 30; i++)
                q.Update(1f / 30f);
            Assert.AreEqual(8, q.Downgrades);
            Assert.AreEqual(1, q.Level.Msaa);
        }

        [Test]
        public void ArenaQuality_FastStream_NeverSteps()
        {
            var q = new ArenaQuality(null);
            q.Apply(null);
            for (var i = 0; i < 30 * 60; i++)
                q.Update(1f / 30f);
            Assert.AreEqual(0, q.Downgrades);
            Assert.AreEqual(4, q.Level.Msaa);
            Assert.IsTrue(q.Level.Shadows);
        }

        [TestCase("low", ArenaQuality.Preset.Low, 1)]
        [TestCase("HIGH", ArenaQuality.Preset.High, 4)]
        [TestCase(" high ", ArenaQuality.Preset.High, 4)]
        public void ArenaQuality_GfxParam_ForcesAPreset_NoLadder(string gfx, ArenaQuality.Preset preset, int msaa)
        {
            var q = new ArenaQuality(null);
            q.Apply(gfx);
            Assert.IsTrue(q.Forced);
            Assert.AreEqual(preset, q.Current);
            for (var i = 0; i < 20 * 30; i++) // 20 fps for 30 s
                q.Update(0.05f);
            Assert.AreEqual(0, q.Downgrades);
            Assert.AreEqual(msaa, q.Level.Msaa);
        }
    }
}
