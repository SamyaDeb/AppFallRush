using NUnit.Framework;

namespace FallRush.Arena.Tests
{
    /// <summary>Smoke-test regression (Goo Tower): an agent knocked out in an earlier round is still in the frames with
    /// this round's flags clear; the director must not orbit / follow it (the view hides it).</summary>
    public sealed class DirectorFallenSeatTests
    {
        [Test]
        public void EliminatedSeat_IsFallen_AndNeverLeader_EvenWithCleanFrameFlags()
        {
            var st = new MatchState { Mode = ArenaMode.Survival };
            var poses = new PlayerPose[ArenaLimits.MaxPlayers];
            for (var s = 0; s < 3; s++)
            {
                poses[s].Present = true;
                poses[s].Slot = s;
                poses[s].State = StateFlags.In | StateFlags.Agent;
                poses[s].Position = new ArenaVec3(0, s == 1 ? 60 : 10 + s, 0); // slot 1 is the highest
            }

            st.Seats[1].Eliminated = true; // knocked out in round 1, frame flags clean
            var d = new ArenaDirector();
            Assert.IsTrue(d.IsFallen(1, st, poses));
            Assert.AreEqual(2, d.LeaderSlot(st, poses), "the highest seat still in the match");
            st.Seats[1].Eliminated = false;
            Assert.AreEqual(1, d.LeaderSlot(st, poses));
        }
    }
}
