//! Ordered warm copies/composition. Shader parameters and arithmetic are unchanged.
use super::*;
#[cfg(test)]
mod budget_tests;
#[cfg(test)]
mod tests;

pub(super) const MAX_TILES: usize = 8;
const MAX_PARAMS: u64 = 64 * 1024;
const MAX_COPIES: u32 = 4096;

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Encoding,
    Upload,
    Submitted,
    Drained,
    Retired,
}
#[cfg(test)]
type EventHook = Box<dyn Fn(Event)>;
#[cfg(test)]
thread_local! { static EVENTS: std::cell::RefCell<Option<EventHook>> = std::cell::RefCell::new(None); }
#[cfg(test)]
fn event(value: Event) {
    EVENTS.with(|hook| {
        if let Some(hook) = hook.borrow().as_ref() {
            hook(value);
        }
    });
}

#[derive(Clone, Copy)]
pub(super) struct Limits {
    stride: u64,
    tiles: usize,
}
impl Limits {
    pub fn new(limits: &wgpu::Limits) -> Option<Self> {
        let alignment = u64::from(limits.min_uniform_buffer_offset_alignment).max(1);
        let stride = 48u64.checked_add(alignment - 1)? / alignment * alignment;
        let tiles = MAX_TILES.min((MAX_PARAMS.min(limits.max_buffer_size) / stride) as usize);
        (tiles != 0 && limits.max_uniform_buffer_binding_size >= 48)
            .then_some(Self { stride, tiles })
    }
    pub fn bytes(self) -> u64 {
        self.stride * self.tiles as u64
    }
}

struct Tile {
    params: Params,
    sources: Vec<(usize, wgpu::Buffer)>,
}
pub(super) enum Push {
    Queued,
    Flush,
    Cold,
}
pub(super) struct Batch<'a> {
    lease: layer_tiles::WarmReadLease<'a>,
    limits: Limits,
    tiles: Vec<Tile>,
    work: u64,
    copies: u32,
}
impl<'a> Batch<'a> {
    pub fn new(lease: layer_tiles::WarmReadLease<'a>, limits: Limits) -> Self {
        Self {
            lease,
            limits,
            tiles: Vec::new(),
            work: 0,
            copies: 0,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }
    pub fn push(
        &mut self,
        params: Params,
        keys: &[(usize, layer_tiles::Key)],
        work: u64,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Push, String> {
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        if keys.iter().any(|(_, key)| !self.lease.contains(key)) {
            return Ok(Push::Cold);
        }
        let copies = keys.len() as u32
            + if params.tile[2] & 15 == 0 {
                1
            } else {
                params.tile[3]
            };
        if self.tiles.len() == self.limits.tiles
            || self.work.saturating_add(work) > MAX_DISPATCH_STAMP_WORK
            || self.copies.saturating_add(copies) > MAX_COPIES
        {
            return Ok(if self.is_empty() {
                Push::Cold
            } else {
                Push::Flush
            });
        }
        let mut sources = Vec::with_capacity(keys.len());
        for (index, key) in keys {
            if cancel() {
                return Err("Asset evaluation cancelled".into());
            }
            sources.push((
                *index,
                self.lease.get(key).expect("warm lease prevents eviction"),
            ));
        }
        self.tiles.push(Tile { params, sources });
        self.work += work;
        self.copies += copies;
        Ok(Push::Queued)
    }
    pub fn flush(
        self,
        gpu: &GpuContext,
        resources: &Resources<'_>,
        arena: &wgpu::Buffer,
        stats: &mut EvaluationStats,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        if self.is_empty() {
            return Ok(());
        }
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        let scope = gpu.error_scope_cancellable("Cached paint source copies", cancel)?;
        let mut bytes = vec![0u8; self.tiles.len() * self.limits.stride as usize];
        let mut binds = Vec::with_capacity(self.tiles.len());
        for (slot, tile) in self.tiles.iter().enumerate() {
            if cancel() {
                return Err("Asset evaluation cancelled".into());
            }
            let offset = slot * self.limits.stride as usize;
            bytes[offset..offset + 48].copy_from_slice(bytemuck::bytes_of(&tile.params));
            let mut entries = vec![wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: arena,
                    offset: offset as u64,
                    size: wgpu::BufferSize::new(48),
                }),
            }];
            entries.extend(resources.buffers.iter().enumerate().map(|(i, b)| {
                wgpu::BindGroupEntry {
                    binding: i as u32 + 1,
                    resource: b.as_entire_binding(),
                }
            }));
            binds.push(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Immutable warm tile params"),
                layout: &resources.pipeline.get_bind_group_layout(0),
                entries: &entries,
            }));
        }
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        for (tile, bind) in self.tiles.iter().zip(&binds) {
            #[cfg(test)]
            event(Event::Encoding);
            encode(
                &mut encoder,
                resources,
                bind,
                &tile.params,
                &tile.sources,
                cancel,
            )?;
        }
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        // Queue writes retain staging until a submit. Do all cancellable work
        // first, then upload/submit without any early-return window.
        #[cfg(test)]
        event(Event::Upload);
        gpu.queue.write_buffer(arena, 0, &bytes);
        let submission = gpu.queue.submit([encoder.finish()]);
        #[cfg(test)]
        event(Event::Submitted);
        stats.tile_submissions += 1;
        let status = scope.finish();
        let (fence, drain_status) = if status.is_err() {
            // Rejected command buffers may leave a Queue::write_buffer upload
            // pending. An empty successful submit starts/owns that upload.
            let scope = gpu
                .error_scope("Cached paint source retirement")
                .map_err(|error| {
                    format!(
                        "{}; upload retirement: {error}",
                        status.as_ref().unwrap_err()
                    )
                })?;
            let drain = gpu.queue.submit([]);
            stats.tile_submissions += 1;
            #[cfg(test)]
            event(Event::Drained);
            let drained = scope.finish();
            (drained.is_ok().then_some(drain), drained)
        } else {
            (Some(submission), Ok(()))
        };
        let waited = gpu
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: fence,
                timeout: None,
            })
            .map_err(|e| e.to_string());
        #[cfg(test)]
        event(Event::Retired);
        if let Err(original) = status {
            if let Err(error) = drain_status.and(waited) {
                return Err(format!("{original}; upload retirement: {error}"));
            }
            return Err(original);
        }
        drain_status?;
        waited?;
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        Ok(())
    }
}

pub(super) fn copy_output(
    encoder: &mut wgpu::CommandEncoder,
    output: &wgpu::Buffer,
    target: &wgpu::Texture,
    params: &Params,
    cancel: &dyn Fn() -> bool,
) -> Result<u32, String> {
    let [x, y, w, h] = params.tile;
    // RGBA32F rows align to256 bytes at every16 pixels (Rust1.88 compatible).
    let rows = if w & 15 == 0 { h } else { 1 };
    let mut copies = 0;
    for row in (0..h).step_by(rows as usize) {
        if row % 64 == 0 && cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: output,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: u64::from(row * w) * 16,
                    bytes_per_row: (rows > 1).then_some(w * 16),
                    rows_per_image: None,
                },
            },
            wgpu::TexelCopyTextureInfo {
                texture: target,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x,
                    y: y + row,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: w,
                height: rows,
                depth_or_array_layers: 1,
            },
        );
        copies += 1;
    }
    Ok(copies)
}

pub(super) struct Resources<'a> {
    pub pipeline: &'a wgpu::ComputePipeline,
    pub buffers: [&'a wgpu::Buffer; 8],
    pub target: &'a wgpu::Texture,
}

pub(super) fn encode(
    encoder: &mut wgpu::CommandEncoder,
    resources: &Resources<'_>,
    bind: &wgpu::BindGroup,
    params: &Params,
    sources: &[(usize, wgpu::Buffer)],
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let [_, _, w, h] = params.tile;
    let bytes = u64::from(w * h) * 16;
    for (index, buffer) in sources {
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        encoder.copy_buffer_to_buffer(
            buffer,
            0,
            resources.buffers[7],
            *index as u64 * bytes,
            bytes,
        );
    }
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(resources.pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
    }
    copy_output(
        encoder,
        resources.buffers[5],
        resources.target,
        params,
        cancel,
    )?;
    Ok(())
}
