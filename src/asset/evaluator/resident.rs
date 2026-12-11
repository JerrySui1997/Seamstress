//! Immutable canonical GPU snapshots and bounded, explicit CPU observation.
use super::*;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc,
};
use std::time::Duration;

pub(crate) mod incremental;
#[cfg(test)]
mod reuse_tests;

const RESIDENT_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const READBACK_BYTES: u64 = 8 * 1024 * 1024;

/// Content identity includes the buffer role. Oversized inputs remain uncached.
#[derive(Default)]
pub(super) struct ResourceCache {
    buffers: HashMap<(&'static str, [u8; 32]), wgpu::Buffer>,
    bytes: usize,
}
impl ResourceCache {
    pub(super) fn upload(
        &mut self,
        gpu: &GpuContext,
        bytes: &[u8],
        label: &'static str,
    ) -> Result<wgpu::Buffer, String> {
        use sha2::{Digest, Sha256};
        let size = bytes.len().max(256);
        self.get_or_upload(label, Sha256::digest(bytes).into(), size, || {
            Ok(gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: if bytes.is_empty() { &[0; 256] } else { bytes },
                    usage: wgpu::BufferUsages::STORAGE,
                }))
        })
    }

    pub(super) fn get_or_upload(
        &mut self,
        label: &'static str,
        digest: [u8; 32],
        size: usize,
        upload: impl FnOnce() -> Result<wgpu::Buffer, String>,
    ) -> Result<wgpu::Buffer, String> {
        let key = (label, digest);
        if let Some(buffer) = self.buffers.get(&key) {
            return Ok(buffer.clone());
        }
        let buffer = upload()?;
        if size <= MAX_RESOURCE_BYTES {
            if self.bytes.saturating_add(size) > MAX_RESOURCE_BYTES {
                self.buffers.clear();
                self.bytes = 0;
            }
            self.bytes += size;
            self.buffers.insert(key, buffer.clone());
        }
        Ok(buffer)
    }
}

struct Reservation {
    ledger: Arc<AtomicU64>,
    bytes: u64,
}
impl Reservation {
    fn acquire(ledger: &Arc<AtomicU64>, bytes: u64, limit: u64) -> Result<Self, String> {
        // fetch_update remains available on the crate's Rust 1.88 minimum.
        #[allow(deprecated)]
        ledger
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes).filter(|total| *total <= limit)
            })
            .map_err(|_| "Resident material resource budget exceeded")?;
        Ok(Self {
            ledger: ledger.clone(),
            bytes,
        })
    }
    fn split(&mut self, bytes: u64) -> Result<Self, String> {
        self.bytes = self
            .bytes
            .checked_sub(bytes)
            .ok_or("Invalid resident reservation transfer")?;
        Ok(Self {
            ledger: self.ledger.clone(),
            bytes,
        })
    }
}
impl Drop for Reservation {
    fn drop(&mut self) {
        self.ledger.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

pub struct ResidentChannel {
    pub(crate) texture: wgpu::Texture,
    pub(crate) display_view: Option<wgpu::TextureView>,
    _reservation: Option<Arc<Reservation>>,
    contains_transparency: bool,
}
impl ResidentChannel {
    pub(super) fn new(gpu: &GpuContext, size: [u32; 2]) -> Result<Self, String> {
        let scope = gpu.error_scope("Resident canonical channel")?;
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Canonical resident material"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        scope.finish()?;
        Ok(Self {
            texture,
            display_view: None,
            _reservation: None,
            contains_transparency: false,
        })
    }
}
pub struct ResidentSet {
    pub resolution: [u32; 2],
    pub transparent: bool,
    pub channels: BTreeMap<Channel, Arc<ResidentChannel>>,
}
pub struct ResidentMaterial {
    pub generation: u64,
    pub revision: u64,
    pub sets: BTreeMap<u64, ResidentSet>,
    pub stats: EvaluationStats,
    gpu: GpuContext,
    readback_slots: Arc<AtomicU64>,
    budget: Arc<AtomicU64>,
}

fn channel_storage_bytes(size: [u32; 2]) -> Result<u64, String> {
    validate_resolution(size)?;
    let canonical = u64::from(size[0])
        .checked_mul(u64::from(size[1]))
        .and_then(|n| n.checked_mul(16))
        .ok_or("Resident storage size overflow")?;
    let mut level = size;
    let mut display = 0u64;
    loop {
        display = display
            .checked_add(u64::from(level[0]) * u64::from(level[1]) * 8)
            .ok_or("Resident storage size overflow")?;
        if level == [1, 1] {
            break;
        }
        level = level.map(|n| (n / 2).max(1));
    }
    canonical
        .checked_add(display)
        .ok_or_else(|| "Resident storage size overflow".into())
}

struct ResidentSetPlan<'a> {
    texture_set_id: u64,
    resolution: [u32; 2],
    dirty: Dirty,
    previous: Option<&'a ResidentSet>,
}
impl ResidentMaterial {
    pub fn matches(&self, generation: u64, revision: u64) -> bool {
        self.generation == generation && self.revision == revision
    }
}
impl GpuEvaluator {
    /// Preview dimensions are derived and never written back into authored state.
    pub fn evaluate_resident_preview(
        &mut self,
        project: &AssetProject,
        generation: u64,
        revision: u64,
        limit: u32,
        cancel: &dyn Fn() -> bool,
    ) -> Result<ResidentMaterial, String> {
        let mut preview = project.clone();
        let limit = limit.clamp(1, 2048);
        for set in &mut preview.texture_sets {
            let ratio =
                (f64::from(limit) / f64::from(set.resolution[0].max(set.resolution[1]))).min(1.);
            set.resolution = set
                .resolution
                .map(|value| (f64::from(value) * ratio).round().max(1.) as u32);
        }
        self.evaluate_resident(&preview, generation, revision, cancel)
    }
    /// Publishes only complete fenced sets. Cancellation never mutates a prior snapshot.
    pub fn evaluate_resident(
        &mut self,
        project: &AssetProject,
        generation: u64,
        revision: u64,
        cancel: &dyn Fn() -> bool,
    ) -> Result<ResidentMaterial, String> {
        project.validate(u64::MAX)?;
        let plans: Vec<_> = project
            .texture_sets
            .iter()
            .map(|set| ResidentSetPlan {
                texture_set_id: set.id,
                resolution: set.resolution,
                dirty: Dirty::full(set.resolution),
                previous: None,
            })
            .collect();
        self.evaluate_resident_planned(project, generation, revision, &plans, cancel)
    }
    fn evaluate_resident_planned(
        &mut self,
        project: &AssetProject,
        generation: u64,
        revision: u64,
        plans: &[ResidentSetPlan<'_>],
        cancel: &dyn Fn() -> bool,
    ) -> Result<ResidentMaterial, String> {
        let mut result = self.evaluate_resident_inner(project, generation, revision, plans, cancel);
        let optional_cache_failure = result.as_ref().err().is_some_and(|error| {
            error.starts_with("Material resources:")
                || error.starts_with("Paint layer tile:")
                || error.starts_with("Cached paint source copies:")
        });
        if optional_cache_failure && self.layer_tiles.budget() > 0 && !cancel() {
            let budget = self.layer_tiles.budget();
            self.layer_tiles.set_budget(0);
            self.layer_tiles.stats.fallbacks += 1;
            self.resident_resources = ResourceCache::default();
            result = self.evaluate_resident_inner(project, generation, revision, plans, cancel);
            self.layer_tiles.set_budget(budget);
        }
        if result.is_err() {
            // A failed allocation scope must not retain invalid GPU handles.
            self.resident_resources = ResourceCache::default();
        }
        result
    }
    fn evaluate_resident_inner(
        &mut self,
        project: &AssetProject,
        generation: u64,
        revision: u64,
        plans: &[ResidentSetPlan<'_>],
        cancel: &dyn Fn() -> bool,
    ) -> Result<ResidentMaterial, String> {
        let mut stages = crate::asset::runtime::PerformanceStages::new(Some(revision));
        project.validate(u64::MAX)?;
        stages.finish("resident_validation");
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        if plans.len() != project.texture_sets.len()
            || plans
                .iter()
                .zip(&project.texture_sets)
                .any(|(plan, set)| plan.texture_set_id != set.id)
        {
            return Err("Invalid resident set plan".into());
        }
        let bytes = plans.iter().try_fold(0u64, |total, plan| {
            if let Some(previous) = plan.previous
                && (previous.resolution != plan.resolution
                    || Channel::ALL
                        .iter()
                        .any(|c| !previous.channels.contains_key(c)))
            {
                return Err("Invalid prior resident material dimensions or channels".to_string());
            }
            let count = Channel::ALL
                .iter()
                .enumerate()
                .filter(|(i, _)| plan.dirty.channel_dirty(*i))
                .count() as u64;
            if count < 8 && plan.previous.is_none() {
                return Err("Clean resident channels require prior material".into());
            }
            let added = channel_storage_bytes(plan.resolution)?
                .checked_mul(count)
                .ok_or("Resident storage size overflow")?;
            total
                .checked_add(added)
                .ok_or_else(|| "Resident storage size overflow".into())
        })?;
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        let mut reservation = Reservation::acquire(&self.resident_budget, bytes, RESIDENT_BYTES)?;
        if bytes > 0 && self.resident_display.is_none() {
            self.resident_display = Some(Arc::new(DisplayPreparation::new(&self.gpu)?));
        }
        let display = self.resident_display.clone();
        let mut sets = BTreeMap::new();
        let mut stats = EvaluationStats::default();
        for plan in plans {
            if cancel() {
                return Err("Asset evaluation cancelled".into());
            }
            let mut channels = BTreeMap::new();
            if plan.dirty.is_empty() {
                channels = plan
                    .previous
                    .ok_or("Clean resident set requires prior material")?
                    .channels
                    .clone();
                stats.reused_sets += 1;
                stats.reused_channels += 8;
            } else {
                self.evaluate_target(
                    project,
                    plan.texture_set_id,
                    plan.resolution,
                    EvaluationReuse {
                        previous: None,
                        previous_resident: plan.previous,
                        dirty: &plan.dirty,
                        stats: &mut stats,
                        preparation: true,
                        trace_revision: Some(revision),
                    },
                    cancel,
                    Some(&mut channels),
                )?;
            }
            stages.finish("resident_target");
            for (channel, target) in &mut channels {
                if !plan.dirty.channel_dirty(*channel as usize) {
                    continue;
                }
                if cancel() {
                    return Err("Asset evaluation cancelled".into());
                }
                let target = Arc::get_mut(target).expect("unpublished resident channel");
                target._reservation = Some(Arc::new(
                    reservation.split(channel_storage_bytes(plan.resolution)?)?,
                ));
                target.contains_transparency = display
                    .as_ref()
                    .ok_or("Missing resident display preparation")?
                    .prepare(&self.gpu, target, *channel)?;
            }
            stages.finish("resident_display");
            let transparent = channels
                .get(&Channel::Opacity)
                .ok_or("Missing resident Opacity channel")?
                .contains_transparency;
            sets.insert(
                plan.texture_set_id,
                ResidentSet {
                    resolution: plan.resolution,
                    channels,
                    transparent,
                },
            );
        }
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        Ok(ResidentMaterial {
            generation,
            revision,
            sets,
            stats,
            gpu: self.gpu.clone(),
            readback_slots: self.resident_readbacks.clone(),
            budget: self.resident_budget.clone(),
        })
    }
}

#[derive(Clone)]
pub struct ResidentReadback {
    gpu: GpuContext,
}
pub struct ReadbackResult {
    pub generation: u64,
    pub revision: u64,
    pub texture_set_id: u64,
    pub region: [u32; 4],
    pub maps: BTreeMap<Channel, Arc<Pixels>>,
}
pub struct ReadbackJob {
    receiver: mpsc::Receiver<Result<ReadbackResult, String>>,
}
impl ReadbackJob {
    #[cfg(test)]
    pub(crate) fn from_test_receiver(
        receiver: mpsc::Receiver<Result<ReadbackResult, String>>,
    ) -> Self {
        Self { receiver }
    }

    pub fn poll(&self) -> Option<Result<ReadbackResult, String>> {
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("Readback worker disconnected".into()))
            }
        }
    }
    pub fn wait(self, timeout: Duration) -> Result<ReadbackResult, String> {
        self.receiver
            .recv_timeout(timeout)
            .map_err(|e| e.to_string())?
    }
}
impl ResidentReadback {
    pub fn new(gpu: GpuContext) -> Self {
        Self { gpu }
    }
    /// Top-left pixel region with exclusive right/bottom. Each job pins its source.
    /// Dropping a job receiver keeps resources pinned until its GPU fence completes.
    pub fn request(
        &self,
        snapshot: Arc<ResidentMaterial>,
        texture_set_id: u64,
        channels: &[Channel],
        region: [u32; 4],
    ) -> Result<ReadbackJob, String> {
        if self.gpu.device != snapshot.gpu.device {
            return Err("Resident snapshot belongs to another GPU device".into());
        }
        let set = snapshot
            .sets
            .get(&texture_set_id)
            .ok_or("Missing resident texture set")?;
        let [left, top, right, bottom] = region;
        if left >= right || top >= bottom || right > set.resolution[0] || bottom > set.resolution[1]
        {
            return Err("Readback region is outside resident texture set".into());
        }
        let unique: std::collections::BTreeSet<_> = channels.iter().copied().collect();
        if unique.is_empty()
            || unique.len() != channels.len()
            || channels.iter().any(|c| !set.channels.contains_key(c))
        {
            return Err("Readback needs unique available channels".into());
        }
        let pitch = ((right - left) * 16).div_ceil(256) * 256;
        let bytes = u64::from(pitch) * u64::from(bottom - top) * channels.len() as u64;
        if bytes > READBACK_BYTES {
            return Err("Readback exceeds the 8 MiB batch limit; request a smaller region".into());
        }
        let reservation = Reservation::acquire(&snapshot.readback_slots, 1, 2)?;
        let gpu = self.gpu.clone();
        let channels = channels.to_vec();
        let (sender, receiver) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("resident-readback".into())
            .spawn(move || {
                let result = read_region(
                    &gpu,
                    &snapshot,
                    texture_set_id,
                    &channels,
                    region,
                    pitch,
                    bytes,
                );
                // Completion consumers may immediately request another strip.
                // The fence has completed, so retire staging before publishing.
                drop(reservation);
                let _ = sender.send(result);
            })
            .map_err(|e| e.to_string())?;
        Ok(ReadbackJob { receiver })
    }
}

fn read_region(
    gpu: &GpuContext,
    snapshot: &ResidentMaterial,
    texture_set_id: u64,
    channels: &[Channel],
    region: [u32; 4],
    pitch: u32,
    bytes: u64,
) -> Result<ReadbackResult, String> {
    let [left, top, right, bottom] = region;
    let width = right - left;
    let height = bottom - top;
    let plane_bytes = u64::from(pitch) * u64::from(height);
    let scope = gpu.error_scope("Resident readback submission")?;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Bounded resident readback"),
        size: bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    for (index, channel) in channels.iter().enumerate() {
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &snapshot.sets[&texture_set_id].channels[channel].texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: left,
                    y: top,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: plane_bytes * index as u64,
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
    let submission = gpu.queue.submit([encoder.finish()]);
    let submission_status = scope.finish();
    let (sender, receiver) = mpsc::sync_channel(1);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
    gpu.device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: None,
        })
        .map_err(|e| e.to_string())?;
    submission_status?;
    receiver
        .recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let mut maps = BTreeMap::new();
    {
        let mapped = buffer.slice(..).get_mapped_range();
        for (index, channel) in channels.iter().enumerate() {
            let mut data = Vec::with_capacity((width * height * 4) as usize);
            for row in 0..height {
                let offset = (index as u64 * plane_bytes + u64::from(row * pitch)) as usize;
                data.extend_from_slice(bytemuck::cast_slice(
                    &mapped[offset..offset + (width * 16) as usize],
                ));
            }
            maps.insert(
                *channel,
                Arc::new(Pixels {
                    width: width as usize,
                    height: height as usize,
                    channels: 4,
                    bits: 8,
                    data,
                }),
            );
        }
    }
    buffer.unmap();
    Ok(ReadbackResult {
        generation: snapshot.generation,
        revision: snapshot.revision,
        texture_set_id,
        region,
        maps,
    })
}

pub(super) struct DisplayPreparation {
    pipeline: wgpu::ComputePipeline,
    mips: crate::app::material_view::MipGenerator,
}
impl DisplayPreparation {
    fn new(gpu: &GpuContext) -> Result<Self, String> {
        let scope = gpu.error_scope("Resident display pipeline")?;
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Unfiltered canonical display conversion"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: wgpu::TextureFormat::Rgba16Float,
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: false },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
        let pipeline_layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[&layout],
                push_constant_ranges: &[],
            });
        let module = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Resident display conversion"),
                source: wgpu::ShaderSource::Wgsl(include_str!("resident_display.wgsl").into()),
            });
        let pipeline = gpu
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            });
        let mips = crate::app::material_view::MipGenerator::new(&gpu.device);
        scope.finish()?;
        Ok(Self { pipeline, mips })
    }
    fn prepare(
        &self,
        gpu: &GpuContext,
        channel: &mut ResidentChannel,
        kind: Channel,
    ) -> Result<bool, String> {
        let scope = gpu.error_scope("Resident display preparation")?;
        let size = channel.texture.size();
        let display = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Resident linear display mips"),
            size,
            mip_level_count: size.width.max(size.height).ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let source = channel.texture.create_view(&Default::default());
        let target = display.create_view(&wgpu::TextureViewDescriptor {
            mip_level_count: Some(1),
            ..Default::default()
        });
        let status = gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Resident validation and opacity flags"),
                contents: &[0; 8],
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            });
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Resident scalar flags"),
            size: 8,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let config = gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&[
                    u32::from(kind.is_color()),
                    u32::from(kind == Channel::Opacity),
                    0,
                    0,
                ]),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&source),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&target),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: status.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: config.as_entire_binding(),
                },
            ],
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(size.width.div_ceil(8), size.height.div_ceil(8), 1);
        }
        encoder.copy_buffer_to_buffer(&status, 0, &readback, 0, 8);
        gpu.queue.submit([encoder.finish()]);
        self.mips.generate(gpu, &display, false);
        let submission = gpu.queue.submit([]);
        let submission_status = scope.finish();
        let (send, recv) = mpsc::sync_channel(1);
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = send.send(result);
            });
        gpu.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .map_err(|e| e.to_string())?;
        submission_status?;
        recv.recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let flags: Vec<u32> = bytemuck::cast_slice(&readback.slice(..).get_mapped_range()).to_vec();
        readback.unmap();
        if flags[0] != 0 {
            return Err("GPU produced non-finite resident samples".into());
        }
        channel.display_view = Some(display.create_view(&Default::default()));
        Ok(flags[1] != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reservations_reject_without_changing_usage_and_release_at_last_owner() {
        let ledger = Arc::new(AtomicU64::new(0));
        let first = Arc::new(Reservation::acquire(&ledger, 8, 16).unwrap());
        let pinned = first.clone();
        let second = Reservation::acquire(&ledger, 8, 16).unwrap();
        assert!(Reservation::acquire(&ledger, 1, 16).is_err());
        assert_eq!(ledger.load(Ordering::Acquire), 16);
        drop(first);
        assert_eq!(ledger.load(Ordering::Acquire), 16);
        drop(second);
        assert_eq!(ledger.load(Ordering::Acquire), 8);
        drop(pinned);
        assert_eq!(ledger.load(Ordering::Acquire), 0);
    }

    #[test]
    fn readback_slots_are_shared_and_bounded_to_two() {
        let slots = Arc::new(AtomicU64::new(0));
        let first = Reservation::acquire(&slots, 1, 2).unwrap();
        let second = Reservation::acquire(&slots, 1, 2).unwrap();
        assert!(Reservation::acquire(&slots, 1, 2).is_err());
        drop(first);
        let third = Reservation::acquire(&slots, 1, 2).unwrap();
        assert_eq!(slots.load(Ordering::Acquire), 2);
        drop((second, third));
        assert_eq!(slots.load(Ordering::Acquire), 0);
    }
}
