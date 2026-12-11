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
