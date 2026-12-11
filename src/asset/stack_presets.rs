//! Portable owned stacks. Processing and project compatibility stay in existing owners.
use super::*;
use crate::document::Document;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

const MAX_PACK: usize = 128 * 1024 * 1024;
const MAX_ARCHIVE: usize = MAX_PACK / 4 * 3 - 4096;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Material,
    Mask,
}
impl Kind {
    pub fn library_kind(self) -> &'static str {
        match self {
            Self::Material => "material_preset",
            Self::Mask => "mask_preset",
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    schema: String,
    version: u32,
    kind: Kind,
    name: String,
    tags: Vec<String>,
    required_mesh: Option<String>,
    layer_count: usize,
    archive: String,
}
pub struct PreparedStack {
    pub kind: Kind,
    pub document: Document,
    pub required_mesh: Option<String>,
    pub checksum: String,
}
fn check(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("Stack preset preparation cancelled".into())
    } else {
        Ok(())
    }
}
fn geometry_bound(layer: &MaterialLayer) -> bool {
    layer.mask.selection.is_some()
        || !layer.mask.strokes.is_empty()
        || matches!(&layer.operation,MaterialOperation::Paint{strokes, ..} if !strokes.is_empty())
        || layer.mask.effects.iter().any(|e| {
            matches!(
                e.operation,
                effects::EffectOperation::Combine {
                    source: effects::MaskSource::Selection { .. },
                    ..
                }
            )
        })
}

pub fn save(
    root: &Path,
    document: &Document,
    params: &Value,
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    check(cancel)?;
    let kind: Kind = serde_json::from_value(params["kind"].clone()).map_err(|e| e.to_string())?;
    let set_id = params["texture_set_id"]
        .as_u64()
        .ok_or("Missing texture_set_id")?;
    let layer_id = params["layer_id"].as_u64().ok_or("Missing layer_id")?;
    let name = params["name"].as_str().ok_or("Missing preset name")?;
    let tags: Vec<String> =
        serde_json::from_value(params.get("tags").cloned().unwrap_or(json!([])))
            .map_err(|e| e.to_string())?;
    let tags = tags
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let original = document.asset.as_ref().ok_or("Import a mesh first")?;
    let source = original.layer(set_id, layer_id)?;
    if kind == Kind::Material && matches!(source.operation, MaterialOperation::MeshMaps(_)) {
        return Err("Mesh maps belong to the destination mesh; save a consumer material or mask preset instead".into());
    }
    let mut snapshot = original.as_ref().clone();
    snapshot.resource_sources.clear();
    snapshot.texture_sets = vec![original.texture_set(set_id)?.clone()];
    if kind == Kind::Mask {
        let mut layer = MaterialLayer::new(layer_id, name, MaterialOperation::Fill);
        layer.mask = source.mask.clone();
        snapshot.texture_sets[0].layers = vec![layer];
    } else {
        let mut ids = BTreeSet::from([layer_id]);
        loop {
            check(cancel)?;
            let before = ids.len();
            for layer in &snapshot.texture_sets[0].layers {
                if layer.parent.is_some_and(|id| ids.contains(&id)) {
                    ids.insert(layer.id);
                }
            }
            if before == ids.len() {
                break;
            }
        }
        snapshot.texture_sets[0]
            .layers
            .retain(|layer| ids.contains(&layer.id));
        snapshot.layer_mut(set_id, layer_id)?.parent = None;
    }
    snapshot.texture_sets[0]
        .layers
        .retain(|layer| !matches!(layer.operation, MaterialOperation::MeshMaps(_)));
    let bound = snapshot.texture_sets[0].layers.iter().any(geometry_bound);
    let required_mesh = bound.then(|| snapshot.mesh.sha256.clone());
    let selected: BTreeSet<u64> = snapshot.texture_sets[0]
        .layers
        .iter()
        .flat_map(|layer| {
            layer
                .mask
                .selection
                .into_iter()
                .chain(layer.mask.effects.iter().filter_map(|e| match e.operation {
                    effects::EffectOperation::Combine {
                        source: effects::MaskSource::Selection { selection_id },
                        ..
                    } => Some(selection_id),
                    _ => None,
                }))
        })
        .collect();
    snapshot.selections.retain(|s| selected.contains(&s.id));
    let mut used = BTreeSet::new();
    for key in snapshot.resources.keys() {
        if resources::image_uses(&snapshot, key, 0, 0, cancel)?.total_uses > 0 {
            used.insert(key.clone());
        }
    }
    // Captured sampling blobs are immutable dependencies, not replaceable images.
    for layer in &snapshot.texture_sets[0].layers {
        let painted = match &layer.operation {
            MaterialOperation::Paint { strokes, .. } => strokes.as_slice(),
            _ => &[],
        };
        for stroke in layer.mask.strokes.iter().chain(painted) {
            check(cancel)?;
            if let Some(capture) = stroke
                .sampling
                .as_ref()
                .and_then(|sampling| sampling.capture.as_ref())
            {
                used.extend(capture.images.values().cloned());
            }
        }
    }
    snapshot.resources.retain(|key, _| used.contains(key));
    if !bound {
        snapshot.mesh = Arc::new(
            mesh::from_obj(
                b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
                "Portable stack",
            )
            .map_err(|e| e.to_string())?,
        );
        snapshot.texture_sets[0].material = 0;
    }
    let layer_count = snapshot.texture_sets[0].layers.len();
    let mut portable = Document::default();
    portable.set_asset_in_context(
        snapshot,
        super::mesh_generators::InputContext::PresetTemplate,
    )?;
    check(cancel)?;
    let archive = archive::encode_preset_template(&portable)?;
    if archive.len() > MAX_ARCHIVE {
        return Err("Portable stack exceeds the 128 MiB encoded-pack limit".into());
    }
    let preset = Preset {
        schema: "texture-workshop-stack-preset".into(),
        version: 1,
        kind,
        name: name.into(),
        tags,
        required_mesh,
        layer_count,
        archive: STANDARD.encode(archive),
    };
    let bytes = serde_json::to_vec(&preset).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_PACK {
        return Err("Portable stack exceeds 128 MiB".into());
    }
    brush_presets::publish_data_preset(
        root,
        kind.library_kind(),
        name,
        &preset.tags,
        &bytes,
        cancel,
    )
}
fn selected(
    root: &Path,
    params: &Value,
    cancel: &dyn Fn() -> bool,
    capacity: &mut dyn FnMut(usize) -> Result<(), String>,
) -> Result<(Preset, String), String> {
    let (bytes, kind) =
        brush_presets::read_data_preset(root, params, MAX_PACK, cancel, &mut |size| {
            capacity(size.saturating_mul(8))
        })?;
    let checksum = format!("{:x}", Sha256::digest(&bytes));
    let preset: Preset = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    brush_presets::metadata(&preset.name, &preset.tags)?;
    if preset.required_mesh.as_ref().is_some_and(|hash| {
        hash.len() != 64
            || !hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }) {
        return Err("Preset mesh identity is invalid".into());
    }
    if preset.schema != "texture-workshop-stack-preset"
        || preset.version != 1
        || preset.kind.library_kind() != kind
        || preset.layer_count == 0
        || preset.layer_count > 4096
    {
        return Err("Unsupported or inconsistent stack preset".into());
    }
    check(cancel)?;
    Ok((preset, checksum))
}
pub fn query(
    root: &Path,
    mode: &str,
    params: &Value,
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    if mode == "list" {
        let kind: Kind =
            serde_json::from_value(params["kind"].clone()).map_err(|e| e.to_string())?;
        let mut filter = params.clone();
        filter["kind"] = json!(kind.library_kind());
        if filter
            .get("query")
            .and_then(Value::as_str)
            .is_some_and(|q| q.trim().is_empty())
        {
            filter.as_object_mut().unwrap().remove("query");
        }
        check(cancel)?;
        let result = crate::library::session_query(root, "search", &filter)?;
        check(cancel)?;
        return Ok(result);
    }
    let (preset, checksum) = selected(root, params, cancel, &mut |_| Ok(()))?;
    Ok(
        json!({"id":params["id"],"kind":preset.kind,"name":preset.name,"tags":preset.tags,"required_mesh":preset.required_mesh,"layer_count":preset.layer_count,"preset_sha256":checksum,"verified":false}),
    )
}
pub fn prepare_apply(
    root: &Path,
    params: &Value,
    cancel: &dyn Fn() -> bool,
) -> Result<PreparedStack, String> {
    prepare_apply_admitted(root, params, cancel, &mut |_| Ok(()))
}
pub(crate) fn prepare_apply_admitted(
    root: &Path,
    params: &Value,
    cancel: &dyn Fn() -> bool,
    capacity: &mut dyn FnMut(usize) -> Result<(), String>,
) -> Result<PreparedStack, String> {
    let (preset, checksum) = selected(root, params, cancel, capacity)?;
    if params["preset_sha256"].as_str() != Some(&checksum) {
        return Err("Stack preset changed; inspect and reconcile its checksum".into());
    }
    let bytes = STANDARD
        .decode(&preset.archive)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_ARCHIVE {
        return Err("Stack archive exceeds its limit".into());
    }
    check(cancel)?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).map_err(|e| e.to_string())?;
    let mut inflated = 0usize;
    for index in 0..zip.len() {
        check(cancel)?;
        inflated = inflated
            .checked_add(
                usize::try_from(zip.by_index(index).map_err(|e| e.to_string())?.size())
                    .map_err(|_| "Preset archive size exceeds the platform limit")?,
            )
            .ok_or("Preset archive size overflow")?;
    }
    capacity(
        preset
            .archive
            .len()
            .saturating_mul(8)
            .saturating_add(inflated.saturating_mul(8)),
    )?;
    let document = archive::decode_preset_template(&bytes, cancel)?;
    let project = document
        .asset
        .as_ref()
        .ok_or("Preset has no material stack")?;
    if project.texture_sets.len() != 1
        || project.texture_sets[0].layers.len() != preset.layer_count
        || (preset.kind == Kind::Mask && preset.layer_count != 1)
    {
        return Err("Preset stack shape differs from its metadata".into());
    }
    let bound = project.texture_sets[0].layers.iter().any(geometry_bound);
    if (bound && preset.required_mesh.as_deref() != Some(&project.mesh.sha256))
        || (!bound && preset.required_mesh.is_some())
    {
        return Err("Preset geometry binding differs from its stack".into());
    }
    check(cancel)?;
    Ok(PreparedStack {
        kind: preset.kind,
        document,
        required_mesh: preset.required_mesh,
        checksum,
    })
}
fn allocate(next: &mut u64) -> Result<u64, String> {
    let id = *next;
    *next = next.checked_add(1).ok_or("Asset identity limit reached")?;
    Ok(id)
}
/// Called on the normal isolated session candidate; final validation/history are shared.
pub fn apply(
    document: &mut Document,
    prepared: PreparedStack,
    params: &Value,
) -> Result<Value, String> {
    let set = params["texture_set_id"]
        .as_u64()
        .ok_or("Missing texture_set_id")?;
    let source = prepared
        .document
        .asset
        .as_ref()
        .ok_or("Missing portable asset")?;
    let project = Arc::make_mut(document.asset.as_mut().ok_or("Import a mesh first")?);
    project.texture_set(set)?;
    if prepared
        .required_mesh
        .as_ref()
        .is_some_and(|hash| hash != &project.mesh.sha256)
    {
        return Err("This preset contains mesh-bound painting/selections; apply it to the matching source mesh".into());
    }
    let mut selections = BTreeMap::new();
    for selection in &source.selections {
        let mut selection = selection.clone();
        let old = selection.id;
        selection.id = allocate(&mut document.next_id)?;
        selections.insert(old, selection.id);
        project.selections.push(selection);
    }
    for (key, resource) in &source.resources {
        if project
            .resources
            .get(key)
            .is_some_and(|r| r.bytes != resource.bytes)
        {
            return Err("Existing resource differs from preset bytes".into());
        }
        project
            .resources
            .entry(key.clone())
            .or_insert_with(|| resource.clone());
    }
    let mut layers = source.texture_sets[0].layers.clone();
    let mut ids = BTreeMap::new();
    for layer in &mut layers {
        let old = layer.id;
        layer.id = allocate(&mut document.next_id)?;
        ids.insert(old, layer.id);
    }
    for layer in &mut layers {
        layer.parent = layer
            .parent
            .map(|parent| {
                ids.get(&parent)
                    .copied()
                    .ok_or("Preset has an external parent")
            })
            .transpose()?;
        layer.mask.selection = layer
            .mask
            .selection
            .map(|id| {
                selections
                    .get(&id)
                    .copied()
                    .ok_or("Preset has an external selection")
            })
            .transpose()?;
        for effect in layer.effects.iter_mut().chain(&mut layer.mask.effects) {
            effect.id = allocate(&mut document.next_id)?;
            if let effects::EffectOperation::Combine {
                source: effects::MaskSource::Selection { selection_id },
                ..
            } = &mut effect.operation
            {
                *selection_id = *selections
                    .get(selection_id)
                    .ok_or("Preset has an external effect selection")?;
            }
        }
    }
    let selected = if prepared.kind == Kind::Mask {
        let target = params["layer_id"]
            .as_u64()
            .ok_or("A mask preset requires layer_id")?;
        project.layer_mut(set, target)?.mask = layers.remove(0).mask;
        target
    } else {
        let parent = params
            .get("parent")
            .filter(|v| !v.is_null())
            .map(|v| v.as_u64().ok_or("Invalid parent"))
            .transpose()?;
        if let Some(parent) = parent
            && !matches!(
                project.layer(set, parent)?.operation,
                MaterialOperation::Group
            )
        {
            return Err("Preset parent must be a Group".into());
        }
        let roots = layers
            .iter()
            .filter(|l| l.parent.is_none())
            .map(|l| l.id)
            .collect::<Vec<_>>();
        if roots.len() != 1 {
            return Err("Material preset needs one root subtree".into());
        }
        for layer in &mut layers {
            if layer.parent.is_none() {
                layer.parent = parent;
            }
        }
        project.texture_set_mut(set)?.layers.extend(layers);
        roots[0]
    };
    Ok(json!({"selected_layer":selected,"kind":prepared.kind,"preset_sha256":prepared.checksum}))
}
