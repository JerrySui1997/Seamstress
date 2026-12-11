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
        public static readonly List<string> FlippedNormals = new List<string>();
        public void SaveAndReimport()
        {
            if (flipGreenChannel) FlippedNormals.Add(PathName);
            File.WriteAllText(PathName + ".meta", "modified settings");
        }
        public void GetSourceTextureWidthAndHeight(out int width, out int height) { width = 2048; height = 2048; }
    }
    public static class AssetDatabase
    {
        public static readonly List<string> LoadedTextures = new List<string>();
        public static string GetAssetPath(UnityEngine.Object asset) => "";
        public static string GenerateUniqueAssetPath(string path)
        {
            string candidate = path;
            int index = 1;
            while (Directory.Exists(candidate)) candidate = path + " " + index++;
            return candidate;
        }
        public static string CreateFolder(string parent, string name) { Directory.CreateDirectory(parent + "/" + name); return "guid"; }
        public static T LoadAssetAtPath<T>(string path) where T : UnityEngine.Object, new()
        {
            if (typeof(T) == typeof(UnityEngine.Texture2D)) LoadedTextures.Add(path);
            return File.Exists(path) ? new T() : null;
        }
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
        Test("existing resource traversal rejected", text => text.Replace("\"asset.obj\"", "\"../External/asset.obj\""), false, null, false, true);
        Test("existing texture directory traversal rejected", text => text.Replace("\"set_1\"", "\"../External/set_1\""), false, null, false, true);
        Test("existing external manifest traversal rejected", text => text, false, "Assets/../Outside/texture-workshop.json", false, true);
        Test("valid Lit succeeds", text => text, false, null, true);
        Test("valid Unlit succeeds", text => text.Replace("unity_urp_lit", "unity_urp_unlit"), false, null, true);
        Test("partial selected set and normal map succeeds", text => {
            var serializer = new JavaScriptSerializer();
            var manifest = (Dictionary<string, object>)serializer.DeserializeObject(text);
            manifest["partial"] = true;
            var first = (Dictionary<string, object>)((object[])manifest["materials"])[0];
            first["maps"] = new[] { "normal.png" };
            manifest["materials"] = new[] { first };
            return serializer.Serialize(manifest);
        }, false, null, true);
        Test("partial declaration still rejects unbound entries", text => {
            var serializer = new JavaScriptSerializer();
            var manifest = (Dictionary<string, object>)serializer.DeserializeObject(text);
            manifest["partial"] = true;
            return serializer.Serialize(manifest).Replace("material_2", "unknown");
        }, false);
        Test("renamed TIFF normal binds and flips once per import", text => BoundNormal(text, "detail-normal.tif", "-Y"), false, null, true);
        Test("canonical renamed normal does not flip", text => BoundNormal(text, "detail-normal.tga", "+Y"), false, null, true);
        Test("undeclared output binding rejected", text => BoundNormal(text, "absent.tif", "+Y", "normal.png"), false,
            expectedError: "undeclared texture file");
        Test("duplicate output binding rejected", text => BoundNormal(text, "normal.png", "+Y", duplicate: true), false,
            expectedError: "Duplicate output binding");
        Test("unknown normal convention rejected", text => BoundNormal(text, "normal.png", "sideways"), false,
            expectedError: "declare +Y or -Y");
        Test("PSD container rejected before material creation", text => BoundNormal(text, "normal.png", "+Y", container: "maps.psd"), false,
            expectedError: "Export individual images for Unity");
        return failures == 0 ? 0 : 1;
    }

    private static string BoundNormal(string text, string file, string convention, string declaredFile = null,
        bool duplicate = false, string container = null)
    {
        var serializer = new JavaScriptSerializer();
        var manifest = (Dictionary<string, object>)serializer.DeserializeObject(text);
        manifest["partial"] = true;
        foreach (Dictionary<string, object> entry in (object[])manifest["materials"])
        {
            entry["maps"] = new[] { declaredFile ?? file };
            var output = new Dictionary<string, object> { { "binding", "normal" }, { "file", file }, { "normal_convention", convention } };
            entry["outputs"] = duplicate ? new[] { output, output } : new[] { output };
            entry["container"] = container;
        }
        return serializer.Serialize(manifest);
    }

    private static void Test(string name, Func<string, string> mutate, bool late,
        string manifestPath = null, bool valid = false, bool confinement = false, string expectedError = null)
    {
        string root = "Assets/Fixture";
        if (Directory.Exists("Assets")) Directory.Delete("Assets", true);
        if (Directory.Exists("Outside")) Directory.Delete("Outside", true);
        Directory.CreateDirectory(root);
        string source = File.ReadAllText("fixture.json");
        // Successful partial fixtures contain only declared maps. An accidental
        // attempt to load an omitted map must fail, rather than find a spare file.
        // Rejection fixtures retain real original resources, so missing-file
        // errors cannot masquerade as confinement/binding validation.
        var parsed = new JavaScriptSerializer().DeserializeObject(valid ? mutate(source) : source) as Dictionary<string, object>;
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
        // Both escapes have real model/map resources. Missing-file rejection cannot
        // satisfy this test, and the external metadata must also survive unchanged.
        foreach (string file in Directory.GetFiles(root, "*", SearchOption.AllDirectories))
        {
            string destination = "Assets/External/" + file.Substring(root.Length + 1);
            Directory.CreateDirectory(Path.GetDirectoryName(destination));
            File.Copy(file, destination, true);
        }
        Directory.CreateDirectory("Outside");
        string externalManifest = source.Replace("\"asset.obj\"", "\"../Assets/External/asset.obj\"")
            .Replace("\"set_1\"", "\"../Assets/External/set_1\"")
            .Replace("\"set_2\"", "\"../Assets/External/set_2\"");
        File.WriteAllText("Outside/texture-workshop.json", externalManifest);
        var watchedFiles = Directory.GetFiles("Assets", "*", SearchOption.AllDirectories)
            .Concat(Directory.GetFiles("Outside", "*", SearchOption.AllDirectories)).ToDictionary(p => p, File.ReadAllBytes);
        UnityEditor.PrefabUtility.Fail = late;
        UnityEditor.AssetDatabase.LoadedTextures.Clear();
        UnityEditor.TextureImporter.FlippedNormals.Clear();
        bool rejected = false;
        bool expectedFailure = expectedError == null;
        bool injectedFailure = false;
        bool confinementFailure = false;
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
            expectedFailure = expectedError == null || error.Message.Contains(expectedError);
            rejected = true;
            injectedFailure = error.ToString().Contains("Injected late prefab save failure");
            confinementFailure = error is InvalidDataException && error.Message.Contains("escapes its export folder");
        }
        bool unchanged = watchedFiles.All(pair => File.Exists(pair.Key) && pair.Value.SequenceEqual(File.ReadAllBytes(pair.Key)))
            && Directory.GetFiles("Assets", "*", SearchOption.AllDirectories).Length
                + Directory.GetFiles("Outside", "*", SearchOption.AllDirectories).Length == watchedFiles.Count;
        bool passed = valid ? !rejected : rejected && unchanged && expectedFailure && (!late || injectedFailure) && (!confinement || confinementFailure);
        if (valid && name == "partial selected set and normal map succeeds")
            passed &= UnityEditor.AssetDatabase.LoadedTextures.Count == 2
                && UnityEditor.AssetDatabase.LoadedTextures.All(path => path.EndsWith("/normal.png", StringComparison.Ordinal));
        if (valid && name == "renamed TIFF normal binds and flips once per import")
            passed &= UnityEditor.AssetDatabase.LoadedTextures.Count == 4
                && UnityEditor.AssetDatabase.LoadedTextures.All(path => path.EndsWith("/detail-normal.tif", StringComparison.Ordinal))
                && UnityEditor.TextureImporter.FlippedNormals.Count == 4;
        if (valid && name == "canonical renamed normal does not flip")
            passed &= UnityEditor.AssetDatabase.LoadedTextures.Count == 4
                && UnityEditor.AssetDatabase.LoadedTextures.All(path => path.EndsWith("/detail-normal.tga", StringComparison.Ordinal))
                && UnityEditor.TextureImporter.FlippedNormals.Count == 0;
        if (valid && name == "canonical renamed normal does not flip")
            passed &= UnityEditor.AssetDatabase.LoadedTextures.Count == 4 && UnityEditor.TextureImporter.FlippedNormals.Count == 0;
        Console.WriteLine((passed ? "PASS " : "FAIL ") + name + " rejected=" + rejected + " unchanged=" + unchanged);
        if (!passed) failures++;
    }
}
