//! Worker-side resolution of camera selection intents into ordinary saved face IDs.
use crate::{
    asset::{
        self, Channel, MaterialOperation, evaluator::GpuEvaluator, selection::ScreenSelection,
        stabilization::control::WorkControl,
    },
    document::Document,
    gpu::GpuContext,
    pixels::Pixels,
};
use serde_json::Value;
use std::collections::BTreeMap;

fn can_change_opacity(project: &asset::AssetProject) -> bool {
    project
        .texture_sets
        .iter()
        .flat_map(|set| &set.layers)
        .filter(|layer| layer.enabled)
        .any(|layer| {
            layer.channels.contains_key(&Channel::Opacity)
                || match &layer.operation {
                    MaterialOperation::Projection { images, .. } => {
                        images.contains_key(&Channel::Opacity)
                    }
                    MaterialOperation::Paint { strokes, .. } => strokes
                        .iter()
                        .any(|stroke| stroke.brush.channels.contains_key(&Channel::Opacity)),
                    _ => false,
                }
        })
}

pub(super) fn prepare(
    document: &Document,
    params: &mut Value,
    gpu: Option<&GpuContext>,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
) -> Result<(), String> {
    if ["triangles", "kind", "target", "targets"]
        .iter()
        .any(|key| params.get(key).is_some())
    {
        return Err(
            "Use a screen/polygon-loop intent without triangles/kind/target/targets".into(),
        );
    }
    let project = document.asset.as_ref().ok_or("Import a mesh first")?;
    if params["mesh_hash"].as_str() != Some(project.mesh.sha256.as_str()) {
        return Err("Selection mesh binding is stale".into());
    }
    let polygon_loop: Option<asset::polygon_loop::LoopRequest> = params
        .get("polygon_loop")
        .map(|value| serde_json::from_value(value.clone()))
        .transpose()
        .map_err(|e| e.to_string())?;
    if let Some(request) = &polygon_loop {
        if request.direction > 1 {
            return Err("Polygon-loop direction must be 0 or 1".into());
        }
        if let Some(triangle) = request.triangle {
            if params.get("screen").is_some() {
                return Err("Use a seed triangle or a captured screen point, not both".into());
            }
            let mut workspace = control
                .scratch
                .reserve(asset::polygon_loop::storage_bytes(&project.mesh, triangle)?)?;
            let faces = asset::polygon_loop::select_loop(
                &project.mesh,
                triangle,
                request.direction,
                cancel,
            )?;
            workspace.resize(faces.capacity().saturating_mul(4))?;
            return store_triangles(params, faces, control);
        }
        if params.get("screen").is_none() {
            return Err("Supply polygon_loop.triangle or a captured one-pixel screen seed".into());
        }
    }
    let request: ScreenSelection =
        serde_json::from_value(params["screen"].clone()).map_err(|error| error.to_string())?;
    request.validate(&project.mesh)?;
    if polygon_loop.is_some() {
        let asset::selection::ScreenRegion::Rectangle { bounds } = request.region else {
            return Err("Polygon-loop screen seeds require a one-pixel rectangle".into());
        };
        if !request.visible_only || bounds[2] - bounds[0] > 1. || bounds[3] - bounds[1] > 1. {
            return Err(
                "Polygon-loop screen seeds require one visible pixel; pick inside a polygon".into(),
            );
        }
    }
    let mut workspace = control
        .scratch
        .reserve(request.storage_bytes(&project.mesh)?)?;
    let mut opacity = BTreeMap::new();
    let mut opacity_permits = Vec::new();
    if request.respect_opacity && can_change_opacity(project) {
        let gpu=gpu.ok_or("A hardware GPU is required to resolve material opacity; turn off Respect opacity for geometry-only selection")?;
        let mut evaluator = GpuEvaluator::new(gpu.clone())?;
        for set in &project.texture_sets {
            if cancel() {
                return Err("Screen selection cancelled".into());
            }
            let [w, h] = set.resolution.map(|v| v as usize);
            let count = w
                .checked_mul(h)
                .and_then(|n| n.checked_mul(4))
                .ok_or("Selection opacity size overflow")?;
            opacity_permits.push(
                control.scratch.reserve(
                    count
                        .checked_mul(4)
                        .ok_or("Selection opacity size overflow")?,
                )?,
            );
            let mut data = Vec::new();
            data.try_reserve_exact(count)
                .map_err(|_| "Selection opacity allocation failed")?;
            // Reuse exact authored-resolution sampling; bounded windows avoid a
            // full material readback or an opacity downsample that changes holes.
            let rows = (asset::sampling::MAX_SOURCE_BYTES / (w * 16)).max(1).min(h);
            let _window = control.scratch.reserve(w * rows * 16)?;
            for top in (0..h).step_by(rows) {
                let bottom = (top + rows).min(h);
                let sample = evaluator.evaluate_source_window(
                    project,
                    set.id,
                    set.resolution,
                    [0, top as u32, w as u32, bottom as u32],
                    &[Channel::Opacity],
                    cancel,
                )?;
                data.extend_from_slice(
                    &sample
                        .maps
                        .get(&Channel::Opacity)
                        .ok_or("Missing evaluated opacity")?
                        .data,
                );
            }
            opacity.insert(
                set.material,
                Pixels {
                    width: w,
                    height: h,
                    channels: 4,
                    bits: 32,
                    data,
                },
            );
        }
    }
    let mut result = asset::selection::select_screen(
        &project.mesh,
        &request,
        &|material, uv| {
            Ok(opacity
                .get(&material)
                .map_or(1., |map| asset::picking::sample_opacity(map, uv)))
        },
        cancel,
    )?;
    if result.triangles.is_empty() {
        return Err("No selectable faces inside the region; enlarge it, change visibility/opacity, or zoom closer".into());
    }
    drop(opacity);
    drop(opacity_permits);
    if let Some(request) = polygon_loop {
        if result.triangles.len() != 1 {
            return Err("Pick inside one visible polygon to start its loop".into());
        }
        let triangle = result.triangles[0];
        workspace.resize(asset::polygon_loop::storage_bytes(&project.mesh, triangle)?)?;
        result.triangles =
            asset::polygon_loop::select_loop(&project.mesh, triangle, request.direction, cancel)?;
    }
    workspace.resize(result.triangles.capacity() * std::mem::size_of::<u32>())?;
    store_triangles(params, result.triangles, control)
}
fn store_triangles(
    params: &mut Value,
    faces: Vec<u32>,
    control: &mut WorkControl,
) -> Result<(), String> {
    let json_bytes = faces
        .len()
        .checked_mul(std::mem::size_of::<Value>())
        .and_then(|n| n.checked_add(16 * 1024))
        .ok_or("Selection result storage overflow")?;
    let json_capacity = control.scratch.reserve(json_bytes)?;
    let triangles = serde_json::to_value(faces).map_err(|error| error.to_string())?;
    let fields = params
        .as_object_mut()
        .ok_or("Selection parameters must be an object")?;
    fields.remove("screen");
    fields.remove("polygon_loop");
    fields.insert("triangles".into(), triangles);
    control.retain(json_capacity);
    Ok(())
}
