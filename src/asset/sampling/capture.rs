use super::*;
use crate::asset::{
    PaintMode, Resource, Stroke, evaluator::GpuEvaluator, stabilization::control::WorkControl,
};
use crate::gpu::GpuContext;
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare(
    project: &AssetProject,
    set: u64,
    layer: u64,
    revision: u64,
    stroke: &mut Stroke,
    gpu: &GpuContext,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
) -> Result<BTreeMap<String, Arc<Resource>>, String> {
    if !stroke.mode.samples_material() {
        return Ok(BTreeMap::new());
    }
    if stroke.evaluator_version != 2 {
        return Err("Material sampling modes require evaluator version 2".into());
    }
    if let Some(capture) = stroke.sampling.as_ref().and_then(|s| s.capture.as_ref()) {
        stroke.sampling.as_ref().unwrap().settings.validate()?;
        capture.validate(project)?;
        return Ok(BTreeMap::new());
    }
    let settings = stroke
        .sampling
        .as_ref()
        .map_or_else(SamplingSettings::default, |s| s.settings.clone());
    settings.validate()?;
    if stroke.mode == PaintMode::CloneBelow
        && stroke
            .clone_offset
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 4.)
    {
        return Err("Clone-below offset must be within ±4 UV tiles".into());
    }
    let target = project.layer(set, layer)?;
    if !matches!(target.operation, MaterialOperation::Paint { .. }) {
        return Err("Select a Paint layer before sampling material".into());
    }
    let mut geometry_stroke = stroke.clone();
    geometry_stroke.sampling = None;
    geometry_stroke.mode = PaintMode::Paint;
    geometry_stroke.evaluator_version = 2;
    project.validate_strokes(std::slice::from_ref(&geometry_stroke))?;
    let knots = if stroke.mode == PaintMode::Smudge {
        let input_count = match &stroke.path {
            crate::asset::StrokePath::Uv { points } => points.len(),
            crate::asset::StrokePath::UvPolygon { points } => points.len(),
            crate::asset::StrokePath::UvStabilized(path) => path.dabs.len(),
            crate::asset::StrokePath::SurfaceStabilized(path) => path.dabs.len(),
            path => path.surface_points().map_or(0, |p| p.len()),
        };
        let geometry_bytes = if stroke.path.surface_points().is_some()
            || matches!(stroke.path, crate::asset::StrokePath::SurfaceStabilized(_))
        {
            project.mesh.triangles.len().saturating_mul(320)
        } else {
            0
        };
        let _temporary = control
            .scratch
            .reserve(geometry_bytes.saturating_add(input_count.saturating_mul(32)))?;
        super::smudge_knots(project, stroke, cancel)?
    } else {
        Vec::new()
    };
    control.charge(knots.capacity().saturating_mul(16))?;
    let rect = geometry::source_rect(project, set, stroke, &settings, cancel)?;
    let empty = rect.is_none();
    let rect = rect.unwrap_or([0, 0, 1, 1]);
    let channels: Vec<_> = stroke.brush.channels.keys().copied().collect();
    let resolution = project.texture_set(set)?.resolution;
    let bytes = (rect[2] - rect[0]) as usize * (rect[3] - rect[1]) as usize * 16 * channels.len()
        + channels.len() * HEADER;
    if bytes > MAX_SOURCE_BYTES {
        return Err(
            "Captured source exceeds 32 MiB; shorten the gesture or select fewer channels".into(),
        );
    }
    // Pixel maps and their immutable encoded resources overlap during capture.
    control.charge(bytes.checked_mul(2).ok_or("Sampling allocation overflow")?)?;
    let prefix = prefix_project(
        project,
        set,
        layer,
        stroke.mode != PaintMode::CloneBelow,
        cancel,
    )?;
    // Prefix metadata is admitted by the session before entering this worker helper.
    let maps = if empty {
        None
    } else {
        Some(
            GpuEvaluator::new(gpu.clone())?
                .evaluate_source_window(&prefix, set, resolution, rect, &channels, cancel)?,
        )
    };
    let mut images = BTreeMap::new();
    let mut resources = BTreeMap::new();
    for channel in channels {
        if cancel() {
            return Err("Material source capture cancelled".into());
        }
        let blank = Pixels {
            width: 1,
            height: 1,
            channels: 4,
            bits: 32,
            data: vec![0.; 4],
        };
        let pixels = maps.as_ref().map_or(&blank, |m| m.maps[&channel].as_ref());
        let bytes = encode_map(pixels, channel, cancel)?;
        let key = format!("{:x}", Sha256::digest(&bytes));
        if let Some(existing) = project.resources.get(&key) {
            if existing.bytes.as_slice() != bytes.as_slice() {
                return Err(
                    "Captured image identity conflicts with existing resource bytes".into(),
                );
            }
        } else {
            resources.insert(
                key.clone(),
                Arc::new(Resource {
                    name: format!("Captured {} source", channel.key()),
                    sha256: key.clone(),
                    provenance: Some(format!(
                        "Material below Paint layer {layer}, revision {revision}"
                    )),
                    bytes: Arc::new(bytes),
                }),
            );
        }
        images.insert(channel, key);
    }
    stroke.evaluator_version = 2;
    stroke.sampling = Some(StrokeSampling {
        settings,
        knots,
        capture: Some(SourceCapture {
            mesh_hash: project.mesh.sha256.clone(),
            texture_set_id: set,
            layer_id: layer,
            source_revision: revision,
            resolution,
            rect,
            images,
        }),
    });
    Ok(resources)
}
