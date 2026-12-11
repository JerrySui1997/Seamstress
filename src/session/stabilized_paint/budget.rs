//! Capacity admission for prepared JSON, before its owned containers grow.
use crate::asset::stabilization::control::json::tree_storage;
pub(super) use crate::asset::stabilization::control::json::{
    json_heap, parse_json, serialized_value,
};
use crate::asset::stabilization::control::{ScratchBudget, ScratchPermit};
use serde_json::Value;
use std::mem::size_of;

/// Heap metadata copied by Document::clone. Image, reconstruction and asset
/// payloads are immutable Arc owners and remain in their existing storage bucket.
pub(super) fn document_metadata_bytes(
    document: &crate::document::Document,
    cancel: &dyn Fn() -> bool,
) -> Result<usize, String> {
    use crate::document::{Layer, Operation, SourceAsset};
    use crate::preview::MapSlot;
    let extensions = &document.extensions;
    let mut bytes = document
        .name
        .capacity()
        .saturating_add(
            document
                .layers
                .capacity()
                .saturating_mul(size_of::<Layer>()),
        )
        .saturating_add(
            extensions
                .python_executable
                .as_ref()
                .map_or(0, String::capacity),
        )
        .saturating_add(extensions.search_path.as_ref().map_or(0, String::capacity))
        .saturating_add(extensions.trusted_root.as_ref().map_or(0, String::capacity))
        .saturating_add(
            extensions
                .enabled
                .capacity()
                .saturating_mul(size_of::<String>()),
        )
        .saturating_add(tree_storage::<MapSlot, std::sync::Arc<SourceAsset>>(
            document.material.maps.len(),
        ));
    for extension in &extensions.enabled {
        bytes = bytes.saturating_add(extension.capacity());
    }
    for layer in &document.layers {
        if cancel() {
            return Err("Preparation cancelled while accounting document metadata".into());
        }
        bytes = bytes.saturating_add(layer.name.capacity());
        match &layer.operation {
            Operation::Grid { points } => {
                bytes = bytes
                    .saturating_add(points.capacity().saturating_mul(size_of::<Vec<[f32; 2]>>()));
                for row in points {
                    bytes =
                        bytes.saturating_add(row.capacity().saturating_mul(size_of::<[f32; 2]>()));
                }
            }
            Operation::PythonEffect {
                plugin_id,
                parameters,
            } => {
                bytes = bytes
                    .saturating_add(plugin_id.capacity())
                    .saturating_add(json_heap(parameters, cancel)?);
            }
            Operation::Reconstruction {
                settings, sources, ..
            } => {
                bytes = bytes
                    .saturating_add(
                        settings
                            .analysis
                            .seeds
                            .capacity()
                            .saturating_mul(size_of::<crate::reconstruction::Seed>()),
                    )
                    .saturating_add(
                        settings
                            .analysis
                            .guides
                            .capacity()
                            .saturating_mul(size_of::<crate::reconstruction::BoundaryGuide>()),
                    )
                    .saturating_add(tree_storage::<MapSlot, std::sync::Arc<SourceAsset>>(
                        sources.maps.len(),
                    ));
                for guide in &settings.analysis.guides {
                    bytes = bytes.saturating_add(
                        guide
                            .points
                            .capacity()
                            .saturating_mul(size_of::<[f32; 2]>()),
                    );
                }
            }
            _ => {}
        }
    }
    Ok(bytes)
}

pub(super) fn stroke_storage(
    strokes: &[crate::asset::Stroke],
    capacity: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<usize, String> {
    use crate::asset::{Channel, Stroke, StrokePath, SurfaceSample};
    let mut bytes = crate::history::stroke_bytes(strokes).saturating_add(
        capacity
            .saturating_sub(strokes.len())
            .saturating_mul(size_of::<Stroke>()),
    );
    for stroke in strokes {
        if cancelled() {
            return Err("Preparation cancelled while accounting strokes".into());
        }
        bytes = bytes.saturating_add(tree_storage::<Channel, [f32; 4]>(
            stroke.brush.channels.len(),
        ));
        bytes = bytes.saturating_add(stroke.brush.alpha.as_ref().map_or(0, String::capacity));
        let extra = match &stroke.path {
            StrokePath::Uv { points } => {
                (points.capacity() - points.len()).saturating_mul(size_of::<[f32; 3]>())
            }
            StrokePath::Surface {
                points, mesh_hash, ..
            } => mesh_hash.capacity().saturating_add(
                (points.capacity() - points.len()).saturating_mul(size_of::<SurfaceSample>()),
            ),
            StrokePath::SurfaceBrush(path) => path.mesh_hash.capacity().saturating_add(
                (path.points.capacity() - path.points.len())
                    .saturating_mul(size_of::<SurfaceSample>()),
            ),
            StrokePath::SurfaceBrushFrame(path) => path.mesh_hash.capacity().saturating_add(
                (path.points.capacity() - path.points.len())
                    .saturating_mul(size_of::<SurfaceSample>()),
            ),
            _ => 0,
        };
        bytes = bytes.saturating_add(extra);
    }
    Ok(bytes)
}

/// Metadata copied by Arc::make_mut. Mesh and image Arcs retain their separate
/// existing storage ownership and are not copied or charged again here.
pub(super) fn project_clone_bytes(
    project: &crate::asset::AssetProject,
    cancelled: &dyn Fn() -> bool,
) -> Result<usize, String> {
    use crate::asset::{
        AssetProject, Channel, MaterialLayer, MaterialOperation, Resource, Selection, TextureSet,
    };
    let mut bytes = size_of::<AssetProject>()
        .saturating_add(
            project
                .texture_sets
                .capacity()
                .saturating_mul(size_of::<TextureSet>()),
        )
        .saturating_add(
            project
                .selections
                .capacity()
                .saturating_mul(size_of::<Selection>()),
        )
        .saturating_add(tree_storage::<String, std::sync::Arc<Resource>>(
            project.resources.len(),
        ));
    for key in project.resources.keys() {
        if cancelled() {
            return Err("Preparation cancelled while accounting resources".into());
        }
        bytes = bytes.saturating_add(key.capacity());
    }
    bytes = bytes.saturating_add(crate::asset::resources::source_heap_bytes(
        project, cancelled,
    )?);
    for selection in &project.selections {
        if cancelled() {
            return Err("Preparation cancelled while accounting selections".into());
        }
        bytes = bytes
            .saturating_add(selection.name.capacity())
            .saturating_add(selection.mesh_hash.capacity())
            .saturating_add(
                selection
                    .triangles
                    .capacity()
                    .saturating_mul(size_of::<u32>()),
            );
    }
    for set in &project.texture_sets {
        bytes = bytes.saturating_add(set.name.capacity()).saturating_add(
            set.layers
                .capacity()
                .saturating_mul(size_of::<MaterialLayer>()),
        );
        for layer in &set.layers {
            if cancelled() {
                return Err("Preparation cancelled while accounting layers".into());
            }
            bytes = bytes
                .saturating_add(layer.name.capacity())
                .saturating_add(tree_storage::<Channel, [f32; 4]>(layer.channels.len()))
                .saturating_add(tree_storage::<Channel, crate::asset::ChannelMixing>(
                    layer.channel_mixing.len(),
                ))
                .saturating_add(layer.mask.image.as_ref().map_or(0, String::capacity))
                .saturating_add(stroke_storage(
                    &layer.mask.strokes,
                    layer.mask.strokes.capacity(),
                    cancelled,
                )?);
            for effects in [&layer.effects, &layer.mask.effects] {
                bytes = bytes.saturating_add(
                    effects.capacity() * size_of::<crate::asset::effects::LayerEffect>(),
                );
                for effect in effects {
                    bytes = bytes.saturating_add(effect.heap_bytes());
                }
            }
            match &layer.operation {
                MaterialOperation::MeshMaps(source) => {
                    bytes = bytes.saturating_add(source.heap_bytes());
                }
                MaterialOperation::Paint { strokes, base } => {
                    bytes = bytes.saturating_add(stroke_storage(
                        strokes,
                        strokes.capacity(),
                        cancelled,
                    )?);
                    if let Some(base) = base {
                        bytes = bytes.saturating_add(base.heap_bytes());
                    }
                }
                MaterialOperation::Projection { images, .. } => {
                    bytes = bytes.saturating_add(tree_storage::<Channel, String>(images.len()));
                    for image in images.values() {
                        bytes = bytes.saturating_add(image.capacity());
                    }
                }
                _ => {}
            }
        }
    }
    Ok(bytes)
}

/// Fixed summary maps have bounded channel/mixing fields. Eight KiB per layer
/// covers its root, operation, channels and mask nodes plus fixed key strings;
/// variable strings and array slots are admitted separately. No dab data enters
/// this response, regardless of the number of saved input or dab records.
pub(super) fn project_summary_bound(
    document: &crate::document::Document,
    cancel: &dyn Fn() -> bool,
) -> Result<usize, String> {
    let mut bytes = 8192usize.saturating_add(document.name.capacity());
    if let Some(project) = &document.asset {
        bytes = bytes
            .saturating_add(project.mesh.name.capacity())
            .saturating_add(project.mesh.sha256.capacity());
        for name in project.mesh.parts.iter().chain(&project.mesh.materials) {
            bytes = bytes.saturating_add(name.capacity() + 2 * size_of::<Value>());
        }
        for set in &project.texture_sets {
            if cancel() {
                return Err("Preparation cancelled while admitting project summary".into());
            }
            bytes = bytes.saturating_add(4096 + set.name.capacity());
            for layer in &set.layers {
                for effect in layer.effects.iter().chain(&layer.mask.effects) {
                    bytes = bytes.saturating_add(
                        4096usize.saturating_add(effect.heap_bytes().saturating_mul(16)),
                    );
                }
                bytes = bytes.saturating_add(
                    8192 + layer.name.capacity()
                        + layer.mask.image.as_ref().map_or(0, String::capacity),
                );
                if let crate::asset::MaterialOperation::Projection { images, .. } = &layer.operation
                {
                    for image in images.values() {
                        bytes = bytes.saturating_add(image.capacity());
                    }
                }
            }
        }
        for resource in project.resources.values() {
            bytes = bytes.saturating_add(
                4096 + resource.name.capacity()
                    + resource.sha256.capacity()
                    + resource.provenance.as_ref().map_or(0, String::capacity),
            );
        }
    }
    Ok(bytes)
}

/// Admission for the one mutable authored candidate. Estimates reserve before
/// typed decoding/Vec growth, then shrink to measured retained metadata.
pub(in crate::session) struct CandidateBudget {
    budget: ScratchBudget,
    permit: ScratchPermit,
    reserved: usize,
    source_project: Option<usize>,
}
impl CandidateBudget {
    pub(in crate::session) fn scratch(&self) -> &ScratchBudget {
        &self.budget
    }
    pub(in crate::session) fn new(
        document: &crate::document::Document,
        budget: &ScratchBudget,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        let reserved = document_metadata_bytes(document, cancel)?.saturating_add(
            document
                .asset
                .as_ref()
                .map(|project| project_clone_bytes(project, cancel))
                .transpose()?
                .unwrap_or(0),
        );
        Ok(Self {
            budget: budget.clone(),
            permit: budget.reserve(reserved)?,
            reserved,
            source_project: document
                .asset
                .as_ref()
                .map(|project| std::sync::Arc::as_ptr(project) as usize),
        })
    }
    pub(in crate::session) fn temporary_json(
        &self,
        params: &Value,
        cancel: &dyn Fn() -> bool,
    ) -> Result<ScratchPermit, String> {
        self.budget
            .reserve(size_of::<Value>() + json_heap(params, cancel)?)
    }
    pub(in crate::session) fn before_command(
        &mut self,
        document: &crate::document::Document,
        method: &str,
        params: &Value,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        use crate::asset::{MaterialLayer, Selection, Stroke};
        // Typed strings/maps are bounded by the source JSON ownership. Fixed
        // default maps and collection element headers need additional admission.
        let mut growth = json_heap(params, cancel)?.saturating_add(4096);
        growth = growth.saturating_add(typed_strokes(params, cancel)?);
        if let Some(project) = &document.asset {
            if matches!(
                method,
                "asset.layer.duplicate" | "asset.resource.replace" | "asset.resource.source.update"
            ) {
                growth =
                    growth.saturating_add(project_clone_bytes(project, cancel)?.saturating_mul(2));
            }
            if matches!(
                method,
                "asset.resource.source.track" | "asset.resource.source.update"
            ) {
                // One bounded descriptor and possible source-map/Vec growth.
                growth = growth.saturating_add(32 * 1024);
            }
            // Only the mutation's growable collection needs reallocation
            // headroom. Scalar property edits never reserve unrelated stroke Vecs.
            if matches!(method, "asset.layer.add" | "asset.layer.duplicate") {
                let set = project.texture_set(
                    params["texture_set_id"]
                        .as_u64()
                        .ok_or("Missing texture_set_id")?,
                )?;
                growth = growth.saturating_add(
                    set.layers
                        .capacity()
                        .saturating_mul(2 * size_of::<MaterialLayer>()),
                );
            }
            if method == "paint.stroke" {
                let layer = project.layer(
                    params["texture_set_id"]
                        .as_u64()
                        .ok_or("Missing texture_set_id")?,
                    params["layer_id"].as_u64().ok_or("Missing layer_id")?,
                )?;
                let count = if params["mask"] == true {
                    layer.mask.strokes.capacity()
                } else {
                    match &layer.operation {
                        crate::asset::MaterialOperation::Paint { strokes, .. } => strokes.capacity(),
                        _ => 0,
                    }
                };
                growth = growth.saturating_add(count.saturating_mul(2 * size_of::<Stroke>()));
            }
            if matches!(method, "selection.create" | "selection.split") {
                growth = growth.saturating_add(
                    project
                        .selections
                        .capacity()
                        .saturating_mul(2 * size_of::<Selection>()),
                );
            }
            if method == "selection.split"
                && let Some(selection) = project.selections.iter()
                    .find(|selection| Some(selection.id) == params["selection_id"].as_u64())
            {
                // Face/vertex incidence, projected positions and routing queues.
                growth = growth.saturating_add(selection.triangles.len()
                    .min(crate::asset::polygroup_split::MAX_FACES).saturating_mul(1024));
            }
        }
        self.permit.resize(self.reserved.saturating_add(growth))
    }
    pub(in crate::session) fn after_command(
        &mut self,
        document: &crate::document::Document,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        self.reserved =
            document_metadata_bytes(document, cancel)?.saturating_add(match &document.asset {
                Some(project)
                    if Some(std::sync::Arc::as_ptr(project) as usize) != self.source_project =>
                {
                    project_clone_bytes(project, cancel)?
                }
                _ => 0,
            });
        self.permit.resize(self.reserved)
    }
    pub(in crate::session) fn into_permit(self) -> ScratchPermit {
        self.permit
    }
}
fn typed_strokes(value: &Value, cancel: &dyn Fn() -> bool) -> Result<usize, String> {
    use crate::asset::{
        Stroke, SurfaceSample,
        stabilization::{InputPoint, SurfaceDab, UvDab},
    };
    if cancel() {
        return Err("Preparation cancelled while admitting typed input".into());
    }
    let mut bytes = 0usize;
    if let Some(path) = value.get("path") {
        bytes = bytes.saturating_add(size_of::<Stroke>() + 2048);
        let points = path["points"].as_array().map_or(0, Vec::len);
        let input = path["input"].as_array().map_or(0, Vec::len);
        let dabs = path["dabs"].as_array().map_or(0, Vec::len);
        if points > 100_000 || input > 100_000 || dabs > 100_000 {
            return Err("Stroke input/dab record limit reached".into());
        }
        let dab_size = if path["space"] == "uv_stabilized" {
            size_of::<UvDab>()
        } else {
            size_of::<SurfaceDab>()
        };
        bytes = bytes
            .saturating_add(points.saturating_mul(size_of::<SurfaceSample>()))
            .saturating_add(input.saturating_mul(size_of::<InputPoint>()))
            .saturating_add(dabs.saturating_mul(dab_size));
    }
    if let Some(strokes) = value.get("strokes").and_then(Value::as_array) {
        if strokes.len() > 100_000 {
            return Err("Stroke count limit reached".into());
        }
        // Vec<Stroke> may reserve its complete known length before decoding the
        // first element, including malformed elements with no path member.
        bytes = bytes.saturating_add(strokes.len().saturating_mul(size_of::<Stroke>()));
        for stroke in strokes {
            bytes = bytes.saturating_add(typed_strokes(stroke, cancel)?);
        }
    }
    for key in ["stroke", "operation", "mask"] {
        if let Some(child) = value.get(key) {
            bytes = bytes.saturating_add(typed_strokes(child, cancel)?);
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_effect_and_channel_maps_are_admitted_before_project_clones_and_summaries() {
        use crate::asset::{
            AssetProject, Channel, ChannelMixing, MaterialLayer, MaterialOperation,
            effects::{CurveInterpolation, EffectOperation, LayerEffect},
        };
        let mesh = crate::asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "budget",
        )
        .unwrap();
        let mut project = AssetProject::new(mesh, [8, 8]).unwrap();
        project.texture_sets[0].layers.push(MaterialLayer::new(
            2,
            "Effect budget",
            MaterialOperation::Fill,
        ));
        let before = project_clone_bytes(&project, &|| false).unwrap();
        let layer = &mut project.texture_sets[0].layers[0];
        for id in 3..35 {
            layer.effects.push(LayerEffect::new(
                id,
                EffectOperation::Curves {
                    points: (0..16).map(|i| [i as f32 / 15., i as f32 / 15.]).collect(),
                    interpolation: CurveInterpolation::Smooth,
                },
            ));
        }
        layer.channel_mixing = Channel::ALL.map(|c| (c, ChannelMixing::default())).into();
        let typed_lower_bound = 32 * (size_of::<LayerEffect>() + 16 * size_of::<[f32; 2]>())
            + 8 * size_of::<ChannelMixing>();
        assert!(project_clone_bytes(&project, &|| false).unwrap() - before >= typed_lower_bound);
        let effects = serde_json::to_value(&project.texture_sets[0].layers[0].effects).unwrap();
        let mut document = crate::document::Document::default();
        document.set_asset(project).unwrap();
        assert!(
            project_summary_bound(&document, &|| false).unwrap()
                > json_heap(&effects, &|| false).unwrap()
        );
    }

    #[test]
    fn bounded_json_preserves_values_and_releases_all_capacity() {
        let bytes = br#"{"a":[1,2.5,true,null,"escaped\ntext"],"nested":{"x":4},"nested":{"x":5}}"#;
        let budget = ScratchBudget::default();
        let (value, permit) = parse_json(bytes, &budget, &|| false).unwrap();
        assert_eq!(value, serde_json::from_slice::<Value>(bytes).unwrap());
        assert_eq!(
            budget.retained_bytes(),
            size_of::<Value>() + json_heap(&value, &|| false).unwrap()
        );
        drop(value);
        drop(permit);
        assert_eq!(budget.retained_bytes(), 0);
    }

    #[test]
    fn bounded_json_honours_shared_live_capacity_and_cancellation() {
        let budget = ScratchBudget::default();
        let held = budget
            .reserve(crate::asset::stabilization::PREPARATION_BYTES - 64)
            .unwrap();
        assert!(parse_json(br#"{"points":[0,1,2,3]}"#, &budget, &|| false).is_err());
        assert_eq!(
            budget.retained_bytes(),
            crate::asset::stabilization::PREPARATION_BYTES - 64
        );
        drop(held);
        assert!(parse_json(b"[]", &budget, &|| true).is_err());
        assert_eq!(budget.retained_bytes(), 0);
    }
}
