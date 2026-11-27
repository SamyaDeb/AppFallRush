using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    public class PlaybackTests
    {
        [Test]
        public void Buffer_KeepsTenBeats_DedupesAndRecycles()
        {
            var h = new Harness();
            for (var b = 0; b < 15; b++)
                h.Burst(b, b * 10, 10);
            var buf = h.S.Buffer;
            Assert.AreEqual(100, buf.Count, "10 beats × 10 frames");
            Assert.AreEqual(5, buf.Oldest.Beat);
            Assert.AreEqual(50, buf.FirstSeq);
            Assert.AreEqual(150, buf.EndSeq);
            Assert.AreEqual(14, buf.NewestBeat);
            Assert.AreEqual(140, buf.BeatStartSeq(14));
            Assert.AreEqual(149, buf.BeatEndSeq(14));
            Assert.AreEqual(-1, buf.BeatStartSeq(4), "pruned");
            var rec = new FrameRec { Beat = 14, Tick = 140, P = new int[84], Count = 0, LidsLength = -1 };
            Assert.IsFalse(buf.Add(in rec), "not after the newest");
        }

        [Test]
        public void Reload_DropsFramesAfterItsTick_MarksCorrected_SequenceContinues()
        {
            var h = new Harness();
            h.Feed(T.Snapshot());
            h.Burst(3, 100, 30, verify: false);
            Assert.AreEqual(30, h.S.Buffer.Count);
            h.Feed(T.Reload(3, 109));
            Assert.AreEqual(10, h.S.Buffer.Count, "ticks 100..109 kept");
            Assert.AreEqual(20, h.S.ReloadDrops);
            Assert.IsTrue(h.S.Buffer.IsCorrected(3));
            Assert.AreEqual(BeatVerify.Corrected, h.S.State.Chain(3).Verify);
            h.Burst(4, 110, 5);
            Assert.AreEqual(10, h.S.Buffer.Get(10).Tick + 0 - 100, "seq 10 is the next beat's first frame");
            Assert.AreEqual(4, h.S.Buffer.Get(10).Beat);
            Assert.AreNotEqual(h.S.Buffer.Get(9).Epoch, h.S.Buffer.Get(10).Epoch, "a reload starts an epoch");
            h.Run(2000);
            Assert.AreEqual("Beat 4 ✓ checked", h.S.Overlay.ChainTicker);
        }

        [Test]
        public void Reload_WhilePlayingDroppedFrames_ClampsTheClock()
        {
            var h = new Harness();
            h.Burst(1, 0, 60, verify: false);
            h.Run(1500); // 0.3 s buffer, then ~36 frames
            Assert.Greater(h.S.Playback.Position, 30);
            h.Feed(T.Reload(1, 20));
            h.Run(100);
            Assert.AreEqual(20, h.S.Playback.Position, 1e-9, "held at the last kept frame");
            Assert.IsTrue(h.S.Playback.Holding);
        }

        [Test]
        public void Clock_PlaysABurstAtRealSpeed_AfterTheBuffer_ThenHolds()
        {
            var h = new Harness();
            h.Burst(5, 0, 120); // 4 s of play, all arriving at t = 0
            h.Run(290);
            Assert.AreEqual(0, h.S.Playback.Position, 1e-9, "not playable before 0.3 s");
            h.Run(1010);
            Assert.AreEqual(30, h.S.Playback.Position, 1.01, "1 s after the buffer → 30 ticks");
            Assert.AreEqual(1.0, h.S.Playback.Rate, 1e-9);
            Assert.IsFalse(h.S.Playback.Holding);
            h.Run(3500);
            Assert.AreEqual(119, h.S.Playback.Position, 1e-9);
            Assert.IsTrue(h.S.Playback.Holding, "decision window: hold the last frame");
            Assert.AreEqual(0, h.S.Playback.LagTicks, 1e-9);
        }

        [Test]
        public void Clock_CatchesUpWhenTheNextBurstArrivesEarly()
        {
            var h = new Harness();
            h.Burst(5, 0, 120);
            h.Run(1300); // 1 s played, 3 s of beat 5 left
            h.Burst(6, 120, 120);
            h.Run(400);
            Assert.Greater(h.S.Playback.BehindSeconds, 2.0);
            Assert.AreEqual(1.5, h.S.Playback.Rate, 1e-9, "> 2 s behind → 1.5×");
            var p0 = h.S.Playback.Position;
            h.Run(300);
            Assert.AreEqual(13.5, h.S.Playback.Position - p0, 0.01, "1.5 × 30 ticks/s");
            h.Run(6000);
            Assert.GreaterOrEqual(h.S.Playback.Position, 120);
            Assert.AreEqual(1.0, h.S.Playback.Rate, 1e-9, "inside the newest beat: real time");
        }

        [Test]
        public void Clock_JumpsToNearLiveWhenFarBehind()
        {
            var h = new Harness();
            h.Burst(1, 0, 120);
            h.Run(1000);
            for (var b = 2; b <= 6; b++)
                h.Burst(b, b * 120, 120); // a background tab: five more beats arrived at once
            h.Run(400);
            Assert.AreEqual(1, h.S.Playback.Jumps);
            Assert.AreEqual(h.S.Buffer.BeatStartSeq(6), (long)h.S.Playback.Position, 13, "at the newest beat");
            Assert.AreEqual(6, FrameInterpolator.FrameAt(h.S.Buffer, h.S.Playback.Position).Beat);
        }

        [Test]
        public void Clock_JoinStartsAtTheNewestBeat()
        {
            var h = new Harness();
            h.Feed(T.Snapshot(beat: 4));
            h.Burst(3, 0, 60);
            h.Burst(4, 60, 60);
            h.Run(400);
            Assert.AreEqual(4, FrameInterpolator.FrameAt(h.S.Buffer, h.S.Playback.Position).Beat, "the ring's older beat is not replayed live");
        }

        [Test]
        public void Clock_SlowMotionReplay_EndsOrYieldsToLive()
        {
            var h = new Harness();
            h.Burst(1, 0, 120);
            h.Run(5000);
            var c = h.S.Playback;
            Assert.IsTrue(c.StartReplay(h.S.Buffer, 30, 60));
            void Advance(double ms)
            {
                for (var k = 0; k < ms / 50.0; k++)
                {
                    h.Clock.NowMs += 50;
                    c.Update(h.Clock.NowMs, h.S.Buffer);
                }
            }

            Advance(1000);
            Assert.AreEqual(45, c.DisplayPosition, 1e-6, "0.5 × 30 ticks/s");
            Assert.AreEqual(119, c.Position, 1e-9, "live holds meanwhile");
            Advance(1500);
            Assert.IsFalse(c.InReplay);
            Assert.IsTrue(c.ReplayFinished);
            Assert.AreEqual(119, c.DisplayPosition, 1e-9);
            // a replay is cut short when live frames play again
            Assert.IsTrue(c.StartReplay(h.S.Buffer, 0, 100));
            h.Burst(2, 120, 60);
            Advance(400);
            Assert.IsFalse(c.InReplay);
        }
    }
}
