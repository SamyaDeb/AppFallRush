using FallRush.Arena.Views;
using UnityEditor;
using UnityEditor.SceneManagement;
using UnityEngine;
using UnityEngine.SceneManagement;

namespace FallRush.Arena.EditorTools
{
    /// <summary>
    /// Generates Assets/_Game/Scenes/ArenaSpectate.unity from code, so the scene is reproducible and reviewable as a diff:
    /// <code>Unity -batchmode -nographics -quit -projectPath client-unity -executeMethod FallRush.Arena.EditorTools.ArenaSceneBuilder.Generate</code>
    /// The scene holds only the ArenaSpectate root and its camera: the round maps load additively at runtime (map_key);
    /// overlays are built in code. It is NOT added to EditorBuildSettings (only ArenaBuild.WebGLSpectate builds it).
    /// </summary>
    public static class ArenaSceneBuilder
    {
        public const string ScenePath = "Assets/_Game/Scenes/ArenaSpectate.unity";

        [MenuItem("Fall Rush/Arena/Generate ArenaSpectate scene")]
        public static void Generate()
        {
            var scene = EditorSceneManager.NewScene(NewSceneSetup.EmptyScene, NewSceneMode.Single);
            var root = new GameObject("ArenaSpectate");
            root.AddComponent<ArenaSpectate>();
            var cam = new GameObject("ArenaCamera", typeof(Camera), typeof(AudioListener));
            cam.transform.SetParent(root.transform, false);
            cam.transform.position = new Vector3(0f, 30f, -40f);
            cam.transform.rotation = Quaternion.Euler(35f, 0f, 0f);
            var c = cam.GetComponent<Camera>();
            c.clearFlags = CameraClearFlags.SolidColor;
            c.backgroundColor = new Color(0.75f, 0.89f, 1f); // the sky until the first map loads
            cam.tag = "MainCamera";
            // a soft key light until the map's own light arrives (disabled by nothing: maps add theirs; this one is dim)
            var light = new GameObject("FallbackLight", typeof(Light));
            light.transform.SetParent(root.transform, false);
            light.transform.rotation = Quaternion.Euler(50f, -30f, 0f);
            var l = light.GetComponent<Light>();
            l.type = LightType.Directional;
            l.intensity = 0.35f;
            l.shadows = LightShadows.None;
            EditorSceneManager.SaveScene(scene, ScenePath);
            Debug.Log("[arena] generated " + ScenePath);
        }
    }
}
