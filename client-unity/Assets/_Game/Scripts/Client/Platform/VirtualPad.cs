#if UNITY_ANDROID || UNITY_EDITOR
using UnityEngine;

namespace FallRush.Client
{
    /// <summary>
    /// A11 mobile: on-screen controls (written by FallRush.Mobile's TouchControls) merged into the normal input path.
    /// Read only under <c>#if UNITY_ANDROID</c> (PlayerInputSampler, FollowCamera): WebGL and the Mac player never
    /// look at it; the file is empty outside Android and the editor (scripts/m0-android-webgl-identity.sh).
    /// </summary>
    public static class VirtualPad
    {
        /// <summary>The touch layer is on screen (false = nothing is merged).</summary>
        public static bool Active;
        /// <summary>Screen-space stick, x right, y up, length ≤ 1 (camera-relative like WASD).</summary>
        public static Vector2 Move;
        public static bool JumpHeld, DiveHeld;
        /// <summary>Press edges since the last sampled tick (cleared by the sampler).</summary>
        public static bool JumpEdge, DiveEdge;
        /// <summary>Camera drag since the last frame, in mouse-delta units (consumed by FollowCamera).</summary>
        public static Vector2 Look;

        public static Vector2 ConsumeLook()
        {
            var l = Look;
            Look = Vector2.zero;
            return l;
        }
    }
}
#endif
