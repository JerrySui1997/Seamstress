## File integrations/unity/Editor/TextureWorkshopImporter.cs
```
using System;
using System.Collections.Generic;
using System.IO;
using UnityEditor;
using UnityEngine;
using UnityEngine.Rendering;

namespace TextureWorkshop.Editor
{
    /// <summary>Creates URP materials and a prefab from a Texture Workshop export.</summary>
    public static class TextureWorkshopImporter
    {
        [Serializable]
        private sealed class Manifest
        {
            public string format;
            public int version;
            public string preset;
            public string mesh;
            public string normal_convention;
            public MaterialEntry[] materials;
        }

        [Serializable]
        private sealed class MaterialEntry
        {
            public long texture_set_id;
            public string name;
            public string mesh_material;
            public string directory;
            public int[] resolution;
            public bool transparent;
            public float height_min_metres;
            public float height_max_metres;
            public string[] maps;
        }

        [MenuItem("Assets/Texture Workshop/Import URP Materials", false, 2100)]
        private static void ImportSelected()
        {
            string manifestPath = AssetDatabase.GetAssetPath(Selection.activeObject);
            Selection.activeObject = Import(manifestPath);
        }

        [MenuItem("Assets/Texture Workshop/Import URP Materials", true)]
        private static bool CanImportSelected()
        {
            return Path.GetFileName(AssetDatabase.GetAssetPath(Selection.activeObject)) == "texture-workshop.json";
        }

        public static GameObject Import(string manifestPath)
        {
            if (string.IsNullOrWhiteSpace(manifestPath))
                throw new ArgumentException("Select texture-workshop.json inside this project's Assets folder.");
            manifestPath = manifestPath.Replace('\\', '/');
            if (!manifestPath.StartsWith("Assets/", StringComparison.Ordinal) || !File.Exists(manifestPath))
                throw new ArgumentException("Select texture-workshop.json inside this project's Assets folder.");
            manifestPath = ResolveInside("Assets", manifestPath.Substring("Assets/".Length));
            Manifest manifest = JsonUtility.FromJson<Manifest>(File.ReadAllText(manifestPath));
            if (manifest == null || manifest.format != "texture-workshop-materials" || manifest.version != 1)
                throw new InvalidDataException("Unsupported Texture Workshop export manifest.");
            if (manifest.normal_convention != "+Y")
                throw new InvalidDataException("The export must contain canonical +Y normal maps.");
            if (manifest.materials == null || manifest.materials.Length == 0 || manifest.materials.Length > 128)
                throw new InvalidDataException("The manifest needs between 1 and 128 materials.");
            bool unlit = manifest.preset == "unity_urp_unlit";
            if (!unlit && manifest.preset != "unity_urp_lit" && manifest.preset != "standard")
                throw new InvalidDataException("Choose a Unity URP export preset.");
            Shader shader = Shader.Find(unlit ? "Universal Render Pipeline/Unlit" : "Universal Render Pipeline/Lit");
            if (shader == null)
                throw new InvalidOperationException("Install the Universal Render Pipeline package before importing these materials.");
            string folder = Path.GetDirectoryName(manifestPath).Replace('\\', '/');
            string meshPath = ResolveInside(folder, manifest.mesh);
            if (!string.Equals(Path.GetExtension(meshPath), ".obj", StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("The export mesh must be an OBJ.");
            GameObject source = AssetDatabase.LoadAssetAtPath<GameObject>(meshPath);
            if (source == null)
                throw new InvalidDataException("The exported OBJ must finish importing before creating the prefab.");

            // Validate every resource before creating project assets.
            Dictionary<string, byte[]> importerBackups = ValidateResources(folder, manifest, source, unlit);

            string output = AssetDatabase.GenerateUniqueAssetPath(folder + "/Workshop Materials");
            bool createdOutput = false;
            GameObject instance = null;
            var materials = new Dictionary<string, Material>(StringComparer.Ordinal);
            try
            {
                string outputGuid = AssetDatabase.CreateFolder(folder, Path.GetFileName(output));
                if (string.IsNullOrEmpty(outputGuid))
                    throw new IOException("Could not create the material destination.");
                createdOutput = true;
                foreach (MaterialEntry entry in manifest.materials)
                {
                    string directory = ResolveInside(folder, entry.directory);
                    var material = new Material(shader) { name = entry.name };
                    material.SetColor("_BaseColor", Color.white);
                    material.SetTexture("_BaseMap", LoadTexture(directory, "base_color.png", true));
                    if (!unlit)
                    {
                        material.SetFloat("_WorkflowMode", 1);
                        material.SetFloat("_Metallic", 1);
                        material.SetFloat("_Smoothness", 1);
                        material.SetFloat("_SmoothnessTextureChannel", 0);
                        material.SetTexture("_MetallicGlossMap", LoadTexture(directory, "metallic_smoothness.png", false));
                        material.EnableKeyword("_METALLICSPECGLOSSMAP");
                        material.SetTexture("_BumpMap", LoadTexture(directory, "normal.png", false, true));
                        material.SetFloat("_BumpScale", 1);
                        material.EnableKeyword("_NORMALMAP");
                        material.SetTexture("_OcclusionMap", LoadTexture(directory, "occlusion.png", false));
                        material.SetFloat("_OcclusionStrength", 1);
                        material.EnableKeyword("_OCCLUSIONMAP");
                        material.SetTexture("_EmissionMap", LoadTexture(directory, "emission.png", true));
                        material.SetColor("_EmissionColor", Color.white);
                        material.EnableKeyword("_EMISSION");
                        material.globalIlluminationFlags = MaterialGlobalIlluminationFlags.BakedEmissive;
                    }
                    if (entry.transparent)
                    {
                        material.SetFloat("_Surface", 1);
                        material.SetFloat("_Blend", 0);
                        material.SetFloat("_SrcBlend", (float)BlendMode.SrcAlpha);
                        material.SetFloat("_DstBlend", (float)BlendMode.OneMinusSrcAlpha);
                        material.SetFloat("_SrcBlendAlpha", (float)BlendMode.One);
                        material.SetFloat("_DstBlendAlpha", (float)BlendMode.OneMinusSrcAlpha);
                        material.SetFloat("_ZWrite", 0);
                        material.EnableKeyword("_SURFACE_TYPE_TRANSPARENT");
                        material.SetOverrideTag("RenderType", "Transparent");
                        material.renderQueue = (int)RenderQueue.Transparent;
                        material.SetShaderPassEnabled("ShadowCaster", false);
                    }
                    string materialPath = output + "/Set " + entry.texture_set_id + ".mat";
                    AssetDatabase.CreateAsset(material, materialPath);
                    if (!materials.TryAdd(entry.mesh_material, material))
                        throw new InvalidDataException("Duplicate mesh material binding in the manifest.");
                }
                instance = UnityEngine.Object.Instantiate(source);
                instance.name = Path.GetFileName(folder);
                foreach (Renderer renderer in instance.GetComponentsInChildren<Renderer>(true))
                {
                    Material[] assigned = renderer.sharedMaterials;
                    for (int index = 0; index < assigned.Length; index++)
                    {
                        string name = assigned[index] == null ? "" : assigned[index].name;
                        if (!materials.TryGetValue(name, out Material material))
                            throw new InvalidDataException("No exported texture set matches mesh material " + name);
                        assigned[index] = material;
                    }
                    renderer.sharedMaterials = assigned;
                }
                GameObject prefab = PrefabUtility.SaveAsPrefabAsset(instance, output + "/Textured Asset.prefab");
                if (prefab == null)
                    throw new IOException("Unity could not save the textured prefab.");
                AssetDatabase.SaveAssets();
                return prefab;
            }
            catch (Exception failure)
            {
                // Only this invocation's fresh destination is owned. Existing materials and
                // all source texture metadata survive even a failure during prefab creation.
                var failures = new List<Exception> { failure };
                if (createdOutput)
                {
                    try
                    {
                        if (!AssetDatabase.DeleteAsset(output))
                            throw new IOException("Could not remove failed import destination: " + output);
                    }
                    catch (Exception cleanupFailure) { failures.Add(cleanupFailure); }
                }
                foreach (var backup in importerBackups)
                {
                    try
                    {
                        File.WriteAllBytes(backup.Key + ".meta", backup.Value);
                        AssetDatabase.ImportAsset(backup.Key, ImportAssetOptions.ForceUpdate);
                    }
                    catch (Exception restoreFailure) { failures.Add(restoreFailure); }
                }
                if (failures.Count > 1)
                    throw new AggregateException("Import failed; rollback also encountered an error.", failures);
                throw;
            }
            finally
            {
                if (instance != null)
                    UnityEngine.Object.DestroyImmediate(instance);
            }
        }

        private static Dictionary<string, byte[]> ValidateResources(
            string folder, Manifest manifest, GameObject source, bool unlit)
        {
            var ids = new HashSet<long>();
            var bindings = new HashSet<string>(StringComparer.Ordinal);
            var directories = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            var backups = new Dictionary<string, byte[]>(StringComparer.OrdinalIgnoreCase);
            string[] required = unlit
                ? new[] { "base_color.png" }
                : new[] { "base_color.png", "normal.png", "metallic_smoothness.png", "occlusion.png", "emission.png" };
            foreach (MaterialEntry entry in manifest.materials)
            {
                if (entry == null || entry.texture_set_id <= 0 || !ids.Add(entry.texture_set_id))
                    throw new InvalidDataException("Texture set IDs must be positive and unique.");
                if (string.IsNullOrWhiteSpace(entry.name) || string.IsNullOrWhiteSpace(entry.mesh_material)
                    || !bindings.Add(entry.mesh_material))
                    throw new InvalidDataException("Each texture set needs a name and a unique mesh material binding.");
                if (entry.resolution == null || entry.resolution.Length != 2
                    || entry.resolution[0] < 1 || entry.resolution[1] < 1
                    || entry.resolution[0] > 8192 || entry.resolution[1] > 8192
                    || (long)entry.resolution[0] * entry.resolution[1] > 40000000)
                    throw new InvalidDataException("Invalid texture set resolution.");
                if (float.IsNaN(entry.height_min_metres) || float.IsInfinity(entry.height_min_metres)
                    || float.IsNaN(entry.height_max_metres) || float.IsInfinity(entry.height_max_metres)
                    || entry.height_min_metres > entry.height_max_metres)
                    throw new InvalidDataException("Invalid height range in metres.");
                string directory = ResolveInside(folder, entry.directory);
                if (!directories.Add(directory))
                    throw new InvalidDataException("Texture sets must use independent directories.");
                if (entry.maps == null || entry.maps.Length == 0 || entry.maps.Length > 32)
                    throw new InvalidDataException("A texture set is missing its map list.");
                var maps = new HashSet<string>(StringComparer.Ordinal);
                foreach (string map in entry.maps)
                {
                    if (!maps.Add(map))
                        throw new InvalidDataException("Duplicate texture map in manifest.");
                    string path = ResolveInside(directory, map);
                    string metadataPath = ResolveInside(directory, map + ".meta");
                    var importer = AssetImporter.GetAtPath(path) as TextureImporter;
                    if (!File.Exists(path) || importer == null || !File.Exists(metadataPath))
                        throw new InvalidDataException("A required texture has not imported: " + path);
                    importer.GetSourceTextureWidthAndHeight(out int width, out int height);
                    if (width != entry.resolution[0] || height != entry.resolution[1])
                        throw new InvalidDataException("Texture dimensions disagree with manifest: " + path);
                    backups[path] = File.ReadAllBytes(metadataPath);
                }
                foreach (string map in required)
                    if (!maps.Contains(map))
                        throw new InvalidDataException("Missing required texture map declaration: " + map);
            }
            var used = new HashSet<string>(StringComparer.Ordinal);
            foreach (Renderer renderer in source.GetComponentsInChildren<Renderer>(true))
            {
                foreach (Material material in renderer.sharedMaterials)
                {
                    if (material == null || !bindings.Contains(material.name))
                        throw new InvalidDataException("An OBJ material has no exported texture set.");
                    used.Add(material.name);
                }
            }
            if (!used.SetEquals(bindings))
                throw new InvalidDataException("Manifest bindings must match all used OBJ materials exactly.");
            return backups;
        }

        private static Texture2D LoadTexture(string folder, string name, bool srgb, bool normal = false)
        {
            string path = ResolveInside(folder, name);
            var importer = AssetImporter.GetAtPath(path) as TextureImporter;
            if (importer == null)
                throw new InvalidDataException("Missing texture importer for " + path);
            importer.textureType = normal ? TextureImporterType.NormalMap : TextureImporterType.Default;
            importer.sRGBTexture = srgb;
            importer.convertToNormalmap = false;
            importer.flipGreenChannel = false;
            importer.alphaSource = TextureImporterAlphaSource.FromInput;
            importer.alphaIsTransparency = false;
            importer.mipmapEnabled = true;
            importer.wrapMode = TextureWrapMode.Clamp;
            importer.npotScale = TextureImporterNPOTScale.None;
            importer.maxTextureSize = 8192;
            importer.SaveAndReimport();
            Texture2D texture = AssetDatabase.LoadAssetAtPath<Texture2D>(path);
            if (texture == null)
                throw new InvalidDataException("Unity could not load the imported texture: " + path);
            return texture;
        }

        private static string ResolveInside(string folder, string relative)
        {
            if (string.IsNullOrWhiteSpace(relative) || Path.IsPathRooted(relative))
                throw new InvalidDataException("Manifest resources must use relative paths.");
            string root = Path.GetFullPath(folder) + Path.DirectorySeparatorChar;
            string absolute = Path.GetFullPath(Path.Combine(folder, relative));
            if (!absolute.StartsWith(root, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("Manifest resource escapes its export folder.");
            // Windows junctions/symlinks must not turn a lexically confined path into
            // a write to another project. Check existing ancestors as well as the file.
            for (string current = absolute; !string.IsNullOrEmpty(current); current = Path.GetDirectoryName(current))
            {
                if ((File.Exists(current) || Directory.Exists(current))
                    && (File.GetAttributes(current) & FileAttributes.ReparsePoint) != 0)
                    throw new InvalidDataException("Manifest resources cannot traverse symbolic links or junctions.");
            }
            return Path.GetRelativePath(Directory.GetCurrentDirectory(), absolute).Replace('\\', '/');
        }
    }
}
```

## File tests/UnityImporterContract.cs
```
// Filesystem-backed test doubles exercise importer transactions without an editor license.
// These tests do not establish Unity engine behavior; UnityUrpValidation owns that check.
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Web.Script.Serialization;

namespace UnityEngine
{
    public class Object
    {
        public string name;
        public static T Instantiate<T>(T value) where T : Object => value;
        public static void DestroyImmediate(Object value) { }
    }
    public class GameObject : Object
    {
        public T[] GetComponentsInChildren<T>(bool include = false) => new[] { (T)(object)new Renderer { sharedMaterials = new[] { new Material(null) { name = "material_1" }, new Material(null) { name = "material_2" } } } };
    }
    public class Renderer { public Material[] sharedMaterials; }
    public class Shader : Object { public static Shader Find(string name) => new Shader(); }
    public class Texture2D : Object { }
    public class Material : Object
    {
        public Material(Shader shader) { }
        public int renderQueue;
        public Rendering.MaterialGlobalIlluminationFlags globalIlluminationFlags;
        public void SetColor(string key, Color value) { }
        public void SetTexture(string key, Texture2D value) { }
        public void SetFloat(string key, float value) { }
        public void EnableKeyword(string key) { }
        public void SetOverrideTag(string key, string value) { }
        public void SetShaderPassEnabled(string key, bool enabled) { }
    }
    public struct Color { public static Color white => new Color(); }
    public enum TextureWrapMode { Clamp }
    public static class JsonUtility
    {
        public static T FromJson<T>(string value) => new JavaScriptSerializer().Deserialize<T>(value);
    }
}
namespace UnityEngine.Rendering
{
    public enum BlendMode { SrcAlpha, OneMinusSrcAlpha, One }
    public enum RenderQueue { Transparent = 3000 }
    public enum MaterialGlobalIlluminationFlags { BakedEmissive }
}
namespace UnityEditor
{
    [AttributeUsage(AttributeTargets.Method, AllowMultiple = true)]
    public class MenuItem : Attribute { public MenuItem(string name, bool validate, int order = 0) { } }
    public static class Selection { public static UnityEngine.Object activeObject; }
    public enum TextureImporterType { Default, NormalMap }
    public enum TextureImporterAlphaSource { FromInput }
    public enum TextureImporterNPOTScale { None }
    public enum ImportAssetOptions { ForceUpdate }
    public class AssetImporter
    {
        public static AssetImporter GetAtPath(string path) => File.Exists(path) ? new TextureImporter { PathName = path } : null;
    }
    public class TextureImporter : AssetImporter
    {
        public string PathName;
        public TextureImporterType textureType;
        public bool sRGBTexture, convertToNormalmap, flipGreenChannel, alphaIsTransparency, mipmapEnabled;
        public TextureImporterAlphaSource alphaSource;
        public TextureImporterNPOTScale npotScale;
        public UnityEngine.TextureWrapMode wrapMode;
        public int maxTextureSize;
        public void SaveAndReimport() { File.WriteAllText(PathName + ".meta", "modified settings"); }
        public void GetSourceTextureWidthAndHeight(out int width, out int height) { width = 2048; height = 2048; }
    }
    public static class AssetDatabase
    {
        public static string GetAssetPath(UnityEngine.Object asset) => "";
        public static string GenerateUniqueAssetPath(string path)
        {
            string candidate = path;
            int index = 1;
            while (Directory.Exists(candidate)) candidate = path + " " + index++;
            return candidate;
        }
        public static string CreateFolder(string parent, string name) { Directory.CreateDirectory(parent + "/" + name); return "guid"; }
        public static T LoadAssetAtPath<T>(string path) where T : UnityEngine.Object, new() => File.Exists(path) ? new T() : null;
        public static void CreateAsset(UnityEngine.Object asset, string path) { File.WriteAllText(path, "material"); }
        public static bool DeleteAsset(string path) { Directory.Delete(path, true); return true; }
        public static void ImportAsset(string path, ImportAssetOptions options) { }
        public static bool Contains(UnityEngine.Object value) => false;
        public static void SaveAssets() { }
    }
    public static class PrefabUtility
    {
        public static bool Fail;
        public static UnityEngine.GameObject SaveAsPrefabAsset(UnityEngine.GameObject instance, string path)
        {
            if (Fail) throw new IOException("Injected late prefab save failure");
            File.WriteAllText(path, "prefab");
            return instance;
        }
    }
}
public static class ImporterContract
{
    private static int failures;
    public static int Main(string[] args)
    {
        string output = Path.GetFullPath(args[0]);
        string allowed = Path.GetFullPath("outputs") + Path.DirectorySeparatorChar;
        if (!output.StartsWith(allowed, StringComparison.OrdinalIgnoreCase))
            throw new ArgumentException("Contract evidence must be inside this workspace's outputs directory.");
        Directory.SetCurrentDirectory(output);
        Test("duplicate binding rejection is atomic", text => text.Replace("material_2", "material_1"), false);
        Test("duplicate ID rejected atomically", text => text.Replace("\"texture_set_id\": 2", "\"texture_set_id\": 1"), false);
        Test("undeclared normal rejected", text => text.Replace("\"normal.png\",", ""), false);
        Test("unbound OBJ material rejected atomically", text => text.Replace("material_2", "unknown"), false);
        Test("late prefab failure restores texture settings", text => text, true);
        Test("resource traversal rejected", text => text.Replace("\"asset.obj\"", "\"../outside.obj\""), false);
        Test("manifest traversal rejected", text => text, false, "Assets/../outside/texture-workshop.json");
        Test("valid Lit succeeds", text => text, false, null, true);
        Test("valid Unlit succeeds", text => text.Replace("unity_urp_lit", "unity_urp_unlit"), false, null, true);
        return failures == 0 ? 0 : 1;
    }
    private static void Test(string name, Func<string, string> mutate, bool late,
        string manifestPath = null, bool valid = false)
    {
        string root = "Assets/Fixture";
        if (Directory.Exists("Assets")) Directory.Delete("Assets", true);
        Directory.CreateDirectory(root);
        string source = File.ReadAllText("fixture.json");
        var parsed = new JavaScriptSerializer().DeserializeObject(source) as Dictionary<string, object>;
        foreach (Dictionary<string, object> entry in (object[])parsed["materials"])
        {
            string directory = root + "/" + entry["directory"];
            Directory.CreateDirectory(directory);
            foreach (string map in (object[])entry["maps"])
            {
                File.WriteAllText(directory + "/" + map, "texture");
                File.WriteAllText(directory + "/" + map + ".meta", "original settings");
            }
        }
        File.WriteAllText(root + "/asset.obj", "obj");
        File.WriteAllText(root + "/texture-workshop.json", mutate(source));
        UnityEditor.PrefabUtility.Fail = late;
        bool rejected = false;
        bool injectedFailure = false;
        try
        {
            TextureWorkshop.Editor.TextureWorkshopImporter.Import(manifestPath ?? root + "/texture-workshop.json");
            if (valid)
            {
                TextureWorkshop.Editor.TextureWorkshopImporter.Import(root + "/texture-workshop.json");
                if (Directory.GetFiles(root, "Textured Asset.prefab", SearchOption.AllDirectories).Length != 2)
                    throw new Exception("Repeated import did not create fresh prefabs");
            }
        }
        catch (Exception error)
        {
            rejected = true;
            injectedFailure = error.ToString().Contains("Injected late prefab save failure");
        }
        bool unchanged = !Directory.GetDirectories(root, "Workshop Materials*").Any()
            && Directory.GetFiles(root, "*.meta", SearchOption.AllDirectories).All(p => File.ReadAllText(p) == "original settings");
        bool passed = valid ? !rejected : rejected && unchanged && (!late || injectedFailure);
        Console.WriteLine((passed ? "PASS " : "FAIL ") + name + " rejected=" + rejected + " unchanged=" + unchanged);
        if (!passed) failures++;
    }
}
```

## File tests/UnityUrpValidation.cs
```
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
```

## File tests/unity_urp_setup.py
```
"""Create a fresh isolated Unity import validation project (never edits package sources)."""
import argparse
import json
from pathlib import Path
import shutil


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    output = args.output.resolve()
    output.relative_to(root / "outputs")
    output.mkdir(exist_ok=False)
    project = output / "project"
    editor = project / "Assets/Editor"
    editor.mkdir(parents=True)
    packages = project / "Packages"
    packages.mkdir()
    game = Path("D:/UnityVCS/ProjectWonder/Wright Of Wonder")
    sources = {}
    for source in (game / "Library/PackageCache").iterdir():
        manifest = source / "package.json"
        if manifest.exists():
            sources[json.loads(manifest.read_text(encoding="utf-8"))["name"]] = source
    sources["com.unity.render-pipelines.core"] = game / "Packages/com.unity.render-pipelines.core"
    copied = {}

    def copy_package(name):
        if name in copied or name.startswith("com.unity.modules."):
            return
        source = sources[name]
        metadata = json.loads((source / "package.json").read_text(encoding="utf-8"))
        copied[name] = metadata["version"]
        shutil.copytree(source, packages / name)
        for dependency in metadata.get("dependencies", {}):
            copy_package(dependency)

    copy_package("com.unity.render-pipelines.universal")
    modules = {"com.unity.modules.imageconversion": "1.0.0", "com.unity.modules.physics": "1.0.0", "com.unity.modules.jsonserialize": "1.0.0", "com.unity.modules.imgui": "1.0.0", "com.unity.modules.terrain": "1.0.0", "com.unity.modules.ui": "1.0.0"}
    (packages / "manifest.json").write_text(json.dumps({"dependencies": modules}, indent=2))
    (output / "packages.json").write_text(json.dumps(copied, indent=2))
    settings = project / "ProjectSettings"
    settings.mkdir()
    (settings / "ProjectVersion.txt").write_text("m_EditorVersion: 6000.3.26f1\n")
    shutil.copy2(root / "integrations/unity/Editor/TextureWorkshopImporter.cs", editor)
    shutil.copy2(root / "tests/UnityUrpValidation.cs", editor)
    shutil.copytree(root / "outputs/laundromat-texturing-20261114-01/washer-export", project / "Assets/Washer")
    print(project)


if __name__ == "__main__":
    main()
```

## File tests/unity_urp_verify.ps1
```
param(
    [Parameter(Mandatory=$true)][string]$Output,
    [string]$Unity = 'D:/Unity/6000.3.26f1/Editor/Unity.exe',
    [string]$Game = 'D:/UnityVCS/ProjectWonder/Wright Of Wonder'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$outputPath = [IO.Path]::GetFullPath((Join-Path $root $Output))
$allowed = [IO.Path]::GetFullPath((Join-Path $root 'outputs')) + [IO.Path]::DirectorySeparatorChar
if (!$outputPath.StartsWith($allowed, [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Evidence must be inside workspace outputs.'
}
& .tools/venv/Scripts/python.exe -X utf8 tests/unity_urp_setup.py $outputPath
if ($LASTEXITCODE -ne 0) { throw 'Project setup failed.' }
$data = Join-Path (Split-Path $Unity) 'Data'
$mono = Join-Path $data 'MonoBleedingEdge/bin/mono.exe'
$compiler = Join-Path $data 'MonoBleedingEdge/lib/mono/4.5/csc.exe'
$contract = Join-Path $outputPath 'contract'
New-Item -ItemType Directory -Path $contract | Out-Null
Copy-Item outputs/laundromat-texturing-20261114-01/washer-export/texture-workshop.json (Join-Path $contract 'fixture.json')
& $mono $compiler -nologo -nowarn:0649 -r:System.Web.Extensions.dll "-out:$contract/contract.exe" tests/UnityImporterContract.cs integrations/unity/Editor/TextureWorkshopImporter.cs
if ($LASTEXITCODE -ne 0) { throw 'Contract runner compilation failed.' }
& $mono "$contract/contract.exe" $contract | Tee-Object "$contract/results.txt"
if ($LASTEXITCODE -ne 0) { throw 'Contract tests failed.' }
$references = @('-nologo', '-noconfig', '-nowarn:0649', '-target:library', '-nostdlib', "-r:$data/NetStandard/ref/2.1.0/netstandard.dll", "-r:$data/Managed/UnityEditor.dll")
$references += Get-ChildItem "$data/Managed/UnityEngine" -Filter '*.dll' | ForEach-Object { '-r:' + $_.FullName }
& $mono $compiler $references "-out:$outputPath/TextureWorkshopImporter.dll" integrations/unity/Editor/TextureWorkshopImporter.cs 2>&1 | Tee-Object "$outputPath/compile.txt"
if ($LASTEXITCODE -ne 0) { throw 'Importer compilation against Unity failed.' }
& $mono $compiler $references "-out:$outputPath/UnityUrpValidation.dll" "-r:$outputPath/TextureWorkshopImporter.dll" "-r:$Game/Library/ScriptAssemblies/Unity.RenderPipelines.Universal.Runtime.dll" "-r:$Game/Library/ScriptAssemblies/Unity.RenderPipelines.Core.Runtime.dll" tests/UnityUrpValidation.cs 2>&1 | Tee-Object "$outputPath/harness-compile.txt"
if ($LASTEXITCODE -ne 0) { throw 'Unity harness compilation failed.' }
$projectPath = Join-Path $outputPath 'project'
$logPath = Join-Path $outputPath 'unity.log'
$process = Start-Process -FilePath $Unity -ArgumentList @('-batchmode', '-projectPath', $projectPath, '-executeMethod', 'UnityUrpValidation.Run', '-logFile', $logPath) -WindowStyle Hidden -PassThru
$process.Id | Set-Content "$outputPath/unity.pid"
$stopAt = [DateTime]::UtcNow.AddMinutes(5)
while (!$process.HasExited -and [DateTime]::UtcNow -lt $stopAt) {
    Start-Sleep -Milliseconds 500
    $process.Refresh()
}
if (!$process.HasExited) {
    Stop-Process -Id $process.Id
    throw 'Unity validation timed out; inspect unity.log.'
}
$process.ExitCode | Set-Content "$outputPath/unity-exit.txt"
Write-Output "Unity exit: $($process.ExitCode). Evidence: $outputPath"
exit $process.ExitCode
```

