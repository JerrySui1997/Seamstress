using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using UnityEditor;
using UnityEngine;
using UnityEngine.Rendering;
using UnityEngine.Rendering.Universal;
using TextureWorkshop.Editor;

public static class UnityUrpValidation
{
    [Serializable] private sealed class Manifest
    {
        public string format, preset, mesh, normal_convention;
        public int version;
        public Entry[] materials;
    }
    [Serializable] private sealed class Entry
    {
        public long texture_set_id;
        public string name, mesh_material, directory;
        public int[] resolution;
        public bool transparent;
        public float height_min_metres, height_max_metres;
        public string[] maps;
    }
    private static readonly List<string> results = new List<string>();
    private const string PathName = "Assets/Washer/texture-workshop.json";
    private static string original;

    public static void Run()
    {
        original = File.ReadAllText(PathName);
        try
        {
            AssetDatabase.Refresh(ImportAssetOptions.ForceSynchronousImport);
            Check("reject traversal before mutation", () => Reject(m => m.mesh = "../Washer/../missing.obj"));
            Check("reject duplicate bindings without assets or importer edits", () => Reject(m => m.materials[1].mesh_material = m.materials[0].mesh_material));
            Check("reject duplicate IDs without assets or importer edits", () => Reject(m => m.materials[1].texture_set_id = m.materials[0].texture_set_id));
            Check("reject undeclared required map", () => Reject(m => m.materials[0].maps = m.materials[0].maps.Where(p => p != "normal.png").ToArray()));
            Check("reject missing OBJ binding", () => Reject(m => m.materials[1].mesh_material = "unknown"));
            Check("reject incorrect resolution", () => Reject(m => m.materials[0].resolution = new[] { 5, 7 }));
            Check("late failure restores import settings and removes owned output", LateFailure);
            GameObject prefab = null;
            Check("valid Lit flags, shader properties and prefab bindings", () => { prefab = TextureWorkshopImporter.Import(PathName); Validate(prefab, false); });
            Check("repeat import creates fresh destination", () =>
            {
                var second = TextureWorkshopImporter.Import(PathName);
                Require(AssetDatabase.GetAssetPath(second) != AssetDatabase.GetAssetPath(prefab), "Prefab path reused");
                Validate(second, false);
            });
            Check("Unlit opacity and bindings", () =>
            {
                var manifest = JsonUtility.FromJson<Manifest>(original);
                manifest.preset = "unity_urp_unlit";
                File.WriteAllText(PathName, JsonUtility.ToJson(manifest));
                Validate(TextureWorkshopImporter.Import(PathName), true);
                File.WriteAllText(PathName, original);
            });
            Check("visible URP engine render", () => Render(prefab));
        }
        catch (Exception error) { results.Add("FATAL " + error); }
        finally
        {
            File.WriteAllText(PathName, original);
            File.WriteAllLines("../results.txt", results);
            EditorApplication.Exit(results.Any(s => s.StartsWith("FAIL") || s.StartsWith("FATAL")) ? 1 : 0);
        }
    }
    private static void Check(string name, Action action)
    {
        try { action(); results.Add("PASS " + name); }
        catch (Exception error) { results.Add("FAIL " + name + "\n" + error); }
        Debug.Log(results[results.Count - 1]);
    }
    private static void Require(bool condition, string message)
    {
        if (!condition) throw new Exception(message);
    }
    private static string[] Files() => Directory.GetFiles("Assets/Washer", "*", SearchOption.AllDirectories).OrderBy(p => p).ToArray();
    private static Dictionary<string, byte[]> Metas() => Files().Where(p => p.EndsWith(".png.meta")).ToDictionary(p => p, File.ReadAllBytes);
    private static void Reject(Action<Manifest> modify)
    {
        var before = Files();
        var metas = Metas();
        var manifest = JsonUtility.FromJson<Manifest>(original);
        modify(manifest);
        File.WriteAllText(PathName, JsonUtility.ToJson(manifest));
        bool rejected = false;
        try { TextureWorkshopImporter.Import(PathName); }
        catch (Exception) { rejected = true; }
        finally { File.WriteAllText(PathName, original); }
        Require(rejected, "Invalid manifest accepted");
        Require(before.SequenceEqual(Files()), "Rejected import left new assets");
        foreach (var item in metas) Require(item.Value.SequenceEqual(File.ReadAllBytes(item.Key)), "Rejected import changed " + item.Key);
    }
    private static void LateFailure()
    {
        // A real filesystem conflict blocks prefab save after texture reimports.
        // The watcher runs without Unity calls and only touches this fresh test output.
        bool injected = false;
        using var watcher = new FileSystemWatcher("Assets/Washer");
        watcher.Created += (sender, change) =>
        {
            if (change.Name.StartsWith("Workshop Materials", StringComparison.Ordinal)
                && Directory.Exists(change.FullPath))
            {
                Directory.CreateDirectory(System.IO.Path.Combine(change.FullPath, "Textured Asset.prefab"));
                injected = true;
            }
        };
        var before = Files();
        var metas = Metas();
        bool rejected = false;
        watcher.EnableRaisingEvents = true;
        try { TextureWorkshopImporter.Import(PathName); }
        catch (Exception) { rejected = true; }
        finally { watcher.EnableRaisingEvents = false; }
        Require(injected, "Filesystem conflict was not injected");
        Require(rejected, "Late failure was not propagated");
        Require(before.SequenceEqual(Files()), "Late failure left created assets");
        foreach (var item in metas) Require(item.Value.SequenceEqual(File.ReadAllBytes(item.Key)), "Late failure changed " + item.Key);
    }
    private static void Validate(GameObject prefab, bool unlit)
    {
        Require(prefab != null, "No prefab");
        var all = prefab.GetComponentsInChildren<Renderer>(true).SelectMany(r => r.sharedMaterials).ToArray();
        Require(all.Length > 0 && all.All(m => m != null), "Incomplete renderer bindings");
        Require(all.Select(m => m.name).Distinct().Count() == 2, "Expected two material bindings");
        foreach (Material material in all.Distinct())
        {
            Require(material.shader.name == "Universal Render Pipeline/" + (unlit ? "Unlit" : "Lit"), "Incorrect shader");
            Require(material.GetTexture("_BaseMap") != null, "No base map");
            var importer = (TextureImporter)AssetImporter.GetAtPath(AssetDatabase.GetAssetPath(material.GetTexture("_BaseMap")));
            Require(importer.sRGBTexture && !importer.alphaIsTransparency, "Base color flags");
            Require(importer.npotScale == TextureImporterNPOTScale.None, "Source dimensions must survive import");
            if (!unlit)
            {
                foreach (var property in new[] { "_BumpMap", "_MetallicGlossMap", "_OcclusionMap", "_EmissionMap" })
                    Require(material.GetTexture(property) != null, "Missing " + property);
                var normal = (TextureImporter)AssetImporter.GetAtPath(AssetDatabase.GetAssetPath(material.GetTexture("_BumpMap")));
                Require(normal.textureType == TextureImporterType.NormalMap && !normal.flipGreenChannel && !normal.convertToNormalmap, "Canonical normal flags");
                var packed = (TextureImporter)AssetImporter.GetAtPath(AssetDatabase.GetAssetPath(material.GetTexture("_MetallicGlossMap")));
                Require(!packed.sRGBTexture && material.GetFloat("_Smoothness") == 1, "Metallic/smoothness flags");
                Require(material.IsKeywordEnabled("_NORMALMAP") && material.IsKeywordEnabled("_METALLICSPECGLOSSMAP"), "Lit keywords");
            }
            if (material.name == "Hardware")
            {
                Require(material.GetFloat("_Surface") == 1 && material.GetFloat("_ZWrite") == 0 && material.renderQueue == 3000, "Transparency state");
                Require(importer.DoesSourceTextureHaveAlpha(), "Opacity alpha was lost");
                Require(!material.GetShaderPassEnabled("ShadowCaster"), "Transparent surfaces cast opaque shadows");
            }
        }
    }
    private static void Render(GameObject prefab)
    {
        Require(prefab != null, "Missing render prefab");
        var rendererData = ScriptableObject.CreateInstance<UniversalRendererData>();
        var pipeline = UniversalRenderPipelineAsset.Create(rendererData);
        GraphicsSettings.defaultRenderPipeline = pipeline;
        QualitySettings.renderPipeline = pipeline;
        var instance = UnityEngine.Object.Instantiate(prefab);
        var bounds = new Bounds();
        foreach (var renderer in instance.GetComponentsInChildren<Renderer>()) bounds.Encapsulate(renderer.bounds);
        var camera = new GameObject("Validation Camera").AddComponent<Camera>();
        camera.transform.position = bounds.center + new Vector3(1.4f, 0.9f, -1.8f) * bounds.size.magnitude;
        camera.transform.LookAt(bounds.center);
        camera.clearFlags = CameraClearFlags.SolidColor;
        camera.backgroundColor = new Color(0.035f, 0.045f, 0.065f);
        camera.nearClipPlane = 0.01f;
        camera.farClipPlane = 10000;
        camera.fieldOfView = 32;
        camera.gameObject.AddComponent<UniversalAdditionalCameraData>();
        var light = new GameObject("Validation Sun").AddComponent<Light>();
        light.type = LightType.Directional;
        light.intensity = 2;
        light.transform.rotation = Quaternion.Euler(35, -35, 0);
        RenderSettings.ambientLight = Color.gray;
        var target = new RenderTexture(960, 720, 24);
        target.Create();
        var request = new UniversalRenderPipeline.SingleCameraRequest { destination = target };
        RenderPipeline.SubmitRenderRequest(camera, request);
        RenderTexture.active = target;
        var image = new Texture2D(960, 720, TextureFormat.RGB24, false);
        image.ReadPixels(new Rect(0, 0, 960, 720), 0, 0);
        image.Apply();
        File.WriteAllBytes("../washer-urp.png", image.EncodeToPNG());
        var pixels = image.GetPixels32();
        Require(pixels.Select(p => (p.r << 16) | (p.g << 8) | p.b).Distinct().Count() > 100, "Render is blank");
        RenderTexture.active = null;
        target.Release();
    }
}
