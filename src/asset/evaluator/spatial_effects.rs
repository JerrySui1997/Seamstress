//! Bounded, ordered layer passes. Only the halo-free inner tile is composited.
use super::*;

const INNER_PIXELS: u64 = (TILE as u64 + 2) * (TILE as u64 + 2);
const MAX_HALO: u32 = 256;
struct Entry {
    node: usize,
    mask: bool,
    raw_mode: u32,
    channels: u32,
    result_offset: u64,
    halo: [u32; 2],
    spatial: Vec<u8>,
}
pub(super) struct Filters {
    entries: Vec<Entry>,
    original_nodes: wgpu::Buffer,
    scratch: [wgpu::Buffer; 2],
    stage: wgpu::ComputePipeline,
    pub working_bytes: u64,
    pub result_bytes: u64,
}
impl Filters {
    pub fn new(
        gpu: &GpuContext,
        pipelines: &mut pipelines::Pipelines,
        program: &Program<'_>,
        resolution: [u32; 2],
        cancel: &dyn Fn() -> bool,
    ) -> Result<Option<Self>, String> {
        let mut entries = Vec::new();
        let mut maximum = [0; 2];
        let mut slots = 0;
        for (index, node) in program.nodes.iter().enumerate() {
            if cancel() {
                return Err("Mask filter preparation cancelled".into());
            }
            if node.kind[0] == 4 {
                continue;
            }
            for mask in [true, false] {
                let effect_index = if mask { 0 } else { 2 };
                let mut halo = [0_u32; 2];
                let mut spatial = Vec::new();
                for stage in 0..node.effects[effect_index + 1] {
                    let offset = node.effects[effect_index] as usize + stage as usize * 3;
                    let active = match program.data[offset][0] as u32 {
                        6..=9 => 1,
                        10 => 2,
                        _ => 0,
                    };
                    spatial.push(active);
                    if active != 0 {
                        for axis in 0..2 {
                            halo[axis] = halo[axis].saturating_add(
                                (program.data[offset + 1][axis] * resolution[axis] as f32).ceil()
                                    as u32,
                            );
                        }
                    }
                }
                if !spatial.iter().any(|active| *active != 0) {
                    continue;
                }
                if halo.iter().any(|radius| *radius > MAX_HALO) {
                    return Err("Ordered mask filters exceed a 256-texel halo; reduce radii or active spatial effects for this evaluation resolution".into());
                }
                for axis in 0..2 {
                    maximum[axis] = maximum[axis].max(halo[axis] + 1);
                }
                entries.push(Entry {
                    node: index,
                    mask,
                    raw_mode: if mask {
                        8
                    } else if node.kind[0] == 1 {
                        4
                    } else {
                        16
                    },
                    channels: node.kind[2],
                    result_offset: slots * INNER_PIXELS,
                    halo,
                    spatial,
                });
                slots += if mask { 1 } else { 2 };
            }
        }
        if entries.is_empty() {
            return Ok(None);
        }
        let dimensions =
            std::array::from_fn::<_, 2, _>(|axis| resolution[axis].min(TILE + 2 * maximum[axis]));
        let plane_bytes = u64::from(dimensions[0]) * u64::from(dimensions[1]) * 16;
        let result_bytes = slots * INNER_PIXELS * 16;
        let working_bytes =
            plane_bytes * 4 + program.nodes.len() as u64 * std::mem::size_of::<Node>() as u64;
        let limit = u64::from(gpu.device.limits().max_storage_buffer_binding_size)
            .min(gpu.device.limits().max_buffer_size);
        if plane_bytes * 2 > limit
            || result_bytes + 256 > limit
            || working_bytes + result_bytes > layer_tiles::BUDGET
        {
            return Err("Mask filter scratch exceeds the material budget; reduce filters or evaluation resolution".into());
        }
        let stage = pipelines.effect_stage(gpu, cancel)?;
        let scope = gpu.error_scope_cancellable("Mask filter scratch", cancel)?;
        let original_nodes = gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Original mask program"),
                contents: bytemuck::cast_slice(&program.nodes),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let scratch = std::array::from_fn(|_| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Ordered mask ping-pong"),
                size: plane_bytes * 2,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        });
        scope.finish()?;
        Ok(Some(Self {
            entries,
            original_nodes,
            scratch,
            stage,
            working_bytes,
            result_bytes,
        }))
    }
    pub fn composition_nodes(&self, original: &[Node], raw_bytes: u64) -> Vec<Node> {
        let mut nodes = original.to_vec();
        for entry in &self.entries {
            let index = if entry.mask { 0 } else { 2 };
            nodes[entry.node].effects[index] = (raw_bytes / 16 + entry.result_offset) as u32;
            nodes[entry.node].effects[index + 1] = NONE;
        }
        nodes
    }
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &self,
        gpu: &GpuContext,
        pipeline: &wgpu::ComputePipeline,
        buffers: [&wgpu::Buffer; 9],
        params: Params,
        raw_bytes: u64,
        raw_extent: u32,
        cancel: &dyn Fn() -> bool,
        stats: &mut EvaluationStats,
    ) -> Result<(), String> {
        let resolution = [params.size[0], params.size[1]];
        let [x, y, w, h] = params.tile;
        let inner_origin = [x.saturating_sub(1), y.saturating_sub(1)];
        let inner_end = [
            (x + w + 1).min(resolution[0]),
            (y + h + 1).min(resolution[1]),
        ];
        let inner_width = inner_end[0] - inner_origin[0];
        for entry in &self.entries {
            if cancel() {
                return Err("Mask filtering cancelled".into());
            }
            let derived_height = params.size[2] == 3 && params.info[0] & 2 != 0;
            if entry.channels & (1 << params.size[2]) == 0
                && !(derived_height && entry.channels & (1 << Channel::Height as u32) != 0)
            {
                continue;
            }
            let channels = if entry.mask {
                [8, 8]
            } else {
                [params.size[2], 4]
            };
            let count = if !entry.mask && params.size[2] == 3 && params.info[0] & 2 != 0 {
                2
            } else {
                1
            };
            for (plane, &channel) in channels[..count].iter().enumerate() {
                if !entry.mask && entry.channels & (1 << channel) == 0 {
                    continue;
                }
                let origin = [
                    x.saturating_sub(entry.halo[0] + 1),
                    y.saturating_sub(entry.halo[1] + 1),
                ];
                let end = [
                    (x + w + entry.halo[0] + 1).min(resolution[0]),
                    (y + h + entry.halo[1] + 1).min(resolution[1]),
                ];
                let dimensions = [end[0] - origin[0], end[1] - origin[1]];
                let bytes = u64::from(dimensions[0]) * u64::from(dimensions[1]) * 16;
                let mut raw_buffers = buffers;
                raw_buffers[1] = &self.original_nodes;
                raw_buffers[8] = &self.scratch[1];
                for top in (origin[1]..end[1]).step_by(raw_extent as usize) {
                    for left in (origin[0]..end[0]).step_by(raw_extent as usize) {
                        let size = [raw_extent.min(end[0] - left), raw_extent.min(end[1] - top)];
                        let mut raw = params;
                        raw.size[2] = channel;
                        raw.tile = [left, top, size[0], size[1]];
                        raw.info[0] =
                            (params.info[0] & 1) | entry.raw_mode | ((entry.node as u32) << 8);
                        dispatch(
                            gpu,
                            pipeline,
                            raw_buffers,
                            raw,
                            |encoder| {
                                for row in 0..size[1] {
                                    let target = (u64::from(top - origin[1] + row)
                                        * u64::from(dimensions[0])
                                        + u64::from(left - origin[0]))
                                        * 16;
                                    encoder.copy_buffer_to_buffer(
                                        buffers[6],
                                        u64::from(row * size[0]) * 16,
                                        &self.scratch[0],
                                        target,
                                        u64::from(size[0]) * 16,
                                    );
                                }
                            },
                            cancel,
                            stats,
                        )?;
                    }
                }
                let mut current = 0;
                for (stage, &spatial) in entry.spatial.iter().enumerate() {
                    for axis in 0..if spatial == 1 { 2 } else { 1 } {
                        let next = 1 - current;
                        let mut stage_buffers = buffers;
                        stage_buffers[1] = &self.original_nodes;
                        stage_buffers[6] = &self.scratch[next];
                        stage_buffers[8] = &self.scratch[current];
                        let mut pass = params;
                        pass.size[2] = channel;
                        pass.tile = [origin[0], origin[1], dimensions[0], dimensions[1]];
                        pass.info[0] = (params.info[0] & 1)
                            | ((entry.node as u32) << 8)
                            | ((stage as u32) << 24)
                            | if axis == 1 { 64 } else { 0 };
                        dispatch(
                            gpu,
                            &self.stage,
                            stage_buffers,
                            pass,
                            |encoder| {
                                if spatial == 1 && axis == 0 {
                                    encoder.copy_buffer_to_buffer(
                                        &self.scratch[current],
                                        0,
                                        &self.scratch[next],
                                        bytes,
                                        bytes,
                                    );
                                }
                            },
                            cancel,
                            stats,
                        )?;
                        current = next;
                    }
                }
                let scope =
                    gpu.error_scope_cancellable("Filtered mask tile publication", cancel)?;
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                let target = raw_bytes + (entry.result_offset + plane as u64 * INNER_PIXELS) * 16;
                for row in 0..inner_end[1] - inner_origin[1] {
                    let source = (u64::from(inner_origin[1] - origin[1] + row)
                        * u64::from(dimensions[0])
                        + u64::from(inner_origin[0] - origin[0]))
                        * 16;
                    encoder.copy_buffer_to_buffer(
                        &self.scratch[current],
                        source,
                        buffers[8],
                        target + u64::from(row * inner_width) * 16,
                        u64::from(inner_width) * 16,
                    );
                }
                let submission = gpu.queue.submit([encoder.finish()]);
                stats.tile_submissions += 1;
                let status = scope.finish();
                gpu.device
                    .poll(wgpu::PollType::Wait {
                        submission_index: Some(submission),
                        timeout: None,
                    })
                    .map_err(|error| error.to_string())?;
                status?;
            }
        }
        if cancel() {
            return Err("Mask filtering cancelled".into());
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch(
    gpu: &GpuContext,
    pipeline: &wgpu::ComputePipeline,
    buffers: [&wgpu::Buffer; 9],
    params: Params,
    copy: impl FnOnce(&mut wgpu::CommandEncoder),
    cancel: &dyn Fn() -> bool,
    stats: &mut EvaluationStats,
) -> Result<(), String> {
    if cancel() {
        return Err("Mask filtering cancelled".into());
    }
    let scope = gpu.error_scope_cancellable("Ordered mask filter pass", cancel)?;
    let entries = buffers
        .iter()
        .enumerate()
        .map(|(i, buffer)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: buffer.as_entire_binding(),
        })
        .collect::<Vec<_>>();
    let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Mask filter resources"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    });
    gpu.queue
        .write_buffer(buffers[0], 0, bytemuck::bytes_of(&params));
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(params.tile[2].div_ceil(8), params.tile[3].div_ceil(8), 1);
    }
    copy(&mut encoder);
    let submission = gpu.queue.submit([encoder.finish()]);
    stats.tile_submissions += 1;
    let status = scope.finish();
    gpu.device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: None,
        })
        .map_err(|error| error.to_string())?;
    status?;
    if cancel() {
        return Err("Mask filtering cancelled".into());
    }
    Ok(())
}
