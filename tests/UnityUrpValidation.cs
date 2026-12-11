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
            PrepareExternalResources();
            Check("reject existing OBJ outside export", () => Reject(m => m.mesh = "../External/asset.obj", confinement: true));
            Check("reject existing maps outside export", () => Reject(m => m.materials[0].directory = "../External/set_1", confinement: true));
            Check("reject existing manifest outside Assets", () => Reject(m => { }, "Assets/../Outside/texture-workshop.json", true));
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
    private static string[] Files() => Directory.GetFiles("Assets", "*", SearchOption.AllDirectories)
        .Concat(Directory.GetFiles("Outside", "*", SearchOption.AllDirectories)).OrderBy(p => p).ToArray();
    private static Dictionary<string, byte[]> Metas() => Files().Where(p => p.EndsWith(".png.meta")).ToDictionary(p => p, File.ReadAllBytes);
    private static void PrepareExternalResources()
    {
        foreach (string file in Directory.GetFiles("Assets/Washer", "*", SearchOption.AllDirectories))
        {
            if (file.EndsWith(".meta", StringComparison.Ordinal)) continue;
            string destination = "Assets/External/" + file.Substring("Assets/Washer/".Length);
            Directory.CreateDirectory(System.IO.Path.GetDirectoryName(destination));
            File.Copy(file, destination);
        }
        Directory.CreateDirectory("Outside");
        var manifest = JsonUtility.FromJson<Manifest>(original);
        manifest.mesh = "../Assets/External/asset.obj";
        foreach (var entry in manifest.materials) entry.directory = "../Assets/External/" + entry.directory;
        File.WriteAllText("Outside/texture-workshop.json", JsonUtility.ToJson(manifest));
        AssetDatabase.Refresh(ImportAssetOptions.ForceSynchronousImport);
        Require(AssetDatabase.LoadAssetAtPath<GameObject>("Assets/External/asset.obj") != null, "External OBJ control must import successfully");
    }
    private static void Reject(Action<Manifest> modify, string path = PathName, bool confinement = false)
    {
        var before = Files();
        var metas = Metas();
        string beforeManifest = File.ReadAllText(path);
        var manifest = JsonUtility.FromJson<Manifest>(beforeManifest);
        modify(manifest);
        File.WriteAllText(path, JsonUtility.ToJson(manifest));
        bool rejected = false;
        try { TextureWorkshopImporter.Import(path); }
        catch (Exception error)
        {
            rejected = !confinement || (error is InvalidDataException && error.Message.Contains("escapes its export folder"));
        }
        finally { File.WriteAllText(path, beforeManifest); }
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
        var manifest = JsonUtility.FromJson<Manifest>(File.ReadAllText(PathName));
        var entries = manifest.materials.ToDictionary(entry => entry.mesh_material);
        var source = AssetDatabase.LoadAssetAtPath<GameObject>("Assets/Washer/" + manifest.mesh);
        var expectedRenderers = source.GetComponentsInChildren<Renderer>(true);
        var actualRenderers = prefab.GetComponentsInChildren<Renderer>(true);
        Require(expectedRenderers.Length > 0 && expectedRenderers.Length == actualRenderers.Length, "Renderer count changed");
        string destination = System.IO.Path.GetDirectoryName(AssetDatabase.GetAssetPath(prefab)).Replace('\\', '/');
        for (int rendererIndex = 0; rendererIndex < expectedRenderers.Length; rendererIndex++)
        {
            var expected = expectedRenderers[rendererIndex];
            var actual = actualRenderers[rendererIndex];
            Require(AnimationUtility.CalculateTransformPath(expected.transform, source.transform)
                == AnimationUtility.CalculateTransformPath(actual.transform, prefab.transform), "Renderer hierarchy changed");
            Require(expected.sharedMaterials.Length == actual.sharedMaterials.Length, "Material slot count changed");
            for (int slot = 0; slot < expected.sharedMaterials.Length; slot++)
            {
                Entry entry = entries[expected.sharedMaterials[slot].name];
                Material material = actual.sharedMaterials[slot];
                Require(material != null, "Unbound renderer slot");
                Require(AssetDatabase.GetAssetPath(material) == destination + "/Set " + entry.texture_set_id + ".mat", "Wrong material assigned to renderer slot");
                Require(material.name == entry.name, "Material identity changed");
                ValidateMaterial(material, entry, unlit);
            }
        }
    }
    private static void ValidateMaterial(Material material, Entry entry, bool unlit)
    {
        Require(material.shader.name == "Universal Render Pipeline/" + (unlit ? "Unlit" : "Lit"), "Incorrect shader");
        ValidateMap(material, entry, "_BaseMap", "base_color.png", true);
        Require(material.GetColor("_BaseColor") == Color.white, "Base color multiplier changed");
        VerifyImportedAlpha((Texture2D)material.GetTexture("_BaseMap"), entry);
        if (!unlit)
        {
            ValidateMap(material, entry, "_BumpMap", "normal.png", false, true);
            ValidateMap(material, entry, "_MetallicGlossMap", "metallic_smoothness.png", false);
            ValidateMap(material, entry, "_OcclusionMap", "occlusion.png", false);
            ValidateMap(material, entry, "_EmissionMap", "emission.png", true);
            foreach (string property in new[] { "_WorkflowMode", "_Metallic", "_Smoothness", "_BumpScale", "_OcclusionStrength" })
                Require(material.GetFloat(property) == 1, "Incorrect Lit property " + property);
            Require(material.GetFloat("_SmoothnessTextureChannel") == 0, "Packed alpha must supply smoothness");
            Require(material.GetColor("_EmissionColor") == Color.white, "Emission multiplier changed");
            foreach (string keyword in new[] { "_NORMALMAP", "_METALLICSPECGLOSSMAP", "_OCCLUSIONMAP", "_EMISSION" })
                Require(material.IsKeywordEnabled(keyword), "Missing keyword " + keyword);
            Require(material.globalIlluminationFlags == MaterialGlobalIlluminationFlags.BakedEmissive, "Emission GI flag");
        }
        Require(material.GetFloat("_Surface") == (entry.transparent ? 1 : 0), "Surface state");
        Require(material.IsKeywordEnabled("_SURFACE_TYPE_TRANSPARENT") == entry.transparent, "Transparency keyword");
        if (entry.transparent)
        {
            Require(material.GetFloat("_Blend") == 0 && material.GetFloat("_ZWrite") == 0 && material.renderQueue == 3000, "Transparency state");
            Require(material.GetFloat("_SrcBlend") == (float)BlendMode.SrcAlpha
                && material.GetFloat("_DstBlend") == (float)BlendMode.OneMinusSrcAlpha
                && material.GetFloat("_SrcBlendAlpha") == (float)BlendMode.One
                && material.GetFloat("_DstBlendAlpha") == (float)BlendMode.OneMinusSrcAlpha, "Transparency blend factors");
            Require(material.GetTag("RenderType", false) == "Transparent", "Transparency tag");
            Require(!material.GetShaderPassEnabled("ShadowCaster"), "Transparent surfaces cast opaque shadows");
        }
    }
    private static void ValidateMap(Material material, Entry entry, string property, string filename, bool srgb, bool normal = false)
    {
        Texture texture = material.GetTexture(property);
        string path = "Assets/Washer/" + entry.directory + "/" + filename;
        Require(texture != null && AssetDatabase.GetAssetPath(texture) == path, "Wrong texture set/map at " + property);
        var importer = (TextureImporter)AssetImporter.GetAtPath(path);
        Require(importer.textureType == (normal ? TextureImporterType.NormalMap : TextureImporterType.Default), "Texture type " + path);
        Require(importer.sRGBTexture == srgb, "Texture color space " + path);
        Require(!importer.flipGreenChannel && !importer.convertToNormalmap, "Canonical normal conversion " + path);
        Require(importer.alphaSource == TextureImporterAlphaSource.FromInput && !importer.alphaIsTransparency, "Alpha settings " + path);
        Require(importer.npotScale == TextureImporterNPOTScale.None && importer.mipmapEnabled
            && importer.wrapMode == TextureWrapMode.Clamp && importer.maxTextureSize == 8192, "Texture sizing/filter flags " + path);
        Require(texture.width == entry.resolution[0] && texture.height == entry.resolution[1], "Imported texture dimensions " + path);
    }
    private static void VerifyImportedAlpha(Texture2D imported, Entry entry)
    {
        // Read the GPU-imported texture, rather than merely inspecting PNG metadata.
        // Alpha is linear even when RGB uses sRGB; permit bounded compression error.
        var source = new Texture2D(2, 2, TextureFormat.RGBA32, false, true);
        Require(ImageConversion.LoadImage(source, File.ReadAllBytes(AssetDatabase.GetAssetPath(imported))), "Could not decode source alpha");
        var target = RenderTexture.GetTemporary(imported.width, imported.height, 0, RenderTextureFormat.ARGBFloat, RenderTextureReadWrite.Linear);
        var readback = new Texture2D(imported.width, imported.height, TextureFormat.RGBAFloat, false, true);
        RenderTexture previous = RenderTexture.active;
        try
        {
            Graphics.Blit(imported, target);
            RenderTexture.active = target;
            readback.ReadPixels(new Rect(0, 0, imported.width, imported.height), 0, 0);
            readback.Apply();
            Color32[] expected = source.GetPixels32();
            Color[] actual = readback.GetPixels();
            Require(actual.Length == expected.Length, "Alpha sample dimensions");
            for (int index = 0; index < actual.Length; index++)
                Require(Mathf.Abs(actual[index].a - expected[index].a / 255f) <= 0.025f, "Imported alpha differs at pixel " + index);
            if (entry.transparent)
                Require(expected.Any(pixel => pixel.a > 0 && pixel.a < 255), "Transparency fixture needs fractional source alpha");
        }
        finally
        {
            RenderTexture.active = previous;
            RenderTexture.ReleaseTemporary(target);
            UnityEngine.Object.DestroyImmediate(source);
            UnityEngine.Object.DestroyImmediate(readback);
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
