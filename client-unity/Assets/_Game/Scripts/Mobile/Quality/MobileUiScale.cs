using System.Collections.Generic;
using UnityEngine;
using UnityEngine.SceneManagement;
using UnityEngine.UI;

namespace FallRush.Mobile.Quality
{
    /// <summary>
    /// M1 mobile UI: the game's canvases scale from 1280×720 with match 0.5 (UiKit.CreateCanvas), which on a 20:9 phone
    /// leaves the text about 1.3 mm tall. On Android the scaler matches height and the UI grows by the extra width the
    /// phone has over 16:9 (1.25× on 20:9, capped), so the 1280-unit design width still fits on screen. Canvases are
    /// adjusted at runtime (no shared code change): on scene load and every 0.5 s for canvases built later.
    /// </summary>
    public sealed class MobileUiScale : MonoBehaviour
    {
        public const float MaxBoost = 1.3f;
        private static readonly Vector2 Design = new Vector2(1280, 720);
        private readonly HashSet<int> _done = new HashSet<int>();
        private float _next;

        /// <summary>Pure: the UI boost for a screen (EditMode-tested). 1 on 16:9 or narrower, then the width surplus.</summary>
        public static float Boost(int width, int height)
        {
            if (height <= 0)
                return 1f;
            var aspect = Mathf.Max(width, height) / (float)Mathf.Min(width, height);
            return Mathf.Clamp(aspect / (16f / 9f), 1f, MaxBoost);
        }

        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void Install()
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            var go = new GameObject("MobileUiScale");
            DontDestroyOnLoad(go);
            go.AddComponent<MobileUiScale>();
#endif
        }

        private void OnEnable() => SceneManager.sceneLoaded += OnScene;
        private void OnDisable() => SceneManager.sceneLoaded -= OnScene;
        private void OnScene(Scene s, LoadSceneMode m) => _next = 0;

        private void Update()
        {
            if (Time.unscaledTime < _next)
                return;
            _next = Time.unscaledTime + 0.5f;
            var boost = Boost(Screen.width, Screen.height);
            foreach (var sc in FindObjectsByType<CanvasScaler>(FindObjectsSortMode.None))
            {
                if (sc.uiScaleMode != CanvasScaler.ScaleMode.ScaleWithScreenSize || sc.referenceResolution != Design || !_done.Add(sc.GetInstanceID()))
                    continue;
                sc.matchWidthOrHeight = 1f;
                sc.referenceResolution = Design / boost;
            }
        }
    }
}
