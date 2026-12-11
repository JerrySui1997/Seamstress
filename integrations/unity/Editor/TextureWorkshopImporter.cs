using System;
using System.Collections.Generic;
using System.IO;
using UnityEditor;
using UnityEngine;
using UnityEngine.Rendering;

namespace TextureWorkshop.Editor
{
    /// <summary>Creates URP materials and a prefab from a Seamstress export.</summary>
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
            public bool partial;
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
            public OutputEntry[] outputs;
            public string container;
        }

        [Serializable]
        private sealed class OutputEntry
        {
            public string binding;
            public string file;
            public string normal_convention;
        }

        [MenuItem("Assets/Seamstress/Import URP Materials", false, 2100)]
        private static void ImportSelected()
        {
            string manifestPath = AssetDatabase.GetAssetPath(Selection.activeObject);
            Selection.activeObject = Import(manifestPath);
        }

        [MenuItem("Assets/Seamstress/Import URP Materials", true)]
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
                throw new InvalidDataException("Unsupported Seamstress export manifest.");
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
                    if (HasMap(entry, "base_color.png"))
                        material.SetTexture("_BaseMap", LoadMap(directory, entry, "base_color.png", true));
                    if (!unlit)
                    {
                        material.SetFloat("_WorkflowMode", 1);
                        material.SetFloat("_SmoothnessTextureChannel", 0);
                        if (HasMap(entry, "metallic_smoothness.png"))
                        {
                            material.SetFloat("_Metallic", 1);
                            material.SetFloat("_Smoothness", 1);
                            material.SetTexture("_MetallicGlossMap", LoadMap(directory, entry, "metallic_smoothness.png", false));
                            material.EnableKeyword("_METALLICSPECGLOSSMAP");
                        }
                        if (HasMap(entry, "normal.png"))
                        {
                            material.SetTexture("_BumpMap", LoadMap(directory, entry, "normal.png", false, true));
                            material.SetFloat("_BumpScale", 1);
                            material.EnableKeyword("_NORMALMAP");
                        }
                        if (HasMap(entry, "occlusion.png"))
                        {
                            material.SetTexture("_OcclusionMap", LoadMap(directory, entry, "occlusion.png", false));
                            material.SetFloat("_OcclusionStrength", 1);
                            material.EnableKeyword("_OCCLUSIONMAP");
                        }
                        if (HasMap(entry, "emission.png"))
                        {
                            material.SetTexture("_EmissionMap", LoadMap(directory, entry, "emission.png", true));
                            material.SetColor("_EmissionColor", Color.white);
                            material.EnableKeyword("_EMISSION");
                            material.globalIlluminationFlags = MaterialGlobalIlluminationFlags.BakedEmissive;
                        }
                    }
                    if (entry.transparent && HasMap(entry, "base_color.png"))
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
                        if (materials.TryGetValue(name, out Material material))
                            assigned[index] = material;
                        else if (!manifest.partial)
                            throw new InvalidDataException("No exported texture set matches mesh material " + name);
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
                if (!string.IsNullOrEmpty(entry.container))
                    throw new InvalidDataException("PSD is a map container. Export individual images for Unity.");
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
                var maps = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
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
                if (entry.outputs != null)
                {
                    if (entry.outputs.Length == 0 || entry.outputs.Length > 32)
                        throw new InvalidDataException("Invalid output definitions in the manifest.");
                    var roles = new HashSet<string>(StringComparer.Ordinal);
                    foreach (OutputEntry item in entry.outputs)
                    {
                        if (item == null || !maps.Contains(item.file))
                            throw new InvalidDataException("An output references an undeclared texture file.");
                        if (!string.IsNullOrEmpty(item.binding) && !roles.Add(item.binding))
                            throw new InvalidDataException("Duplicate output binding in the manifest.");
                        if (item.binding == "normal" && item.normal_convention != "+Y" && item.normal_convention != "-Y")
                            throw new InvalidDataException("Normal outputs must declare +Y or -Y.");
                    }
                }
                foreach (string map in required)
                    if (!manifest.partial && !HasMap(entry, map))
                        throw new InvalidDataException("Missing required texture map declaration: " + map);
            }
            var used = new HashSet<string>(StringComparer.Ordinal);
            foreach (Renderer renderer in source.GetComponentsInChildren<Renderer>(true))
            {
                foreach (Material material in renderer.sharedMaterials)
                {
                    if (material == null || (!manifest.partial && !bindings.Contains(material.name)))
                        throw new InvalidDataException("An OBJ material has no exported texture set.");
                    used.Add(material.name);
                }
            }
            if (manifest.partial ? !bindings.IsSubsetOf(used) : !used.SetEquals(bindings))
                throw new InvalidDataException("Manifest bindings must match all used OBJ materials exactly.");
            return backups;
        }

        private static bool HasMap(MaterialEntry entry, string name)
        {
            return MapFile(entry, name) != null;
        }

        private static OutputEntry MapOutput(MaterialEntry entry, string name)
        {
            if (entry.outputs == null) return null;
            string role = Path.GetFileNameWithoutExtension(name);
            foreach (OutputEntry item in entry.outputs)
                if (item != null && item.binding == role) return item;
            return null;
        }

        private static string MapFile(MaterialEntry entry, string name)
        {
            if (entry.outputs != null) return MapOutput(entry, name)?.file;
            return Array.IndexOf(entry.maps, name) >= 0 ? name : null;
        }

        private static Texture2D LoadMap(string folder, MaterialEntry entry, string name, bool srgb, bool normal = false)
        {
            OutputEntry output = MapOutput(entry, name);
            return LoadTexture(folder, MapFile(entry, name), srgb, normal, output?.normal_convention == "-Y");
        }

        private static Texture2D LoadTexture(string folder, string name, bool srgb, bool normal, bool flipGreen)
        {
            string path = ResolveInside(folder, name);
            var importer = AssetImporter.GetAtPath(path) as TextureImporter;
            if (importer == null)
                throw new InvalidDataException("Missing texture importer for " + path);
            importer.textureType = normal ? TextureImporterType.NormalMap : TextureImporterType.Default;
            importer.sRGBTexture = srgb;
            importer.convertToNormalmap = false;
            importer.flipGreenChannel = normal && flipGreen;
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
