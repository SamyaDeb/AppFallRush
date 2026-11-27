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
                    // Final: a top-angled wide on the lid shelf; elsewhere a high three-quarter view of the whole map
                    var r = Mathf.Max(ext.x, ext.z);
                    look = c;
                    var down = Final ? 62f : 45f;
                    pos = Orbit(c, r * (Final ? 1.55f : 1.25f) + 6f, down, Final ? 200f : 210f);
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

        private Vector3 Orbit(Vector3 centre, float dist, float downDeg, float yawDeg)
        {
            var d = Quaternion.Euler(downDeg, yawDeg, 0f) * Vector3.forward;
            return centre - d * dist;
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
