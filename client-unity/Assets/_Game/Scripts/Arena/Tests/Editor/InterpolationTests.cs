using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    public class InterpolationTests
    {
        private static PlayerRow R(int x, int y, int z, int yaw = 0, int motor = MotorFlags.Grounded, int state = 33) =>
            new PlayerRow { Slot = 0, X = x, Y = y, Z = z, Yaw = (byte)yaw, Motor = (byte)motor, State = (byte)state };

        [Test]
        public void Positions_LerpInMetres()
        {
            var p = FrameInterpolator.Blend(R(0, 1000, 0), R(300, 1000, -300), 0.5);
            Assert.AreEqual(0.15, p.Position.X, 1e-12);
            Assert.AreEqual(1.0, p.Position.Y, 1e-12);
            Assert.AreEqual(-0.15, p.Position.Z, 1e-12);
            Assert.AreEqual(9.0, p.Velocity.X, 1e-9, "0.3 m per 1/30 s");
            Assert.IsFalse(p.Snapped);
            Assert.IsTrue((p.Anim & AnimFlags.Run) != 0);
        }

        [TestCase(250, 10, 0.5, 2.0)] // across 0: 250 → 266 (=10), halfway = 258 = 2
        [TestCase(10, 250, 0.5, 2.0)]
        [TestCase(0, 128, 0.5, 192.0)] // exactly opposite: d = −128 (sbyte), goes down
        [TestCase(100, 120, 0.25, 105.0)]
        [TestCase(255, 0, 1.0, 0.0)]
        public void Yaw_ShortestArcOnTheByteCircle(int a, int b, double t, double expect)
        {
            Assert.AreEqual(expect, FrameInterpolator.LerpYaw256((byte)a, (byte)b, t), 1e-9);
        }

        [Test]
        public void YawDegrees_RushlingConvention()
        {
            var p = FrameInterpolator.Blend(R(0, 0, 0, 64), R(0, 0, 0, 64), 0);
            Assert.AreEqual(90.0, p.YawDegrees, 1e-9);
        }

        [Test]
        public void Respawn_Edge_Snaps_NoLerp()
        {
            var fallen = R(5000, -12000, 5000, 10, MotorFlags.Respawning);
            var spawned = R(0, 35, 0, 200, MotorFlags.Grounded);
            var mid = FrameInterpolator.Blend(fallen, spawned, 0.7);
            Assert.IsTrue(mid.Snapped);
            Assert.AreEqual(5.0, mid.Position.X, 1e-12, "holds the earlier frame");
            Assert.AreEqual(0, mid.Velocity.Length, 1e-12);
            Assert.IsTrue((mid.Anim & AnimFlags.Respawning) != 0);
            var at = FrameInterpolator.Blend(fallen, spawned, 1.0);
            Assert.AreEqual(0.0, at.Position.X, 1e-12);
            // entering RESPAWNING is an edge too
            Assert.IsTrue(FrameInterpolator.IsSnap(spawned, fallen));
        }

        [Test]
        public void Teleport_OverTwoMetres_Snaps()
        {
            Assert.IsFalse(FrameInterpolator.IsSnap(R(0, 0, 0), R(1900, 0, 0)));
            Assert.IsTrue(FrameInterpolator.IsSnap(R(0, 0, 0), R(2100, 0, 0)));
            Assert.IsTrue(FrameInterpolator.Blend(R(0, 0, 0), R(0, 0, 9000), 0.5).Snapped);
        }

        [Test]
        public void AnimFlags_FromMotorAndState()
        {
            ArenaVec3 still = default, run = new ArenaVec3(3, 0, 0);
            Assert.AreEqual(AnimFlags.Idle, FrameInterpolator.Anim(MotorFlags.Grounded, 1, still));
            Assert.AreEqual(AnimFlags.Run, FrameInterpolator.Anim(MotorFlags.Grounded, 1, run));
            Assert.AreEqual(AnimFlags.Air, FrameInterpolator.Anim(0, 1, run));
            Assert.AreEqual(AnimFlags.Air | AnimFlags.Dive, FrameInterpolator.Anim(MotorFlags.Diving, 1, run));
            Assert.AreEqual(AnimFlags.DiveLanding, FrameInterpolator.Anim(MotorFlags.Grounded | MotorFlags.DiveLanding, 1, run));
            Assert.AreEqual(AnimFlags.Stumble | AnimFlags.Run, FrameInterpolator.Anim(MotorFlags.Grounded | MotorFlags.Stumbling, 1, run));
            Assert.AreEqual(AnimFlags.Respawning, FrameInterpolator.Anim(MotorFlags.Respawning, 1, still));
            var f = FrameInterpolator.Anim(MotorFlags.Grounded | MotorFlags.Bot, StateFlags.Out | StateFlags.Eliminated | StateFlags.Qualified | StateFlags.Done, still);
            Assert.AreEqual(AnimFlags.Idle | AnimFlags.Bot | AnimFlags.Out | AnimFlags.Eliminated | AnimFlags.Qualified | AnimFlags.Done, f);
        }

        [Test]
        public void Sample_FromTheBuffer_AcrossEpochs_AndAtTheEnd()
        {
            var h = new Harness();
            h.Feed(T.Frame(1, 10, T.Row(0, 0, 0, 0) + "," + T.Row(2, 0, 0, 0)));
            h.Feed(T.Frame(1, 11, T.Row(0, 100, 0, 0) + "," + T.Row(1, 5, 5, 5)));
            h.Feed(T.Reload(1, 11)); // new epoch
            h.Feed(T.Frame(2, 12, T.Row(0, 200, 0, 0) + "," + T.Row(1, 5, 5, 5)));
            var poses = new PlayerPose[12];
            var buf = h.S.Buffer;
            Assert.AreEqual(2, FrameInterpolator.Sample(buf, 0.4, poses));
            Assert.AreEqual(0.04, poses[0].Position.X, 1e-12);
            Assert.IsFalse(poses[1].Present, "appears in the later frame: not before the midpoint");
            Assert.IsTrue(poses[2].Present, "gone in the later frame: visible until the midpoint");
            FrameInterpolator.Sample(buf, 0.75, poses);
            Assert.IsTrue(poses[1].Present);
            Assert.IsFalse(poses[2].Present);
            FrameInterpolator.Sample(buf, 1.5, poses);
            Assert.IsTrue(poses[0].Snapped, "no blend across a reload epoch");
            Assert.AreEqual(0.1, poses[0].Position.X, 1e-12);
            FrameInterpolator.Sample(buf, 2.0, poses);
            Assert.AreEqual(0.2, poses[0].Position.X, 1e-12, "the newest frame");
        }
    }
}
