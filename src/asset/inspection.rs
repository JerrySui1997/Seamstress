//! Revision-bound mesh captures and compact material diagnostics.
use super::{
    AssetProject, Channel,
    render::{MeshRenderer, ViewMode, ViewSettings},
    runtime::MaterialMaps,
};
use crate::{
    gpu::{GpuContext, wgpu},
    jobs::JobControl,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CaptureView {
    pub name: String,
    pub settings: ViewSettings,
}

#[allow(clippy::too_many_arguments)]
pub fn capture_bundle(
    project: Arc<AssetProject>,
    maps: Arc<MaterialMaps>,
    gpu: GpuContext,
    revision: u64,
    destination: &Path,
    size: [u32; 2],
    views: &[CaptureView],
    control: &JobControl,
) -> Result<(), String> {
    validate_views(size, views)?;
    capture_material_bundle(
        project,
        MaterialObservation::Cpu(maps),
        gpu,
        revision,
        destination,
        size,
        views,
        control,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn capture_material_bundle(
    project: Arc<AssetProject>,
    material: MaterialObservation,
    gpu: GpuContext,
    revision: u64,
    destination: &Path,
    size: [u32; 2],
    views: &[CaptureView],
    control: &JobControl,
) -> Result<(), String> {
    validate_views(size, views)?;
    let mut renderer = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8UnormSrgb)?;
    match &material {
        MaterialObservation::Cpu(maps) => renderer.set_scene(project.clone(), maps.clone())?,
        MaterialObservation::Resident(snapshot, _) => {
            renderer.set_resident_scene(project.clone(), snapshot.clone())?
        }
    }
    let diagnostics = material.diagnostics_checked(&project, &|| control.check())?;
    super::archive::publish_directory(destination, |directory| {
        let mut files = Vec::new();
        for view in views {
            for mode in [
                view.settings.mode.clone(),
                ViewMode::Unlit,
                ViewMode::PartId,
                ViewMode::Depth,
                ViewMode::Normal,
                ViewMode::Uv,
                ViewMode::Channel(Channel::Roughness),
            ] {
                control.check()?;
                let mut settings = view.settings.clone();
                settings.mode = mode;
                let pass = pass_name(&settings.mode);
                let name = format!("{}-{pass}.png", view.name);
                if directory.join(&name).exists() {
                    continue;
                }
                let image = renderer.capture(size, &settings)?;
                let rgba = image::RgbaImage::from_raw(size[0], size[1], image.rgba)
                    .ok_or("Invalid GPU capture storage")?;
                let mut encoded = std::io::Cursor::new(Vec::new());
                image::DynamicImage::ImageRgba8(rgba)
                    .write_to(&mut encoded, image::ImageFormat::Png)
                    .map_err(|e| e.to_string())?;
                super::archive::write_atomic_new(&directory.join(&name), &encoded.into_inner())?;
                files.push(json!({"path":name,"view":view.name,"settings":settings,"size":size,"revision":revision,"mesh_hash":project.mesh.sha256}));
            }
        }
        let mut manifest = json!({"format":"texture-workshop-observation","version":1,"revision":revision,"mesh_hash":project.mesh.sha256,"images":files,"encodings":super::render::inspection_encoding(),"diagnostics":diagnostics});
        if views.iter().any(|view| view.settings.mode == ViewMode::Polygroups) {
            use super::polygroups::{OVERLAP, UNASSIGNED, color};
            let groups: Vec<_> = project.selections.iter().map(|selection| {
                json!({"selection_id":selection.id,"name":selection.name,"rgb":color(selection.id)})
            }).collect();
            manifest["polygroups"] = json!({"groups":groups,"unassigned":UNASSIGNED,"overlap":OVERLAP});
        }
        super::archive::write_atomic_new(
            &directory.join("observation.json"),
            &serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
        )?;
        control.check()
    })
}

pub fn validate_views(size: [u32; 2], views: &[CaptureView]) -> Result<(), String> {
    if size.contains(&0)
        || size.iter().any(|v| *v > 4096)
        || u64::from(size[0]) * u64::from(size[1]) > 16_000_000
    {
        return Err("Capture size exceeds 4096 axis / 16 million pixel limit".into());
    }
    if views.is_empty() || views.len() > 16 {
        return Err("Observation bundles need 1–16 named views".into());
    }
    let mut names = std::collections::HashSet::new();
    for view in views {
        if view.name.is_empty()
            || view.name.len() > 64
            || !view
                .name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            || !names.insert(&view.name)
        {
            return Err(
                "View names must be unique short letters, digits, dashes or underscores".into(),
            );
        }
        view.settings.validate()?;
    }
    Ok(())
}

fn pass_name(mode: &ViewMode) -> String {
    match mode {
        ViewMode::Lit => "lit",
        ViewMode::Unlit => "unlit",
        ViewMode::PartId => "part_id",
        ViewMode::Depth => "depth",
        ViewMode::Normal => "normal",
        ViewMode::Uv => "uv",
        ViewMode::Polygroups => "polygroups",
        ViewMode::Channel(channel) => return format!("channel_{}", channel.key()),
    }
    .into()
}

pub fn sample(maps: &MaterialMaps, set_id: u64, uv: [f32; 2]) -> Result<Value, String> {
    if uv
        .iter()
        .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
    {
        return Err("Sample UV must be in the 0–1 tile".into());
    }
    let set = maps
        .get(&set_id)
        .ok_or("Texture set has no evaluated maps")?;
    let x =
        ((uv[0] * set.resolution[0] as f32).floor() as usize).min(set.resolution[0] as usize - 1);
    let y = (((1. - uv[1]) * set.resolution[1] as f32).floor() as usize)
        .min(set.resolution[1] as usize - 1);
    let values: serde_json::Map<String, Value> = set
        .maps
        .iter()
        .map(|(channel, map)| (channel.key().into(), json!(map.pixel(x, y))))
        .collect();
    Ok(
        json!({"texture_set_id":set_id,"uv":uv,"texel":[x,y],"evaluated_resolution":set.resolution,"channels":values,"normal_encoding":"+Y encoded 0..1","height_units":"metres"}),
    )
}

pub fn diagnostics(project: &AssetProject, maps: Option<&MaterialMaps>) -> Value {
    let mut sets = Vec::new();
    for set in &project.texture_sets {
        const GRID: usize = 128;
        let mut coverage = vec![0u16; GRID * GRID];
        let mut zero_uv_area = 0usize;
        for triangle in project
            .mesh
            .triangles
            .iter()
            .filter(|t| t.material == set.material)
        {
            let [a, b, c] = triangle
                .vertices
                .map(|index| glam::Vec2::from(project.mesh.vertices[index as usize].uv));
            let determinant = (b - a).perp_dot(c - a);
            if determinant.abs() < 1e-12 {
                zero_uv_area += 1;
                continue;
            }
            let low = a.min(b).min(c).clamp(glam::Vec2::ZERO, glam::Vec2::ONE) * GRID as f32;
            let high = a.max(b).max(c).clamp(glam::Vec2::ZERO, glam::Vec2::ONE) * GRID as f32;
            for y in low.y.floor() as usize..(high.y.ceil() as usize).min(GRID) {
                for x in low.x.floor() as usize..(high.x.ceil() as usize).min(GRID) {
                    let p = glam::Vec2::new(
                        (x as f32 + 0.5) / GRID as f32,
                        (y as f32 + 0.5) / GRID as f32,
                    );
                    let u = (p - a).perp_dot(c - a) / determinant;
                    let v = (b - a).perp_dot(p - a) / determinant;
                    // Exclude shared triangle edges from the overlap estimate.
                    if u > 1e-6 && v > 1e-6 && u + v < 1. - 1e-6 {
                        coverage[y * GRID + x] = coverage[y * GRID + x].saturating_add(1);
                    }
                }
            }
        }
        let filled = coverage.iter().filter(|&&c| c > 0).count();
        let overlap = coverage.iter().filter(|&&c| c > 1).count();
        let ranges = maps.and_then(|maps| maps.get(&set.id)).map(|evaluated| {
            evaluated
                .maps
                .iter()
                .map(|(channel, map)| {
                    let mut low = [f32::INFINITY; 4];
                    let mut high = [f32::NEG_INFINITY; 4];
                    for pixel in map.data.as_chunks::<4>().0 {
                        for c in 0..4 {
                            low[c] = low[c].min(pixel[c]);
                            high[c] = high[c].max(pixel[c]);
                        }
                    }
                    (
                        channel.key().to_string(),
                        json!({"minimum":low,"maximum":high}),
                    )
                })
                .collect::<serde_json::Map<_, _>>()
        });
        sets.push(json!({"texture_set_id":set.id,"sample_grid":[GRID,GRID],"sampled_coverage_fraction":filled as f64/(GRID*GRID) as f64,"sampled_overlap_fraction":overlap as f64/(GRID*GRID) as f64,"degenerate_uv_triangles":zero_uv_area,"channel_ranges":ranges}));
    }
    json!({"texture_sets":sets,"overlap_sampling":"128-square interior sample grid; narrow overlaps may fall between samples","shared_texel_behavior":"Overlapping triangles of one material share texture values. Surface lookup uses the first triangle in mesh order.","embedded_resources":project.resources.len()})
}

/// Immutable material input retained until observation reads complete.
#[derive(Clone)]
pub enum MaterialObservation {
    Cpu(Arc<MaterialMaps>),
    Resident(
        Arc<super::evaluator::resident::ResidentMaterial>,
        super::evaluator::resident::ResidentReadback,
    ),
}
impl MaterialObservation {
    pub fn sample(&self, set_id: u64, uv: [f32; 2]) -> Result<Value, String> {
        let (snapshot, reader) = match self {
            Self::Cpu(maps) => return sample(maps, set_id, uv),
            Self::Resident(snapshot, reader) => (snapshot, reader),
        };
        if uv
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        {
            return Err("Sample UV must be in the 0–1 tile".into());
        }
        let set = snapshot
            .sets
            .get(&set_id)
            .ok_or("Texture set has no evaluated maps")?;
        let [width, height] = set.resolution;
        let x = ((uv[0] * width as f32).floor() as u32).min(width - 1);
        let y = (((1. - uv[1]) * height as f32).floor() as u32).min(height - 1);
        let channels: Vec<_> = set.channels.keys().copied().collect();
        let read = reader
            .request(snapshot.clone(), set_id, &channels, [x, y, x + 1, y + 1])?
            .wait(std::time::Duration::from_secs(60))?;
        let values: serde_json::Map<String, Value> = read
            .maps
            .iter()
            .map(|(channel, pixels)| (channel.key().into(), json!(pixels.pixel(0, 0))))
            .collect();
        Ok(
            json!({"texture_set_id":set_id,"uv":uv,"texel":[x,y],"evaluated_resolution":set.resolution,"channels":values,"normal_encoding":"+Y encoded 0..1","height_units":"metres"}),
        )
    }
    pub fn diagnostics(&self, project: &AssetProject) -> Result<Value, String> {
        self.diagnostics_checked(project, &|| Ok(()))
    }
    fn diagnostics_checked(
        &self,
        project: &AssetProject,
        check: &dyn Fn() -> Result<(), String>,
    ) -> Result<Value, String> {
        check()?;
        let (snapshot, reader) = match self {
            Self::Cpu(maps) => return Ok(diagnostics(project, Some(maps))),
            Self::Resident(snapshot, reader) => (snapshot, reader),
        };
        let mut value = diagnostics(project, None);
        for set_value in value["texture_sets"]
            .as_array_mut()
            .ok_or("Missing diagnostics sets")?
        {
            let set_id = set_value["texture_set_id"]
                .as_u64()
                .ok_or("Missing diagnostics set")?;
            let Some(set) = snapshot.sets.get(&set_id) else {
                continue;
            };
            let mut ranges = serde_json::Map::new();
            let pitch = (set.resolution[0] * 16).div_ceil(256) * 256;
            let rows = (8 * 1024 * 1024 / pitch).max(1);
            for channel in set.channels.keys() {
                let mut minimum = [f32::INFINITY; 4];
                let mut maximum = [f32::NEG_INFINITY; 4];
                for top in (0..set.resolution[1]).step_by(rows as usize) {
                    check()?;
                    let bottom = (top + rows).min(set.resolution[1]);
                    let read = reader
                        .request(
                            snapshot.clone(),
                            set_id,
                            &[*channel],
                            [0, top, set.resolution[0], bottom],
                        )?
                        .wait(std::time::Duration::from_secs(60))?;
                    for pixel in read.maps[channel].data.as_chunks::<4>().0 {
                        for c in 0..4 {
                            minimum[c] = minimum[c].min(pixel[c]);
                            maximum[c] = maximum[c].max(pixel[c]);
                        }
                    }
                }
                ranges.insert(
                    channel.key().into(),
                    json!({"minimum":minimum,"maximum":maximum}),
                );
            }
            set_value["channel_ranges"] = json!(ranges);
        }
        Ok(value)
    }
    pub(crate) fn pick_snapshot(
        &self,
        project: &AssetProject,
        scene_epoch: u64,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Arc<super::picking::PickSnapshot>, String> {
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        match self {
            Self::Cpu(maps) => {
                super::picking::PickSnapshot::from_scene(project, maps, false, scene_epoch)
            }
            Self::Resident(snapshot, reader) => {
                let mut maps = MaterialMaps::new();
                for (id, set) in &snapshot.sets {
                    if cancel() {
                        return Err("Stroke preparation cancelled".into());
                    }
                    let opacity = super::render::read_resident_channel(
                        reader,
                        snapshot.clone(),
                        *id,
                        Channel::Opacity,
                    )?;
                    maps.insert(
                        *id,
                        Arc::new(super::evaluator::EvaluatedSet {
                            texture_set_id: *id,
                            resolution: set.resolution,
                            maps: [(Channel::Opacity, opacity)].into(),
                        }),
                    );
                }
                super::picking::PickSnapshot::from_scene(project, &maps, false, scene_epoch)
            }
        }
    }
    pub fn pick(
        &self,
        project: &AssetProject,
        pixel: [f32; 2],
        size: [u32; 2],
        settings: &ViewSettings,
    ) -> Result<Option<super::mesh::SurfacePoint>, String> {
        match self {
            Self::Cpu(maps) => super::render::pick_surface(project, maps, pixel, size, settings),
            Self::Resident(snapshot, reader) => {
                let mut maps = MaterialMaps::new();
                for (id, set) in &snapshot.sets {
                    let opacity = super::render::read_resident_channel(
                        reader,
                        snapshot.clone(),
                        *id,
                        Channel::Opacity,
                    )?;
                    maps.insert(
                        *id,
                        Arc::new(super::evaluator::EvaluatedSet {
                            texture_set_id: *id,
                            resolution: set.resolution,
                            maps: [(Channel::Opacity, opacity)].into(),
                        }),
                    );
                }
                super::render::pick_surface(project, &maps, pixel, size, settings)
            }
        }
    }
}
