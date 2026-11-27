namespace FallRush.Arena
{
    /// <summary>rush-core <c>MotorState.flags</c> as streamed in <c>frame.p[5]</c> (same bits as FallRush.Shared.MotorState).</summary>
    public static class MotorFlags
    {
        public const byte Grounded = 1;
        public const byte Diving = 2;
        public const byte DiveLanding = 4;
        public const byte Respawning = 8;
        public const byte Stumbling = 16;
        public const byte Bot = 128;
    }

    /// <summary>rush-core <c>SlotRules.flags</c> (<c>sf</c>) as streamed in <c>frame.p[6]</c>.</summary>
    public static class StateFlags
    {
        public const byte In = 1;
        public const byte Out = 2;
        public const byte Done = 4;
        public const byte Qualified = 8;
        public const byte Eliminated = 16;
        public const byte Agent = 32;
    }

    /// <summary>rush-core <c>hazards::lid::LidState</c> (same values as FallRush.Shared.Hazards.LidState).</summary>
    public static class LidStates
    {
        public const byte Idle = 0;
        public const byte Lit = 1;
        public const byte Flipped = 2;
        public const byte Retired = 3;
        public const byte RetireWarn = 4;
    }

    public enum ArenaMode : byte
    {
        None = 0,
        Race = 1,
        Survival = 2,
        Skill = 3,
        Final = 4,
    }

    /// <summary>Stream <c>map_key</c> values and the round each one is (gateway <c>frames::ROUND_NAMES</c>).</summary>
    public static class MapKeys
    {
        public const int BlockPartyDash = 0;
        public const int GooTower = 1;
        public const int StarScramble = 2;
        public const int CrumbleShelf = 3;
        public const int Lobby = 254;

        public static ArenaMode ModeOf(int mapKey)
        {
            switch (mapKey)
            {
                case BlockPartyDash: return ArenaMode.Race;
                case GooTower: return ArenaMode.Survival;
                case StarScramble: return ArenaMode.Skill;
                case CrumbleShelf: return ArenaMode.Final;
                default: return ArenaMode.None;
            }
        }

        /// <summary>The round number shown to people (1–4; 0 = lobby / unknown).</summary>
        public static int RoundOf(int mapKey) => (int)ModeOf(mapKey);

        /// <summary>Gateway round names (<c>frames::ROUND_NAMES</c>), indexed by round number.</summary>
        public static readonly string[] RoundNames = { "Lobby", "Capsule Run (Race)", "Goo Tower (Survival)", "Star Fountain (Skill)", "Lid Flip (Final)" };

        public static ArenaMode ParseMode(string mode)
        {
            switch (mode)
            {
                case "race": return ArenaMode.Race;
                case "survival": return ArenaMode.Survival;
                case "skill": return ArenaMode.Skill;
                case "final": return ArenaMode.Final;
                default: return ArenaMode.None;
            }
        }
    }

    public static class ArenaLimits
    {
        public const int MaxPlayers = 12;
        public const double TicksPerSecond = 30.0;
        /// <summary>Wire value for "no actor" in <c>event.a</c>.</summary>
        public const int NoActor = 255;
    }
}
