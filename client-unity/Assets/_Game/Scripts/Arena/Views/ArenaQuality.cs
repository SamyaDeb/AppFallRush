using UnityEngine;
using UnityEngine.Rendering.Universal;

namespace FallRush.Arena.Views
{
    /// <summary>
    /// Quality presets (doc 08 §2): "Broadcast" (Byte captures 1280×720 at 30 fps: a 720p-equivalent render scale,
    /// shadows only near the action, 30 fps target) and "Low" (no shadows, lower render scale). <c>?gfx=low|high</c>
    /// overrides; otherwise Broadcast, auto-downgraded to Low when fps stays under 25 for 3 s (never upgraded back
    /// mid-stream: no flicker on the broadcast).
    /// </summary>
    public sealed class ArenaQuality
    {
        public enum Preset { Broadcast, Low, High }

        public Preset Current { get; private set; } = Preset.Broadcast;
        public bool Forced { get; private set; }
        public float Fps { get; private set; } = 30f;
        public int Downgrades { get; private set; }

        private readonly Camera _cam;
        private float _slowFor, _acc;
        private int _frames;

        public ArenaQuality(Camera cam) => _cam = cam;

        public void Apply(string gfx)
        {
            var g = (gfx ?? "").Trim().ToLowerInvariant();
            Forced = g == "low" || g == "high";
            Set(g == "low" ? Preset.Low : g == "high" ? Preset.High : Preset.Broadcast);
        }

        public void Set(Preset p)
        {
            Current = p;
            var urp = UnityEngine.Rendering.GraphicsSettings.currentRenderPipeline as UniversalRenderPipelineAsset;
            // render at ≈ 720p whatever the canvas size (the capture is 720p): scale = 720 / screen height
            var h = Mathf.Max(1, Screen.height);
            var scale = p == Preset.High ? 1f : Mathf.Clamp(720f / h, 0.5f, 1f) * (p == Preset.Low ? 0.75f : 1f);
            // the URP asset is shared with the main game: in the editor a runtime edit would be saved into it (and change the
            // main build), so presets touch it only in a player
#if !UNITY_EDITOR
            if (urp != null)
            {
                urp.renderScale = scale;
                urp.shadowDistance = p == Preset.Low ? 0f : p == Preset.High ? 60f : 22f; // near players only
                urp.msaaSampleCount = p == Preset.High ? 4 : 1;
            }
#endif

#if !UNITY_EDITOR
            QualitySettings.shadows = p == Preset.Low ? UnityEngine.ShadowQuality.Disable : UnityEngine.ShadowQuality.HardOnly;
#endif
            Application.targetFrameRate = 30;
        }

        private int _appliedHeight = -1;

        public void Update(float dt)
        {
            // the render scale targets 720p from the canvas height: re-apply when the iframe is resized
            if (Screen.height != _appliedHeight)
            {
                _appliedHeight = Screen.height;
                Set(Current);
            }

            _acc += dt;
            _frames++;
            if (_acc >= 0.5f)
            {
                Fps = _frames / _acc;
                _acc = 0f;
                _frames = 0;
            }

            if (Forced || Current == Preset.Low || dt <= 0f)
                return;
            // a hidden tab delivers huge dt (or none): never downgrade on a background stall, only on sustained slow frames
            if (dt > 0.5f)
                return;
            _slowFor = Fps < 25f ? _slowFor + dt : 0f;
            if (_slowFor >= 3f)
            {
                Downgrades++;
                Set(Preset.Low);
            }
        }
    }
}
