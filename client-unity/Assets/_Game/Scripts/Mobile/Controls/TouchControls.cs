using FallRush.Client;
using UnityEngine;
using UnityEngine.EventSystems;
using UnityEngine.InputSystem.EnhancedTouch;
using UnityEngine.UI;
using ETouch = UnityEngine.InputSystem.EnhancedTouch.Touch;
using TouchPhase = UnityEngine.InputSystem.TouchPhase;

namespace FallRush.Mobile.Controls
{
    /// <summary>
    /// M1 touch controls → <see cref="VirtualPad"/> (merged by PlayerInputSampler / FollowCamera on Android).
    /// Left half: floating stick (appears under the thumb). Right half: drag = camera. Two buttons bottom-right:
    /// Jump (big) and Dive. Multi-touch via EnhancedTouch; a touch that starts on menu UI is ignored. Shown only
    /// while a <see cref="PlayerInputSampler"/> is driving a player.
    /// </summary>
    public sealed class TouchControls : MonoBehaviour
    {
        // layout in reference pixels (CanvasScaler 1920×1080, match height)
        private const float StickRadius = 150f, KnobRadius = 70f, DeadZone = 0.12f;
        private const float JumpSize = 230f, DiveSize = 170f;
        /// <summary>Touch-drag pixels → mouse-delta units (FollowCamera multiplies by GameSettings.Sensitivity).</summary>
        public static float LookScale = 0.35f;

        private static TouchControls _instance;
        private RectTransform _root, _stickBase, _knob, _jump, _dive;
        private Image _jumpImg, _diveImg;
        private int _stickId = -1, _lookId = -1, _jumpId = -1, _diveId = -1;
        private Vector2 _stickOrigin;
        private float _nextScan;
        private bool _shown;

        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void Install()
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            Ensure();
#endif
        }

        public static TouchControls Ensure()
        {
            if (_instance != null)
                return _instance;
            var go = new GameObject("TouchControls");
            DontDestroyOnLoad(go);
            _instance = go.AddComponent<TouchControls>();
            return _instance;
        }

        private void OnEnable()
        {
            EnhancedTouchSupport.Enable();
            Build();
        }

        private void OnDisable()
        {
            VirtualPad.Active = false;
            VirtualPad.Move = Vector2.zero;
            VirtualPad.JumpHeld = VirtualPad.DiveHeld = false;
        }

        private void Build()
        {
            if (_root != null)
                return;
            var canvas = gameObject.AddComponent<Canvas>();
            canvas.renderMode = RenderMode.ScreenSpaceOverlay;
            canvas.sortingOrder = 500;
            var scaler = gameObject.AddComponent<CanvasScaler>();
            scaler.uiScaleMode = CanvasScaler.ScaleMode.ScaleWithScreenSize;
            scaler.referenceResolution = new Vector2(1920, 1080);
            scaler.matchWidthOrHeight = 1f;
            _root = (RectTransform)transform;

            // readable on the pale arenas: dark translucent fills with a white ring + a dark outline ring (emulator check)
            var circle = MakeCircle(128);
            var ring = MakeRing(128, 0.12f);
            _stickBase = Disc("StickBase", circle, StickRadius * 2, BaseFill, out _stickImg);
            Ring(_stickBase, ring, StickRadius * 2, new Color(1, 1, 1, 0.85f));
            Ring(_stickBase, ring, StickRadius * 2 + 10, Outline);
            _knob = Disc("Knob", circle, KnobRadius * 2, new Color(1, 1, 1, 0.9f), out _);
            _knob.SetParent(_stickBase, false);
            Ring(_knob, ring, KnobRadius * 2 + 8, Outline);
            _jump = Disc("Jump", circle, JumpSize, JumpIdle, out _jumpImg);
            _dive = Disc("Dive", circle, DiveSize, DiveIdle, out _diveImg);
            Ring(_jump, ring, JumpSize + 8, Outline);
            Ring(_dive, ring, DiveSize + 8, Outline);
            // the stick rests here (dimmed) until a thumb goes down anywhere on the left half
            _stickBase.anchorMin = _stickBase.anchorMax = Vector2.zero;
            _stickBase.anchoredPosition = StickHome;
            Anchor(_jump, new Vector2(-190, 190));
            Anchor(_dive, new Vector2(-430, 120));
            Label(_jump, "JUMP");
            Label(_dive, "DIVE");
            SetShown(false);
        }

        private static readonly Color Outline = new Color(0.16f, 0.08f, 0.3f, 0.75f);
        private static readonly Color BaseFill = new Color(0.16f, 0.08f, 0.3f, 0.3f);
        private static readonly Color JumpIdle = new Color(1f, 0.78f, 0.15f, 0.75f);
        private static readonly Color DiveIdle = new Color(0.25f, 0.7f, 1f, 0.75f);
        private static readonly Vector2 StickHome = new Vector2(330, 290);
        private Image _stickImg;

        private static void Ring(RectTransform parent, Sprite s, float size, Color c)
        {
            var go = new GameObject("Ring", typeof(RectTransform), typeof(Image));
            var rt = (RectTransform)go.transform;
            rt.SetParent(parent, false);
            rt.sizeDelta = new Vector2(size, size);
            var img = go.GetComponent<Image>();
            img.sprite = s;
            img.color = c;
            img.raycastTarget = false;
        }

        /// <summary>A ring: alpha 1 between (1 − thickness)·r and r, anti-aliased.</summary>
        private static Sprite MakeRing(int n, float thickness)
        {
            var tex = new Texture2D(n, n, TextureFormat.RGBA32, false) { wrapMode = TextureWrapMode.Clamp };
            var px = new Color32[n * n];
            var r = n / 2f;
            var inner = r * (1f - thickness);
            for (var y = 0; y < n; y++)
            for (var x = 0; x < n; x++)
            {
                var d = Mathf.Sqrt((x + 0.5f - r) * (x + 0.5f - r) + (y + 0.5f - r) * (y + 0.5f - r));
                var a = Mathf.Clamp01(r - d) * Mathf.Clamp01(d - inner);
                px[y * n + x] = new Color32(255, 255, 255, (byte)(a * 255));
            }

            tex.SetPixels32(px);
            tex.Apply(false, true);
            return Sprite.Create(tex, new Rect(0, 0, n, n), new Vector2(0.5f, 0.5f), 100f);
        }

        private void RestStick()
        {
            _stickBase.anchoredPosition = StickHome;
            _knob.anchoredPosition = Vector2.zero;
            _stickBase.GetComponent<CanvasGroup>().alpha = 0.45f;
        }

        private RectTransform Disc(string name, Sprite s, float size, Color c, out Image img)
        {
            var go = new GameObject(name, typeof(RectTransform), typeof(Image));
            var rt = (RectTransform)go.transform;
            rt.SetParent(_root, false);
            rt.sizeDelta = new Vector2(size, size);
            img = go.GetComponent<Image>();
            img.sprite = s;
            img.color = c;
            img.raycastTarget = false; // touches are routed here by position, never through UGUI
            return rt;
        }

        private static void Anchor(RectTransform rt, Vector2 fromBottomRight)
        {
            rt.anchorMin = rt.anchorMax = new Vector2(1, 0);
            rt.anchoredPosition = fromBottomRight;
        }

        private static void Label(RectTransform parent, string text)
        {
            var go = new GameObject("Label", typeof(RectTransform), typeof(Text));
            var rt = (RectTransform)go.transform;
            rt.SetParent(parent, false);
            rt.anchorMin = Vector2.zero;
            rt.anchorMax = Vector2.one;
            rt.offsetMin = rt.offsetMax = Vector2.zero;
            var t = go.GetComponent<Text>();
            t.text = text;
            t.alignment = TextAnchor.MiddleCenter;
            t.fontSize = 40;
            t.fontStyle = FontStyle.Bold;
            t.color = Color.white;
            var o = go.AddComponent<Outline>();
            o.effectColor = new Color(0.16f, 0.08f, 0.3f, 0.9f);
            o.effectDistance = new Vector2(2, -2);
            t.font = Resources.GetBuiltinResource<Font>("LegacyRuntime.ttf");
            t.raycastTarget = false;
        }

        private static Sprite MakeCircle(int n)
        {
            var tex = new Texture2D(n, n, TextureFormat.RGBA32, false) { wrapMode = TextureWrapMode.Clamp };
            var px = new Color32[n * n];
            var r = n / 2f;
            for (var y = 0; y < n; y++)
            for (var x = 0; x < n; x++)
            {
                var d = Mathf.Sqrt((x + 0.5f - r) * (x + 0.5f - r) + (y + 0.5f - r) * (y + 0.5f - r));
                var a = Mathf.Clamp01(r - d); // 1 px anti-aliased edge
                px[y * n + x] = new Color32(255, 255, 255, (byte)(a * 255));
            }

            tex.SetPixels32(px);
            tex.Apply(false, true);
            return Sprite.Create(tex, new Rect(0, 0, n, n), new Vector2(0.5f, 0.5f), 100f);
        }

        private void SetShown(bool on)
        {
            _shown = on;
            _jump.gameObject.SetActive(on);
            _dive.gameObject.SetActive(on);
            _stickBase.gameObject.SetActive(on);
            if (!_stickBase.GetComponent<CanvasGroup>())
                _stickBase.gameObject.AddComponent<CanvasGroup>().blocksRaycasts = false;
            RestStick();
            VirtualPad.Active = on;
            if (!on)
            {
                _stickId = _lookId = _jumpId = _diveId = -1;
                VirtualPad.Move = Vector2.zero;
                VirtualPad.JumpHeld = VirtualPad.DiveHeld = false;
            }
        }

        private void Update()
        {
            if (Time.unscaledTime >= _nextScan)
            {
                _nextScan = Time.unscaledTime + 0.5f;
                var sampler = FindAnyObjectByType<PlayerInputSampler>();
                var want = sampler != null && sampler.isActiveAndEnabled && !CursorPolicy.Spectating;
                if (want != _shown)
                    SetShown(want);
            }

            if (!_shown)
                return;
            var scale = _root.lossyScale.x > 0 ? _root.lossyScale.x : 1f; // reference px → screen px
            var jumpC = RectTransformUtility.WorldToScreenPoint(null, _jump.position);
            var diveC = RectTransformUtility.WorldToScreenPoint(null, _dive.position);
            var jumpR = JumpSize * 0.5f * scale * 1.25f; // generous hit circles
            var diveR = DiveSize * 0.5f * scale * 1.25f;

            foreach (var t in ETouch.activeTouches)
            {
                var id = t.touchId;
                var p = t.screenPosition;
                switch (t.phase)
                {
                    case TouchPhase.Began:
                        if (EventSystem.current != null && EventSystem.current.IsPointerOverGameObject(id))
                            break; // a menu / HUD button got it
                        if (_jumpId < 0 && (p - jumpC).sqrMagnitude <= jumpR * jumpR)
                        {
                            _jumpId = id;
                            VirtualPad.JumpEdge = true;
                        }
                        else if (_diveId < 0 && (p - diveC).sqrMagnitude <= diveR * diveR)
                        {
                            _diveId = id;
                            VirtualPad.DiveEdge = true;
                        }
                        else if (_stickId < 0 && p.x < Screen.width * 0.5f)
                        {
                            _stickId = id;
                            _stickOrigin = p;
                            _stickBase.position = p;
                            _stickBase.GetComponent<CanvasGroup>().alpha = 1f;
                            _knob.anchoredPosition = Vector2.zero;
                        }
                        else if (_lookId < 0 && p.x >= Screen.width * 0.5f)
                            _lookId = id;
                        break;
                    case TouchPhase.Moved:
                    case TouchPhase.Stationary:
                        if (id == _stickId)
                        {
                            var d = (p - _stickOrigin) / (StickRadius * scale);
                            if (d.sqrMagnitude > 1f)
                                d.Normalize();
                            _knob.anchoredPosition = d * StickRadius;
                            VirtualPad.Move = d.magnitude < DeadZone ? Vector2.zero : d;
                        }
                        else if (id == _lookId)
                            VirtualPad.Look += t.delta * LookScale / scale;
                        break;
                    case TouchPhase.Ended:
                    case TouchPhase.Canceled:
                        Release(id);
                        break;
                }
            }

            VirtualPad.JumpHeld = _jumpId >= 0;
            VirtualPad.DiveHeld = _diveId >= 0;
            _jumpImg.color = _jumpId >= 0 ? new Color(1f, 0.9f, 0.4f, 0.95f) : JumpIdle;
            _diveImg.color = _diveId >= 0 ? new Color(0.5f, 0.85f, 1f, 0.95f) : DiveIdle;
        }

        private void Release(int id)
        {
            if (id == _stickId)
            {
                _stickId = -1;
                VirtualPad.Move = Vector2.zero;
                RestStick();
            }

            if (id == _lookId)
                _lookId = -1;
            if (id == _jumpId)
                _jumpId = -1;
            if (id == _diveId)
                _diveId = -1;
        }

        private void OnApplicationPause(bool paused)
        {
            if (paused)
                SetShown(false); // no stuck stick / held buttons after the wallet app or a call
        }
    }
}
