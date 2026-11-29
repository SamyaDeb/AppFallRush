using System;
using System.IO;
using FallRush.Arena;
using FallRush.Client;
using FallRush.Net;
using FallRush.Shared;
using UnityEngine;
using UnityEngine.SceneManagement;

namespace FallRush.Arena.Views
{
    /// <summary>
    /// The Arena Spectate scene root (doc 08 §3–§6). It never simulates players: frames come from the gateway stream
    /// (WebGL: arena-bridge.js via <see cref="WebGLArenaSource"/>; editor: a recorded JSONL through
    /// <see cref="ReplayFrameSource"/>), the platform-neutral <see cref="ArenaSession"/> buffers, paces, interpolates and
    /// directs, and this class only draws: the map scene of the displayed round (loaded additively by map_key), one
    /// RushlingVisuals per seat, hazards (W6-03), the director camera, overlays and the podium.
    /// Never gated on focus or visibility (Application.runInBackground; doc 08 §1).
    /// </summary>
    public sealed class ArenaSpectate : MonoBehaviour
    {
        [Tooltip("Editor / batch: a recorded stream (record.mjs JSONL). Default: tools/arena-frames/rec/league-seed1.jsonl")]
        public string replayPath = "";
        public double replaySpeed = 1.0;

        public ArenaSession Session { get; private set; }
        public string LoadedMapScene { get; private set; }
        public int LoadedMapKey { get; private set; } = int.MinValue;
        public int VisualCount => _vis != null ? Array.FindAll(_vis, v => v != null).Length : 0;
        public string LastError { get; private set; }
        /// <summary>Seconds since the current map finished loading.</summary>
        public float MapSeconds => _mapLoadedAt > 0 ? Time.realtimeSinceStartup - _mapLoadedAt : 0f;
        public float Fps => _quality != null ? _quality.Fps : 0f;
        private float _mapLoadedAt;

        private IArenaFrameSource _source;
        private ArenaCameraRig _rig;
        private ArenaOverlays _ui;
        private ArenaQuality _quality;
        private MapInfo _map;
        private Scene _mapScene;
        private bool _loading;
        private RushlingVisuals[] _vis;
        private HazardViewDriver _hazards;
        private ArenaLidGridView _lids;
        private HazardSet _hz, _lidGeometry;
        private uint _roundStart;
        private ChampionPodium _podium;

        private void Awake()
        {
            Application.runInBackground = true;
            Application.targetFrameRate = 30;
            QualitySettings.vSyncCount = 0;
            var cam = GetComponentInChildren<Camera>() ?? Camera.main;
            if (cam == null)
            {
                cam = new GameObject("ArenaCamera", typeof(Camera), typeof(AudioListener)).GetComponent<Camera>();
                cam.transform.SetParent(transform, false);
            }

            cam.tag = "MainCamera";
            _rig = new ArenaCameraRig(cam);
            _ui = new ArenaOverlays();
            _quality = new ArenaQuality(cam);
            OpenSource();
        }

        private void OpenSource()
        {
            IArenaClock clock;
            if (WebGLArenaSource.Available)
            {
                var src = new WebGLArenaSource();
                if (src.State == ArenaLinkState.Idle)
                    src.Connect(WebGLArenaSource.PageWatchUrl, -1); // the page normally opened it before Unity loaded
                _source = src;
                clock = src;
                _quality.Apply(WebGLArenaSource.PageGfx);
                ArenaWording.Cluster = WebGLArenaSource.PageCluster;
            }
            else
            {
                clock = new SystemClock();
                var path = string.IsNullOrEmpty(replayPath) ? DefaultReplay() : replayPath;
                if (path != null && File.Exists(path))
                {
                    var sp = ArgValue("-arenaReplaySpeed");
                    var speed = ReplaySpeedOverride > 0 ? ReplaySpeedOverride
                        : double.TryParse(sp, System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out var v) && v > 0 ? v : replaySpeed;
                    var r = new ReplayFrameSource(File.ReadAllBytes(path), clock) { Speed = speed };
                    r.Connect(path, -1);
                    _source = r;
                }
                else
                    LastError = "no stream: set replayPath (run node tools/arena-frames/unpack.mjs)";
                _quality.Apply(ArgValue("-arenaGfx"));
                ArenaWording.Cluster = ArgValue("-arenaChain");
            }

            Session = new ArenaSession(_source, clock);
            Session.OnDiagnostic = d => Debug.LogWarning("[arena] " + d);
        }

        /// <summary>Tests: the recorded stream (and its speed) the next ArenaSpectate opens in the editor.</summary>
        public static string ReplayOverride;
        public static double ReplaySpeedOverride;

        private static string DefaultReplay()
        {
            if (!string.IsNullOrEmpty(ReplayOverride))
                return ReplayOverride;
            var arg = ArgValue("-arenaReplay");
            if (!string.IsNullOrEmpty(arg))
                return arg;
            var p = Path.GetFullPath(Path.Combine(Application.dataPath, "../../tools/arena-frames/rec/league-seed1.jsonl"));
            return File.Exists(p) ? p : null;
        }

        private static string ArgValue(string key)
        {
            var a = Environment.GetCommandLineArgs();
            for (var i = 0; i < a.Length - 1; i++)
                if (a[i] == key)
                    return a[i + 1];
            return "";
        }

        private void Update() => Tick(Time.unscaledDeltaTime);

        /// <summary>One frame of the spectator (Update, or a batch smoke test calling it directly).</summary>
        public void Tick(float dt)
        {
            try
            {
                Session.Update();
                EnsureMap(Session.State.MapKey);
                if (_map != null && !_loading)
                {
                    DrivePlayers(dt);
                    DriveHazards();
                    DrivePodium();
                }

                _rig.MapBounds = WideBounds();
                var shot = Session.Shot;
                if (shot.Kind == ShotKind.Podium && _podium != null)
                    PodiumCamera(dt);
                else
                    _rig.Apply(in shot, Session.Poses, dt);
                _ui.Update(Session.Overlay, Session, _rig.Camera, Session.Poses);
                _quality.Update(dt);
            }
            catch (Exception e)
            {
                LastError = e.ToString();
                Debug.LogException(e);
            }
        }

        // ------------------------------------------------------------------ map scenes

        private void EnsureMap(int mapKey)
        {
            if (mapKey < 0 || _loading || mapKey == LoadedMapKey)
                return;
            var scene = NetBootstrap.SceneForMap((byte)mapKey);
            if (string.IsNullOrEmpty(scene))
                return;
            _loading = true;
            var prev = _mapScene;
            var target = mapKey;
            ClearMapViews();
            var op = SceneManager.LoadSceneAsync(scene, LoadSceneMode.Additive);
            if (op == null)
            {
                _loading = false;
                LastError = "map scene not in the build: " + scene;
                LoadedMapKey = mapKey;
                return;
            }

            op.completed += _ =>
            {
                if (prev.IsValid() && prev.isLoaded)
                    SceneManager.UnloadSceneAsync(prev);
                try
                {
                    _mapScene = SceneManager.GetSceneByName(scene);
                    OnMapLoaded(_mapScene, target, scene);
                }
                catch (Exception e)
                {
                    // never leave _loading stuck: the stream goes on (players without hazards beat a frozen view)
                    LastError = e.ToString();
                    Debug.LogException(e);
                }
                finally
                {
                    _loading = false;
                }
            };
        }

        private void OnMapLoaded(Scene s, int mapKey, string name)
        {
            LoadedMapKey = mapKey;
            LoadedMapScene = name;
            _mapLoadedAt = Time.realtimeSinceStartup;
            _map = null;
            foreach (var root in s.GetRootGameObjects())
            {
                // the map's own camera / listener would fight the director; its light and look stay
                foreach (var c in root.GetComponentsInChildren<Camera>(true))
                    c.enabled = false;
                foreach (var l in root.GetComponentsInChildren<AudioListener>(true))
                    l.enabled = false;
                if (_map == null)
                    _map = root.GetComponentInChildren<MapInfo>(true);
            }

            if (s.IsValid())
                SceneManager.SetActiveScene(s); // lighting / skybox / fog of the map
            WorldLook.OnMapLoaded(); // the game's look (ambient, sun, fog, sky), as SandboxView does on every map
            BuildVisuals();
            _hazards = _map != null ? new HazardViewDriver(_map) { DrawInstanced = false } : null;
            _lids = _map != null && _map.lidGrids != null && _map.lidGrids.Length > 0 ? new ArenaLidGridView(_map) : null;
            _mapBounds = MapBounds(s);
            _rig.MapBounds = _mapBounds;
            _rig.GooTower = mapKey == MapPoolV1.GooTower;
            _rig.Final = mapKey == MapPoolV1.CrumbleShelf;
            RebuildHazards(force: true);
        }

        /// <summary>What a wide shot frames. The Final: its main lid grid + the live players on a grid
        /// (<see cref="ArenaCameraRig.FinalFrame"/>; D4). Elsewhere the live players (the map scenes' renderer bounds
        /// include far cloud backdrops, which framed the Final from 200 m up).</summary>
        private Bounds WideBounds()
        {
            var poses = Session.Poses;
            _live.Clear();
            for (var i = 0; i < poses.Length; i++)
            {
                if (!poses[i].Present || Session.Overlay.Agents[i].Out || (poses[i].Anim & AnimFlags.Out) != 0)
                    continue;
                _live.Add(new Vector3((float)poses[i].Position.X, (float)poses[i].Position.Y, (float)poses[i].Position.Z));
            }

            var grids = LidGridBounds();
            if (grids.Length > 0)
                return ArenaCameraRig.FinalFrame(grids, _live);

            Bounds? b = null;
            foreach (var p in _live)
            {
                if (b is Bounds bb) { bb.Encapsulate(p); b = bb; }
                else b = new Bounds(p, Vector3.one);
            }

            if (b is not Bounds r)
                return _mapBounds;
            r.Expand(new Vector3(8f, 2f, 8f));
            if (r.extents.x < 8f || r.extents.z < 8f)
                r.extents = new Vector3(Mathf.Max(8f, r.extents.x), r.extents.y, Mathf.Max(8f, r.extents.z));
            return r;
        }

        private readonly System.Collections.Generic.List<Vector3> _live = new System.Collections.Generic.List<Vector3>(ArenaLimits.MaxPlayers);
        private Bounds _mapBounds = new Bounds(Vector3.zero, new Vector3(30, 10, 30));

        private static Bounds MapBounds(Scene s)
        {
            var b = new Bounds(Vector3.zero, Vector3.zero);
            var any = false;
            foreach (var root in s.GetRootGameObjects())
            foreach (var r in root.GetComponentsInChildren<Renderer>())
            {
                if (r.bounds.size.magnitude > 400f)
                    continue; // skydomes / backdrops
                if (!any)
                {
                    b = r.bounds;
                    any = true;
                }
                else
                    b.Encapsulate(r.bounds);
            }

            return any ? b : new Bounds(Vector3.zero, new Vector3(30, 10, 30));
        }

        private void ClearMapViews()
        {
            if (_vis != null)
                foreach (var v in _vis)
                    if (v != null)
                        Destroy(v.gameObject);
            _vis = null;
            _hazards = null;
            _lids = null;
            _hz = _lidGeometry = null;
            _gridBounds = null;
            if (_podium != null)
                Destroy(_podium.gameObject);
            _podium = null;
            _map = null;
        }

        // ------------------------------------------------------------------ players

        private void BuildVisuals()
        {
            _vis = new RushlingVisuals[ArenaLimits.MaxPlayers];
            for (var i = 0; i < _vis.Length; i++)
            {
                var go = new GameObject("Rushling" + i);
                go.transform.SetParent(transform, false);
                var v = go.AddComponent<RushlingVisuals>();
                v.Build(i, _map != null ? _map.playerMaterial : null, _map != null ? _map.unlitMaterial : null);
                v.SetVisible(false);
                _vis[i] = v;
            }
        }

        private void DrivePlayers(float dt)
        {
            if (_vis == null)
                return;
            var poses = Session.Poses;
            for (var i = 0; i < _vis.Length; i++)
            {
                var v = _vis[i];
                ref readonly var p = ref poses[i];
                var tag = Session.Overlay.Agents[i];
                var show = p.Present && !tag.Out && (p.Anim & AnimFlags.Out) == 0;
                v.SetVisible(show);
                if (!show)
                    continue;
                v.SetPose(tag.Qualified ? RushlingVisuals.Pose.Qualified : RushlingVisuals.Pose.None);
                var feet = new Vector3((float)p.Position.X, (float)p.Position.Y, (float)p.Position.Z);
                var vel = new Vector3((float)p.Velocity.X, (float)p.Velocity.Y, (float)p.Velocity.Z);
                var yaw = (byte)((int)Math.Round(p.Yaw256) & 255);
                v.Drive(feet, vel, p.Motor, yaw, 0, p.Snapped ? 0.0001f : dt);
                if (p.Snapped)
                    v.transform.position = feet;
            }
        }

        // ------------------------------------------------------------------ hazards (W6-03)

        /// <summary>Timed hazards need the round's RoundParams; they exist only while the held World (snapshot / reload)
        /// is the displayed map's. Lid geometry falls back to variant A when the World is another round's: lid STATES
        /// always come from the frame nibbles.</summary>
        private void RebuildHazards(bool force)
        {
            if (_map == null)
                return;
            var wb = Session.State.WorldBytes;
            var exact = wb != null && wb.Length >= 22 && wb[7] == LoadedMapKey;
            if (!force && (_hz != null) == exact)
                return;
            if (exact)
            {
                var rp = new RoundParams
                {
                    MapId = wb[7], RoundIndex = wb[6], Variant = wb[8], Modifier = wb[9],
                    HazardSeed = BitConverter.ToUInt64(wb, 10), RoundStartTick = BitConverter.ToUInt32(wb, 18),
                };
                _roundStart = rp.RoundStartTick;
                _hz = _map.BuildHazards(in rp, out _);
                _lidGeometry = _hz;
            }
            else
            {
                _hz = null;
                _lidGeometry = _lids != null ? _map.BuildHazards(new RoundParams { MapId = (byte)Math.Max(0, LoadedMapKey) }, out _) : null;
            }

            _gridBounds = null;
        }

        /// <summary>One line about the current shot's target (smoke tests / diagnostics).</summary>
        public string DebugShot()
        {
            var sh = Session.Shot;
            var t = sh.TargetSlot;
            var cam = _rig.Camera.transform.position;
            if (t < 0 || t >= ArenaLimits.MaxPlayers)
                return $"shot {sh} cam {cam}";
            var p = Session.Poses[t];
            var vis = _vis != null && _vis[t] != null ? _vis[t].gameObject.activeInHierarchy + "@" + _vis[t].transform.position : "none";
            return $"shot {sh} target {t} present {p.Present} pos ({p.Position.X:F1},{p.Position.Y:F1},{p.Position.Z:F1}) out {Session.Overlay.Agents[t].Out} vis {vis} cam {cam}";
        }

        /// <summary>The director camera (framing tests).</summary>
        public Camera DirectorCamera => _rig.Camera;

        /// <summary>What the last wide shot framed (world bounds).</summary>
        public Bounds WideFrame => _rig.MapBounds;

        /// <summary>World bounds of each lid grid of the shown map (lid tops, in hazard order; empty off the Final).</summary>
        public Bounds[] LidGridBounds()
        {
            if (_lidGeometry == null || _lids == null)
                return Array.Empty<Bounds>();
            if (_gridBounds != null)
                return _gridBounds;
            var r = new Bounds[_lidGeometry.LidGrids.Length];
            for (var g = 0; g < r.Length; g++)
            {
                ref readonly var d = ref _lidGeometry.LidGrids[g];
                var half = (d.N * d.PitchMm - d.GapMm) * 0.0005f;
                r[g] = new Bounds(new Vector3(d.OriginXMm, d.TopMm - d.ThicknessMm * 0.5f, d.OriginZMm) * 0.001f,
                    new Vector3(half * 2f, d.ThicknessMm * 0.001f, half * 2f));
            }

            return _gridBounds = r;
        }

        private Bounds[] _gridBounds;

        /// <summary>True when timed hazards are posed from the round's own parameters (for the proof / smoke report).</summary>
        public bool HazardsExact => _hz != null;

        private void DriveHazards()
        {
            RebuildHazards(force: false);
            var f = Session.ShownFrame;
            if (f == null)
                return;
            var frac = Session.Playback.DisplayPosition - Math.Floor(Session.Playback.DisplayPosition);
            var tick = f.Tick + frac;
            if (_hz != null && _hazards != null)
                _hazards.Update(_hz, tick - _roundStart, false);
            if (_lids != null && _lidGeometry != null)
            {
                _lids.StreamStates = f.LidCount > 0 ? f.Lids : null;
                _lids.StreamCount = f.LidCount;
                _lids.Pose(_lidGeometry, tick - _roundStart, false);
                _lids.Draw();
            }
        }

        // ------------------------------------------------------------------ end

        private void DrivePodium()
        {
            var champ = Session.State.ChampionAnnounced ? Session.State.Champion : -1;
            if (champ >= 0 && _podium == null && _map != null)
                _podium = ChampionPodium.Create(transform, champ, _map);
        }

        private void PodiumCamera(float dt)
        {
            var cam = _rig.Camera.transform;
            var focus = _podium.FocusPoint;
            var pos = focus + new Vector3(0f, 2.2f, -8f);
            cam.position = Vector3.Lerp(cam.position, pos, 1f - Mathf.Exp(-dt * 3f));
            cam.rotation = Quaternion.LookRotation(focus - cam.position, Vector3.up);
        }

        /// <summary>
        /// Renders the director camera AND the overlays into a w×h texture (proof screenshots, batch smoke tests: there is
        /// no Game view in batch mode). The overlay canvas is switched to camera space for the capture and restored.
        /// </summary>
        public Texture2D Capture(int w = 1280, int h = 720)
        {
            var cam = _rig.Camera;
            var canvas = _ui.Root.GetComponent<Canvas>();
            var rt = RenderTexture.GetTemporary(w, h, 24);
            var prevTarget = cam.targetTexture;
            var prevMode = canvas.renderMode;
            try
            {
                cam.targetTexture = rt;
                canvas.renderMode = RenderMode.ScreenSpaceCamera;
                canvas.worldCamera = cam;
                canvas.planeDistance = cam.nearClipPlane + 0.05f;
                Canvas.ForceUpdateCanvases();
                cam.Render();
                var prevActive = RenderTexture.active;
                RenderTexture.active = rt;
                var tex = new Texture2D(w, h, TextureFormat.RGB24, false);
                tex.ReadPixels(new Rect(0, 0, w, h), 0, 0);
                tex.Apply();
                RenderTexture.active = prevActive;
                return tex;
            }
            finally
            {
                canvas.renderMode = prevMode;
                canvas.worldCamera = null;
                cam.targetTexture = prevTarget;
                RenderTexture.ReleaseTemporary(rt);
            }
        }

        private void OnDestroy()
        {
            try { _source?.Close(); } catch { /* closing */ }
        }
    }
}
