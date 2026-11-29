using UnityEngine;
using UnityEngine.Rendering.Universal;

namespace FallRush.Arena.Views
{
    /// <summary>
    /// Quality presets (doc 08 §2): "Broadcast" (the default: a ≈ 1080p drawing height whatever the canvas size, 4× MSAA,
    /// shadows only near the action, 30 fps target), "High" (native resolution, 4× MSAA, far shadows) and "Low" (≈ 720p × 0.75,
    /// no MSAA, no shadows). <c>?gfx=low|high</c> forces a preset; otherwise Broadcast steps DOWN a ladder when fps stays under
    /// 25 for 3 s (<see cref="ArenaQualityLadder"/>: MSAA 4× → 2× → 1×, then render scale × 0.85 per step down to 0.5 of the
    /// target, shadows off last), one step per 3 s of sustained slow frames, never back up mid-stream (no flicker).
    /// </summary>
    public sealed class ArenaQuality
    {
        public enum Preset { Broadcast, Low, High }

        public Preset Current { get; private set; } = Preset.Broadcast;
        public bool Forced { get; private set; }
        public float Fps { get; private set; } = 30f;
        /// <summary>Ladder steps taken so far (0 = the preset's full quality).</summary>
        public int Downgrades => _level.Steps;
        public ArenaQualityLadder.Level Level => _level;
        /// <summary>The render scale last applied (after the ladder and the 1080p target).</summary>
        public float RenderScale { get; private set; } = 1f;

        private readonly Camera _cam;
        private ArenaQualityLadder.Level _level = ArenaQualityLadder.Initial(Preset.Broadcast);
        private ArenaQualityLadder.SlowFrames _slow;
        private float _acc;
        private int _frames;

        public ArenaQuality(Camera cam) => _cam = cam;

        public void Apply(string gfx)
        {
            var g = (gfx ?? "").Trim().ToLowerInvariant();
            Forced = g == "low" || g == "high";
            Set(g == "low" ? Preset.Low : g == "high" ? Preset.High : Preset.Broadcast);
        }

        /// <summary>Switches to a preset at its full quality (ladder reset).</summary>
        public void Set(Preset p)
        {
            Current = p;
            _level = ArenaQualityLadder.Initial(p);
            _slow = default;
            ApplyLevel();
        }

        private void ApplyLevel()
        {
            var h = Mathf.Max(1, Screen.height);
            RenderScale = ArenaQualityLadder.RenderScale(Current, h, _level);
            var shadowDistance = ArenaQualityLadder.ShadowDistance(Current, _level);
            if (_cam != null)
                _cam.allowMSAA = _level.Msaa > 1;
            // the URP asset is shared with the main game: in the editor a runtime edit would be saved into it (and change the
            // main build), so presets touch it only in a player
#if !UNITY_EDITOR
            var urp = UnityEngine.Rendering.GraphicsSettings.currentRenderPipeline as UniversalRenderPipelineAsset;
            if (urp != null)
            {
                urp.renderScale = RenderScale;
                urp.shadowDistance = shadowDistance;
                urp.msaaSampleCount = _level.Msaa;
            }

            QualitySettings.shadows = _level.Shadows ? UnityEngine.ShadowQuality.HardOnly : UnityEngine.ShadowQuality.Disable;
#endif
            Application.targetFrameRate = 30;
            Debug.Log($"[arena-gfx] preset={Current} forced={Forced} step={_level.Steps} msaa={_level.Msaa} scale={RenderScale:0.###} "
                      + $"(factor {_level.ScaleFactor:0.###}) shadows={(_level.Shadows ? shadowDistance.ToString("0") + "m" : "off")} "
                      + $"screen={Screen.width}x{Screen.height} draw≈{Mathf.RoundToInt(Screen.width * RenderScale)}x{Mathf.RoundToInt(h * RenderScale)}");
        }

        private int _appliedHeight = -1;

        public void Update(float dt)
        {
            // the render scale targets 1080p from the canvas height: re-apply (same ladder step) when the iframe is resized
            if (Screen.height != _appliedHeight)
            {
                _appliedHeight = Screen.height;
                ApplyLevel();
            }

            _acc += dt;
            _frames++;
            if (_acc >= 0.5f)
            {
                Fps = _frames / _acc;
                _acc = 0f;
                _frames = 0;
            }

            if (Forced || Current != Preset.Broadcast || ArenaQualityLadder.AtBottom(_level))
                return;
            if (_slow.Feed(dt, Fps) && ArenaQualityLadder.TryStepDown(ref _level))
                ApplyLevel();
        }
    }

    /// <summary>
    /// The pure part of <see cref="ArenaQuality"/> (no player, no URP asset: EditMode-testable): the step-down ladder, the
    /// render scale it maps to, and the sustained-slow-frame trigger.
    /// </summary>
    public static class ArenaQualityLadder
    {
        /// <summary>Broadcast's drawing-height target (px): render scale = clamp(1080 / screen height, 0.5, 1).</summary>
        public const float BroadcastTargetHeight = 1080f;
        /// <summary>Low's (forced) basis: ≈ 720p × 0.75, as before.</summary>
        public const float LowTargetHeight = 720f;
        public const float LowScale = 0.75f;
        /// <summary>Each render-scale step multiplies the factor by this, down to <see cref="MinScaleFactor"/>.</summary>
        public const float ScaleStep = 0.85f;
        public const float MinScaleFactor = 0.5f;
        /// <summary>fps under this for <see cref="SlowSeconds"/> (sustained) = one step down.</summary>
        public const float SlowFps = 25f;
        public const float SlowSeconds = 3f;
        /// <summary>A frame longer than this is a background stall (hidden tab), not a slow frame: ignored.</summary>
        public const float StallDt = 0.5f;

        public struct Level
        {
            public int Msaa;
            public float ScaleFactor;
            public bool Shadows;
            public int Steps;

            public override string ToString() => $"msaa {Msaa} × scale {ScaleFactor:0.###} shadows {(Shadows ? "on" : "off")} (step {Steps})";
        }

        public static Level Initial(ArenaQuality.Preset p) => p == ArenaQuality.Preset.Low
            ? new Level { Msaa = 1, ScaleFactor = 1f, Shadows = false }
            : new Level { Msaa = 4, ScaleFactor = 1f, Shadows = true };

        /// <summary>True when no step is left (MSAA off, scale at its floor, shadows off).</summary>
        public static bool AtBottom(in Level l) => l.Msaa <= 1 && l.ScaleFactor <= MinScaleFactor + 1e-4f && !l.Shadows;

        /// <summary>
        /// One step down: MSAA 4 → 2 → 1, then scale factor × 0.85 (floored at 0.5), then shadows off. False (unchanged) at the
        /// bottom. Every step lowers the cost; there is no step up.
        /// </summary>
        public static bool TryStepDown(ref Level l)
        {
            if (l.Msaa > 2)
                l.Msaa = 2;
            else if (l.Msaa > 1)
                l.Msaa = 1;
            else if (l.ScaleFactor > MinScaleFactor + 1e-4f)
                l.ScaleFactor = Mathf.Max(MinScaleFactor, l.ScaleFactor * ScaleStep);
            else if (l.Shadows)
                l.Shadows = false;
            else
                return false;
            l.Steps++;
            return true;
        }

        /// <summary>The preset's target render scale for a drawing buffer <paramref name="screenHeight"/> px high (before the ladder).</summary>
        public static float TargetScale(ArenaQuality.Preset p, int screenHeight)
        {
            var h = Mathf.Max(1, screenHeight);
            switch (p)
            {
                case ArenaQuality.Preset.High: return 1f;
                case ArenaQuality.Preset.Low: return Mathf.Clamp(LowTargetHeight / h, 0.5f, 1f) * LowScale;
                default: return Mathf.Clamp(BroadcastTargetHeight / h, 0.5f, 1f);
            }
        }

        public static float RenderScale(ArenaQuality.Preset p, int screenHeight, in Level l) =>
            Mathf.Clamp(TargetScale(p, screenHeight) * l.ScaleFactor, 0.1f, 1f);

        public static float ShadowDistance(ArenaQuality.Preset p, in Level l) =>
            !l.Shadows ? 0f : p == ArenaQuality.Preset.High ? 60f : 22f; // Broadcast: near players only

        /// <summary>
        /// Sustained-slow-frame trigger: true once fps has stayed under <see cref="SlowFps"/> for <see cref="SlowSeconds"/> of
        /// frames, then restarts the count (the next step needs another full 3 s). A fast window resets it; a stall frame
        /// (dt &gt; 0.5 s, e.g. a hidden tab) neither counts nor resets.
        /// </summary>
        public struct SlowFrames
        {
            public float SlowFor;

            public bool Feed(float dt, float fps)
            {
                if (dt <= 0f || dt > StallDt)
                    return false;
                SlowFor = fps < SlowFps ? SlowFor + dt : 0f;
                if (SlowFor < SlowSeconds)
                    return false;
                SlowFor = 0f;
                return true;
            }
        }
    }
}
