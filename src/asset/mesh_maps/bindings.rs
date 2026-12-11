use super::*;
use crate::asset::{AssetProject, MaterialOperation, Resource, TextureSet};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MeshMapSettings {
    pub resolution: [u32; 2],
    pub roles: Vec<MeshMapKind>,
    /// Relative to the whole mesh diagonal, independent of texture resolution.
    pub ao_distance: f32,
    pub ao_samples: u32,
    pub selection: Option<u64>,
}
impl Default for MeshMapSettings {
    fn default() -> Self {
        Self {
            resolution: DEFAULT_RESOLUTION,
            roles: MeshMapKind::ALL.to_vec(),
            ao_distance: 0.05,
            ao_samples: 32,
            selection: None,
        }
    }
}
impl MeshMapSettings {
    pub fn validate(&self) -> Result<(), String> {
        decoded_bytes(self.resolution)?;
        if self.roles.is_empty()
            || self.roles.len() > 4
            || self
                .roles
                .iter()
                .enumerate()
                .any(|(i, role)| self.roles[..i].contains(role))
        {
            return Err("Choose one to four distinct mesh-map roles".into());
        }
        if !self.ao_distance.is_finite()
            || !(0.00001..=2.).contains(&self.ao_distance)
            || !(8..=128).contains(&self.ao_samples)
        {
            return Err("AO needs distance in [0.00001,2] mesh diagonals and 8–128 samples".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MeshMapSource {
    pub settings: MeshMapSettings,
    pub bindings: BTreeMap<MeshMapKind, MeshMapBinding>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum MeshMapProvenance {
    Generated {
        algorithm_version: u32,
        source_revision: u64,
        settings: MeshMapSettings,
    },
    Imported {
        source_sha256: String,
        encoding: ImportEncoding,
        curvature_scale: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportEncoding {
    Canonical,
    Signed,
    Unorm,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshMapBinding {
    pub resource: String,
    pub mesh_hash: String,
    pub texture_set_id: u64,
    pub material: u32,
    pub uv_set: u32,
    pub resolution: [u32; 2],
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub selection_sha256: Option<String>,
    pub provenance: MeshMapProvenance,
}

#[derive(Debug)]
pub struct ResolvedMap<'a> {
    pub owner_layer_id: u64,
    pub binding: &'a MeshMapBinding,
    pub resource: &'a Resource,
}

pub fn resolve(
    project: &AssetProject,
    set: u64,
    kind: MeshMapKind,
) -> Result<ResolvedMap<'_>, String> {
    resolve_cancellable(project, set, kind, &|| false)
}

pub fn resolve_cancellable<'a>(
    project: &'a AssetProject,
    set: u64,
    kind: MeshMapKind,
    cancel: &dyn Fn() -> bool,
) -> Result<ResolvedMap<'a>, String> {
    cancelled(cancel)?;
    let set = project.texture_set(set)?;
    fn visit<'a>(
        set: &'a TextureSet,
        parent: Option<u64>,
        kind: MeshMapKind,
        depth: usize,
        winner: &mut Option<(u64, &'a MeshMapBinding)>,
    ) -> Result<(), String> {
        if depth > 16 {
            return Err("Mesh-map provider group nesting exceeds limit".into());
        }
        for layer in set
            .layers
            .iter()
            .filter(|layer| layer.parent == parent && layer.enabled)
        {
            match &layer.operation {
                MaterialOperation::MeshMaps(source) => {
                    if let Some(binding) = source.bindings.get(&kind) {
                        *winner = Some((layer.id, binding));
                    }
                }
                MaterialOperation::Group => visit(set, Some(layer.id), kind, depth + 1, winner)?,
                _ => {}
            }
        }
        Ok(())
    }
    let mut winner = None;
    visit(set, None, kind, 0, &mut winner)?;
    let (owner_layer_id, binding) = winner.ok_or_else(|| {
        format!(
            "{} mesh map is missing; generate or import it in Mesh maps",
            kind.label()
        )
    })?;
    let resource = validate_binding(project, set, kind, binding, cancel)?;
    Ok(ResolvedMap {
        owner_layer_id,
        binding,
        resource,
    })
}

pub(crate) fn validate_source(
    project: &AssetProject,
    set: &TextureSet,
    source: &MeshMapSource,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    source.settings.validate()?;
    if let Some(id) = source.settings.selection {
        selection_hash(project, id, cancel)?;
    }
    for (&kind, binding) in &source.bindings {
        cancelled(cancel)?;
        validate_binding(project, set, kind, binding, cancel)?;
    }
    Ok(())
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
}

pub(crate) fn selection_hash(
    project: &AssetProject,
    id: u64,
    cancel: &dyn Fn() -> bool,
) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let selection = project
        .selections
        .iter()
        .find(|s| s.id == id)
        .ok_or("Mesh-map region selection is missing")?;
    if selection.mesh_hash != project.mesh.sha256 {
        return Err("Mesh-map region selection is stale".into());
    }
    let mut hash = Sha256::new();
    for (i, triangle) in selection.triangles.iter().enumerate() {
        if i % 1024 == 0 {
            cancelled(cancel)?;
        }
        hash.update(triangle.to_le_bytes());
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub(crate) fn validate_binding<'a>(
    project: &'a AssetProject,
    set: &TextureSet,
    kind: MeshMapKind,
    binding: &MeshMapBinding,
    cancel: &dyn Fn() -> bool,
) -> Result<&'a Resource, String> {
    use sha2::{Digest, Sha256};
    cancelled(cancel)?;
    let (min, max) = project.mesh.bounds();
    if binding.mesh_hash != project.mesh.sha256
        || binding.texture_set_id != set.id
        || binding.material != set.material
        || binding.uv_set != 0
        || binding.bounds_min != min
        || binding.bounds_max != max
    {
        return Err(format!(
            "{} mesh-map binding is stale or belongs to another mesh, set or UV context",
            kind.label()
        ));
    }
    if !valid_hash(&binding.resource) {
        return Err("Invalid mesh-map resource identity".into());
    }
    match &binding.provenance {
        MeshMapProvenance::Generated {
            algorithm_version,
            settings,
            ..
        } => {
            settings.validate()?;
            if *algorithm_version != 1
                || settings.resolution != binding.resolution
                || !settings.roles.contains(&kind)
            {
                return Err("Generated mesh-map provenance does not match its binding".into());
            }
            let expected = settings
                .selection
                .map(|id| selection_hash(project, id, cancel))
                .transpose()?;
            if binding.selection_sha256 != expected {
                return Err("Mesh-map region binding is stale".into());
            }
        }
        MeshMapProvenance::Imported {
            source_sha256,
            curvature_scale,
            ..
        } => {
            if !valid_hash(source_sha256)
                || !curvature_scale.is_finite()
                || *curvature_scale <= 0.
                || binding.selection_sha256.is_some()
            {
                return Err("Imported mesh-map provenance is invalid".into());
            }
        }
    }
    let resource = project
        .resources
        .get(&binding.resource)
        .ok_or("Mesh-map resource is missing; restore or regenerate it")?;
    if resource.sha256 != binding.resource {
        return Err("Mesh-map resource identity is invalid".into());
    }
    let mut hash = Sha256::new();
    for chunk in resource.bytes.chunks(64 * 1024) {
        cancelled(cancel)?;
        hash.update(chunk);
    }
    if format!("{:x}", hash.finalize()) != binding.resource {
        return Err("Mesh-map checksum does not match its immutable resource".into());
    }
    let (role, resolution) = blob_info(&resource.bytes)?;
    if role != kind || resolution != binding.resolution {
        return Err("Mesh-map declared role or dimensions differ from its blob".into());
    }
    for (i, raw) in resource.bytes[HEADER_BYTES..].chunks_exact(16).enumerate() {
        if i % 1024 == 0 {
            cancelled(cancel)?;
        }
        let pixel =
            std::array::from_fn(|c| f32::from_le_bytes(raw[c * 4..c * 4 + 4].try_into().unwrap()));
        validate_pixel(kind, &pixel)?;
    }
    Ok(resource)
}

impl MeshMapSource {
    /// Owned metadata only. Immutable blob payloads are counted by Resource.
    pub(crate) fn heap_bytes(&self) -> usize {
        let mut bytes = self.settings.roles.capacity() * std::mem::size_of::<MeshMapKind>()
            + crate::asset::stabilization::control::json::tree_storage::<MeshMapKind, MeshMapBinding>(
                self.bindings.len(),
            );
        for binding in self.bindings.values() {
            bytes += binding.resource.capacity()
                + binding.mesh_hash.capacity()
                + binding
                    .selection_sha256
                    .as_ref()
                    .map_or(0, String::capacity);
            bytes += match &binding.provenance {
                MeshMapProvenance::Generated { settings, .. } => {
                    settings.roles.capacity() * std::mem::size_of::<MeshMapKind>()
                }
                MeshMapProvenance::Imported { source_sha256, .. } => source_sha256.capacity(),
            };
        }
        bytes
    }
}

pub fn uses_project(project: &AssetProject) -> bool {
    project
        .texture_sets
        .iter()
        .flat_map(|set| &set.layers)
        .any(|layer| matches!(layer.operation, MaterialOperation::MeshMaps(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset::MaterialLayer;
    use std::sync::Arc;
    fn fixture() -> AssetProject {
        AssetProject::new(
            crate::asset::mesh::from_obj(
                b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
                "maps",
            )
            .unwrap(),
            [1024, 1024],
        )
        .unwrap()
    }
    fn source(project: &mut AssetProject, id: u64, value: f32) -> MaterialLayer {
        use sha2::{Digest, Sha256};
        let bytes = encode_blob(
            MeshMapKind::Ao,
            [1, 1],
            &[[value, value, value, 1.]],
            &|| false,
        )
        .unwrap();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        project.resources.insert(
            hash.clone(),
            Arc::new(Resource {
                name: "AO".into(),
                sha256: hash.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        let (bounds_min, bounds_max) = project.mesh.bounds();
        let binding = MeshMapBinding {
            resource: hash,
            mesh_hash: project.mesh.sha256.clone(),
            texture_set_id: 1,
            material: 0,
            uv_set: 0,
            resolution: [1, 1],
            bounds_min,
            bounds_max,
            selection_sha256: None,
            provenance: MeshMapProvenance::Generated {
                algorithm_version: 1,
                source_revision: 0,
                settings: MeshMapSettings {
                    resolution: [1, 1],
                    roles: vec![MeshMapKind::Ao],
                    ..Default::default()
                },
            },
        };
        let mut layer = MaterialLayer::new(
            id,
            "Mesh maps",
            MaterialOperation::MeshMaps(MeshMapSource {
                settings: MeshMapSettings::default(),
                bindings: BTreeMap::from([(MeshMapKind::Ao, binding)]),
            }),
        );
        layer.channels.clear();
        layer
    }
    #[test]
    fn providers_follow_effective_tree_order_and_never_hide_a_stale_winner() {
        let mut project = fixture();
        let first = source(&mut project, 2, 1.);
        let mut hidden = source(&mut project, 4, 0.);
        hidden.parent = Some(3);
        let mut group = MaterialLayer::new(3, "Hidden group", MaterialOperation::Group);
        group.enabled = false;
        project.texture_sets[0].layers = vec![first, hidden, group];
        assert_eq!(
            resolve(&project, 1, MeshMapKind::Ao)
                .unwrap()
                .owner_layer_id,
            2
        );
        project.texture_sets[0].layers[2].enabled = true;
        assert_eq!(
            resolve(&project, 1, MeshMapKind::Ao)
                .unwrap()
                .owner_layer_id,
            4
        );
        if let MaterialOperation::MeshMaps(source) =
            &mut project.texture_sets[0].layers[1].operation
        {
            source.bindings.get_mut(&MeshMapKind::Ao).unwrap().mesh_hash = "stale".into();
        }
        assert!(
            resolve(&project, 1, MeshMapKind::Ao)
                .unwrap_err()
                .contains("stale")
        );
    }
    #[test]
    fn map_dimensions_follow_blob_not_output_and_invalid_disabled_bindings_reject() {
        let mut project = fixture();
        let layer = source(&mut project, 2, 1.);
        project.texture_sets[0].layers.push(layer);
        project.texture_sets[0].resolution = [2048, 2048];
        project.validate(3).unwrap();
        assert_eq!(
            resolve(&project, 1, MeshMapKind::Ao)
                .unwrap()
                .binding
                .resolution,
            [1, 1]
        );
        project.texture_sets[0].layers[0].enabled = false;
        if let MaterialOperation::MeshMaps(source) =
            &mut project.texture_sets[0].layers[0].operation
        {
            source
                .bindings
                .get_mut(&MeshMapKind::Ao)
                .unwrap()
                .resolution = [2, 1];
        }
        assert!(project.validate(3).is_err());
    }

    #[test]
    fn maps_require_v9_even_disabled_while_legacy_eligibility_stays_v4() {
        use std::io::{Cursor, Read, Write};
        let mut project = fixture();
        assert_eq!(crate::asset::archive::project_version(&project), 4);
        let mut layer = source(&mut project, 2, 1.);
        layer.enabled = false;
        project.texture_sets[0].layers.push(layer);
        assert_eq!(crate::asset::archive::project_version(&project), 9);
        let mut document = crate::document::Document::default();
        document.set_asset(project).unwrap();
        let encoded = crate::asset::archive::encode(&document).unwrap();
        assert_eq!(crate::asset::archive::decode(&encoded).unwrap(), document);
        let mut input = zip::ZipArchive::new(Cursor::new(encoded)).unwrap();
        let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..input.len() {
            let mut entry = input.by_index(i).unwrap();
            let name = entry.name().to_owned();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            if name == "manifest.json" {
                let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                value["version"] = 8.into();
                bytes = serde_json::to_vec(&value).unwrap();
            }
            output
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            output.write_all(&bytes).unwrap();
        }
        assert!(
            crate::asset::archive::decode(&output.finish().unwrap().into_inner())
                .unwrap_err()
                .contains("version 9")
        );
    }

    #[test]
    fn provider_cancellation_reaches_single_payload_validation() {
        let mut project = fixture();
        let layer = source(&mut project, 2, 1.);
        project.texture_sets[0].layers.push(layer);
        let calls = std::cell::Cell::new(0);
        let error = resolve_cancellable(&project, 1, MeshMapKind::Ao, &|| {
            calls.set(calls.get() + 1);
            calls.get() > 3
        })
        .unwrap_err();
        assert!(error.contains("cancelled"), "{error}");
        assert_eq!(
            calls.get(),
            4,
            "single-role payload traversal must observe cancellation"
        );
    }
}
