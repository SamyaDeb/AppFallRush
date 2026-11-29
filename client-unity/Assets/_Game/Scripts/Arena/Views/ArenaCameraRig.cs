using System.Collections.Generic;
using FallRush.Arena;
using UnityEngine;

namespace FallRush.Arena.Views
{
    /// <summary>
    /// The director's camera (doc 08 §5): poses a plain Camera from <see cref="ArenaDirector"/>'s <see cref="Shot"/>.
    /// No Cinemachine, no input. A new shot is a hard cut; inside a shot the camera eases after its target. Look-down
    /// ≥ 32° except on Goo Tower (the game's P7 spectator rule, FollowCamera.cs: its laps overhead put a high camera
    /// inside the tower; there a closer camera keeps the target in view).
    /// </summary>
    public sealed class ArenaCameraRig
    {
        public const float MinLookDown = 32f;
        private readonly Camera _cam;
        private Vector3 _pos, _look;
        private Shot _last;
        private bool _has;
        private float _orbit;
        private float _followYaw = float.NaN;

        /// <summary>World bounds of the current map (centre + half extents, metres) for wide shots.</summary>
        public Bounds MapBounds = new Bounds(Vector3.zero, new Vector3(30, 10, 30));
        public bool GooTower;
        public bool Final;

        public ArenaCameraRig(Camera cam)
        {
            _cam = cam;
            _cam.fieldOfView = 50f;
            _cam.nearClipPlane = 0.2f;
            _cam.farClipPlane = 600f;
        }

        public Camera Camera => _cam;

        public void Update(in Shot shot, PlayerPose[] poses, float dt)
        {
            var cut = !_has || !shot.SameAs(in _last);
            _last = shot;
            _has = true;
            _orbit += dt * 12f;
            Target(in shot, poses, out var look, out var pos);
            if (cut)
            {
                _look = look;
                _pos = pos;
            }
            else
            {
                var k = 1f - Mathf.Exp(-dt * 3.5f);
                _look = Vector3.Lerp(_look, look, k);
                _pos = Vector3.Lerp(_pos, pos, k);
            }

            _cam.transform.position = _pos;
            _cam.transform.rotation = Quaternion.LookRotation((_look - _pos).normalized, Vector3.up);
        }

        private static bool Get(PlayerPose[] poses, int slot, out Vector3 p)
        {
            p = default;
            if (poses == null || slot < 0 || slot >= poses.Length || !poses[slot].Present)
                return false;
            var a = poses[slot].Position;
            p = new Vector3((float)a.X, (float)a.Y, (float)a.Z);
            return true;
        }

        private void Target(in Shot s, PlayerPose[] poses, out Vector3 look, out Vector3 pos)
        {
            var c = MapBounds.center;
            var ext = MapBounds.extents;
            switch (s.Kind)
            {
                case ShotKind.Wide:
                case ShotKind.None:
                default:
                {
                    if (Final)
                    {
                        // D4: the Final frames its lid shelf (MapBounds = FinalFrame: the grid + the players on it), the
                        // distance fitted to the lens; it was r × 1.55 + 6 m of bounds that took in every present seat
                        look = c;
                        pos = look - Dir(FinalDown, FinalYaw) * FitDistance(MapBounds, FinalDown, FinalYaw, _cam.fieldOfView, _cam.aspect);
                        return;
                    }

                    // elsewhere a high three-quarter view of the whole map
                    var r = Mathf.Max(ext.x, ext.z);
                    look = c;
                    pos = Orbit(c, r * 1.25f + 6f, 45f, 210f);
                    return;
                }
                case ShotKind.Orbit:
                {
                    if (!Get(poses, s.TargetSlot, out var p))
                        p = c;
                    look = p + Vector3.up * 0.6f;
                    pos = Orbit(look, 7.5f, GooTower ? 22f : 35f, _orbit);
                    return;
                }
            }
        }

        private Vector3 Orbit(Vector3 centre, float dist, float downDeg, float yawDeg) => centre - Dir(downDeg, yawDeg) * dist;

        private static Vector3 Dir(float downDeg, float yawDeg) => Quaternion.Euler(downDeg, yawDeg, 0f) * Vector3.forward;

        // ------------------------------------------------------------------ the Final's wide (D4)

        /// <summary>The Final's wide looks straight along the grid's columns (a three-quarter yaw shows the grid as a diamond
        /// and needs a third more distance), steeply enough that the camera stays inside the claw machine's top rim
        /// (±10.6 m, 19.6–20 m up) and looks down through the opening: from further out the rim, the claw rail and the glass
        /// cut across the grid. The horizon stays far above the frame.</summary>
        public const float FinalDown = 70f;
        public const float FinalYaw = 180f;
        /// <summary>Where the framed bounds may reach, in normalised device coordinates (−1..1): clear of the side and
        /// bottom edges, and of most of the round card / beat ring along the top (≈ 13 % of the height).</summary>
        public const float FitSide = 0.95f, FitTop = 0.78f, FitBottom = -0.95f;
        public const float FinalMinDistance = 8f, FinalMaxDistance = 60f;

        /// <summary>
        /// Distance from the bounds' centre, along the view direction (<paramref name="downDeg"/>, <paramref name="yawDeg"/>),
        /// at which all 8 corners of <paramref name="b"/> project inside the fit margins. Closed form per corner: with the
        /// corner at (x, y, z) in camera axes relative to the centre, its NDC x is x / ((d + z)·tan(hfov/2)), so
        /// d ≥ |x| / (tan·margin) − z; the same for y with the top / bottom margins.
        /// </summary>
        public static float FitDistance(Bounds b, float downDeg, float yawDeg, float vfovDeg, float aspect)
        {
            var rot = Quaternion.Euler(downDeg, yawDeg, 0f);
            Vector3 f = rot * Vector3.forward, r = rot * Vector3.right, u = rot * Vector3.up;
            var tanV = Mathf.Tan(vfovDeg * 0.5f * Mathf.Deg2Rad);
            var tanH = tanV * Mathf.Max(0.2f, aspect);
            var d = FinalMinDistance;
            for (var i = 0; i < 8; i++)
            {
                var k = Vector3.Scale(b.extents, new Vector3((i & 1) != 0 ? 1 : -1, (i & 2) != 0 ? 1 : -1, (i & 4) != 0 ? 1 : -1));
                float x = Vector3.Dot(k, r), y = Vector3.Dot(k, u), z = Vector3.Dot(k, f);
                d = Mathf.Max(d, Mathf.Abs(x) / (tanH * FitSide) - z);
                d = Mathf.Max(d, y >= 0f ? y / (tanV * FitTop) - z : -y / (tanV * -FitBottom) - z);
            }

            return Mathf.Min(d, FinalMaxDistance);
        }

        /// <summary>
        /// What the Final's wide frames: the main (largest) lid grid, plus every live player standing on or just above a
        /// grid (the lower shelf lies under the top one). Players anywhere else are left to the follow shots: falling
        /// through the clouds, or a stale pose far from the shelf. After a join mid-Final the knocked-out seats are not
        /// marked out yet and keep their last poses from earlier rounds (up to 185 m away): those stretched the frame to
        /// ~190 m and the camera framed the clouds from far above (A6-spectator §7b, D4).
        /// </summary>
        public static Bounds FinalFrame(Bounds[] grids, IReadOnlyList<Vector3> livePlayers)
        {
            var main = 0;
            for (var g = 1; g < grids.Length; g++)
                if (grids[g].size.x * grids[g].size.z > grids[main].size.x * grids[main].size.z)
                    main = g;
            var b = grids[main];
            if (livePlayers == null)
                return b;
            foreach (var p in livePlayers)
                for (var g = 0; g < grids.Length; g++)
                {
                    var gb = grids[g];
                    if (Mathf.Abs(p.x - gb.center.x) > gb.extents.x + 1.5f || Mathf.Abs(p.z - gb.center.z) > gb.extents.z + 1.5f
                        || p.y < gb.max.y - 2.5f || p.y > gb.max.y + 6f)
                        continue;
                    b.Encapsulate(p);
                    b.Encapsulate(p + Vector3.up * 1.6f); // the rushling's head and name tag
                    break;
                }

            return b;
        }

        /// <summary>Follow-type framing, used by <see cref="Update"/> for every shot kind that names a target.</summary>
        public static bool IsFollow(ShotKind k) => k != ShotKind.Wide && k != ShotKind.None && k != ShotKind.Orbit;

        /// <summary>Behind-and-above framing of one target (and an optional second), look-down per the P7 rule.</summary>
        public void Follow(in Shot s, PlayerPose[] poses, float dt)
        {
            var cut = !_has || !s.SameAs(in _last);
            _last = s;
            _has = true;
            if (!Get(poses, s.TargetSlot, out var a))
            {
                Update(Shot.Make(ShotKind.Wide, -1, "no target"), poses, dt);
                return;
            }

            var look = a + Vector3.up * 0.7f;
            var dist = 7f;
            if (Get(poses, s.SecondarySlot, out var b))
            {
                look = (a + b) * 0.5f + Vector3.up * 0.7f;
                dist = Mathf.Clamp(Vector3.Distance(a, b) * 1.4f + 5f, 6f, 16f);
            }

            if (s.Kind == ShotKind.Knockout || s.Kind == ShotKind.Qualify)
                dist *= 0.85f;
            // face from outside the map towards its centre (the course runs past the target, not away from it)
            var away = new Vector3(look.x - MapBounds.center.x, 0f, look.z - MapBounds.center.z);
            if (away.sqrMagnitude < 1f)
                away = Vector3.back;
            // the side is chosen once per shot: recomputing it every frame flipped the camera up to 180° when the target
            // crossed the map centre (Star Fountain), swinging it through the target
            if (cut || float.IsNaN(_followYaw))
                _followYaw = Mathf.Atan2(away.x, away.z) * Mathf.Rad2Deg + 180f + 20f;
            var yaw = _followYaw;
            var down = GooTower ? 24f : Mathf.Max(MinLookDown, 36f);
            var pos = Orbit(look, dist, down, yaw);
            if (cut)
            {
                _look = look;
                _pos = pos;
            }
            else
            {
                var k = 1f - Mathf.Exp(-dt * 4f);
                _look = Vector3.Lerp(_look, look, k);
                _pos = Vector3.Lerp(_pos, pos, k);
            }

            _cam.transform.position = _pos;
            _cam.transform.rotation = Quaternion.LookRotation((_look - _pos).normalized, Vector3.up);
        }

        /// <summary>One entry point: follow-type shots frame their target, the rest are wide / orbit.</summary>
        public void Apply(in Shot s, PlayerPose[] poses, float dt)
        {
            if (IsFollow(s.Kind))
                Follow(in s, poses, dt);
            else
                Update(in s, poses, dt);
        }
    }
}
