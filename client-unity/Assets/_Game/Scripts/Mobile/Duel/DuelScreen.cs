using System;
using UnityEngine;

namespace FallRush.Mobile.Duel
{
    /// <summary>
    /// M4 (stub stage): the Duel side of the app.
    /// <list type="bullet">
    /// <item>B8: the app is landscape-only (MobileBuild); a Duel runs in portrait: <see cref="Portrait"/> on entry,
    /// <see cref="Landscape"/> on exit.</item>
    /// <item>"Beat my ghost": <see cref="Share"/> sends the link through Android's share sheet. The link is the custom
    /// scheme <c>fallrusharena://duel/&lt;id&gt;</c> (FallRushActivity accepts only that shape); a clickable https App
    /// Link needs the domain decision (S8).</item>
    /// <item>Opening a duel link: a ghost saved on this phone replays on the 2D board; any other id says plainly that
    /// ghosts cannot travel between phones yet (that needs the Duel program to store runs: no owner yet).</item>
    /// </list>
    /// </summary>
    public static class DuelScreen
    {
        /// <summary>FIN-03 fallback (judge wording): the release ships the Duel as a practice replay. The Duel program's
        /// open / submit / settle round trip through the rollup is not proven yet, so the app never claims a settled Duel.</summary>
        public const string PracticeLabel = "Practice Duel: ghost replay, no settlement";

        public static string Link(string id) => GhostTrack.IsId(id) ? "fallrusharena://duel/" + id : null;

        public const string ShareLead = "Beat my ghost — a replay of a recorded run";

        public static string ShareText(string id) => $"{ShareLead} in Fall Rush Arena ({PracticeLabel.ToLowerInvariant()}): {Link(id)}";

        public static void Portrait()
        {
            Screen.autorotateToLandscapeLeft = Screen.autorotateToLandscapeRight = false;
            Screen.autorotateToPortrait = true;
            Screen.autorotateToPortraitUpsideDown = false;
            Screen.orientation = ScreenOrientation.Portrait;
        }

        public static void Landscape()
        {
            Screen.autorotateToPortrait = Screen.autorotateToPortraitUpsideDown = false;
            Screen.autorotateToLandscapeLeft = Screen.autorotateToLandscapeRight = true;
            Screen.orientation = ScreenOrientation.AutoRotation;
        }

        /// <summary>Android share sheet with the ghost link (no-op outside Android players).</summary>
        public static void Share(string id)
        {
            if (Link(id) == null)
                return;
#if UNITY_ANDROID && !UNITY_EDITOR
            try
            {
                using (var up = new AndroidJavaClass("com.unity3d.player.UnityPlayer"))
                using (var act = up.GetStatic<AndroidJavaObject>("currentActivity"))
                using (var share = new AndroidJavaClass("com.fallrusharena.mobile.FallRushShare"))
                    share.CallStatic("share", act, ShareText(id));
            }
            catch (Exception e)
            {
                Debug.LogWarning("[mduel] share: " + e.Message);
            }
#endif
            Debug.Log("[mduel] shared ghost " + id);
        }

        /// <summary>A duel link was opened: replay the ghost if this phone has it; returns what happened (logged).</summary>
        public static string Open(string id)
        {
            if (!GhostTrack.IsId(id))
                return "not a ghost id";
            var g = GhostTrack.Load(Application.persistentDataPath, id);
            if (g == null)
                return PracticeLabel + ". This ghost is not on this phone: ghosts cannot travel between phones yet.";
            var why = FallRush.Mobile.Watch.ArenaBoard2D.OpenReplay(g.AsFrames(), "PRACTICE DUEL · GHOST " + id.Substring(0, 8) + " · NO SETTLEMENT");
            return why ?? $"{PracticeLabel}: replaying ghost {id.Substring(0, 8)} ({g.Samples.Length} ticks)";
        }
    }
}
