//! Portable, data-only brush packs. File work runs on the session preparation worker.
mod path_guard;
use super::{Brush, Resource, SurfaceBrushReach};
use path_guard::DirectoryPins;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

const MAX_JSON: usize = 64 * 1024;
const MAX_ALPHA: usize = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BrushAlignmentMode {
    TangentPlane,
    FixedPlane,
    CameraPlane,
}

impl<'de> Deserialize<'de> for BrushAlignmentMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            #[serde(rename = "type")]
            mode: String,
        }
        match Wire::deserialize(deserializer)?.mode.as_str() {
            "tangent_plane" => Ok(Self::TangentPlane),
            "fixed_plane" => Ok(Self::FixedPlane),
            "camera_plane" => Ok(Self::CameraPlane),
            _ => Err(serde::de::Error::custom("Unknown brush alignment mode")),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrushFootprint {
    #[default]
    Legacy,
    Mesh {
        alignment: BrushAlignmentMode,
        sizing: super::BrushSizing,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrushToolSettings {
    pub particles: Option<super::particles::ParticleSettings>,
    pub stabilization: super::stabilization::StabilizationIntent,
    pub brush: Brush,
    pub surface_reach: SurfaceBrushReach,
    pub footprint: BrushFootprint,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacySettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    particles: Option<super::particles::ParticleSettings>,
    #[serde(deserialize_with = "strict_brush")]
    brush: Brush,
    #[serde(deserialize_with = "strict_reach")]
    surface_reach: SurfaceBrushReach,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExplicitSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    particles: Option<super::particles::ParticleSettings>,
    #[serde(deserialize_with = "strict_brush")]
    brush: Brush,
    #[serde(deserialize_with = "strict_reach")]
    surface_reach: SurfaceBrushReach,
    alignment: BrushAlignmentMode,
    sizing: super::BrushSizing,
}

impl Serialize for BrushToolSettings {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.stabilization.enabled {
            let mut off = self.clone();
            off.stabilization.enabled = false;
            let mut wire = serde_json::to_value(off).map_err(serde::ser::Error::custom)?;
            wire["stabilization"] = serde_json::to_value(
                super::stabilization::PortableStabilization::from(self.stabilization),
            )
            .map_err(serde::ser::Error::custom)?;
            return wire.serialize(serializer);
        }
        match self.footprint {
            BrushFootprint::Legacy => LegacySettings {
                particles: self.particles.clone(),
                brush: self.brush.clone(),
                surface_reach: self.surface_reach,
            }
            .serialize(serializer),
            BrushFootprint::Mesh { alignment, sizing } => ExplicitSettings {
                particles: self.particles.clone(),
                brush: self.brush.clone(),
                surface_reach: self.surface_reach,
                alignment,
                sizing,
            }
            .serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for BrushToolSettings {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut value = Value::deserialize(deserializer)?;
        let stabilization = match value
            .as_object_mut()
            .and_then(|object| object.remove("stabilization"))
        {
            Some(wire) => {
                let portable: super::stabilization::PortableStabilization =
                    serde_json::from_value(wire).map_err(serde::de::Error::custom)?;
                let intent = super::stabilization::StabilizationIntent::from(portable);
                intent.validate().map_err(serde::de::Error::custom)?;
                intent
            }
            None => Default::default(),
        };
        if value.get("alignment").is_some() || value.get("sizing").is_some() {
            let wire: ExplicitSettings =
                serde_json::from_value(value).map_err(serde::de::Error::custom)?;
            Ok(Self {
                particles: wire.particles,
                stabilization,
                brush: wire.brush,
                surface_reach: wire.surface_reach,
                footprint: BrushFootprint::Mesh {
                    alignment: wire.alignment,
                    sizing: wire.sizing,
                },
            })
        } else {
            let wire: LegacySettings =
                serde_json::from_value(value).map_err(serde::de::Error::custom)?;
            Ok(Self {
                particles: wire.particles,
                stabilization,
                brush: wire.brush,
                surface_reach: wire.surface_reach,
                footprint: BrushFootprint::Legacy,
            })
        }
    }
}
pub(crate) fn strict_brush<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Brush, D::Error> {
    let value = Value::deserialize(d)?;
    let object = value
        .as_object()
        .ok_or_else(|| serde::de::Error::custom("Brush must be an object"))?;
    if !object.contains_key("alpha") {
        return Err(serde::de::Error::missing_field("alpha"));
    }
    for key in object.keys() {
        if ![
            "radius",
            "hardness",
            "opacity",
            "flow",
            "spacing",
            "angle",
            "size_jitter",
            "angle_jitter",
            "seed",
            "alpha",
            "channels",
            "dynamics",
            "procedural_alpha",
            "procedural_alpha",
        ]
        .contains(&key.as_str())
        {
            return Err(serde::de::Error::custom(format!(
                "Unknown brush setting {key}"
            )));
        }
    }
    serde_json::from_value(value).map_err(serde::de::Error::custom)
}
pub(crate) fn strict_reach<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<SurfaceBrushReach, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RequiredReach {
        same_component: bool,
        normal_min_dot: f32,
        depth_radius: f32,
    }
    let reach = RequiredReach::deserialize(d)?;
    Ok(SurfaceBrushReach {
        same_component: reach.same_component,
        normal_min_dot: reach.normal_min_dot,
        depth_radius: reach.depth_radius,
    })
}
impl BrushToolSettings {
    pub fn envelope_version(&self) -> u32 {
        if self.particles.is_some() || self.brush.procedural_alpha.is_some() {
            return 4;
        }
        if self.stabilization.enabled {
            return 3;
        }
        match self.footprint {
            BrushFootprint::Legacy => 1,
            BrushFootprint::Mesh { .. } => 2,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        self.stabilization.validate()?;
        if let Some(settings) = &self.particles {
            settings.validate()?;
        }

        match self.footprint {
            BrushFootprint::Legacy => super::validate_brush(&self.brush)?,
            BrushFootprint::Mesh { sizing, .. } => sizing.validate_brush(&self.brush)?,
        }
        self.surface_reach.validate()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlphaDescriptor {
    pub file: String,
    pub sha256: String,
    pub encoded_bytes: usize,
    pub semantics: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    schema: String,
    version: u32,
    name: String,
    tags: Vec<String>,
    settings: BrushToolSettings,
    #[serde(deserialize_with = "required_alpha")]
    alpha: Option<AlphaDescriptor>,
}
fn required_alpha<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<AlphaDescriptor>, D::Error> {
    Option::<AlphaDescriptor>::deserialize(d)
}
pub struct PreparedPreset {
    pub settings: BrushToolSettings,
    pub resource: Option<Resource>,
    pub preset_sha256: String,
}

fn check(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("Brush preset operation cancelled".into())
    } else {
        Ok(())
    }
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub(crate) fn metadata(name: &str, tags: &[String]) -> Result<(), String> {
    if name.trim().is_empty()
        || name.chars().count() > 128
        || tags.len() > 32
        || tags
            .iter()
            .any(|t| t.trim().is_empty() || t.chars().count() > 64)
    {
        return Err(
            "Preset needs a name of 1–128 characters and at most 32 tags of 1–64 characters".into(),
        );
    }
    Ok(())
}
pub(crate) fn read(
    path: &Path,
    limit: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    check(cancel)?;
    let _pins = DirectoryPins::new(path.parent().ok_or("Missing preset parent directory")?)?;
    let verify_path = || -> Result<(), String> {
        if path.canonicalize().map_err(|e| e.to_string())? != path {
            return Err("Preset file path changed during preparation".into());
        }
        Ok(())
    };
    verify_path()?;
    let file = path_guard::open_read(path)?;
    let data = read_bounded(file, limit, cancel)?;
    verify_path()?;
    Ok(data)
}
/// Pin the same verified file path while admitting each owned buffer growth.
pub(crate) fn read_prepared(
    path: &Path,
    limit: usize,
    cancel: &dyn Fn() -> bool,
    capacity: &mut dyn FnMut(usize) -> Result<(), String>,
) -> Result<Vec<u8>, String> {
    check(cancel)?;
    let _pins = DirectoryPins::new(
        path.parent()
            .ok_or("Missing prepared file parent directory")?,
    )?;
    let verify_path = || -> Result<(), String> {
        if path.canonicalize().map_err(|error| error.to_string())? != path {
            return Err("Prepared file path changed during preparation".into());
        }
        Ok(())
    };
    verify_path()?;
    let mut file = path_guard::open_read(path)?;
    let mut data = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        check(cancel)?;
        let count = file.read(&mut chunk).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        if count > limit.saturating_sub(data.len()) {
            return Err("Prepared file exceeds size limit".into());
        }
        let wanted = data.len() + count;
        capacity(wanted.max(data.capacity()))?;
        data.try_reserve_exact(count)
            .map_err(|error| error.to_string())?;
        capacity(data.capacity())?;
        data.extend_from_slice(&chunk[..count]);
    }
    verify_path()?;
    Ok(data)
}
fn read_bounded(
    reader: impl Read,
    limit: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    check(cancel)?;
    let mut data = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    check(cancel)?;
    if data.len() > limit {
        return Err("Preset file exceeds size limit".into());
    }
    Ok(data)
}
fn relative(base: &Path, file: &str) -> Result<PathBuf, String> {
    if file.contains(['\\', ':'])
        || Path::new(file).is_absolute()
        || file
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..")
    {
        return Err("Preset path must stay within its pack".into());
    }
    let path = base.join(file).canonicalize().map_err(|e| e.to_string())?;
    if !path.starts_with(base) || !path.is_file() {
        return Err("Preset path escapes its pack".into());
    }
    Ok(path)
}
fn selected(
    workspace: &Path,
    params: &Value,
    cancel: &dyn Fn() -> bool,
) -> Result<(Preset, String, PathBuf, DirectoryPins), String> {
    check(cancel)?;
    let selected = crate::library::session_query(workspace, "get", params)?;
    let asset = &selected["asset"];
    if asset["kind"] != "brush_preset" {
        return Err("Selected asset is not a brush preset".into());
    }
    let manifest = PathBuf::from(
        asset["manifest"]
            .as_str()
            .ok_or("Missing preset manifest")?,
    );
    let pins = DirectoryPins::new(manifest.parent().ok_or("Missing pack directory")?)?;
    let manifest_bytes = read(&manifest, MAX_JSON, cancel)?;
    let manifest_value: Value =
        serde_json::from_slice(&manifest_bytes).map_err(|e| e.to_string())?;
    let local = asset["asset_id"]
        .as_str()
        .ok_or("Missing preset asset ID")?;
    let entry = manifest_value["assets"]
        .as_array()
        .ok_or("Missing preset asset list")?
        .iter()
        .find(|a| a["id"] == local)
        .ok_or("Preset manifest changed")?;
    if entry["kind"] != "brush_preset" {
        return Err("Preset manifest changed".into());
    }
    let base = manifest
        .parent()
        .ok_or("Missing pack directory")?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let path = relative(&base, entry["file"].as_str().ok_or("Missing preset file")?)?;
    let bytes = read(&path, MAX_JSON, cancel)?;
    let preset: Preset = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if preset.schema != "texture-workshop-brush-preset"
        || preset.version != preset.settings.envelope_version()
    {
        return Err("Unsupported brush preset schema/version".into());
    }
    metadata(&preset.name, &preset.tags)?;
    preset.settings.validate()?;
    if preset.settings.brush.alpha.is_some() {
        return Err("Portable brush alpha must be null".into());
    }
    if let Some(a) = &preset.alpha
        && (!valid_hash(&a.sha256)
            || a.encoded_bytes > MAX_ALPHA
            || a.semantics != "linear_coverage"
            || a.file != format!("resources/{}.img", a.sha256))
    {
        return Err("Invalid portable alpha descriptor".into());
    }
    Ok((preset, hash(&bytes), base, pins))
}
pub fn query(
    workspace: &Path,
    mode: &str,
    params: &Value,
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    check(cancel)?;
    if mode == "list" {
        let mut filter = params.clone();
        filter["kind"] = json!("brush_preset");
        let result = crate::library::session_query(workspace, "search", &filter)?;
        check(cancel)?;
        return Ok(result);
    }
    let (preset, checksum, base, _pins) = selected(workspace, params, cancel)?;
    let available = preset.alpha.as_ref().is_none_or(|a| {
        relative(&base, &a.file)
            .and_then(|p| std::fs::metadata(p).map_err(|e| e.to_string()))
            .is_ok_and(|m| m.len() == a.encoded_bytes as u64)
    });
    Ok(
        json!({"id":params["id"],"name":preset.name,"tags":preset.tags,"settings":preset.settings,"alpha":preset.alpha,"preset_sha256":checksum,"available":available,"verified":false}),
    )
}
pub fn prepare_apply(
    workspace: &Path,
    params: &Value,
    cancel: &dyn Fn() -> bool,
) -> Result<PreparedPreset, String> {
    let (mut preset, checksum, base, _pins) = selected(workspace, params, cancel)?;
    if params["preset_sha256"].as_str() != Some(&checksum) {
        return Err("Brush preset changed; inspect it again before applying".into());
    }
    let resource = if let Some(alpha) = preset.alpha {
        let bytes = read(&relative(&base, &alpha.file)?, MAX_ALPHA, cancel)?;
        if bytes.len() != alpha.encoded_bytes || hash(&bytes) != alpha.sha256 {
            return Err("Preset alpha size/checksum mismatch".into());
        }
        crate::pixels::Pixels::decode(&bytes)?;
        check(cancel)?;
        preset.settings.brush.alpha = Some(alpha.sha256.clone());
        Some(Resource {
            name: preset.name,
            sha256: alpha.sha256,
            provenance: Some(format!("brush-preset:{checksum}")),
            bytes: Arc::new(bytes),
        })
    } else {
        None
    };
    Ok(PreparedPreset {
        settings: preset.settings,
        resource,
        preset_sha256: checksum,
    })
}
fn reject_alias(path: &Path) -> Result<(), String> {
    let metadata = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err("Managed preset paths cannot be reparse aliases".into());
        }
    }
    if metadata.file_type().is_symlink() {
        return Err("Managed preset paths cannot be links".into());
    }
    Ok(())
}

fn exact_entries(path: &Path, expected: &[&str]) -> Result<(), String> {
    let entries = std::fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .take(expected.len() + 1)
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<Result<BTreeSet<_>, _>>()
        .map_err(|e| e.to_string())?;
    let expected = expected.iter().map(std::ffi::OsString::from).collect();
    if entries != expected {
        return Err("Existing preset pack contains unexpected entries".into());
    }
    Ok(())
}

fn verify_pack_entries(path: &Path, alpha: Option<&AlphaDescriptor>) -> Result<(), String> {
    let expected: &[&str] = if alpha.is_some() {
        &["manifest.json", "preset.json", "resources"]
    } else {
        &["manifest.json", "preset.json"]
    };
    exact_entries(path, expected)?;
    if let Some(alpha) = alpha {
        exact_entries(&path.join("resources"), &[&format!("{}.img", alpha.sha256)])?;
    }
    Ok(())
}

pub fn save(
    workspace: &Path,
    name: &str,
    tags: &[String],
    settings: &BrushToolSettings,
    resource: Option<&Resource>,
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    check(cancel)?;
    let tags = tags
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    metadata(name, &tags)?;
    settings.validate()?;
    let mut settings = settings.clone();
    let alpha = match &settings.brush.alpha {
        Some(key) => {
            let resource =
                resource.ok_or("Alpha unavailable: reapply the preset or clear alpha")?;
            if resource.bytes.len() > MAX_ALPHA
                || key != &resource.sha256
                || hash(&resource.bytes) != *key
            {
                return Err("Corrupt source alpha identity".into());
            }
            crate::pixels::Pixels::decode(&resource.bytes)?;
            Some(AlphaDescriptor {
                file: format!("resources/{key}.img"),
                sha256: key.clone(),
                encoded_bytes: resource.bytes.len(),
                semantics: "linear_coverage".into(),
            })
        }
        None => None,
    };
    settings.brush.alpha = None;
    let preset = Preset {
        schema: "texture-workshop-brush-preset".into(),
        version: settings.envelope_version(),
        name: name.into(),
        tags: tags
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        settings,
        alpha,
    };
    let mut value = serde_json::to_value(&preset).map_err(|e| e.to_string())?;
    // Integer fields retain their representation; only floating-point negative zero is normalized.
    fn zeros(v: &mut Value) {
        match v {
            Value::Number(n) if n.is_f64() && n.as_f64() == Some(0.) => *v = json!(0.0),
            Value::Array(a) => a.iter_mut().for_each(zeros),
            Value::Object(o) => o.values_mut().for_each(zeros),
            _ => {}
        }
    }
    zeros(&mut value);
    let bytes = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_JSON {
        return Err("Preset JSON exceeds 64 KiB".into());
    }
    publish_pack(
        workspace,
        "brush_preset",
        name,
        &preset.tags,
        &bytes,
        preset.alpha.as_ref(),
        resource,
        cancel,
    )
}

/// Material/mask packs use the same immutable publication and path ownership.
pub(crate) fn publish_data_preset(
    workspace: &Path,
    kind: &str,
    name: &str,
    tags: &[String],
    bytes: &[u8],
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    metadata(name, tags)?;
    publish_pack(workspace, kind, name, tags, bytes, None, None, cancel)
}

/// Read a self-contained pack while its manifest and ancestors stay pinned.
pub(crate) fn read_data_preset(
    workspace: &Path,
    params: &Value,
    limit: usize,
    cancel: &dyn Fn() -> bool,
    capacity: &mut dyn FnMut(usize) -> Result<(), String>,
) -> Result<(Vec<u8>, String), String> {
    check(cancel)?;
    let selected = crate::library::session_query(workspace, "get", params)?;
    let asset = &selected["asset"];
    let kind = asset["kind"].as_str().ok_or("Missing preset kind")?;
    if !matches!(kind, "material_preset" | "mask_preset") {
        return Err("Selected asset is not a material or mask preset".into());
    }
    let manifest = PathBuf::from(
        asset["manifest"]
            .as_str()
            .ok_or("Missing preset manifest")?,
    );
    let base = manifest.parent().ok_or("Missing preset pack")?;
    let _pins = DirectoryPins::new(base)?;
    let manifest_bytes = read(&manifest, MAX_JSON, cancel)?;
    let manifest: Value = serde_json::from_slice(&manifest_bytes).map_err(|e| e.to_string())?;
    let entry = manifest["assets"]
        .as_array()
        .ok_or("Missing preset entries")?
        .iter()
        .find(|entry| entry["id"] == asset["asset_id"])
        .ok_or("Preset manifest changed")?;
    if entry["kind"] != kind || entry["file"] != "preset.json" {
        return Err("Preset manifest changed or has an unsupported payload path".into());
    }
    Ok((
        read_prepared(&relative(base, "preset.json")?, limit, cancel, capacity)?,
        kind.into(),
    ))
}

#[allow(clippy::too_many_arguments)]
fn publish_pack(
    workspace: &Path,
    kind: &str,
    name: &str,
    tags: &[String],
    bytes: &[u8],
    alpha: Option<&AlphaDescriptor>,
    resource: Option<&Resource>,
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    let prefix = match kind {
        "brush_preset" => "brush",
        "material_preset" => "material",
        "mask_preset" => "mask",
        _ => return Err("Unsupported managed preset kind".into()),
    };
    let checksum = hash(bytes);
    let id = format!("{prefix}-{checksum}/preset");
    let manifest=serde_json::to_vec(&json!({"schema":"texture-workshop-asset-library","version":1,"id":format!("{prefix}-{checksum}"),"name":name,"assets":[{"id":"preset","kind":kind,"file":"preset.json","name":name,"tags":tags}]})).map_err(|e|e.to_string())?;
    let workspace = workspace.canonicalize().map_err(|e| e.to_string())?;
    let mut pins = DirectoryPins::new(&workspace)?;
    let mut parent = workspace.clone();
    for component in [".texture-workshop", "brush-presets"] {
        parent.push(component);
        if !parent.exists() {
            std::fs::create_dir(&parent).map_err(|e| e.to_string())?;
        }
        reject_alias(&parent)?;
        pins.push(&parent)?;
        if !parent
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(&workspace)
        {
            return Err("Managed preset output escapes workspace".into());
        }
    }
    let destination = parent.join(&checksum);
    let mut files: Vec<(String, &[u8])> = vec![
        ("preset.json".to_string(), bytes),
        ("manifest.json".to_string(), &manifest),
    ];
    if let Some(alpha) = alpha {
        files.push((alpha.file.clone(), resource.unwrap().bytes.as_slice()));
    }
    files.sort_by_key(|(name, _)| name == "manifest.json");
    let verify = |path: &Path| -> Result<(), String> {
        let mut existing_pins = DirectoryPins::new(path)?;
        reject_alias(path)?;
        if alpha.is_some() {
            reject_alias(&path.join("resources"))?;
            existing_pins.push(&path.join("resources"))?;
        }
        verify_pack_entries(path, alpha)?;
        let mut verified_files = Vec::new();
        for (name, bytes) in &files {
            let file = path.join(name);
            reject_alias(&file)?;
            let mut captured = path_guard::open_immutable(&file)?;
            if read_bounded(&mut captured, bytes.len(), cancel)?.as_slice() != *bytes {
                return Err("Existing preset pack differs".into());
            }
            verified_files.push(captured);
        }
        // This final bounded entry-set check defines reuse acceptance while all
        // expected leaves and their directory identities remain held.
        verify_pack_entries(path, alpha)
    };
    if destination.exists() {
        verify(&destination)?;
        return Ok(json!({"id":id,"preset_sha256":checksum,"path":destination,"reused":true}));
    }
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    // Staging is outside the discoverable library root.
    let staging = parent
        .parent()
        .unwrap()
        .join(format!(".brush-staging-{}", hash(&random)));
    std::fs::create_dir(&staging).map_err(|e| e.to_string())?;
    let stage = path_guard::OwnedStage::open(&staging)?;
    let mut resource_stage = None;
    let mut immutable_files = Vec::new();
    let mut publication_pins = Vec::new();
    let mut anchors = Vec::new();
    let mut provisional_created = false;
    let result: Result<bool, String> = (|| {
        if alpha.is_some() {
            std::fs::create_dir(staging.join("resources")).map_err(|e| e.to_string())?;
            resource_stage = Some(path_guard::OwnedStage::open(&staging.join("resources"))?);
        }
        for (name, bytes) in &files {
            check(cancel)?;
            immutable_files.push(path_guard::OwnedFile::create(&staging.join(name))?);
            let immutable = immutable_files.last_mut().unwrap();
            immutable.write(bytes)?;
            if read_bounded(immutable, bytes.len(), cancel)?.as_slice() != *bytes {
                return Err("Preset staging verification failed".into());
            }
        }
        let expected = if alpha.is_some() { 3 } else { 2 };
        if std::fs::read_dir(&staging)
            .map_err(|e| e.to_string())?
            .take(expected + 1)
            .count()
            != expected
        {
            return Err("Staging directory contains unexpected entries".into());
        }
        if alpha.is_some()
            && std::fs::read_dir(staging.join("resources"))
                .map_err(|e| e.to_string())?
                .take(2)
                .count()
                != 1
        {
            return Err("Staging resources contain unexpected entries".into());
        }
        check(cancel)?;
        reject_alias(&parent)?;
        reject_alias(parent.parent().ok_or("Missing managed parent")?)?;
        if parent.canonicalize().map_err(|e| e.to_string())? != parent {
            return Err("Managed preset output changed during preparation".into());
        }
        if destination.exists() {
            verify(&destination)?;
            return Ok(true);
        }
        // Until manifest.json arrives, bounded library discovery ignores this
        // provisional directory. A fresh name is required even for a racing saver.
        std::fs::create_dir(&destination).map_err(|e| e.to_string())?;
        provisional_created = true;
        let mut capture = DirectoryPins::empty();
        capture.push(&destination)?;
        anchors.push(path_guard::OwnedFile::create(
            &destination.join(".publication"),
        )?);
        publication_pins.push(DirectoryPins::publication(&destination)?);
        drop(capture);
        if alpha.is_some() {
            let resources = destination.join("resources");
            std::fs::create_dir(&resources).map_err(|e| e.to_string())?;
            let mut capture = DirectoryPins::empty();
            capture.push(&resources)?;
            anchors.push(path_guard::OwnedFile::create(
                &resources.join(".publication"),
            )?);
            publication_pins.push(DirectoryPins::publication(&resources)?);
            drop(capture);
        }
        for ((name, _), file) in files.iter().zip(&mut immutable_files) {
            if name == "manifest.json" {
                break;
            }
            check(cancel)?;
            let target_parent = if name.starts_with("resources/") {
                &publication_pins[1]
            } else {
                &publication_pins[0]
            };
            file.publish(target_parent, &destination.join(name))?;
        }
        // Every publication parent now contains a pinned payload. Remove the
        // temporary children before making the complete manifest discoverable.
        for anchor in &anchors {
            anchor.remove()?;
        }
        anchors.clear();
        let expected = if alpha.is_some() { 2 } else { 1 };
        if std::fs::read_dir(&destination)
            .map_err(|e| e.to_string())?
            .take(expected + 1)
            .count()
            != expected
        {
            return Err("Provisional preset directory contains unexpected entries".into());
        }
        if alpha.is_some()
            && std::fs::read_dir(destination.join("resources"))
                .map_err(|e| e.to_string())?
                .take(2)
                .count()
                != 1
        {
            return Err("Provisional preset resources contain unexpected entries".into());
        }
        check(cancel)?;
        immutable_files
            .last_mut()
            .unwrap()
            .publish(&publication_pins[0], &destination.join("manifest.json"))?;
        Ok(false)
    })();
    let mut retained_provisional = false;
    if !matches!(result, Ok(false)) {
        // Acquire cleanup rights while every directory still has a retained
        // owned child. No pathname is reopened during the sharing transition.
        let mut cleanup_directories = Vec::new();
        while let Some(directory) = publication_pins.pop() {
            let child = immutable_files
                .iter()
                .chain(&anchors)
                .find(|file| directory.contains(file));
            let Some(child) = child else {
                retained_provisional = true;
                continue;
            };
            match directory.into_cleanup(child) {
                Ok(directory) => cleanup_directories.push(directory),
                Err(_) => retained_provisional = true,
            }
        }
        for file in &immutable_files {
            let _ = file.remove();
        }
        for anchor in &anchors {
            let _ = anchor.remove();
        }
        drop(immutable_files);
        anchors.clear();
        for directory in cleanup_directories {
            if directory.remove_empty().is_err() {
                retained_provisional = true;
            }
        }
    }
    drop(anchors);
    drop(publication_pins);
    if let Some(resources) = resource_stage {
        let _ = resources.remove_empty();
    }
    let _ = stage.remove_empty();
    let reused = result.map_err(|error| {
        if provisional_created && (retained_provisional || destination.exists()) {
            format!(
                "{error}. Unpublished preset directory retained at {}",
                destination.display()
            )
        } else {
            error
        }
    })?;
    Ok(json!({"id":id,"preset_sha256":checksum,"path":destination,"reused":reused}))
}

#[cfg(test)]
mod bounded_read_tests {
    use super::*;

    #[test]
    fn failed_save_preserves_foreign_planned_filename() {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let root = std::env::temp_dir().join(format!(
            "tw-preset-collision-{:x}",
            u64::from_le_bytes(random)
        ));
        std::fs::create_dir(&root).unwrap();
        let collision = std::cell::RefCell::new(None);
        let result = save(
            &root,
            "Collision",
            &[],
            &BrushToolSettings::default(),
            None,
            &|| {
                let parent = root.join(".texture-workshop");
                if collision.borrow().is_none() && parent.exists() {
                    let stage = std::fs::read_dir(parent).unwrap().flatten().find(|entry| {
                        entry
                            .file_name()
                            .to_string_lossy()
                            .starts_with(".brush-staging-")
                    });
                    if let Some(stage) = stage {
                        let path = stage.path().join("preset.json");
                        std::fs::write(&path, b"foreign sentinel").unwrap();
                        *collision.borrow_mut() = Some(path);
                    }
                }
                false
            },
        );
        assert!(result.is_err());
        let path = collision
            .into_inner()
            .expect("Fixture inserted planned filename before create_new");
        let preserved = std::fs::read(path);
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(preserved.unwrap(), b"foreign sentinel");
    }

    #[test]
    fn cancelled_publication_preserves_foreign_destination_file() {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let root = std::env::temp_dir().join(format!(
            "tw-preset-foreign-{:x}",
            u64::from_le_bytes(random)
        ));
        std::fs::create_dir(&root).unwrap();
        let collision = std::cell::RefCell::new(None);
        let result = save(
            &root,
            "Foreign",
            &[],
            &BrushToolSettings::default(),
            None,
            &|| {
                let managed = root.join(".texture-workshop/brush-presets");
                if collision.borrow().is_none()
                    && managed.exists()
                    && let Some(pack) = std::fs::read_dir(managed).unwrap().flatten().next()
                {
                    let path = pack.path().join("foreign.txt");
                    std::fs::write(&path, b"foreign sentinel").unwrap();
                    *collision.borrow_mut() = Some(path);
                    return true;
                }
                false
            },
        );
        assert!(
            result
                .unwrap_err()
                .contains("Unpublished preset directory retained")
        );
        let path = collision
            .into_inner()
            .expect("Foreign file inserted in provisional destination");
        assert_eq!(std::fs::read(&path).unwrap(), b"foreign sentinel");
        assert!(!path.parent().unwrap().join("manifest.json").exists());
        assert!(!path.parent().unwrap().join("preset.json").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn managed_save_pins_ancestors_across_file_creation_and_publication() {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let root = std::env::temp_dir().join(format!(
            "tw-preset-publish-pin-{:x}",
            u64::from_le_bytes(random)
        ));
        std::fs::create_dir(&root).unwrap();
        let parent = root.join(".texture-workshop");
        let moved = root.join("moved");
        let attempted = std::cell::Cell::new(false);
        let blocked = std::cell::Cell::new(false);
        let result = save(
            &root,
            "Guard lifetime",
            &[],
            &BrushToolSettings::default(),
            None,
            &|| {
                if parent.exists() && !attempted.replace(true) {
                    blocked.set(std::fs::rename(&parent, &moved).is_err());
                }
                false
            },
        );
        let held = blocked.get();
        if parent.exists() {
            std::fs::rename(&parent, &moved).expect("Save completion releases ancestor handles");
        }
        std::fs::remove_dir_all(root).unwrap();
        assert!(attempted.get());
        assert!(
            held,
            "Managed ancestor rename must remain denied across publication"
        );
        assert!(result.is_ok(), "{result:?}");
    }

    #[cfg(windows)]
    #[test]
    fn selected_read_pins_directory_until_captured_bytes_are_checked() {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let root =
            std::env::temp_dir().join(format!("tw-preset-pin-{:x}", u64::from_le_bytes(random)));
        let pack = root.join("pack");
        let moved = root.join("moved");
        std::fs::create_dir_all(&pack).unwrap();
        std::fs::write(pack.join("input"), b"captured").unwrap();
        let input = pack.join("input").canonicalize().unwrap();
        let checks = std::cell::Cell::new(0);
        let blocked = std::cell::Cell::new(false);
        let result = read(&input, 16, &|| {
            checks.set(checks.get() + 1);
            if checks.get() == 2 {
                blocked.set(std::fs::rename(&pack, &moved).is_err());
            }
            false
        });
        let held = blocked.get();
        if pack.exists() {
            std::fs::rename(&pack, &moved).expect("Read completion releases directory handle");
        }
        std::fs::remove_dir_all(root).unwrap();
        assert!(held, "Directory rename must be denied throughout the read");
        assert_eq!(result.unwrap(), b"captured");
    }

    struct EndlessReader<'a>(&'a std::cell::Cell<usize>);
    impl Read for EndlessReader<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            buffer.fill(b'x');
            self.0.set(self.0.get() + buffer.len());
            Ok(buffer.len())
        }
    }

    #[test]
    fn bounded_reader_accepts_exact_limit_and_consumes_only_one_overflow_byte() {
        assert_eq!(read_bounded(&b"four"[..], 4, &|| false).unwrap(), b"four");
        let observed = std::cell::Cell::new(0);
        let error = read_bounded(EndlessReader(&observed), 4, &|| false).unwrap_err();
        assert!(error.contains("size limit"));
        assert_eq!(observed.get(), 5);
    }

    #[test]
    fn bounded_reader_honours_cancellation_before_read_and_after_capture() {
        let observed = std::cell::Cell::new(0);
        assert!(read_bounded(EndlessReader(&observed), 4, &|| true).is_err());
        assert_eq!(observed.get(), 0);
        let checks = std::cell::Cell::new(0);
        assert!(
            read_bounded(&b"four"[..], 4, &|| {
                checks.set(checks.get() + 1);
                checks.get() == 2
            })
            .unwrap_err()
            .contains("cancelled")
        );
    }

    #[test]
    fn bounded_reader_propagates_partial_read_failure_without_returning_payload() {
        struct BrokenReader(bool);
        impl Read for BrokenReader {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                if self.0 {
                    return Err(std::io::Error::other("fixture read failure"));
                }
                self.0 = true;
                buffer[0] = b'x';
                Ok(1)
            }
        }
        assert!(
            read_bounded(BrokenReader(false), 4, &|| false)
                .unwrap_err()
                .contains("fixture read failure")
        );
    }

    #[cfg(windows)]
    #[test]
    fn captured_canonical_path_rejects_reparse_replacement_before_open() {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let root =
            std::env::temp_dir().join(format!("tw-preset-read-{:x}", u64::from_le_bytes(random)));
        let pack = root.join("pack");
        let original = root.join("original");
        let outside = root.join("outside");
        std::fs::create_dir_all(&pack).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(pack.join("source.img"), b"source").unwrap();
        std::fs::write(outside.join("source.img"), b"outside").unwrap();
        let captured = pack.join("source.img").canonicalize().unwrap();
        let swapped = std::cell::Cell::new(false);
        let result = read(&captured, 16, &|| {
            if !swapped.replace(true) {
                std::fs::rename(&pack, &original).unwrap();
                let junction = std::process::Command::new("cmd.exe")
                    .args(["/D", "/C", "mklink", "/J"])
                    .arg(&pack)
                    .arg(&outside)
                    .output()
                    .unwrap();
                assert!(
                    junction.status.success(),
                    "Junction fixture unavailable: {}",
                    String::from_utf8_lossy(&junction.stderr)
                );
            }
            false
        });
        let rejected = result.is_err();
        assert_eq!(
            std::fs::read(outside.join("source.img")).unwrap(),
            b"outside"
        );
        std::fs::remove_dir(&pack).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(
            rejected,
            "A formerly canonical file became an outside alias before opening"
        );
    }
}
