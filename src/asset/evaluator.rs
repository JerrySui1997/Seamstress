//! Deterministic tile-local GPU material compositor. Authored state stays in AssetProject.
use super::*;
use crate::{
    gpu::{GpuContext, wgpu},
    pixels::Pixels,
};
use bytemuck::{Pod, Zeroable};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, OnceLock},
};
use wgpu::util::DeviceExt;
#[cfg(test)]
mod dynamics_tests;
#[cfg(test)]
mod effect_tests;
pub mod incremental;
pub mod layer_tiles;
mod mesh_generator;
#[cfg(test)]
mod mesh_generator_tests;
#[cfg(test)]
mod object_projection_tests;
#[cfg(test)]
mod pipeline_tests;
mod pipelines;
pub mod resident;
mod sampled;
mod spatial_effects;
mod warm_batches;
use incremental::{Dirty, EvaluationStats};

const NONE: u32 = u32::MAX;
const TILE: u32 = 256;
const MAX_RESOURCE_BYTES: usize = 128 * 1024 * 1024;
const UV_GRID: usize = 32;
const MAX_UV_INDEX_BYTES: usize = 16 * 1024 * 1024;
const MAX_PIXEL_STAMP_WORK: u64 = 65_536;
const MAX_DISPATCH_STAMP_WORK: u64 = 16_777_216;
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Node {
    values: [[f32; 4]; 8],
    // operation (fill/paint/projection/adjustment/group-begin/group-end),
    // blend mode, selected-channel bits, projection repeat.
    kind: [u32; 4],
    // opacity, exposure stops, saturation, projection rotation radians.
    config: [f32; 4],
    projection: [f32; 4],
    images: [[u32; 4]; 2],
    // image resource, selection offset/count (NONE means empty), inverted.
    mask: [u32; 4],
    // layer stroke offset/count, mask stroke offset/count.
    strokes: [u32; 4],
    // Mask descriptor offset/count, then content descriptor offset/count.
    effects: [u32; 4],
}
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct StrokeGpu {
    values: [[f32; 4]; 8],
    // stamp offset/count, paint/erase/clone mode, alpha image.
    range: [u32; 4],
    config: [f32; 4],
    clone_data: [f32; 4],
    channels: [u32; 4],
    // same-component flag, minimum normal dot, relative depth, explicit-reach flag.
    reach: [f32; 4],
    source: [u32; 4],
    // image, sorted face-list offset/count (NONE means empty), invert.
    protection: [u32; 4],
    // sorted excluded part offset/count and excluded face offset/count.
    excluded: [u32; 4],
}
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Stamp {
    // UV or world point, pressure. Surface stamps retain a world normal.
    point: [f32; 4],
    normal: [f32; 4],
    uv: [f32; 4],
    // Independent radius and flow multipliers; remaining components reserved.
    dynamics: [f32; 4],
    plane_u: [f32; 4],
    plane_v: [f32; 4],
    plane_depth: [f32; 4],
}
const _: () = assert!(std::mem::size_of::<Stamp>() == brush_geometry::COMPILED_FRAME_STAMP_BYTES);
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct TriangleGpu {
    positions: [[f32; 4]; 3],
    uvs: [[f32; 4]; 3],
    normals: [[f32; 4]; 3],
}
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Params {
    // output width/height, current channel, number of program nodes.
    size: [u32; 4],
    // tile origin x/y and clipped width/height.
    tile: [u32; 4],
    // surface/height feature flags, material, UV-bin header offset, grid width.
    info: [u32; 4],
}
pub struct EvaluatedSet {
    pub texture_set_id: u64,
    pub resolution: [u32; 2],
    pub maps: BTreeMap<Channel, Arc<Pixels>>,
}
struct EvaluationReuse<'a> {
    previous: Option<&'a EvaluatedSet>,
    previous_resident: Option<&'a resident::ResidentSet>,
    dirty: &'a Dirty,
    stats: &'a mut EvaluationStats,
    preparation: bool,
    trace_revision: Option<u64>,
}
pub struct GpuEvaluator {
    gpu: GpuContext,
    capture_window: Option<CaptureWindow>,
    pipelines: pipelines::Pipelines,
    last_features: Option<pipelines::Features>,
    #[cfg(test)]
    pipeline_override: Option<wgpu::ComputePipeline>,
    #[cfg(test)]
    force_general: bool,
    #[cfg(test)]
    reject_resident_seed_once: bool,
    #[cfg(test)]
    resident_after_write: Option<Box<dyn Fn() + Send>>,
    preparation: Option<PreparedGeometry>,
    decoded: HashMap<String, DecodedImage>,
    resident_budget: Arc<std::sync::atomic::AtomicU64>,
    resident_readbacks: Arc<std::sync::atomic::AtomicU64>,
    resident_resources: resident::ResourceCache,
    resident_display: Option<Arc<resident::DisplayPreparation>>,
    layer_tiles: layer_tiles::LayerTileCache,
    #[cfg(test)]
    reference_replay: bool,
    #[cfg(test)]
    legacy_bindings: bool,
    #[cfg(test)]
    reject_cache_binding_once: bool,
}
impl GpuEvaluator {
    /// The live publisher can use idle time after evaluating a selected empty
    /// Paint layer to compile the first ordinary dab's variant. No pixels are
    /// evaluated here and the currently selected pipeline remains authoritative.
    pub(crate) fn warm_live_brush(&mut self, surface: bool, cancelled: &dyn Fn() -> bool) {
        if let Some(previous) = self.last_features
            && !previous.paint
            && !cancelled()
        {
            let next = pipelines::Features {
                paint: true,
                surface: surface || previous.surface,
                ..previous
            };
            // An optional preparation failure must not discard a completed frame.
            let _ = self.pipelines.get(&self.gpu, next, cancelled);
        }
    }
    /// Worker reset runs between fenced requests; old snapshots keep their own storage.
    pub(crate) fn clear_project_caches(&mut self) {
        self.preparation = None;
        self.decoded.clear();
        self.resident_resources = resident::ResourceCache::default();
        let budget = self.layer_tiles.budget();
        self.layer_tiles = layer_tiles::LayerTileCache::default();
        self.layer_tiles.set_budget(budget);
    }
    pub fn pipeline_stats(&self) -> &pipelines::PipelineStats {
        &self.pipelines.stats
    }
    pub fn layer_cache_stats(&self) -> &layer_tiles::CacheStats {
        &self.layer_tiles.stats
    }
    pub fn set_layer_cache_budget(&mut self, bytes: u64) {
        self.layer_tiles.set_budget(bytes);
    }
    #[cfg(test)]
    pub(crate) fn resident_bytes(&self) -> u64 {
        self.resident_budget
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn new(gpu: GpuContext) -> Result<Self, String> {
        Ok(Self {
            gpu,
            capture_window: None,
            pipelines: Default::default(),
            last_features: None,
            #[cfg(test)]
            pipeline_override: None,
            #[cfg(test)]
            force_general: false,
            #[cfg(test)]
            reject_resident_seed_once: false,
            #[cfg(test)]
            resident_after_write: None,
            preparation: None,
            decoded: HashMap::new(),
            resident_budget: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            resident_readbacks: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            resident_resources: resident::ResourceCache::default(),
            resident_display: None,
            layer_tiles: Default::default(),
            #[cfg(test)]
            reference_replay: false,
            #[cfg(test)]
            legacy_bindings: false,
            #[cfg(test)]
            reject_cache_binding_once: false,
        })
    }
    pub fn evaluate_set(
        &mut self,
        project: &AssetProject,
        texture_set_id: u64,
        resolution: [u32; 2],
        cancel: &dyn Fn() -> bool,
    ) -> Result<EvaluatedSet, String> {
        self.evaluate_dirty(
            project,
            texture_set_id,
            resolution,
            EvaluationReuse {
                previous: None,
                previous_resident: None,
                dirty: &Dirty::full(resolution),
                stats: &mut EvaluationStats::default(),
                preparation: false,
                trace_revision: None,
            },
            cancel,
        )
    }
    /// Evaluate an authored-resolution source window without derived height normals.
    /// This is an explicit authoring capture, separate from preview resolution.
    pub(crate) fn evaluate_source_window(
        &mut self,
        project: &AssetProject,
        set: u64,
        resolution: [u32; 2],
        rect: [u32; 4],
        channels: &[Channel],
        cancel: &dyn Fn() -> bool,
    ) -> Result<EvaluatedSet, String> {
        validate_resolution(resolution)?;
        if rect[0] >= rect[2]
            || rect[1] >= rect[3]
            || rect[2] > resolution[0]
            || rect[3] > resolution[1]
            || channels.is_empty()
            || channels.len() > 8
        {
            return Err("Invalid material capture window".into());
        }
        let bytes = u64::from(rect[2] - rect[0])
            * u64::from(rect[3] - rect[1])
            * 16
            * channels.len() as u64;
        if bytes > sampling::MAX_SOURCE_BYTES as u64 {
            return Err(
                "Source window exceeds 32 MiB; shorten the gesture or select fewer channels".into(),
            );
        }
        let previous = self.capture_window.replace(CaptureWindow {
            rect,
            channels: channels.iter().copied().collect(),
        });
        let result = self.evaluate_set(project, set, resolution, cancel);
        self.capture_window = previous;
        result
    }
    fn evaluate_dirty(
        &mut self,
        project: &AssetProject,
        texture_set_id: u64,
        resolution: [u32; 2],
        reuse: EvaluationReuse<'_>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<EvaluatedSet, String> {
        self.evaluate_target(project, texture_set_id, resolution, reuse, cancel, None)
    }
    fn evaluate_target(
        &mut self,
        project: &AssetProject,
        texture_set_id: u64,
        resolution: [u32; 2],
        reuse: EvaluationReuse<'_>,
        cancel: &dyn Fn() -> bool,
        mut resident: Option<&mut BTreeMap<Channel, Arc<resident::ResidentChannel>>>,
    ) -> Result<EvaluatedSet, String> {
        let EvaluationReuse {
            previous,
            previous_resident,
            dirty,
            stats,
            preparation,
            trace_revision,
        } = reuse;
        let mut stages = super::runtime::PerformanceStages::new(trace_revision);
        let window = self.capture_window.clone();
        let rect = window
            .as_ref()
            .map_or([0, 0, resolution[0], resolution[1]], |w| w.rect);
        let output_size = [rect[2] - rect[0], rect[3] - rect[1]];
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        // Validate even for direct engine clients, without relying on the session adapter.
        project.validate(u64::MAX)?;
        validate_resolution(resolution)?;
        if previous.is_some() && previous_resident.is_some() {
            return Err("Material evaluation cannot mix CPU and resident prior sources".into());
        }
        if previous_resident.is_some_and(|set| {
            set.resolution != resolution
                || Channel::ALL.iter().any(|c| !set.channels.contains_key(c))
        }) {
            return Err("Invalid prior resident material dimensions or channels".into());
        }
        if project
            .mesh
            .triangles
            .len()
            .saturating_mul(std::mem::size_of::<TriangleGpu>())
            > self.gpu.device.limits().max_storage_buffer_binding_size as usize
        {
            return Err("Mesh exceeds GPU geometry buffer capacity".into());
        }
        let set = project.texture_set(texture_set_id)?;
        stages.finish("target_validation");
        if !preparation {
            self.decoded.clear();
        }
        let mut program = match self
            .preparation
            .as_ref()
            .filter(|p| preparation && p.mesh == project.mesh)
        {
            Some(prepared) => Program::from_prepared(project, prepared, &mut self.decoded),
            None => Program::new(project, cancel, &mut self.decoded)?,
        };
        program.resource_limit = crate::gpu::MATERIAL_RESOURCE_BYTES
            .min(u64::from(
                self.gpu.device.limits().max_storage_buffer_binding_size,
            ))
            .min(self.gpu.device.limits().max_buffer_size)
            as usize;
        if self
            .preparation
            .as_ref()
            .is_none_or(|p| p.mesh != project.mesh)
        {
            let bytes = program.triangles.len() * std::mem::size_of::<TriangleGpu>()
                + program.components.len() * 4
                + program.data.len() * 16
                + project.mesh.vertices.len() * std::mem::size_of::<mesh::Vertex>()
                + project.mesh.triangles.len() * std::mem::size_of::<mesh::Triangle>();
            self.preparation = (bytes <= MAX_RESOURCE_BYTES).then(|| PreparedGeometry {
                mesh: project.mesh.clone(),
                triangles: program.triangles.clone(),
                components: program.components.clone(),
                bins: program.data.clone(),
            });
        }
        program.children(set, None, cancel)?;
        program.assign_image_addresses();
        stages.finish("material_program");
        #[cfg(test)]
        if self.reference_replay {
            for stroke in &mut program.strokes {
                if stroke.channels[1] == 2 {
                    stroke.channels[1] = 0;
                }
            }
        }
        let surface_required = program.object_tangents.is_some()
            || program.effect_surface
            || program.nodes.iter().any(|n| n.mask[2] != 0)
            || program.strokes.iter().any(|s| s.protection[2] != 0)
            || program
                .strokes
                .iter()
                .any(|s| s.excluded[1] != 0 || s.excluded[3] != 0)
            || program.stamps.iter().any(|s| s.uv[3] > 0.5)
            || program
                .strokes
                .iter()
                .any(|s| s.clone_data[2] > 0. || s.clone_data[3] > 0.);
        let height_required = window.is_none() && incremental::requires_height(set, cancel)?;
        let flags = u32::from(surface_required)
            | (u32::from(height_required) << 1)
            | (u32::from(program.object_height) << 5);
        // Prefix clones multiply actual stamp visits, not just stroke count.
        // Reject excessive per-pixel work before any GPU resources/submission.
        let tile_extents = program.tile_extents(height_required)?;
        let features =
            pipelines::Features::for_program(&program, surface_required, height_required);
        self.last_features = Some(features);
        #[cfg(test)]
        let features = if self.force_general {
            pipelines::Features {
                procedural: features.procedural,
                sampling: features.sampling,
                paint_base: features.paint_base,
                projector: features.projector,
                effects: features.effects,
                spatial: features.spatial,
                protection: features.protection,
                mixing: features.mixing,
                object_projection: features.object_projection,
                mesh_generators: features.mesh_generators,
                ..pipelines::Features::GENERAL
            }
        } else {
            features
        };
        #[cfg(not(test))]
        let pipeline = self.pipelines.get(&self.gpu, features, cancel)?;
        #[cfg(test)]
        let pipeline = match &self.pipeline_override {
            Some(pipeline) => pipeline.clone(),
            None => self.pipelines.get(&self.gpu, features, cancel)?,
        };
        let spatial_masks = spatial_effects::Filters::new(
            &self.gpu,
            &mut self.pipelines,
            &program,
            resolution,
            cancel,
        )?;
        let filter_scratch = spatial_masks
            .as_ref()
            .map_or(0, |m| m.working_bytes + m.result_bytes);
        let limits = self.gpu.device.limits();
        let batch_limits = resident
            .as_ref()
            .and_then(|_| warm_batches::Limits::new(&limits));
        #[cfg(test)]
        let batch_limits = if self.legacy_bindings {
            None
        } else {
            batch_limits
        };
        let arena_bytes = if spatial_masks.is_none() {
            batch_limits.map_or(0, |limits| limits.bytes())
        } else {
            0
        };
        let scratch_bytes = (program.nodes.len() as u64 * u64::from(TILE * TILE) * 16).max(256);
        let cache_channels = (0..8)
            .filter(|channel| dirty.channel_dirty(*channel))
            .fold(0, |mask, channel| mask | (1 << channel))
            & layer_tiles::CACHE_CHANNELS;
        let cache_enabled = resident.is_some()
            && program
                .nodes
                .iter()
                .any(|node| node.kind[0] == 1 && node.kind[2] & cache_channels != 0
                    && (node.strokes[1] != 0 || node.kind[3] >> 1 == 0))
            && scratch_bytes <= u64::from(limits.max_storage_buffer_binding_size)
            && scratch_bytes <= limits.max_buffer_size
            && self
                .layer_tiles
                .begin(scratch_bytes + filter_scratch + arena_bytes + 48);
        let batch_enabled = spatial_masks.is_none()
            && batch_limits.is_some()
            && (cache_enabled || self.layer_tiles.begin(256 + arena_bytes + 48));
        let raw_cache_bytes = if cache_enabled { scratch_bytes } else { 256 };
        let cache_bytes = raw_cache_bytes + spatial_masks.as_ref().map_or(0, |m| m.result_bytes);
        if spatial_masks.is_some()
            && (cache_bytes > u64::from(limits.max_storage_buffer_binding_size)
                || !self
                    .layer_tiles
                    .begin_required(raw_cache_bytes + filter_scratch + 48))
        {
            return Err("Mask filters and paint cache exceed the GPU material budget".into());
        }
        let layer_keys = if cache_enabled {
            layer_tiles::identities(
                project,
                set,
                resolution,
                &program.layer_ids,
                cache_channels,
                cancel,
            )?
        } else {
            vec![None; program.nodes.len()]
        };
        for (node, key) in program.nodes.iter_mut().zip(&layer_keys) {
            if node.kind[0] == 1 && key.is_some() {
                node.kind[3] |= 1;
            }
        }
        stages.finish("pipeline_and_tile_keys");
        let data_key = resident
            .is_some()
            .then(|| program.data_key(cancel))
            .transpose()?;
        let data_bytes = program.packed_data_bytes();
        if data_bytes > limits.max_storage_buffer_binding_size as usize
            || data_bytes as u64 > limits.max_buffer_size
        {
            return Err("Material data exceeds GPU buffer limit".into());
        }
        let data = if let Some(key) = data_key {
            self.resident_resources.get_or_upload(
                "Immutable image resources",
                key,
                data_bytes,
                || program.create_data_buffer(&self.gpu, cancel),
            )?
        } else {
            program.create_data_buffer(&self.gpu, cancel)?
        };
        let allocation_scope = self
            .gpu
            .error_scope_cancellable("Material resources", cancel)?;
        let mut storage = |bytes: &[u8], label| -> Result<wgpu::Buffer, String> {
            if bytes.len() > limits.max_storage_buffer_binding_size as usize
                || bytes.len() as u64 > limits.max_buffer_size
            {
                return Err(format!("{label} exceeds GPU buffer limit"));
            }
            if resident.is_some() {
                return self.resident_resources.upload(&self.gpu, bytes, label);
            }
            Ok(self
                .gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: if bytes.is_empty() { &[0; 256] } else { bytes },
                    usage: wgpu::BufferUsages::STORAGE,
                }))
        };
        let composition_nodes = spatial_masks
            .as_ref()
            .map(|m| m.composition_nodes(&program.nodes, raw_cache_bytes));
        let nodes = storage(
            bytemuck::cast_slice(composition_nodes.as_deref().unwrap_or(&program.nodes)),
            "Material program",
        )?;
        let strokes = storage(bytemuck::cast_slice(&program.strokes), "Recorded strokes")?;
        let stamps = storage(bytemuck::cast_slice(&program.stamps), "Brush stamps")?;
        let triangles = storage(bytemuck::cast_slice(&program.triangles), "UV geometry")?;
        let uv_bins = storage(
            bytemuck::cast_slice(&program.uv_bins),
            "UV brush spatial index",
        )?;
        let cache_usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        #[cfg(test)]
        let cache_usage = if cache_enabled && std::mem::take(&mut self.reject_cache_binding_once) {
            wgpu::BufferUsages::COPY_DST
        } else {
            cache_usage
        };
        let cached_sources = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Layer tile composition scratch"),
            size: cache_bytes,
            usage: cache_usage,
            mapped_at_creation: false,
        });
        let output = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Material tile"),
            size: u64::from(TILE * TILE) * 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = resident.is_none().then(|| {
            self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Material tile readback"),
                size: u64::from(TILE * TILE) * 16,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let uniform = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Material tile parameters"),
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let arena = batch_enabled.then(|| {
            self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Bounded warm tile params"),
                size: arena_bytes,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let buffers = [
            &uniform,
            &nodes,
            &strokes,
            &stamps,
            &data,
            &triangles,
            &output,
            &uv_bins,
            &cached_sources,
        ];
        let binding_count = buffers.len();
        #[cfg(test)]
        let binding_count = if self.legacy_bindings {
            8
        } else {
            binding_count
        };
        let entries = buffers
            .iter()
            .take(binding_count)
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: b.as_entire_binding(),
            })
            .collect::<Vec<_>>();
        let bind = self
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Material tile resources"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
        allocation_scope.finish()?;
        stages.finish("material_buffers");
        let mut maps = BTreeMap::new();
        for (channel_index, channel) in Channel::ALL.into_iter().enumerate() {
            if window
                .as_ref()
                .is_some_and(|w| !w.channels.contains(&channel))
            {
                continue;
            }
            if !dirty.channel_dirty(channel_index) {
                if let Some(output) = resident.as_mut() {
                    let prior = previous_resident
                        .ok_or("Clean resident channel requires prior material")?;
                    output.insert(channel, prior.channels[&channel].clone());
                } else {
                    let prior = previous.ok_or("Clean CPU channel requires prior maps")?;
                    maps.insert(channel, prior.maps[&channel].clone());
                }
                stats.reused_channels += 1;
                continue;
            }
            let resident_channel = if resident.is_some() {
                Some(resident::ResidentChannel::new(&self.gpu, resolution)?)
            } else {
                None
            };
            if let (Some(target), Some(prior)) = (&resident_channel, previous_resident)
                && !dirty.channel_full(channel_index)
            {
                if cancel() {
                    return Err("Asset evaluation cancelled".into());
                }
                let scope = self
                    .gpu
                    .error_scope_cancellable("Resident seed submission", cancel)?;
                let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
                let size = target.texture.size();
                #[cfg(test)]
                let size = {
                    let mut size = size;
                    if std::mem::take(&mut self.reject_resident_seed_once) {
                        size.width += 1;
                    }
                    size
                };
                encoder.copy_texture_to_texture(
                    prior.channels[&channel].texture.as_image_copy(),
                    target.texture.as_image_copy(),
                    size,
                );
                let submission = self.gpu.queue.submit([encoder.finish()]);
                stats.tile_submissions += 1;
                let status = scope.finish();
                // Rejected command buffers do not establish a successful index.
                // Still fence any successful work before dropping staged storage.
                self.gpu
                    .device
                    .poll(wgpu::PollType::Wait {
                        submission_index: status.is_ok().then_some(submission),
                        timeout: None,
                    })
                    .map_err(|e| e.to_string())?;
                status?;
                if cancel() {
                    return Err("Asset evaluation cancelled".into());
                }
            }
            let mut pixels = previous
                .map(|p| p.maps[&channel].data.clone())
                .unwrap_or_else(|| {
                    if resident.is_some() {
                        Vec::new()
                    } else {
                        vec![0.; output_size[0] as usize * output_size[1] as usize * 4]
                    }
                });
            let tile_extent = tile_extents[channel_index];
            let mut tiles = (0..resolution[1])
                .step_by(tile_extent as usize)
                .flat_map(|y| {
                    (0..resolution[0])
                        .step_by(tile_extent as usize)
                        .map(move |x| {
                            [
                                x,
                                y,
                                tile_extent.min(resolution[0] - x),
                                tile_extent.min(resolution[1] - y),
                            ]
                        })
                })
                .filter_map(|r| {
                    let left = r[0].max(rect[0]);
                    let top = r[1].max(rect[1]);
                    let right = (r[0] + r[2]).min(rect[2]);
                    let bottom = (r[1] + r[3]).min(rect[3]);
                    (left < right && top < bottom).then(|| [left, top, right - left, bottom - top])
                })
                .filter(|r| dirty.intersects(channel_index, r[0], r[1], r[2], r[3]))
                .peekable();
            let warm_work = program.warm_work(channel_index, surface_required);
            while tiles.peek().is_some() {
                if batch_enabled && channel_index != 3 && channel_index != 4 {
                    let mut batch = warm_batches::Batch::new(
                        self.layer_tiles.warm_lease(),
                        batch_limits.unwrap(),
                    );
                    while let Some(&rect) = tiles.peek() {
                        let mut keys = Vec::new();
                        let mut eligible = true;
                        for (index, node) in program.nodes.iter().enumerate() {
                            if node.kind[0] == 1 && node.kind[2] & (1 << channel_index) != 0 {
                                if let Some(identity) = layer_keys[index] {
                                    keys.push((
                                        index,
                                        layer_tiles::Key(identity, channel_index as u32, rect),
                                    ));
                                } else if node.strokes[1] != 0 {
                                    eligible = false;
                                }
                            }
                        }
                        if !eligible {
                            break;
                        }
                        let params = Params {
                            size: [
                                resolution[0],
                                resolution[1],
                                channel_index as u32,
                                program.nodes.len() as u32,
                            ],
                            tile: rect,
                            info: [flags, set.material, 0, 32],
                        };
                        let work =
                            warm_work.saturating_mul(u64::from(rect[2]) * u64::from(rect[3]));
                        match batch.push(params, &keys, work, cancel)? {
                            warm_batches::Push::Queued => {
                                tiles.next();
                            }
                            warm_batches::Push::Flush | warm_batches::Push::Cold => break,
                        }
                    }
                    if !batch.is_empty() {
                        let resources = warm_batches::Resources {
                            pipeline: &pipeline,
                            buffers: [
                                &nodes,
                                &strokes,
                                &stamps,
                                &data,
                                &triangles,
                                &output,
                                &uv_bins,
                                &cached_sources,
                            ],
                            target: &resident_channel.as_ref().unwrap().texture,
                        };
                        batch.flush(
                            &self.gpu,
                            &resources,
                            arena.as_ref().unwrap(),
                            stats,
                            cancel,
                        )?;
                        #[cfg(test)]
                        if let Some(hook) = &self.resident_after_write {
                            hook();
                        }
                        continue;
                    }
                }
                let [x, y, w, h] = tiles.next().unwrap();
                if cancel() {
                    return Err("Asset evaluation cancelled".into());
                }
                let params = Params {
                    size: [
                        resolution[0],
                        resolution[1],
                        channel_index as u32,
                        program.nodes.len() as u32,
                    ],
                    tile: [x, y, w, h],
                    info: [flags, set.material, 0, 32],
                };
                if let Some(masks) = &spatial_masks {
                    masks.prepare(
                        &self.gpu,
                        &pipeline,
                        buffers,
                        params,
                        raw_cache_bytes,
                        *tile_extents.iter().min().unwrap_or(&TILE),
                        cancel,
                        stats,
                    )?;
                }
                if cache_enabled && channel_index != 3 && channel_index != 4 {
                    let bytes = u64::from(w * h) * 16;
                    let mut hits = Vec::new();
                    let mut misses = Vec::new();
                    for (index, identity) in layer_keys.iter().enumerate() {
                        let Some(identity) = identity else {
                            continue;
                        };
                        if program.nodes[index].kind[0] != 1
                            || program.nodes[index].kind[2] & (1 << channel_index) == 0
                        {
                            continue;
                        }
                        let key = layer_tiles::Key(*identity, channel_index as u32, [x, y, w, h]);
                        if cancel() {
                            return Err("Asset evaluation cancelled".into());
                        }
                        match self.layer_tiles.get(&key) {
                            Some(buffer) => hits.push((index, buffer)),
                            None => misses.push((index, key)),
                        }
                    }
                    if !hits.is_empty() {
                        let scope = self
                            .gpu
                            .error_scope_cancellable("Cached paint source copies", cancel)?;
                        let mut encoder =
                            self.gpu.device.create_command_encoder(&Default::default());
                        for (index, buffer) in &hits {
                            encoder.copy_buffer_to_buffer(
                                buffer,
                                0,
                                &cached_sources,
                                *index as u64 * bytes,
                                bytes,
                            );
                        }
                        let submission = self.gpu.queue.submit([encoder.finish()]);
                        stats.tile_submissions += 1;
                        let status = scope.finish();
                        self.gpu
                            .device
                            .poll(wgpu::PollType::Wait {
                                submission_index: Some(submission),
                                timeout: None,
                            })
                            .map_err(|e| e.to_string())?;
                        status?;
                    }
                    // No admission can retire a buffer until its queued copy is fenced.
                    drop(hits);
                    for (index, key) in misses {
                        if cancel() {
                            return Err("Asset evaluation cancelled".into());
                        }
                        let retain = self.layer_tiles.admit(bytes);
                        let scope = self
                            .gpu
                            .error_scope_cancellable("Paint layer tile", cancel)?;
                        let target = if retain {
                            Some(self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
                                label: Some("Cached paint source"),
                                size: bytes,
                                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                                mapped_at_creation: false,
                            }))
                        } else {
                            None
                        };
                        let mut encoder =
                            self.gpu.device.create_command_encoder(&Default::default());
                        {
                            let mut raw = params;
                            raw.info[0] |= 4 | ((index as u32) << 8);
                            self.gpu
                                .queue
                                .write_buffer(&uniform, 0, bytemuck::bytes_of(&raw));
                            {
                                let mut pass = encoder.begin_compute_pass(&Default::default());
                                pass.set_pipeline(&pipeline);
                                pass.set_bind_group(0, &bind, &[]);
                                pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
                            }
                            if let Some(target) = &target {
                                encoder.copy_buffer_to_buffer(&output, 0, target, 0, bytes);
                            }
                        }
                        encoder.copy_buffer_to_buffer(
                            &output,
                            0,
                            &cached_sources,
                            index as u64 * bytes,
                            bytes,
                        );
                        let submission = self.gpu.queue.submit([encoder.finish()]);
                        stats.tile_submissions += 1;
                        let status = scope.finish();
                        self.gpu
                            .device
                            .poll(wgpu::PollType::Wait {
                                submission_index: Some(submission),
                                timeout: None,
                            })
                            .map_err(|e| e.to_string())?;
                        status?;
                        if let Some(target) = target {
                            self.layer_tiles.insert(key, target, bytes);
                        }
                    }
                }
                let scope = self
                    .gpu
                    .error_scope_cancellable("Material tile encoding", cancel)?;
                let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
                {
                    let mut pass = encoder.begin_compute_pass(&Default::default());
                    pass.set_pipeline(&pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
                }
                let bytes = u64::from(w * h) * 16;
                if let Some(target) = &resident_channel {
                    // Aligned tiles use one transfer. Clipped widths use rows
                    // so the reference shader's packed output needs no padding.
                    warm_batches::copy_output(
                        &mut encoder,
                        &output,
                        &target.texture,
                        &params,
                        cancel,
                    )?;
                } else {
                    encoder.copy_buffer_to_buffer(&output, 0, readback.as_ref().unwrap(), 0, bytes);
                }
                let commands = encoder.finish();
                scope.finish()?;
                // Release encoding ownership before the pre-upload checkpoint.
                // Once uniforms are queued, submit without an early-return window.
                if cancel() {
                    return Err("Asset evaluation cancelled".into());
                }
                let scope = self
                    .gpu
                    .error_scope_cancellable("Material tile submission", cancel)?;
                self.gpu
                    .queue
                    .write_buffer(&uniform, 0, bytemuck::bytes_of(&params));
                let submission = self.gpu.queue.submit([commands]);
                stats.tile_submissions += 1;
                let submission_status = scope.finish();
                if resident_channel.is_some() {
                    self.gpu
                        .device
                        .poll(wgpu::PollType::Wait {
                            submission_index: Some(submission),
                            timeout: None,
                        })
                        .map_err(|e| format!("Resident material GPU wait: {e}"))?;
                    submission_status?;
                    #[cfg(test)]
                    if let Some(hook) = &self.resident_after_write {
                        hook();
                    }
                    continue;
                }
                submission_status?;
                let readback = readback.as_ref().unwrap();
                let (send, recv) = std::sync::mpsc::sync_channel(1);
                readback
                    .slice(..bytes)
                    .map_async(wgpu::MapMode::Read, move |r| {
                        let _ = send.send(r);
                    });
                self.gpu
                    .device
                    .poll(wgpu::PollType::Wait {
                        submission_index: Some(submission),
                        timeout: Some(std::time::Duration::from_secs(30)),
                    })
                    .map_err(|e| format!("Material GPU wait: {e}"))?;
                recv.recv_timeout(std::time::Duration::from_secs(1))
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                {
                    let mapped = readback.slice(..bytes).get_mapped_range();
                    let floats: &[f32] = bytemuck::cast_slice(&mapped);
                    // Row copies only: all pixel arithmetic and encodings run in the shader.
                    for row in 0..h as usize {
                        let target = (((y - rect[1]) as usize + row) * output_size[0] as usize
                            + (x - rect[0]) as usize)
                            * 4;
                        pixels[target..target + w as usize * 4].copy_from_slice(
                            &floats[row * w as usize * 4..(row + 1) * w as usize * 4],
                        );
                    }
                }
                readback.unmap();
            }
            if let Some(channel_texture) = resident_channel {
                resident
                    .as_mut()
                    .unwrap()
                    .insert(channel, Arc::new(channel_texture));
                continue;
            }
            if pixels.iter().any(|v| !v.is_finite()) {
                return Err(format!("GPU produced non-finite {} samples", channel.key()));
            }
            // Asset maps permit 1px axes (unlike legacy source-image authoring).
            // Storage size was checked above; this loop is validation, not processing.
            maps.insert(
                channel,
                Arc::new(Pixels {
                    width: output_size[0] as usize,
                    height: output_size[1] as usize,
                    channels: 4,
                    bits: 8,
                    data: pixels,
                }),
            );
        }
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        stages.finish("material_composition");
        Ok(EvaluatedSet {
            texture_set_id,
            resolution: output_size,
            maps,
        })
    }
}
#[derive(Clone)]
struct CaptureWindow {
    rect: [u32; 4],
    channels: std::collections::BTreeSet<Channel>,
}
struct PreparedGeometry {
    mesh: Arc<mesh::MeshAsset>,
    triangles: Arc<Vec<TriangleGpu>>,
    components: Arc<Vec<u32>>,
    bins: Vec<[f32; 4]>,
}
struct DecodedImage {
    resource: Arc<Resource>,
    size: [u32; 2],
    pixels: Arc<ImagePixels>,
}
struct ImagePixels {
    values: Vec<[f32; 4]>,
    digest: OnceLock<[u8; 32]>,
}
impl ImagePixels {
    fn new(values: Vec<[f32; 4]>) -> Arc<Self> {
        Arc::new(Self {
            values,
            digest: OnceLock::new(),
        })
    }

    fn digest(&self, cancel: &dyn Fn() -> bool) -> Result<&[u8; 32], String> {
        if let Some(digest) = self.digest.get() {
            return Ok(digest);
        }
        let mut digest = Sha256::new();
        for bytes in bytemuck::cast_slice::<_, u8>(&self.values).chunks(1024 * 1024) {
            incremental::check_cancel(cancel)?;
            digest.update(bytes);
        }
        Ok(self.digest.get_or_init(|| digest.finalize().into()))
    }
}
struct ImagePayload {
    header: usize,
    pixels: Arc<ImagePixels>,
}
struct Program<'a> {
    project: &'a AssetProject,
    effect_surface: bool,
    spatial_effects: bool,
    resource_limit: usize,
    nodes: Vec<Node>,
    layer_ids: Vec<u64>,
    strokes: Vec<StrokeGpu>,
    stamps: Vec<Stamp>,
    frame_reservations: Vec<brush_geometry::PlanReservation>,
    uv_bins: Vec<[u32; 4]>,
    data: Vec<[f32; 4]>,
    images: HashMap<String, u32>,
    image_payloads: Vec<ImagePayload>,
    image_texel_count: usize,
    mesh_map_bytes: usize,
    mesh_generators: bool,
    object_tangents: Option<u32>,
    object_height: bool,
    triangles: Arc<Vec<TriangleGpu>>,
    components: Arc<Vec<u32>>,
    decoded: &'a mut HashMap<String, DecodedImage>,
}
impl<'a> Program<'a> {
    fn packed_data_len(&self) -> usize {
        self.data.len() + self.image_texel_count
    }

    fn packed_data_bytes(&self) -> usize {
        self.packed_data_len() * 16
    }

    fn assign_image_addresses(&mut self) {
        let mut offset = self.data.len() as u32;
        for image in &self.image_payloads {
            // Preserve exact addresses across both 16-bit limbs of the shader header.
            let header = &mut self.data[image.header];
            header[0] = (offset & 0xffff) as f32;
            header[3] = (offset >> 16) as f32;
            offset += image.pixels.values.len() as u32;
        }
    }

    fn data_key(&self, cancel: &dyn Fn() -> bool) -> Result<[u8; 32], String> {
        let mut digest = Sha256::new();
        digest.update(b"material program metadata and ordered texel payloads");
        digest.update(self.data.len().to_le_bytes());
        for bytes in bytemuck::cast_slice::<_, u8>(&self.data).chunks(1024 * 1024) {
            incremental::check_cancel(cancel)?;
            digest.update(bytes);
        }
        for image in &self.image_payloads {
            incremental::check_cancel(cancel)?;
            digest.update(image.pixels.digest(cancel)?);
        }
        Ok(digest.finalize().into())
    }

    fn create_data_buffer(
        &self,
        gpu: &GpuContext,
        cancel: &dyn Fn() -> bool,
    ) -> Result<wgpu::Buffer, String> {
        let allocation = gpu.error_scope_cancellable("Material resources", cancel)?;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Immutable image resources"),
            size: self.packed_data_bytes() as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: true,
        });
        allocation.finish()?;
        // Copying into the mapped range is CPU work. Let the viewport use the
        // device while the worker fills it and checks for superseding edits.
        {
            let mut mapped = buffer.slice(..).get_mapped_range_mut();
            let mut offset = 0;
            let parts = std::iter::once(self.data.as_slice()).chain(
                self.image_payloads
                    .iter()
                    .map(|image| image.pixels.values.as_slice()),
            );
            for part in parts {
                for bytes in bytemuck::cast_slice::<_, u8>(part).chunks(1024 * 1024) {
                    incremental::check_cancel(cancel)?;
                    let end = offset + bytes.len();
                    mapped[offset..end].copy_from_slice(bytes);
                    offset = end;
                }
            }
        }
        let upload = gpu.error_scope_cancellable("Material resources", cancel)?;
        buffer.unmap();
        upload.finish()?;
        Ok(buffer)
    }

    fn warm_work(&self, channel: usize, surface: bool) -> u64 {
        // Clone programs retain the GENERAL shader context: UV mask clone
        // prefixes still call surface(source_uv), even without runtime hits.
        let geometry = if surface || self.strokes.iter().any(|s| s.range[2] == 2) {
            self.data
                .iter()
                .take(UV_GRID * UV_GRID)
                .map(|v| v[1] as u64)
                .max()
                .unwrap_or(0)
        } else {
            0
        };
        let mut work = (self.nodes.len() as u64).max(1).saturating_add(geometry);
        for node in &self.nodes {
            if node.kind[0] == 4 || node.kind[2] & (1 << channel) == 0 {
                continue;
            }
            let start = node.strokes[2] as usize;
            let end = start + node.strokes[3] as usize;
            let mask_strokes = &self.strokes[start..end];
            let masks = self.indexed_work(mask_strokes, None, None);
            let taps = if mask_strokes.iter().any(|s| s.range[3] != NONE) {
                4
            } else {
                0
            };
            work = work.saturating_add(masks.saturating_mul(geometry.saturating_add(1 + taps)));
            if node.mask[0] != NONE {
                work = work.saturating_add(4);
            }
            if node.kind[0] == 2 && node.images[channel / 4][channel % 4] != NONE {
                work = work.saturating_add(if node.kind[3] >> 1 != 0 { 128 } else { 4 });
            }
            if node.kind[0] == 1 && node.kind[3] >> 1 != 0 && node.kind[3] & 1 == 0
                && node.images[channel / 4][channel % 4] != NONE
            {
                work = work.saturating_add(16);
            }
        }
        work
    }
    fn tile_extents(&self, height_required: bool) -> Result<[u32; 8], String> {
        // Ordinary paint samples one spatial cell. Clones can sample a remote
        // prefix, so use each stroke's worst cell for that bounded replay.
        let cloned = self.strokes.iter().any(|s| s.range[2] == 2);
        let cells = if cloned { 1 } else { UV_GRID * UV_GRID };
        let mut costs: [Vec<u64>; 8] = std::array::from_fn(|_| vec![0; cells]);
        let mut base_work = [0u64; 8];
        for node in &self.nodes {
            if node.kind[0] == 4 {
                continue;
            }
            let mask_start = node.strokes[2] as usize;
            let mask_end = mask_start + node.strokes[3] as usize;
            let start = node.strokes[0] as usize;
            let end = start + node.strokes[1] as usize;
            for (channel, cost) in costs.iter_mut().enumerate() {
                if node.kind[2] & (1 << channel) == 0 {
                    continue;
                }
                if node.kind[0] == 1 && node.kind[3] >> 1 != 0
                    && node.images[channel / 4][channel % 4] != NONE
                {
                    let clones = self.strokes[start..end].iter().filter(|stroke| {
                        stroke.range[2] == 2 && stroke.channels[0] & (1 << channel) != 0
                    }).count();
                    // A four-tap raster sample uses up to sixteen image reads.
                    // Account for one sample per clone prefix in dispatch size,
                    // without charging image reads against the stamp limit.
                    base_work[channel] = base_work[channel].saturating_add(16u64 << clones.min(59));
                }
                for (cell, value) in cost.iter_mut().enumerate() {
                    if node.kind[0] == 2 && node.kind[3] >> 1 != 0 {
                        *value = value.saturating_add(128);
                    }
                    *value =
                        value.saturating_add(u64::from(node.effects[1] + node.effects[3]) * 64);
                    let cell = (!cloned).then_some(cell);
                    *value = value.saturating_add(self.indexed_work(
                        &self.strokes[mask_start..mask_end],
                        None,
                        cell,
                    ));
                    if node.kind[0] == 1 {
                        *value = value.saturating_add(self.indexed_work(
                            &self.strokes[start..end],
                            Some(channel),
                            cell,
                        ));
                    }
                }
            }
        }
        let mut maximum = costs.map(|values| values.into_iter().max().unwrap_or(0));
        if height_required {
            maximum[3] = maximum[3].saturating_add(maximum[4].saturating_mul(4));
            base_work[3] = base_work[3].saturating_add(base_work[4].saturating_mul(4));
        }
        let mut extents = [TILE; 8];
        for (extent, (stamps, base)) in extents.iter_mut().zip(maximum.into_iter().zip(base_work)) {
            *extent = bounded_tile_extent(stamps, base)?;
        }
        Ok(extents)
    }
    fn indexed_work(
        &self,
        strokes: &[StrokeGpu],
        channel: Option<usize>,
        cell: Option<usize>,
    ) -> u64 {
        let mut work = 0u64;
        for stroke in strokes {
            if channel.is_some_and(|c| stroke.channels[0] & (1 << c) == 0) {
                work = work.saturating_add(1);
                continue;
            }
            if stroke.range[2] == 2 {
                work = work.saturating_mul(2);
            }
            let visits = if stroke.channels[1] == 2 {
                cell.map_or(stroke.channels[3], |cell| {
                    self.uv_bins[stroke.channels[2] as usize + cell][1]
                })
            } else {
                stroke.range[1]
            };
            work = work.saturating_add(u64::from(visits) + 1);
            if stroke.source[3] != 0 {
                let cost = self.data[stroke.source[3] as usize - 1][2] as u64;
                work = work.saturating_add(u64::from(visits).saturating_mul(cost));
            }
            if stroke.clone_data[2] > 0. || stroke.clone_data[3] > 0. {
                work = work.saturating_add(32);
            }
            if stroke.source[0] != 0 {
                work = work.saturating_add(if stroke.range[2] == 5 {
                    48
                } else {
                    8 + u64::from(stroke.source[2]) * 2
                });
            }
        }
        work
    }
    fn from_prepared(
        project: &'a AssetProject,
        prepared: &PreparedGeometry,
        decoded: &'a mut HashMap<String, DecodedImage>,
    ) -> Self {
        Self {
            project,
            effect_surface: false,
            spatial_effects: false,
            resource_limit: MAX_RESOURCE_BYTES,
            nodes: vec![],
            layer_ids: vec![],
            strokes: vec![],
            stamps: vec![],
            frame_reservations: vec![],
            uv_bins: vec![],
            data: prepared.bins.clone(),
            images: HashMap::new(),
            image_payloads: Vec::new(),
            image_texel_count: 0,
            mesh_map_bytes: 0,
            mesh_generators: false,
            object_tangents: None,
            object_height: false,
            triangles: prepared.triangles.clone(),
            components: prepared.components.clone(),
            decoded,
        }
    }
    fn new(
        project: &'a AssetProject,
        cancel: &dyn Fn() -> bool,
        decoded: &'a mut HashMap<String, DecodedImage>,
    ) -> Result<Self, String> {
        // Weld by geometric position, including duplicated UV seam vertices. Shared
        // positions connect triangles; separate parts remain deliberately isolated.
        let mut parent = (0..project.mesh.triangles.len()).collect::<Vec<_>>();
        let mut owners = HashMap::new();
        fn root(p: &[usize], mut i: usize) -> usize {
            while p[i] != i {
                i = p[i];
            }
            i
        }
        for (i, t) in project.mesh.triangles.iter().enumerate() {
            if cancel() {
                return Err("Asset evaluation cancelled".into());
            }
            for index in t.vertices {
                let pos = project.mesh.vertices[index as usize]
                    .position
                    .map(|v| if v == 0. { 0 } else { v.to_bits() });
                let key = (t.part, pos);
                if let Some(&other) = owners.get(&key) {
                    let a = root(&parent, i);
                    let b = root(&parent, other);
                    parent[a] = b;
                } else {
                    owners.insert(key, i);
                }
            }
        }
        let components = (0..parent.len())
            .map(|i| root(&parent, i) as u32)
            .collect::<Vec<_>>();
        let triangles = project
            .mesh
            .triangles
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let v = t.vertices.map(|j| &project.mesh.vertices[j as usize]);
                TriangleGpu {
                    positions: v.map(|v| {
                        [
                            v.position[0],
                            v.position[1],
                            v.position[2],
                            components[i] as f32,
                        ]
                    }),
                    uvs: v.map(|v| [v.uv[0], v.uv[1], t.material as f32, i as f32]),
                    normals: v.map(|v| [v.normal[0], v.normal[1], v.normal[2], t.part as f32]),
                }
            })
            .collect::<Vec<_>>();
        // Metadata acceleration, not CPU rasterization: each bin lists triangles
        // whose UV bounds intersect it. Exact barycentrics remain GPU work.
        let mut bins = vec![Vec::<u32>::new(); 32 * 32];
        let mut references = 0usize;
        for (i, t) in triangles.iter().enumerate() {
            if cancel() {
                return Err("Asset evaluation cancelled".into());
            }
            let low = t
                .uvs
                .iter()
                .fold([1f32; 2], |a, v| [a[0].min(v[0]), a[1].min(v[1])]);
            let high = t
                .uvs
                .iter()
                .fold([0f32; 2], |a, v| [a[0].max(v[0]), a[1].max(v[1])]);
            let lo = low.map(|v| ((v * 32.).floor() as i32).clamp(0, 31) as usize);
            let hi = high.map(|v| ((v * 32.).floor() as i32).clamp(0, 31) as usize);
            for y in lo[1]..=hi[1] {
                for x in lo[0]..=hi[0] {
                    references += 1;
                    if references > 4_000_000 {
                        return Err(
                            "UV acceleration exceeds four million triangle references".into()
                        );
                    }
                    bins[y * 32 + x].push(i as u32);
                }
            }
        }
        let mut data = vec![[0.; 4]; 1024];
        for (i, bin) in bins.iter().enumerate() {
            data[i] = [data.len() as f32, bin.len() as f32, 0., 0.];
            data.extend(bin.iter().map(|&index| [index as f32, 0., 0., 0.]));
        }
        Ok(Self {
            project,
            effect_surface: false,
            spatial_effects: false,
            resource_limit: MAX_RESOURCE_BYTES,
            nodes: vec![],
            layer_ids: vec![],
            strokes: vec![],
            stamps: vec![],
            frame_reservations: vec![],
            data,
            uv_bins: vec![],
            images: HashMap::new(),
            image_payloads: Vec::new(),
            image_texel_count: 0,
            mesh_map_bytes: 0,
            mesh_generators: false,
            object_tangents: None,
            object_height: false,
            triangles: Arc::new(triangles),
            components: Arc::new(components),
            decoded,
        })
    }
    fn image(&mut self, key: Option<&str>) -> Result<u32, String> {
        self.image_controlled(key, &|| false)
    }
    fn image_controlled(
        &mut self,
        key: Option<&str>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u32, String> {
        let Some(key) = key else { return Ok(NONE) };
        if let Some(&id) = self.images.get(key) {
            return Ok(id);
        }
        let resource = self
            .project
            .resources
            .get(key)
            .ok_or("Missing image resource")?;
        let mesh_map_upload = if super::mesh_maps::is_blob(&resource.bytes) {
            let (_, size) = super::mesh_maps::blob_info(&resource.bytes)?;
            let needed = super::mesh_maps::decoded_bytes(size)?.saturating_add(16);
            if self.mesh_map_bytes.saturating_add(needed) > MAX_RESOURCE_BYTES {
                return Err(
                    "Active mesh-map inputs exceed 128 MiB; use 1K maps or fewer active roles"
                        .into(),
                );
            }
            if self.packed_data_bytes().saturating_add(needed) > self.resource_limit {
                return Err("Mesh-map inputs exceed remaining GPU material capacity".into());
            }
            Some(needed)
        } else {
            None
        };
        if mesh_map_upload.is_some()
            && self
                .decoded
                .get(key)
                .is_none_or(|entry| entry.resource.bytes != resource.bytes)
        {
            let image = super::mesh_maps::decode_blob(&resource.bytes, cancel)?;
            let retained: usize = self
                .decoded
                .values()
                .map(|entry| entry.pixels.values.len() * 16 + entry.resource.bytes.len())
                .sum();
            if retained.saturating_add(image.pixels.len() * 16 + resource.bytes.len())
                > MAX_RESOURCE_BYTES * 2
            {
                self.decoded.clear();
            }
            self.decoded.insert(
                key.into(),
                DecodedImage {
                    resource: resource.clone(),
                    size: image.resolution,
                    pixels: ImagePixels::new(image.pixels),
                },
            );
        }
        if resource.bytes.starts_with(sampling::MAGIC)
            && self
                .decoded
                .get(key)
                .is_none_or(|entry| entry.resource.bytes != resource.bytes)
        {
            let limit = self
                .resource_limit
                .saturating_sub(self.packed_data_bytes());
            let (size, _, pixels) = sampling::decode_map(&resource.bytes, limit, cancel)?;
            let retained: usize = self
                .decoded
                .values()
                .map(|e| e.pixels.values.len() * 16 + e.resource.bytes.len())
                .sum();
            if retained.saturating_add(pixels.len() * 16 + resource.bytes.len())
                > MAX_RESOURCE_BYTES * 2
            {
                self.decoded.clear();
            }
            self.decoded.insert(
                key.into(),
                DecodedImage {
                    resource: resource.clone(),
                    size,
                    pixels: ImagePixels::new(pixels),
                },
            );
        }
        if self
            .decoded
            .get(key)
            .is_none_or(|entry| entry.resource.bytes != resource.bytes)
        {
            if resource.bytes.len() > MAX_RESOURCE_BYTES {
                return Err("Encoded image exceeds 128 MiB".into());
            }
            let (width, height) =
                image::ImageReader::new(std::io::Cursor::new(resource.bytes.as_slice()))
                    .with_guessed_format()
                    .map_err(|e| e.to_string())?
                    .into_dimensions()
                    .map_err(|e| e.to_string())?;
            validate_resolution([width, height])?;
            let needed = (width as usize * height as usize + 1) * 16;
            if self.packed_data_bytes() + needed > self.resource_limit {
                return Err(format!(
                    "Image resources exceed GPU material capacity ({} MiB)",
                    self.resource_limit / 1024 / 1024
                ));
            }
            let mut reader =
                image::ImageReader::new(std::io::Cursor::new(resource.bytes.as_slice()))
                    .with_guessed_format()
                    .map_err(|e| e.to_string())?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(8192);
            limits.max_image_height = Some(8192);
            limits.max_alloc = Some(self.resource_limit as u64);
            reader.limits(limits);
            let image = reader
                .decode()
                .map_err(|e| format!("Image resource {}: {e}", resource.name))?
                .into_rgba32f();
            let (w, h) = image.dimensions();
            validate_resolution([w, h])?;
            let needed = (w as usize * h as usize + 1) * 16;
            if self.packed_data_bytes() + needed > self.resource_limit {
                return Err(format!(
                    "Image resources exceed GPU material capacity ({} MiB)",
                    self.resource_limit / 1024 / 1024
                ));
            }
            let pixels = image.as_raw().as_chunks::<4>().0.to_vec();
            let retained: usize = self
                .decoded
                .values()
                .map(|entry| entry.pixels.values.len() * 16 + entry.resource.bytes.len())
                .sum();
            if retained + pixels.len() * 16 + resource.bytes.len() > MAX_RESOURCE_BYTES * 2 {
                self.decoded.clear();
            }
            self.decoded.insert(
                key.into(),
                DecodedImage {
                    resource: resource.clone(),
                    size: [w, h],
                    pixels: ImagePixels::new(pixels),
                },
            );
        }
        let image = &self.decoded[key];
        if self
            .packed_data_len()
            .saturating_add(image.pixels.values.len())
            .saturating_add(1)
            > self.resource_limit / 16
        {
            return Err(format!(
                "Image resources exceed GPU material capacity ({} MiB)",
                self.resource_limit / 1024 / 1024
            ));
        }
        let id = self.data.len() as u32;
        self.data.push([0., image.size[0] as f32, image.size[1] as f32, 0.]);
        self.image_texel_count += image.pixels.values.len();
        self.image_payloads.push(ImagePayload {
            header: id as usize,
            pixels: image.pixels.clone(),
        });
        self.mesh_map_bytes += mesh_map_upload.unwrap_or(0);
        self.images.insert(key.into(), id);
        Ok(id)
    }
    fn children(
        &mut self,
        set: &TextureSet,
        parent: Option<u64>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        for layer in set
            .layers
            .iter()
            .filter(|l| l.parent == parent && l.enabled)
        {
            if cancel() {
                return Err("Asset evaluation cancelled".into());
            }
            if matches!(layer.operation, MaterialOperation::MeshMaps(_)) {
                continue;
            }
            let mut node = Node::zeroed();
            node.config[0] = layer.opacity;
            node.kind[1] = layer.blend as u32;
            if !layer.channel_mixing.is_empty() {
                // The upper 24 bits address eight vec4 descriptors; preserve the
                // legacy node stride and low-byte layer blend codes.
                let address = self.data.len() + 1;
                if address > 0x00ff_ffff || (self.packed_data_len() + 8) * 16 > self.resource_limit {
                    return Err("Channel mixing descriptors exceed the material budget".into());
                }
                node.kind[1] |= (address as u32) << 8;
                for channel in Channel::ALL {
                    let mixing = layer
                        .channel_mixing
                        .get(&channel)
                        .copied()
                        .unwrap_or_default();
                    let mode = if channel == Channel::Normal {
                        16 + mixing.normal_blend as u32
                    } else {
                        mixing.blend.unwrap_or(layer.blend) as u32
                    };
                    self.data.push([mixing.opacity, mode as f32, 0., 0.]);
                }
            }
            for (c, v) in &layer.channels {
                node.values[*c as usize] = *v;
                node.kind[2] |= 1 << (*c as u32);
            }
            node.effects[..2].copy_from_slice(&self.compile_effects(
                set.id,
                &layer.mask.effects,
                effects::EffectScope::Mask,
                cancel,
            )?);
            node.effects[2..].copy_from_slice(&self.compile_effects(
                set.id,
                &layer.effects,
                effects::EffectScope::Content,
                cancel,
            )?);
            node.mask[0] = self.image(layer.mask.image.as_deref())?;
            node.mask[3] = u32::from(layer.mask.inverted);
            if let Some(id) = layer.mask.selection {
                let [start, count] = self.selection(id, cancel)?;
                node.mask[1] = start;
                node.mask[2] = count;
                if count == 0 {
                    node.mask[2] = NONE;
                }
            }
            validate_replay(&layer.mask.strokes)?;
            node.strokes[2] = self.strokes.len() as u32;
            for s in &layer.mask.strokes {
                self.stroke(s, cancel)?;
            }
            node.strokes[3] = self.strokes.len() as u32 - node.strokes[2];
            match &layer.operation {
                MaterialOperation::Fill => node.kind[0] = 0,
                MaterialOperation::Paint { strokes, base } => {
                    validate_replay(strokes)?;
                    node.kind[0] = 1;
                    node.images = [[NONE; 4]; 2];
                    if let Some(base) = base {
                        for (channel, key) in &base.images {
                            node.images[*channel as usize / 4][*channel as usize % 4] = self.image(Some(key))?;
                        }
                        if (self.packed_data_len() + 2) * 16 > self.resource_limit {
                            return Err("Paint base exceeds GPU material capacity".into());
                        }
                        // Bit 0 is reserved for the raw paint tile cache.
                        node.kind[3] = ((self.data.len() as u32) + 1) << 1;
                        self.data.push([
                            base.offset[0],
                            base.offset[1],
                            base.scale[0],
                            base.scale[1],
                        ]);
                        self.data.push([
                            base.resolution[0] as f32,
                            base.resolution[1] as f32,
                            base.rotation,
                            u8::from(base.repeat) as f32,
                        ]);
                    }
                    node.strokes[0] = self.strokes.len() as u32;
                    for s in strokes {
                        self.stroke(s, cancel)?;
                    }
                    node.strokes[1] = self.strokes.len() as u32 - node.strokes[0];
                }
                MaterialOperation::Projection {
                    images,
                    mapping,
                    offset,
                    scale,
                    rotation,
                    repeat,
                } => {
                    node.kind[0] = 2;
                    node.images = [[NONE; 4]; 2];
                    for (c, key) in images {
                        node.images[*c as usize / 4][*c as usize % 4] = self.image(Some(key))?;
                    }
                    node.projection = [offset[0], offset[1], scale[0], scale[1]];
                    node.config[3] = *rotation;
                    node.kind[3] = u32::from(*repeat);
                    if !mapping.is_uv() {
                        let tangent_base = self.object_tangent_table(cancel)?;
                        let descriptor = mapping.descriptor(Some(tangent_base))?;
                        if self.packed_data_len().saturating_add(descriptor.len())
                            > self.resource_limit / 16
                        {
                            return Err("Object projection exceeds GPU material capacity".into());
                        }
                        let address = u32::try_from(self.data.len())
                            .map_err(|_| "Object projection address overflow")?;
                        node.kind[3] |= address
                            .checked_add(1)
                            .and_then(|v| v.checked_mul(2))
                            .ok_or("Object projection address overflow")?;
                        self.data.extend(descriptor);
                        self.object_height |= images.contains_key(&Channel::Height)
                            && layer.channels.contains_key(&Channel::Height);
                    }
                }
                MaterialOperation::Adjustment {
                    exposure,
                    saturation,
                } => {
                    node.kind[0] = 3;
                    node.config[1] = *exposure;
                    node.config[2] = *saturation;
                }
                MaterialOperation::Group => node.kind[0] = 4,
                MaterialOperation::MeshMaps(_) => {
                    unreachable!("data source skipped before beauty compilation")
                }
            }
            self.nodes.push(node);
            self.layer_ids.push(layer.id);
            if matches!(layer.operation, MaterialOperation::Group) {
                self.children(set, Some(layer.id), cancel)?;
                node.kind[0] = 5;
                self.nodes.push(node);
                self.layer_ids.push(layer.id);
            }
        }
        Ok(())
    }
    /// Preserve the renderer's authored tangent/handedness at UV seams. Store once
    /// per program; legacy UV projects allocate nothing and keep their old layout.
    fn object_tangent_table(&mut self, cancel: &dyn Fn() -> bool) -> Result<u32, String> {
        if let Some(base) = self.object_tangents {
            return Ok(base);
        }
        let count = self
            .project
            .mesh
            .triangles
            .len()
            .checked_mul(3)
            .ok_or("Object projection tangent count overflow")?;
        if self.packed_data_len().saturating_add(count) > self.resource_limit / 16 {
            return Err("Object projection tangents exceed GPU material capacity".into());
        }
        let base = u32::try_from(self.data.len()).map_err(|_| "Object tangent address overflow")?;
        self.data
            .try_reserve(count)
            .map_err(|_| "Object tangent allocation failed")?;
        for (index, triangle) in self.project.mesh.triangles.iter().enumerate() {
            if index % 1024 == 0 && cancel() {
                return Err("Object projection preparation cancelled".into());
            }
            self.data.extend(
                triangle
                    .vertices
                    .map(|v| self.project.mesh.vertices[v as usize].tangent),
            );
        }
        self.object_tangents = Some(base);
        Ok(base)
    }
    fn selection(&mut self, id: u64, cancel: &dyn Fn() -> bool) -> Result<[u32; 2], String> {
        let source = self
            .project
            .selections
            .iter()
            .find(|s| s.id == id)
            .ok_or("Unknown selection")?;
        if cancel() {
            return Err("Selection preparation cancelled".into());
        }
        let count = source.triangles.len();
        if self.packed_data_len().saturating_add(count) > self.resource_limit / 16 {
            return Err("Selections and images exceed GPU material capacity".into());
        }
        let mut selected = Vec::new();
        selected
            .try_reserve_exact(count)
            .map_err(|_| "Selection preparation allocation failed")?;
        selected.extend_from_slice(&source.triangles);
        selected.sort_unstable();
        self.data
            .try_reserve_exact(count)
            .map_err(|_| "Selection preparation allocation failed")?;
        let start = self.data.len();
        for (i, &triangle) in selected.iter().enumerate() {
            if i % 1024 == 0 && cancel() {
                return Err("Selection preparation cancelled".into());
            }
            self.data.push([triangle as f32, 0., 0., 0.]);
        }
        Ok([start as u32, count as u32])
    }
    fn compile_effects(
        &mut self,
        set: u64,
        effects: &[effects::LayerEffect],
        scope: effects::EffectScope,
        cancel: &dyn Fn() -> bool,
    ) -> Result<[u32; 2], String> {
        if effects.len() > effects::MAX_EFFECTS {
            return Err("Effect stack exceeds 32 effects".into());
        }
        let start = self.data.len();
        let count = effects
            .iter()
            .filter(|effect| effect.enabled && effect.opacity > 0.)
            .count();
        let end = start.saturating_add(count * 3);
        if self.packed_data_len().saturating_add(count * 3) > self.resource_limit / 16 {
            return Err("Effects and images exceed GPU material capacity".into());
        }
        self.data
            .try_reserve_exact(count * 3)
            .map_err(|_| "Effect preparation allocation failed")?;
        self.data.resize(end, [0.; 4]);
        let mut index = 0;
        for effect in effects {
            if cancel() {
                return Err("Effect preparation cancelled".into());
            }
            effect.validate(scope)?;
            if !effect.enabled || effect.opacity == 0. {
                continue;
            }
            self.spatial_effects |= effect.operation.radius_uv().is_some();
            let channels = effect
                .channels
                .iter()
                .fold(0u32, |bits, c| bits | (1 << (*c as u32)));
            let descriptor = match &effect.operation {
                effects::EffectOperation::Sharpen { radius_uv, amount } => [
                    [9., effect.opacity, channels as f32, 0.],
                    [radius_uv[0], radius_uv[1], *amount, 0.],
                    [0.; 4],
                ],
                effects::EffectOperation::Warp {
                    displacement_uv,
                    frequency,
                    seed,
                    image,
                } => {
                    let source = self.image_controlled(image.as_deref(), cancel)?;
                    [
                        [
                            10.,
                            effect.opacity,
                            channels as f32,
                            (source & 0xffff) as f32,
                        ],
                        [displacement_uv[0], displacement_uv[1], *frequency, 0.],
                        [
                            (seed & 0xffff) as f32,
                            (seed >> 16) as f32,
                            0.,
                            (source >> 16) as f32,
                        ],
                    ]
                }
                effects::EffectOperation::Blur { radius_uv }
                | effects::EffectOperation::Dilate { radius_uv }
                | effects::EffectOperation::Erode { radius_uv } => [
                    [
                        match effect.operation {
                            effects::EffectOperation::Blur { .. } => 6.,
                            effects::EffectOperation::Dilate { .. } => 7.,
                            _ => 8.,
                        },
                        effect.opacity,
                        channels as f32,
                        0.,
                    ],
                    [radius_uv[0], radius_uv[1], 0., 0.],
                    [0.; 4],
                ],
                effects::EffectOperation::Combine {
                    source,
                    mode,
                    inverted,
                } => {
                    let (kind, start, count) = match source {
                        effects::MaskSource::Image { image } => {
                            (4., self.image_controlled(Some(image), cancel)?, 0)
                        }
                        effects::MaskSource::Selection { selection_id } => {
                            self.effect_surface = true;
                            let [start, count] = self.selection(*selection_id, cancel)?;
                            (5., start, count)
                        }
                        effects::MaskSource::MeshGenerator { generator } => {
                            self.effect_surface = true;
                            (11., self.compile_mesh_generator(set, generator, cancel)?, 0)
                        }
                    };
                    [
                        [
                            kind,
                            effect.opacity,
                            channels as f32,
                            (start & 0xffff) as f32,
                        ],
                        [
                            count as f32,
                            *mode as u8 as f32,
                            u8::from(*inverted) as f32,
                            0.,
                        ],
                        [0., 0., 0., (start >> 16) as f32],
                    ]
                }
                effects::EffectOperation::Contrast {
                    contrast,
                    pivot,
                    brightness,
                } => [
                    [2., effect.opacity, channels as f32, 0.],
                    [*contrast, *pivot, *brightness, 0.],
                    [0.; 4],
                ],
                effects::EffectOperation::Hsl {
                    hue_degrees,
                    saturation,
                    lightness,
                } => [
                    [3., effect.opacity, channels as f32, 0.],
                    [*hue_degrees / 60., *saturation, *lightness, 0.],
                    [0.; 4],
                ],
                effects::EffectOperation::Levels {
                    input,
                    gamma,
                    output,
                } => [
                    [0., effect.opacity, channels as f32, 0.],
                    [input[0], input[1], 1. / gamma, 0.],
                    [output[0], output[1], 0., 0.],
                ],
                effects::EffectOperation::Curves {
                    points,
                    interpolation,
                } => {
                    let segments = effects::curve_segments(points, *interpolation)?;
                    if self.packed_data_len().saturating_add(segments.len() * 2)
                        > self.resource_limit / 16
                    {
                        return Err("Curve data exceed GPU material capacity".into());
                    }
                    self.data
                        .try_reserve_exact(segments.len() * 2)
                        .map_err(|_| "Curve preparation allocation failed")?;
                    let extra = self.data.len();
                    for segment in &segments {
                        let [a, b, c, d] = segment.coefficients;
                        self.data.extend_from_slice(&[
                            [segment.range[0], segment.range[1], a, b],
                            [c, d, segment.end, 0.],
                        ]);
                    }
                    [
                        [1., effect.opacity, channels as f32, (extra & 0xffff) as f32],
                        [segments.len() as f32, 0., 0., 0.],
                        [0., 0., 0., (extra >> 16) as f32],
                    ]
                }
            };
            self.data[start + index * 3..start + index * 3 + 3].copy_from_slice(&descriptor);
            index += 1;
        }
        Ok([start as u32, count as u32])
    }
    fn stroke(&mut self, s: &Stroke, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        let mut g = StrokeGpu::zeroed();
        g.protection[0] = NONE;
        if let Some(protection) = &s.protection {
            protection.validate_cancellable(self.project, cancel)?;
            g.protection[0] = self.image(protection.image.as_deref())?;
            g.protection[3] = u32::from(protection.inverted);
            for (offset, indices) in [
                (0, &protection.excluded_parts),
                (2, &protection.excluded_faces),
            ] {
                if self.packed_data_len().saturating_add(indices.len()) > self.resource_limit / 16 {
                    return Err("Geometry exclusion exceeds GPU material capacity".into());
                }
                self.data
                    .try_reserve_exact(indices.len())
                    .map_err(|_| "Geometry exclusion allocation failed")?;
                g.excluded[offset] = self.data.len() as u32;
                g.excluded[offset + 1] = indices.len() as u32;
                for chunk in indices.chunks(4096) {
                    if cancel() {
                        return Err("Asset evaluation cancelled".into());
                    }
                    self.data
                        .extend(chunk.iter().map(|&index| [index as f32, 0., 0., 0.]));
                }
            }
            if let Some(faces) = &protection.triangles {
                if self.packed_data_len().saturating_add(faces.len()) > self.resource_limit / 16 {
                    return Err("Paint protection exceeds GPU material capacity".into());
                }
                self.data
                    .try_reserve_exact(faces.len())
                    .map_err(|_| "Paint protection allocation failed")?;
                g.protection[1] = self.data.len() as u32;
                g.protection[2] = if faces.is_empty() {
                    NONE
                } else {
                    faces.len() as u32
                };
                for (index, &face) in faces.iter().enumerate() {
                    if index % 1024 == 0 && cancel() {
                        return Err("Asset evaluation cancelled".into());
                    }
                    self.data.push([face as f32, 0., 0., 0.]);
                }
            }
        }
        self.compile_sampled_source(s, &mut g, cancel)?;
        if let Some(graph) = &s.brush.procedural_alpha {
            let instructions = graph.instructions()?;
            if self
                .packed_data_len()
                .checked_add(instructions.len())
                .is_none_or(|n| n > self.resource_limit / 16)
            {
                return Err("Procedural alpha exceeds GPU material capacity".into());
            }
            g.source[3] = (self.data.len() + 1) as u32;
            self.data.extend(instructions);
        }
        if let Some(projector) = &s.projector {
            projector.validate(self.project)?;
            let settings = &projector.settings;
            let stencil = self.image(settings.stencil.as_ref().map(|s| s.image.as_str()))?;
            let mut images = [-1.; 8];
            let mut image_high = [0.; 8];
            for (&channel, key) in &settings.images {
                if cancel() {
                    return Err("Asset evaluation cancelled".into());
                }
                let id = self.image(Some(key))?;
                images[channel as usize] = (id & 65535) as f32;
                image_high[channel as usize] = (id >> 16) as f32;
                if s.mode == PaintMode::Paint {
                    g.channels[0] |= 1 << channel as u32;
                }
            }
            const ROWS: usize = 14;
            if self
                .packed_data_len()
                .checked_add(ROWS)
                .is_none_or(|n| n.saturating_mul(16) > self.resource_limit)
            {
                return Err("Projector parameters exceed GPU material capacity".into());
            }
            self.data
                .try_reserve_exact(ROWS)
                .map_err(|_| "Projector allocation failed")?;
            // Numeric u16 halves remain exact even at the largest GPU binding;
            // a single f32 row index loses integer precision above 256 MiB.
            let pointer = (self.data.len() + 1) as u32;
            g.clone_data[2] = (pointer & 65535) as f32;
            g.clone_data[3] = (pointer >> 16) as f32;
            self.data.extend(
                projector
                    .view
                    .camera
                    .matrix(projector.view.viewport)
                    .to_cols_array_2d(),
            );
            self.data.push([
                settings.offset[0],
                settings.offset[1],
                settings.scale[0],
                settings.scale[1],
            ]);
            let angle = settings.rotation_degrees.to_radians();
            self.data.push([
                angle.cos(),
                angle.sin(),
                u8::from(settings.repeat) as f32,
                if stencil == NONE {
                    -1.
                } else {
                    (stencil & 65535) as f32
                },
            ]);
            self.data.push([images[0], images[1], images[2], images[3]]);
            self.data.push([images[4], images[5], images[6], images[7]]);
            let (channel, inverted, opacity) =
                settings.stencil.as_ref().map_or((0., 0., 1.), |s| {
                    (
                        u8::from(s.channel == projector::StencilChannel::Alpha) as f32,
                        u8::from(s.inverted) as f32,
                        s.opacity,
                    )
                });
            self.data.push([
                channel,
                inverted,
                opacity,
                u8::from(settings.front_faces_only) as f32,
            ]);
            self.data.push([
                projector.view.camera.eye[0],
                projector.view.camera.eye[1],
                projector.view.camera.eye[2],
                0.,
            ]);
            self.data.push([
                settings.height_scale_metres,
                settings.height_midpoint,
                if stencil == NONE {
                    0.
                } else {
                    (stencil >> 16) as f32
                },
                0.,
            ]);
            self.data
                .push([image_high[0], image_high[1], image_high[2], image_high[3]]);
            self.data
                .push([image_high[4], image_high[5], image_high[6], image_high[7]]);
            let phase = settings.image_uv([0.5, 0.5])?.unwrap_or([0.5, 0.5]);
            self.data.push([phase[0], phase[1], 0., 0.]);
        }
        if let StrokePath::SurfaceBrush(path) = &s.path {
            g.reach = [
                u8::from(path.reach.same_component) as f32,
                path.reach.normal_min_dot,
                path.reach.depth_radius,
                1.,
            ];
        }
        g.range = [
            self.stamps.len() as u32,
            0,
            match s.mode {
                PaintMode::Paint => 0,
                PaintMode::Erase => 1,
                PaintMode::Clone => 2,
                PaintMode::CloneBelow => 3,
                PaintMode::Smudge => 4,
                PaintMode::Blur => 5,
            },
            self.image(s.brush.alpha.as_deref())?,
        ];
        g.config = [
            s.brush.hardness,
            s.brush.opacity,
            s.brush.flow,
            s.brush.angle,
        ];
        g.clone_data[0] = s.clone_offset[0];
        g.clone_data[1] = s.clone_offset[1];
        for (c, v) in &s.brush.channels {
            g.values[*c as usize] = *v;
            g.channels[0] |= 1 << (*c as u32);
        }
        if let StrokePath::UvPolygon { points } = &s.path {
            g.channels[1] = 1;
            let mut bounds = [
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ];
            for p in points {
                bounds[0] = bounds[0].min(p[0]);
                bounds[1] = bounds[1].min(p[1]);
                bounds[2] = bounds[2].max(p[0]);
                bounds[3] = bounds[3].max(p[1]);
            }
            for p in points {
                if cancel() {
                    return Err("Asset evaluation cancelled".into());
                }
                if self.stamps.len() >= 1_000_000 {
                    return Err("Paint replay exceeds one million vertices".into());
                }
                self.stamps.push(Stamp {
                    plane_u: [0.; 4],
                    plane_v: [0.; 4],
                    plane_depth: [0.; 4],
                    dynamics: [0.; 4],
                    point: [p[0], p[1], 0., 0.],
                    normal: bounds,
                    uv: [0.; 4],
                });
            }
            g.range[1] = points.len() as u32;
            self.strokes.push(g);
            return Ok(());
        }
        let frame_reach = if s.particles.is_some() {
            Some(SurfaceBrushReach::default())
        } else {
            match &s.path {
                StrokePath::SurfaceBrushFrame(path) => Some(path.reach),
                StrokePath::SurfaceStabilized(path) => Some(match &path.footprint {
                    stabilization::StabilizedFootprint::Legacy { reach, .. }
                    | stabilization::StabilizedFootprint::Explicit { reach, .. } => *reach,
                }),
                _ => None,
            }
        };
        if let Some(reach) = frame_reach {
            g.reach = [
                u8::from(reach.same_component) as f32,
                reach.normal_min_dot,
                reach.depth_radius,
                1.,
            ];
            let planned_count =
                if let Some(capture) = s.particles.as_ref().and_then(|p| p.capture.as_ref()) {
                    capture.dabs.len()
                } else {
                    match &s.path {
                        StrokePath::SurfaceStabilized(path) => path.dabs.len(),
                        _ => brush_geometry::frame_stamp_count_bound(self.project, s, cancel)?,
                    }
                };
            let stamp_count = self
                .stamps
                .len()
                .checked_add(planned_count)
                .ok_or("Brush replay allocation size overflow")?;
            if stamp_count > 1_000_000
                || stamp_count
                    .checked_mul(std::mem::size_of::<Stamp>())
                    .is_none_or(|bytes| bytes > self.resource_limit)
            {
                return Err("Brush replay exceeds stamp or GPU binding capacity; increase spacing or shorten the stroke".into());
            }
            let plan = if s.particles.is_some() {
                brush_geometry::plan_particles(self.project, s, cancel)?
            } else if matches!(&s.path, StrokePath::SurfaceStabilized(_)) {
                brush_geometry::plan_stabilized_stroke(self.project, s, cancel)?
            } else {
                brush_geometry::plan_frame_stroke(self.project, s, cancel)?
            };
            if self
                .stamps
                .len()
                .checked_add(plan.stamps.len())
                .is_none_or(|n| n > 1_000_000)
            {
                return Err("Brush replay exceeds one million stamps".into());
            }
            self.stamps
                .try_reserve_exact(plan.stamps.len())
                .map_err(|_| "Brush stamp allocation failed; shorten the stroke")?;
            self.frame_reservations.push(plan.reservation);
            for planned in plan.stamps {
                if cancel() {
                    return Err("Asset evaluation cancelled".into());
                }
                let mut uv = planned.uv;
                uv[3] = 2.;
                self.stamps.push(Stamp {
                    point: planned.point,
                    normal: planned.normal,
                    uv,
                    dynamics: planned.dynamics,
                    plane_u: planned.plane_u,
                    plane_v: planned.plane_v,
                    plane_depth: planned.plane_depth,
                });
            }
            g.range[1] = self.stamps.len() as u32 - g.range[0];
            self.strokes.push(g);
            return Ok(());
        }
        let mut points = Vec::new();
        let (surface, radius) = match &s.path {
            StrokePath::Uv { points: p } => {
                for p in p {
                    points.push(Stamp {
                        plane_u: [0.; 4],
                        plane_v: [0.; 4],
                        plane_depth: [0.; 4],
                        dynamics: [p[2], p[2], 0., 0.],
                        point: [p[0], p[1], 0., p[2]],
                        normal: [0., 0., 1., 0.],
                        uv: [
                            s.brush.radius / s.reference_resolution[0] as f32,
                            s.brush.radius / s.reference_resolution[1] as f32,
                            0.,
                            0.,
                        ],
                    });
                }
                (false, s.brush.radius)
            }
            StrokePath::UvStabilized(path) => {
                for dab in &path.dabs {
                    let p = &dab.point;
                    points.push(Stamp {
                        plane_u: [0.; 4],
                        plane_v: [0.; 4],
                        plane_depth: [0.; 4],
                        dynamics: [p[2], p[2], 0., 0.],
                        point: [p[0], p[1], 0., p[2]],
                        normal: [0., 0., 1., 0.],
                        uv: [
                            s.brush.radius / s.reference_resolution[0] as f32,
                            s.brush.radius / s.reference_resolution[1] as f32,
                            0.,
                            0.,
                        ],
                    });
                }
                (false, s.brush.radius)
            }
            StrokePath::UvPolygon { .. }
            | StrokePath::SurfaceBrushFrame(_)
            | StrokePath::SurfaceStabilized(_) => unreachable!(),
            StrokePath::Surface {
                mesh_hash,
                points: p,
                radius_world,
            }
            | StrokePath::SurfaceBrush(SurfaceBrushPath {
                mesh_hash,
                points: p,
                radius_world,
                ..
            }) => {
                for p in p {
                    if cancel() {
                        return Err("Asset evaluation cancelled".into());
                    }
                    let hit =
                        self.project
                            .mesh
                            .surface_point(mesh_hash, p.triangle, p.barycentric)?;
                    points.push(Stamp {
                        plane_u: [0.; 4],
                        plane_v: [0.; 4],
                        plane_depth: [0.; 4],
                        dynamics: [p.pressure, p.pressure, 0., 0.],
                        point: [
                            hit.position[0],
                            hit.position[1],
                            hit.position[2],
                            p.pressure,
                        ],
                        normal: [hit.normal[0], hit.normal[1], hit.normal[2], *radius_world],
                        uv: [0., 0., self.components[p.triangle as usize] as f32, 1.],
                    });
                }
                (true, *radius_world)
            }
        };
        let spacing = (radius * s.brush.spacing).max(0.000001);
        let mut rng = s.brush.seed;
        let mut emit =
            |mut p: Stamp, direction: glam::Vec3, stamps: &mut Vec<Stamp>| -> Result<(), String> {
                // SplitMix64: stable seeded jitter independent of evaluation resolution/tiles.
                let mut random = || {
                    rng = rng.wrapping_add(0x9e3779b97f4a7c15);
                    let mut z = rng;
                    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
                    ((z ^ (z >> 31)) >> 40) as f32 / 16777216.
                };
                if cancel() {
                    return Err("Asset evaluation cancelled".into());
                }
                let size = 1. - s.brush.size_jitter * random();
                p.uv[0] *= size;
                p.uv[1] *= size;
                p.normal[3] *= size;
                p.uv[3] = if surface { 1. } else { 0. };
                let mut angle = s.brush.angle
                    + (random() * 2. - 1.) * std::f32::consts::PI * s.brush.angle_jitter;
                p.dynamics = [p.point[3], p.point[3], 0., 0.];
                if s.evaluator_version == 2 {
                    let dynamics = &s.brush.dynamics;
                    p.dynamics[0] = dynamics.size_pressure.response(p.point[3]);
                    p.dynamics[1] = dynamics.flow_pressure.response(p.point[3])
                        * (1. - dynamics.flow_jitter * random());
                    let offset_angle = random() * std::f32::consts::TAU;
                    let offset_radius = random().sqrt() * dynamics.position_jitter;
                    let offset =
                        glam::Vec2::new(offset_angle.cos(), offset_angle.sin()) * offset_radius;
                    if surface {
                        let n = glam::Vec3::from_slice(&p.normal[..3]).normalize();
                        let tangent = n
                            .cross(if n.x.abs() < 0.8 {
                                glam::Vec3::X
                            } else {
                                glam::Vec3::Y
                            })
                            .normalize();
                        let bitangent = n.cross(tangent);
                        let projected =
                            glam::Vec2::new(direction.dot(tangent), direction.dot(bitangent));
                        if dynamics.follow_direction && projected.length_squared() > 1e-12 {
                            angle += projected.y.atan2(projected.x);
                        }
                        let offset = (tangent * offset.x + bitangent * offset.y) * radius;
                        for axis in 0..3 {
                            p.point[axis] += offset[axis];
                        }
                    } else {
                        let metric = glam::Vec2::new(
                            direction.x * s.reference_resolution[0] as f32,
                            direction.y * s.reference_resolution[1] as f32,
                        );
                        if dynamics.follow_direction && metric.length_squared() > 1e-12 {
                            angle += metric.y.atan2(metric.x);
                        }
                        p.point[0] += offset.x * radius / s.reference_resolution[0] as f32;
                        p.point[1] += offset.y * radius / s.reference_resolution[1] as f32;
                    }
                }
                if surface {
                    p.uv[0] = angle;
                } else {
                    p.normal[0] = angle;
                }
                if stamps.len() >= 1_000_000 {
                    return Err("Brush replay exceeds one million stamps".into());
                }
                stamps.push(p);
                Ok(())
            };
        if let StrokePath::UvStabilized(path) = &s.path {
            for (point, dab) in points.into_iter().zip(&path.dabs) {
                emit(
                    point,
                    glam::Vec3::new(dab.direction[0], dab.direction[1], 0.),
                    &mut self.stamps,
                )?;
            }
            g.range[1] = self.stamps.len() as u32 - g.range[0];
            self.strokes.push(g);
            return Ok(());
        }
        let initial_direction = points
            .get(1)
            .filter(|p| !surface || p.uv[2] == points[0].uv[2])
            .map_or(glam::Vec3::ZERO, |p| {
                glam::Vec3::from_slice(&p.point[..3])
                    - glam::Vec3::from_slice(&points[0].point[..3])
            });
        emit(points[0], initial_direction, &mut self.stamps)?;
        let mut until = spacing;
        for pair in points.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if surface && a.uv[2] != b.uv[2] {
                emit(b, glam::Vec3::ZERO, &mut self.stamps)?;
                until = spacing;
                continue;
            }
            let delta = glam::Vec3::new(
                b.point[0] - a.point[0],
                b.point[1] - a.point[1],
                b.point[2] - a.point[2],
            );
            let distance = if surface {
                delta.length()
            } else {
                glam::Vec2::new(
                    delta.x * s.reference_resolution[0] as f32,
                    delta.y * s.reference_resolution[1] as f32,
                )
                .length()
            };
            let mut d = until;
            while d <= distance {
                let t = d / distance;
                let mut p = a;
                for j in 0..4 {
                    p.point[j] = a.point[j] + (b.point[j] - a.point[j]) * t;
                }
                if surface {
                    for j in 0..3 {
                        p.normal[j] = a.normal[j] + (b.normal[j] - a.normal[j]) * t;
                    }
                }
                emit(p, delta, &mut self.stamps)?;
                d += spacing;
            }
            until = d - distance;
        }
        g.range[1] = self.stamps.len() as u32 - g.range[0];
        if !surface {
            self.index_uv_stroke(&mut g, cancel)?;
        }
        self.strokes.push(g);
        Ok(())
    }

    fn index_uv_stroke(
        &mut self,
        stroke: &mut StrokeGpu,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        let cells = UV_GRID * UV_GRID;
        let budget = (MAX_UV_INDEX_BYTES / 16).saturating_sub(self.uv_bins.len());
        if budget < cells {
            return Ok(());
        }
        let mut bins = vec![Vec::<u32>::new(); cells];
        let mut references = 0usize;
        let cell = |coordinate: f32| {
            ((coordinate.clamp(0., 1.) * UV_GRID as f32) as usize).min(UV_GRID - 1)
        };
        for index in stroke.range[0]..stroke.range[0] + stroke.range[1] {
            if cancel() {
                return Err("Asset evaluation cancelled".into());
            }
            let stamp = &self.stamps[index as usize];
            let pressure = stamp.dynamics[0];
            if pressure <= 0. {
                continue;
            }
            // UV rotation follows normalization by the two radii in WGSL, so
            // its circular footprint remains inside this axis-aligned ellipse.
            // Expand for f32 boundary rounding. Clamped edge cells also cover
            // clone/height samples beyond 0-1: their stamp centers are in 0-1.
            let low = [0, 1].map(|a| cell(stamp.point[a] - stamp.uv[a] * pressure - 0.000001));
            let high = [0, 1].map(|a| cell(stamp.point[a] + stamp.uv[a] * pressure + 0.000001));
            let count = (high[0] - low[0] + 1) * (high[1] - low[1] + 1);
            references = references.saturating_add(count);
            if references > budget - cells {
                // Spatial metadata is optional; dense paths retain the bounded
                // original replay instead of evicting authored image resources.
                return Ok(());
            }
            for y in low[1]..=high[1] {
                for x in low[0]..=high[0] {
                    bins[y * UV_GRID + x].push(index);
                }
            }
        }
        let headers = self.uv_bins.len();
        self.uv_bins.resize(headers + cells, [0; 4]);
        let mut maximum = 0;
        for (cell, indices) in bins.into_iter().enumerate() {
            let count = indices.len() as u32;
            maximum = maximum.max(count);
            self.uv_bins[headers + cell] = [self.uv_bins.len() as u32, count, 0, 0];
            self.uv_bins
                .extend(indices.into_iter().map(|index| [index, 0, 0, 0]));
        }
        stroke.channels[1] = 2;
        stroke.channels[2] = headers as u32;
        stroke.channels[3] = maximum;
        Ok(())
    }
}

// Clone replay expands prior prefixes. Bound both nesting and total expanded
// work before dispatch rather than truncating a shader result.
fn validate_replay(strokes: &[Stroke]) -> Result<(), String> {
    let mut clones = 0;
    let mut work = 0u64;
    for stroke in strokes {
        if stroke.mode == PaintMode::Clone {
            clones += 1;
            work = work.saturating_mul(2);
        }
        work = work.saturating_add(1);
        if clones > 16 || work > 1_000_000 {
            return Err(
                "Clone replay exceeds 16 nested snapshots or one million expanded strokes".into(),
            );
        }
    }
    Ok(())
}

fn bounded_tile_extent(stamp_work: u64, base_work: u64) -> Result<u32, String> {
    if stamp_work > MAX_PIXEL_STAMP_WORK {
        return Err("Material expanded stamp work exceeds 65536 visits per pixel; simplify paint/clone history".into());
    }
    let work = stamp_work.saturating_add(base_work);
    let mut extent = TILE;
    while extent > 1 && work.saturating_mul(u64::from(extent) * u64::from(extent)) > MAX_DISPATCH_STAMP_WORK {
        extent /= 2;
    }
    Ok(extent)
}

#[cfg(test)]
mod sparse_paint_regressions {
    use super::*;

    #[test]
    fn optional_uv_index_exhaustion_preserves_prior_entries_and_replay() {
        let mesh = mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "index budget",
        )
        .unwrap();
        let project = AssetProject::new(mesh, [32, 16]).unwrap();
        let mut decoded = HashMap::new();
        let mut program = Program::new(&project, &|| false, &mut decoded).unwrap();
        program.stamps.push(Stamp {
            plane_u: [0.; 4],
            plane_v: [0.; 4],
            plane_depth: [0.; 4],
            dynamics: [1., 1., 0., 0.],
            point: [0.5, 0.5, 0., 1.],
            normal: [0.; 4],
            uv: [0.2, 0.2, 0., 0.],
        });
        let mut first = StrokeGpu::zeroed();
        first.range[1] = 1;
        program.index_uv_stroke(&mut first, &|| false).unwrap();
        assert_eq!(first.channels[1], 2);
        let original_entries = program.uv_bins.clone();
        program
            .uv_bins
            .resize(MAX_UV_INDEX_BYTES / 16 - UV_GRID * UV_GRID - 1, [123; 4]);
        let count = program.uv_bins.len();
        let mut fallback = StrokeGpu::zeroed();
        fallback.range[1] = 1;
        program.index_uv_stroke(&mut fallback, &|| false).unwrap();
        assert_eq!(
            fallback.channels, [0; 4],
            "budget exhaustion keeps original stamp replay"
        );
        assert_eq!(fallback.range, [0, 1, 0, 0]);
        assert_eq!(program.uv_bins.len(), count);
        assert_eq!(
            &program.uv_bins[..original_entries.len()],
            &original_entries
        );
        assert!(
            program.uv_bins[original_entries.len()..]
                .iter()
                .all(|v| *v == [123; 4])
        );
    }

    #[test]
    fn a_narrow_long_uv_stroke_keeps_full_sized_dispatches() {
        let mesh = mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "sparse stroke",
        )
        .unwrap();
        let mut project = AssetProject::new(mesh, [1024, 1024]).unwrap();
        let mut layer = MaterialLayer::new(
            2,
            "narrow painted line",
            MaterialOperation::Paint {
                base: None,
                strokes: vec![Stroke {
                    protection: None,
                    particles: None,
                    sampling: None,
                    projector: None,
                    evaluator_version: 1,
                    reference_resolution: [1024, 1024],
                    mode: PaintMode::Paint,
                    brush: Brush {
                        radius: 2.,
                        hardness: 1.,
                        spacing: 0.2,
                        channels: [(Channel::BaseColor, [1., 0., 0., 1.])].into(),
                        ..Default::default()
                    },
                    path: StrokePath::Uv {
                        points: vec![[0.05, 0.5, 1.], [0.95, 0.5, 1.]],
                    },
                    clone_offset: [0.; 2],
                }],
            },
        );
        layer.channels = [(Channel::BaseColor, [1., 0., 0., 1.])].into();
        project.texture_sets[0].layers.push(layer);
        let mut decoded = HashMap::new();
        let mut program = Program::new(&project, &|| false, &mut decoded).unwrap();
        program
            .children(&project.texture_sets[0], None, &|| false)
            .unwrap();
        assert_eq!(
            program.tile_extents(false).unwrap()[Channel::BaseColor as usize],
            TILE,
            "distant stamps must not turn a sparse line into thousands of small dispatches"
        );
    }

    #[test]
    fn indexed_strokes_match_original_replay_with_alpha_jitter_erase_clone_and_height() {
        use sha2::{Digest, Sha256};
        let mesh = mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", "reference replay").unwrap();
        let mut project = AssetProject::new(mesh, [67, 35]).unwrap();
        let alpha = image::GrayImage::from_raw(3, 2, vec![0, 120, 255, 255, 50, 0]).unwrap();
        let mut encoded = std::io::Cursor::new(Vec::new());
        alpha
            .write_to(&mut encoded, image::ImageFormat::Png)
            .unwrap();
        let bytes = encoded.into_inner();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        project.resources.insert(
            hash.clone(),
            Arc::new(Resource {
                name: "alpha".into(),
                sha256: hash.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        let paint = Stroke {
            protection: None,
            particles: None,
            sampling: None,
            projector: None,
            evaluator_version: 1,
            reference_resolution: [67, 35],
            mode: PaintMode::Paint,
            brush: Brush {
                procedural_alpha: None,
                dynamics: BrushDynamics::default(),
                radius: 5.,
                hardness: 0.35,
                opacity: 0.8,
                flow: 0.65,
                spacing: 0.15,
                angle: 0.73,
                size_jitter: 0.4,
                angle_jitter: 0.5,
                seed: 478,
                alpha: Some(hash),
                channels: [
                    (Channel::BaseColor, [0.8, 0.2, 0.1, 1.]),
                    (Channel::Height, [0.002, 0.002, 0.002, 1.]),
                ]
                .into(),
            },
            path: StrokePath::Uv {
                points: vec![[0., 0., 0.25], [0.8, 0.9, 1.], [1., 0.4, 0.65]],
            },
            clone_offset: [0.; 2],
        };
        let mut erase = paint.clone();
        erase.mode = PaintMode::Erase;
        erase.brush.alpha = None;
        erase.path = StrokePath::Uv {
            points: vec![[0.4, 0.4, 0.7], [0.5, 0.6, 1.]],
        };
        let mut cloned = paint.clone();
        cloned.mode = PaintMode::Clone;
        cloned.clone_offset = [-0.4, 0.07];
        cloned.path = StrokePath::Uv {
            points: vec![[0.05, 0.05, 1.], [0.4, 0.5, 0.7]],
        };
        let mut layer = MaterialLayer::new(
            2,
            "paint",
            MaterialOperation::Paint {
                base: None,
                strokes: vec![paint, erase, cloned],
            },
        );
        layer.channels = [(Channel::BaseColor, [1.; 4]), (Channel::Height, [1.; 4])].into();
        project.texture_sets[0].layers.push(layer);
        let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
        let indexed = evaluator
            .evaluate_set(&project, 1, [67, 35], &|| false)
            .unwrap();
        evaluator.reference_replay = true;
        let reference = evaluator
            .evaluate_set(&project, 1, [67, 35], &|| false)
            .unwrap();
        for channel in Channel::ALL {
            assert!(
                indexed.maps[&channel].data == reference.maps[&channel].data,
                "spatial paint replay differs for {channel:?}"
            );
        }
    }
}
