## New file src/asset/evaluator.rs
```
//! Deterministic tile-local GPU material compositor. Authored state stays in AssetProject.
use super::*;
use crate::{
    gpu::{GpuContext, wgpu},
    pixels::Pixels,
};
use bytemuck::{Pod, Zeroable};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use wgpu::util::DeviceExt;
const NONE: u32 = u32::MAX;
const TILE: u32 = 256;
const MAX_RESOURCE_BYTES: usize = 128 * 1024 * 1024;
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
}
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Stamp {
    // UV or world point, pressure. Surface stamps retain a world normal.
    point: [f32; 4],
    normal: [f32; 4],
    uv: [f32; 4],
}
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
pub struct GpuEvaluator {
    gpu: GpuContext,
    pipeline: wgpu::ComputePipeline,
}
impl GpuEvaluator {
    pub fn new(gpu: GpuContext) -> Result<Self, String> {
        gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Asset material evaluation"),
                source: wgpu::ShaderSource::Wgsl(include_str!("evaluate.wgsl").into()),
            });
        let pipeline = gpu
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Asset tiles"),
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            });
        if let Some(e) = pollster::block_on(gpu.device.pop_error_scope()) {
            return Err(format!("Material shader: {e}"));
        }
        Ok(Self { gpu, pipeline })
    }
    pub fn evaluate_set(
        &mut self,
        project: &AssetProject,
        texture_set_id: u64,
        resolution: [u32; 2],
        cancel: &dyn Fn() -> bool,
    ) -> Result<EvaluatedSet, String> {
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        // Validate even for direct engine clients, without relying on the session adapter.
        project.validate(u64::MAX)?;
        validate_resolution(resolution)?;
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
        let mut program = Program::new(project, cancel)?;
        program.children(set, None, cancel)?;
        let surface_required = program.nodes.iter().any(|n| n.mask[2] != 0)
            || program.stamps.iter().any(|s| s.uv[3] > 0.5);
        let height_required = program.nodes.iter().any(|n| {
            (n.kind[2] & (1 << 4)) != 0
                && ((n.kind[0] == 0 && n.values[4][0] != 0.)
                    || (n.kind[0] == 2 && n.images[1][0] != NONE))
        }) || program
            .strokes
            .iter()
            .any(|s| s.channels[0] & (1 << 4) != 0 && s.values[4][0] != 0.);
        let flags = u32::from(surface_required) | (u32::from(height_required) << 1);
        let limits = self.gpu.device.limits();
        let storage = |bytes: &[u8], label| -> Result<wgpu::Buffer, String> {
            if bytes.len() > limits.max_storage_buffer_binding_size as usize
                || bytes.len() as u64 > limits.max_buffer_size
            {
                return Err(format!("{label} exceeds GPU buffer limit"));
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
        let nodes = storage(bytemuck::cast_slice(&program.nodes), "Material program")?;
        let strokes = storage(bytemuck::cast_slice(&program.strokes), "Recorded strokes")?;
        let stamps = storage(bytemuck::cast_slice(&program.stamps), "Brush stamps")?;
        let data = storage(
            bytemuck::cast_slice(&program.data),
            "Immutable image resources",
        )?;
        let triangles = storage(bytemuck::cast_slice(&program.triangles), "UV geometry")?;
        let output = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Material tile"),
            size: u64::from(TILE * TILE) * 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Material tile readback"),
            size: u64::from(TILE * TILE) * 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Material tile parameters"),
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let buffers = [
            &uniform, &nodes, &strokes, &stamps, &data, &triangles, &output,
        ];
        let entries = buffers
            .iter()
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
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
        let mut maps = BTreeMap::new();
        for (channel_index, channel) in Channel::ALL.into_iter().enumerate() {
            let mut pixels = vec![0.; resolution[0] as usize * resolution[1] as usize * 4];
            for y in (0..resolution[1]).step_by(TILE as usize) {
                for x in (0..resolution[0]).step_by(TILE as usize) {
                    if cancel() {
                        return Err("Asset evaluation cancelled".into());
                    }
                    let w = TILE.min(resolution[0] - x);
                    let h = TILE.min(resolution[1] - y);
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
                    self.gpu
                        .queue
                        .write_buffer(&uniform, 0, bytemuck::bytes_of(&params));
                    let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
                    {
                        let mut pass = encoder.begin_compute_pass(&Default::default());
                        pass.set_pipeline(&self.pipeline);
                        pass.set_bind_group(0, &bind, &[]);
                        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
                    }
                    let bytes = u64::from(w * h) * 16;
                    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, bytes);
                    let submission = self.gpu.queue.submit([encoder.finish()]);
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
                            let target =
                                ((y as usize + row) * resolution[0] as usize + x as usize) * 4;
                            pixels[target..target + w as usize * 4].copy_from_slice(
                                &floats[row * w as usize * 4..(row + 1) * w as usize * 4],
                            );
                        }
                    }
                    readback.unmap();
                }
            }
            if pixels.iter().any(|v| !v.is_finite()) {
                return Err(format!("GPU produced non-finite {} samples", channel.key()));
            }
            // Asset maps permit 1px axes (unlike legacy source-image authoring).
            // Storage size was checked above; this loop is validation, not processing.
            maps.insert(
                channel,
                Arc::new(Pixels {
                    width: resolution[0] as usize,
                    height: resolution[1] as usize,
                    channels: 4,
                    bits: 8,
                    data: pixels,
                }),
            );
        }
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        Ok(EvaluatedSet {
            texture_set_id,
            resolution,
            maps,
        })
    }
}
struct Program<'a> {
    project: &'a AssetProject,
    nodes: Vec<Node>,
    strokes: Vec<StrokeGpu>,
    stamps: Vec<Stamp>,
    data: Vec<[f32; 4]>,
    images: HashMap<String, u32>,
    triangles: Vec<TriangleGpu>,
    components: Vec<u32>,
}
impl<'a> Program<'a> {
    fn new(project: &'a AssetProject, cancel: &dyn Fn() -> bool) -> Result<Self, String> {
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
                    normals: v.map(|v| [v.normal[0], v.normal[1], v.normal[2], 0.]),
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
            nodes: vec![],
            strokes: vec![],
            stamps: vec![],
            data,
            images: HashMap::new(),
            triangles,
            components,
        })
    }
    fn image(&mut self, key: Option<&str>) -> Result<u32, String> {
        let Some(key) = key else { return Ok(NONE) };
        if let Some(&id) = self.images.get(key) {
            return Ok(id);
        }
        let resource = self
            .project
            .resources
            .get(key)
            .ok_or("Missing image resource")?;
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
        if self.data.len() * 16 + needed > MAX_RESOURCE_BYTES {
            return Err("Decoded image resources exceed 128 MiB".into());
        }
        let mut reader = image::ImageReader::new(std::io::Cursor::new(resource.bytes.as_slice()))
            .with_guessed_format()
            .map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(MAX_RESOURCE_BYTES as u64);
        reader.limits(limits);
        let image = reader
            .decode()
            .map_err(|e| format!("Image resource {}: {e}", resource.name))?
            .into_rgba32f();
        let (w, h) = image.dimensions();
        validate_resolution([w, h])?;
        let needed = (w as usize * h as usize + 1) * 16;
        if self.data.len() * 16 + needed > MAX_RESOURCE_BYTES {
            return Err("Decoded image resources exceed 128 MiB".into());
        }
        let id = self.data.len() as u32;
        self.data.push([(id + 1) as f32, w as f32, h as f32, 0.]);
        self.data
            .extend_from_slice(image.as_raw().as_chunks::<4>().0);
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
            let mut node = Node::zeroed();
            node.config[0] = layer.opacity;
            node.kind[1] = match layer.blend {
                BlendMode::Normal => 0,
                BlendMode::Multiply => 1,
                BlendMode::Add => 2,
                BlendMode::Screen => 3,
                BlendMode::Overlay => 4,
            };
            for (c, v) in &layer.channels {
                node.values[*c as usize] = *v;
                node.kind[2] |= 1 << (*c as u32);
            }
            node.mask[0] = self.image(layer.mask.image.as_deref())?;
            node.mask[3] = u32::from(layer.mask.inverted);
            if let Some(id) = layer.mask.selection {
                let s = self
                    .project
                    .selections
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or("Unknown selection")?;
                if self.data.len().saturating_add(s.triangles.len()) > MAX_RESOURCE_BYTES / 16 {
                    return Err("Selections and image resources exceed 128 MiB".into());
                }
                node.mask[1] = self.data.len() as u32;
                node.mask[2] = s.triangles.len() as u32;
                for &index in &s.triangles {
                    self.data.push([index as f32, 0., 0., 0.]);
                }
                if s.triangles.is_empty() {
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
                MaterialOperation::Paint { strokes } => {
                    validate_replay(strokes)?;
                    node.kind[0] = 1;
                    node.strokes[0] = self.strokes.len() as u32;
                    for s in strokes {
                        self.stroke(s, cancel)?;
                    }
                    node.strokes[1] = self.strokes.len() as u32 - node.strokes[0];
                }
                MaterialOperation::Projection {
                    images,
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
            }
            self.nodes.push(node);
            if matches!(layer.operation, MaterialOperation::Group) {
                self.children(set, Some(layer.id), cancel)?;
                node.kind[0] = 5;
                self.nodes.push(node);
            }
        }
        Ok(())
    }
    fn stroke(&mut self, s: &Stroke, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        let mut g = StrokeGpu::zeroed();
        g.range = [
            self.stamps.len() as u32,
            0,
            match s.mode {
                PaintMode::Paint => 0,
                PaintMode::Erase => 1,
                PaintMode::Clone => 2,
            },
            self.image(s.brush.alpha.as_deref())?,
        ];
        g.config = [
            s.brush.hardness,
            s.brush.opacity,
            s.brush.flow,
            s.brush.angle,
        ];
        g.clone_data = [s.clone_offset[0], s.clone_offset[1], 0., 0.];
        for (c, v) in &s.brush.channels {
            g.values[*c as usize] = *v;
            g.channels[0] |= 1 << (*c as u32);
        }
        let mut points = Vec::new();
        let (surface, radius) = match &s.path {
            StrokePath::Uv { points: p } => {
                for p in p {
                    points.push(Stamp {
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
            StrokePath::Surface {
                mesh_hash,
                points: p,
                radius_world,
            } => {
                for p in p {
                    let hit =
                        self.project
                            .mesh
                            .surface_point(mesh_hash, p.triangle, p.barycentric)?;
                    points.push(Stamp {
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
        let mut emit = |mut p: Stamp, stamps: &mut Vec<Stamp>| -> Result<(), String> {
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
            let angle =
                s.brush.angle + (random() * 2. - 1.) * std::f32::consts::PI * s.brush.angle_jitter;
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
        emit(points[0], &mut self.stamps)?;
        let mut until = spacing;
        for pair in points.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if surface && a.uv[2] != b.uv[2] {
                emit(b, &mut self.stamps)?;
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
                emit(p, &mut self.stamps)?;
                d += spacing;
            }
            until = d - distance;
        }
        g.range[1] = self.stamps.len() as u32 - g.range[0];
        self.strokes.push(g);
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

```

## New file src/asset/evaluate.wgsl
```
struct Node  {
    values:array<vec4<f32>,8>,kind:vec4<u32>,config:vec4<f32>,projection:vec4<f32>,images:array<vec4<u32>,2>,mask:vec4<u32>,strokes:vec4<u32>
}
struct Stroke  {
    values:array<vec4<f32>,8>,range:vec4<u32>,config:vec4<f32>,clone_data:vec4<f32>,channels:vec4<u32>
}
struct Stamp  {
    point:vec4<f32>,normal:vec4<f32>,uv:vec4<f32>
}
struct Triangle  {
    positions:array<vec4<f32>,3>,uvs:array<vec4<f32>,3>,normals:array<vec4<f32>,3>
}
struct Params  {
    size:vec4<u32>,tile:vec4<u32>,info:vec4<u32>
}
@group(0) @binding(0) var<uniform> params:Params;
@group(0) @binding(1) var<storage,read> nodes:array<Node>;
@group(0) @binding(2) var<storage,read> strokes:array<Stroke>;
@group(0) @binding(3) var<storage,read> stamps:array<Stamp>;
@group(0) @binding(4) var<storage,read> data:array<vec4<f32>>;
@group(0) @binding(5) var<storage,read> triangles:array<Triangle>;
@group(0) @binding(6) var<storage,read_write> output:array<vec4<f32>>;
const NONE=0xffffffffu;
fn decode(v:vec3<f32>)->vec3<f32> {
    return select(v/12.92,pow((v+vec3(0.055))/1.055,vec3(2.4)),v>vec3(0.04045));
}
fn encode(v:vec3<f32>)->vec3<f32> {
    return select(v*12.92,1.055*pow(max(v,vec3(0.)),vec3(1./2.4))-vec3(0.055),v>vec3(0.0031308));
}
fn color(c:u32)->bool {
    return c==0u || c==6u;
}
fn work(v:vec4<f32>,c:u32)->vec4<f32> {
    if color(c) {
        return vec4(decode(v.rgb),v.a);
    }
    return v;
}
fn initial(c:u32)->vec3<f32> {
    switch c {
        case 0u: {
            return decode(vec3(0.5));
        }
        case 1u: {
            return vec3(0.65);
        }
        case 3u: {
            return vec3(0.,0.,1.);
        }
        case 5u,7u: {
            return vec3(1.);
        }
        default: {
            return vec3(0.);
        }
    }
}
fn image_at(id:u32,uv:vec2<f32>,repeat:bool,c:u32)->vec4<f32> {
    if id==NONE {
        return vec4(1.);
    }
    if !repeat && (any(uv<vec2(0.)) || any(uv>vec2(1.))) {
        return vec4(0.);
    }
    let header=data[id];
    let size=vec2<i32>(header.yz);
    let p=vec2(uv.x,1.-uv.y)*header.yz-vec2(0.5);
    let base=vec2<i32>(floor(p));
    let f=fract(p);
    var samples:array<vec4<f32>,4>;
    for(var i=0u;i<4u;i++) {
        var q=base+vec2<i32>(i32(i%2u),i32(i/2u));
        if repeat {
            q=((q%size)+size)%size;
        }
        else {
            q=clamp(q,vec2(0),size-vec2(1));
        }
        samples[i]=work(data[u32(header.x)+u32(q.y*size.x+q.x)],c);
    }
    return mix(mix(samples[0],samples[1],f.x),mix(samples[2],samples[3],f.x),f.y);
}
struct Surface  {
    position:vec3<f32>,normal:vec3<f32>,triangle:u32,component:u32,du:vec3<f32>,dv:vec3<f32>
}
fn surface(uv:vec2<f32>)->Surface {
    var hit:Surface;
    hit.triangle=NONE;
    hit.component=NONE;
    hit.normal=vec3(0.,0.,1.);
    hit.du=vec3(1.,0.,0.);
    hit.dv=vec3(0.,1.,0.);
    let bin=vec2<u32>(clamp(floor(uv*f32(params.info.w)),vec2(0.),vec2(f32(params.info.w-1u))));
    let header=data[params.info.z+bin.y*params.info.w+bin.x];
    for(var j=0u;j<u32(header.y);j++) {
        let i=u32(data[u32(header.x)+j].x);
        let t=triangles[i];
        if u32(t.uvs[0].z)!=params.info.y {
            continue;
        }
        let a=t.uvs[0].xy;
        let b=t.uvs[1].xy-a;
        let c=t.uvs[2].xy-a;
        let p=uv-a;
        let det=b.x*c.y-b.y*c.x;
        if abs(det)<1e-12 {
            continue;
        }
        let v=(p.x*c.y-p.y*c.x)/det;
        let w=(b.x*p.y-b.y*p.x)/det;
        let u=1.-v-w;
        if min(u,min(v,w)) < -0.000001 {
            continue;
        }
        hit.position=t.positions[0].xyz*u+t.positions[1].xyz*v+t.positions[2].xyz*w;
        hit.normal=normalize(t.normals[0].xyz*u+t.normals[1].xyz*v+t.normals[2].xyz*w);
        hit.triangle=u32(t.uvs[0].w);
        hit.component=u32(t.positions[0].w);
        let e1=t.positions[1].xyz-t.positions[0].xyz;
        let e2=t.positions[2].xyz-t.positions[0].xyz;
        hit.du=(e1*c.y-e2*b.y)/det;
        hit.dv=(e2*b.x-e1*c.x)/det;
        break;
    }
    return hit;
}
fn rnm(a:vec3<f32>,b:vec3<f32>)->vec3<f32> {
    let t=a+vec3(0.,0.,1.);
    let u=b*vec3(-1.,-1.,1.);
    return normalize(t*dot(t,u)/max(t.z,0.00001)-u);
}
// Straight-alpha source-over. Group accumulators begin transparent, unlike root.
fn composite(dst:vec4<f32>,src:vec4<f32>,mode:u32,c:u32)->vec4<f32> {
    let alpha=src.a+dst.a*(1.-src.a);
    if alpha<1e-8 {
        return vec4(0.);
    }
    var value=src.rgb;
    switch mode {
        case 1u: {
            value=dst.rgb*src.rgb;
        }
        case 2u: {
            value=dst.rgb+src.rgb;
        }
        case 3u: {
            value=vec3(1.)-(vec3(1.)-dst.rgb)*(vec3(1.)-src.rgb);
        }
        case 4u: {
            value=select(2.*dst.rgb*src.rgb,vec3(1.)-2.*(vec3(1.)-dst.rgb)*(vec3(1.)-src.rgb),dst.rgb>vec3(0.5));
        }
        default: {
        }
    }
    if c==3u {
        value=rnm(select(vec3(0.,0.,1.),normalize(dst.rgb),dst.a>0.),normalize(src.rgb));
    }
    let rgb=(src.rgb*src.a*(1.-dst.a)+value*src.a*dst.a+dst.rgb*dst.a*(1.-src.a))/alpha;
    return vec4(rgb,alpha);
}
fn stroke_coverage(s:Stroke,uv:vec2<f32>,hit:Surface)->f32 {
    var coverage=0.;
    for(var i=0u;i<s.range.y;i++) {
        let stamp=stamps[s.range.x+i];
        let pressure=stamp.point.w;
        if pressure<=0. {
            continue;
        }
        var local:vec2<f32>;
        if stamp.uv.w>0.5 {
            if hit.triangle==NONE || hit.component!=u32(stamp.uv.z) || dot(hit.normal,normalize(stamp.normal.xyz))<=0.1 {
                continue;
            }
            let delta=hit.position-stamp.point.xyz;
            let n=normalize(stamp.normal.xyz);
            let depth=abs(dot(delta,n));
            let radius=stamp.normal.w*pressure;
            if depth>radius*0.25 {
                continue;
            }
            let tangent=normalize(select(cross(n,vec3(0.,1.,0.)),cross(n,vec3(1.,0.,0.)),abs(n.x)<0.8));
            let bitangent=cross(n,tangent);
            let d=vec2(dot(delta,tangent),dot(delta,bitangent))/radius;
            let angle=stamp.uv.x;
            local=vec2(cos(angle)*d.x+sin(angle)*d.y,-sin(angle)*d.x+cos(angle)*d.y);
        }
        else {
            let d=(uv-stamp.point.xy)/(stamp.uv.xy*pressure);
            let angle=stamp.normal.x;
            local=vec2(cos(angle)*d.x+sin(angle)*d.y,-sin(angle)*d.x+cos(angle)*d.y);
        }
        let distance=length(local);
        if distance>=1. {
            continue;
        }
        let feather=1.-smoothstep(s.config.x,1.,distance);
        let alpha=image_at(s.range.w,local*0.5+vec2(0.5),false,8u).r;
        let amount=feather*alpha*s.config.z*pressure;
        coverage=coverage+(1.-coverage)*amount;
    }
    return coverage*s.config.y;
}
// Explicit bounded call stack evaluates clone sources from the immutable prefix
// before that stroke. No sample can see partially written destination pixels.
fn painted(start:u32,count:u32,uv:vec2<f32>,hit:Surface,c:u32,mask:bool)->vec4<f32> {
    var values:array<vec4<f32>,17>;
    var coordinates:array<vec2<f32>,17>;
    var indices:array<u32,17>;
    var ends:array<u32,17>;
    var coverages:array<f32,17>;
    var hits:array<Surface,17>;
    var depth=0u;
    coordinates[0]=uv;
    indices[0]=0u;
    ends[0]=count;
    hits[0]=hit;
    loop {
        if indices[depth]>=ends[depth] {
            let result=values[depth];
            if depth==0u {
                return result;
            }
            depth--;
            var source=result;
            source.a*=coverages[depth];
            values[depth]=composite(values[depth],source,0u,c);
            continue;
        }
        let index=indices[depth];
        indices[depth]++;
        let s=strokes[start+index];
        if !mask && (s.channels.x&(1u<<c))==0u {
            continue;
        }
        let coverage=stroke_coverage(s,coordinates[depth],hits[depth]);
        if s.range.z==1u {
            values[depth].a*=1.-coverage;
            continue;
        }
        if s.range.z==2u {
            coverages[depth]=coverage;
            let source_uv=coordinates[depth]+s.clone_data.xy;
            depth++;
            coordinates[depth]=source_uv;
            hits[depth]=surface(source_uv);
            indices[depth]=0u;
            ends[depth]=index;
            values[depth]=vec4(0.);
            continue;
        }
        var paint=work(s.values[c],c);
        if mask {
            paint=vec4(s.values[0].rrr,1.);
        }
        paint.a*=coverage;
        values[depth]=composite(values[depth],paint,0u,c);
    }
    return values[0];
}
fn mask_value(n:Node,uv:vec2<f32>,hit:Surface)->f32 {
    var value=1.;
    if n.mask.z!=0u {
        value=0.;
        if n.mask.z!=NONE {
            for(var i=0u;i<n.mask.z;i++) {
                if u32(data[n.mask.y+i].x)==hit.triangle {
                    value=1.;
                    break;
                }
            }
        }
    }
    if n.mask.x!=NONE {
        value*=image_at(n.mask.x,uv,false,8u).r;
    }
    if n.strokes.w>0u {
        let paint=painted(n.strokes.z,n.strokes.w,uv,hit,0u,true);
        value*=mix(1.,paint.r,paint.a);
    }
    if n.mask.w!=0u {
        value=1.-value;
    }
    return value;
}
fn evaluate(uv:vec2<f32>,c:u32)->vec3<f32> {
    var hit:Surface;
    hit.triangle=NONE;
    if (params.info.x&1u)!=0u {
        hit=surface(uv);
    }
    var stack:array<vec4<f32>,17>;
    var depth=0u;
    stack[0]=vec4(initial(c),1.);
    for(var i=0u;i<params.size.w;i++) {
        let n=nodes[i];
        if n.kind.x==4u {
            depth++;
            stack[depth]=vec4(0.);
            continue;
        }
        var src:vec4<f32>;
        if n.kind.x==5u {
            src=stack[depth];
            depth--;
        }
        else {
            if (n.kind.z&(1u<<c))==0u {
                continue;
            }
            switch n.kind.x {
                case 0u: {
                    src=work(n.values[c],c);
                }
                case 1u: {
                    src=painted(n.strokes.x,n.strokes.y,uv,hit,c,false);
                }
                case 2u: {
                    let delta=uv-vec2(0.5)-n.projection.xy;
                    let angle=-n.config.w;
                    let p=vec2(cos(angle)*delta.x-sin(angle)*delta.y,sin(angle)*delta.x+cos(angle)*delta.y)/n.projection.zw+vec2(0.5);
                    let image=n.images[c/4u][c%4u];
                    if image==NONE {
                        continue;
                    }
                    src=image_at(image,p,n.kind.w!=0u,c);
                    if c==3u {
                        src=vec4(normalize(src.rgb*2.-vec3(1.)),src.a);
                    }
                }
                case 3u: {
                    if !color(c) {
                        continue;
                    }
                    let v=stack[depth].rgb*exp2(n.config.y);
                    let luminance=dot(v,vec3(0.2126,0.7152,0.0722));
                    src=vec4(mix(vec3(luminance),v,n.config.z),1.);
                }
                default: {
                    continue;
                }
            }
        }
        if (n.kind.z&(1u<<c))==0u {
            continue;
        }
        src.a*=n.config.x*mask_value(n,uv,hit);
        if n.kind.x==3u {
            // Adjustments change existing color and retain isolated-group coverage.
            let adjusted=composite(vec4(stack[depth].rgb,1.),src,n.kind.y,c);
            stack[depth]=vec4(adjusted.rgb,stack[depth].a);
            continue;
        }
        stack[depth]=composite(stack[depth],src,n.kind.y,c);
    }
    return stack[0].rgb;
}
@compute @workgroup_size(8,8) fn main(@builtin(global_invocation_id) gid:vec3<u32>) {
    if gid.x>=params.tile.z || gid.y>=params.tile.w {
        return;
    }
    let pixel=params.tile.xy+gid.xy;
    let uv=vec2((f32(pixel.x)+0.5)/f32(params.size.x),1.-(f32(pixel.y)+0.5)/f32(params.size.y));
    let c=params.size.z;
    var value=evaluate(uv,c);
    if c==3u && (params.info.x&2u)!=0u {
        let step=vec2(1./f32(params.size.x),1./f32(params.size.y));
        let low=max(vec2(0.),uv-step);
        let high=min(vec2(1.),uv+step);
        let dhdu=(evaluate(vec2(high.x,uv.y),4u).r-evaluate(vec2(low.x,uv.y),4u).r)/max(high.x-low.x,1e-8);
        let dhdv=(evaluate(vec2(uv.x,high.y),4u).r-evaluate(vec2(uv.x,low.y),4u).r)/max(high.y-low.y,1e-8);
        let hit=surface(uv);
        if hit.triangle==NONE {
            // Empty atlas space has no physical metric. Preserve authored normals.
            output[gid.y*params.tile.z+gid.x]=vec4(normalize(value)*0.5+vec3(0.5),1.);
            return;
        }
        let tangent=normalize(hit.du);
        let normal=normalize(cross(hit.du,hit.dv));
        let bitangent=normalize(cross(normal,tangent));
        let a=length(hit.du);
        let b=dot(hit.dv,tangent);
        let d=dot(hit.dv,bitangent);
        let gx=dhdu/max(a,1e-8);
        let gy=(dhdv-b*gx)/max(abs(d),1e-8)*sign(d);
        let relief=normalize(vec3(-gx,-gy,1.));
        value=rnm(normalize(value),relief)*0.5+vec3(0.5);
    }
    else if c==3u {
        value=normalize(value)*0.5+vec3(0.5);
    }
    else if color(c) {
        value=encode(value);
    }
    else if c!=4u {
        value=vec3(value.r);
    }
    output[gid.y*params.tile.z+gid.x]=vec4(value,1.);
}

```

## New file tests/asset_evaluation.rs
```
use texture_workshop::{
    asset::{evaluator::GpuEvaluator, *},
    gpu::GpuContext,
};

fn context() -> GpuContext {
    GpuContext::headless().expect("hardware GPU required for compositor acceptance")
}
fn evaluator() -> std::sync::MutexGuard<'static, GpuEvaluator> {
    static EVALUATOR: std::sync::OnceLock<std::sync::Mutex<GpuEvaluator>> =
        std::sync::OnceLock::new();
    EVALUATOR
        .get_or_init(|| std::sync::Mutex::new(GpuEvaluator::new(context()).unwrap()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
fn project() -> AssetProject {
    let mesh = mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", "quad").unwrap();
    AssetProject::new(mesh, [32, 16]).unwrap()
}
fn fill(id: u64, value: f32) -> MaterialLayer {
    let mut layer = MaterialLayer::new(id, "fill", MaterialOperation::Fill);
    layer.channels = [(Channel::BaseColor, [value, value, value, 1.])].into();
    layer
}
#[test]
fn fill_linear_blend_and_channel_isolation_non_square() {
    let mut p = project();
    p.texture_sets[0].layers = vec![fill(2, 0.), fill(3, 1.)];
    p.texture_sets[0].layers[1].opacity = 0.5;
    let result = GpuEvaluator::new(context())
        .unwrap()
        .evaluate_set(&p, 1, [259, 17], &|| false)
        .unwrap();
    let color = &result.maps[&Channel::BaseColor];
    assert_eq!((color.width, color.height), (259, 17));
    assert!((color.pixel(258, 16)[0] - 0.735357).abs() < 0.0001);
    assert!((result.maps[&Channel::Roughness].pixel(0, 0)[0] - 0.65).abs() < 0.0001);
    assert_eq!(
        result.maps[&Channel::Normal].pixel(0, 0),
        &[0.5, 0.5, 1., 1.]
    );
}
fn stroke(mode: PaintMode, pressure: f32) -> Stroke {
    Stroke {
        evaluator_version: 1,
        reference_resolution: [32, 16],
        mode,
        brush: Brush {
            radius: 5.,
            hardness: 1.,
            channels: [(Channel::BaseColor, [1., 0., 0., 1.])].into(),
            ..Brush::default()
        },
        path: StrokePath::Uv {
            points: vec![[0.5, 0.5, pressure]],
        },
        clone_offset: [0.; 2],
    }
}
#[test]
fn paint_erase_pressure_and_deterministic_replay() {
    let mut p = project();
    let mut layer = fill(2, 0.);
    layer.operation = MaterialOperation::Paint {
        strokes: vec![stroke(PaintMode::Paint, 1.), stroke(PaintMode::Erase, 0.5)],
    };
    p.texture_sets[0].layers.push(layer);
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    let b = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert_eq!(a.maps, b.maps);
    let center = a.maps[&Channel::BaseColor].pixel(16, 8);
    assert!(center[0] > 0.5 && center[0] < 1.);
    assert!(center[1] < 0.5);
}
#[test]
fn group_mask_and_cancellation() {
    let mut p = project();
    let mut group = fill(2, 0.);
    group.operation = MaterialOperation::Group;
    group.opacity = 0.5;
    let mut child = fill(3, 1.);
    child.parent = Some(2);
    p.texture_sets[0].layers = vec![group, child];
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!((a.maps[&Channel::BaseColor].pixel(16, 8)[0] - 0.801881).abs() < 0.001);
    assert!(e.evaluate_set(&p, 1, [32, 16], &|| true).is_err());
    p.texture_sets[0].layers[0].mask.inverted = true;
    let b = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!((b.maps[&Channel::BaseColor].pixel(16, 8)[0] - 0.5).abs() < 0.001);
}

#[test]
fn clone_uses_immutable_pre_stroke_snapshot() {
    let mut p = project();
    let mut first = stroke(PaintMode::Paint, 1.);
    first.path = StrokePath::Uv {
        points: vec![[0.25, 0.5, 1.]],
    };
    first.brush.radius = 3.;
    let mut clone = stroke(PaintMode::Clone, 1.);
    clone.path = StrokePath::Uv {
        points: vec![[0.75, 0.5, 1.]],
    };
    clone.clone_offset = [-0.5, 0.];
    clone.brush.radius = 3.;
    let mut l = fill(2, 0.);
    l.operation = MaterialOperation::Paint {
        strokes: vec![first, clone],
    };
    p.texture_sets[0].layers.push(l);
    let a = GpuEvaluator::new(context())
        .unwrap()
        .evaluate_set(&p, 1, [32, 16], &|| false)
        .unwrap();
    assert!(a.maps[&Channel::BaseColor].pixel(24, 8)[0] > 0.99);
    assert!(a.maps[&Channel::BaseColor].pixel(24, 8)[1] < 0.01);
    assert!((a.maps[&Channel::BaseColor].pixel(16, 8)[0] - 0.5).abs() < 0.001);
}
fn resource(p: &mut AssetProject, key: &str, image: image::RgbaImage) {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    p.resources.insert(
        key.into(),
        std::sync::Arc::new(Resource {
            name: key.into(),
            sha256: key.into(),
            provenance: None,
            bytes: std::sync::Arc::new(bytes.into_inner()),
        }),
    );
}
#[test]
fn projection_lower_left_origin_and_selection_mask() {
    let mut p = project();
    let img = image::RgbaImage::from_fn(2, 2, |_, y| {
        image::Rgba(if y == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        })
    });
    resource(&mut p, "image", img);
    let mut l = fill(3, 1.);
    l.operation = MaterialOperation::Projection {
        images: [(Channel::BaseColor, "image".into())].into(),
        offset: [0.; 2],
        scale: [1.; 2],
        rotation: 0.,
        repeat: false,
    };
    p.texture_sets[0].layers.push(l);
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!(a.maps[&Channel::BaseColor].pixel(16, 0)[0] > 0.99);
    assert!(a.maps[&Channel::BaseColor].pixel(16, 15)[2] > 0.99);
    p.selections.push(Selection {
        id: 2,
        name: "lower triangle".into(),
        mesh_hash: p.mesh.sha256.clone(),
        triangles: vec![0],
    });
    p.texture_sets[0].layers[0].mask.selection = Some(2);
    let b = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!((b.maps[&Channel::BaseColor].pixel(0, 0)[0] - 0.5).abs() < 0.001);
    assert!(b.maps[&Channel::BaseColor].pixel(31, 15)[2] > 0.99);
}
#[test]
fn cross_seam_surface_stroke_protects_opposite_normal() {
    use mesh::{MeshAsset, Triangle, Vertex};
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for (left, right, ulo, uhi, normal) in [
        (0., 0.5, 0., 0.4, 1.),
        (0.5, 1., 0.6, 1., 1.),
        (0., 1., 0.45, 0.55, -1.),
    ] {
        let start = vertices.len() as u32;
        for (pos, uv) in [
            ([left, 0., 0.], [ulo, 0.]),
            ([right, 0., 0.], [uhi, 0.]),
            ([right, 1., 0.], [uhi, 1.]),
            ([left, 1., 0.], [ulo, 1.]),
        ] {
            vertices.push(Vertex {
                position: pos,
                normal: [0., 0., normal],
                uv,
                tangent: [1., 0., 0., 1.],
            });
        }
        triangles.push(Triangle {
            vertices: [start, start + 1, start + 2],
            material: 0,
            part: 0,
        });
        triangles.push(Triangle {
            vertices: [start, start + 2, start + 3],
            material: 0,
            part: 0,
        });
    }
    let mesh = MeshAsset {
        name: "seam fixture".into(),
        sha256: "fixture".into(),
        vertices,
        triangles,
        materials: vec!["mat".into()],
        parts: vec!["connected".into()],
    };
    let mut p = AssetProject::new(mesh, [100, 32]).unwrap();
    let mut s = stroke(PaintMode::Paint, 1.);
    s.path = StrokePath::Surface {
        mesh_hash: "fixture".into(),
        points: vec![SurfaceSample {
            triangle: 0,
            barycentric: [0., 0.5, 0.5],
            pressure: 1.,
        }],
        radius_world: 0.2,
    };
    let mut l = fill(2, 0.);
    l.operation = MaterialOperation::Paint { strokes: vec![s] };
    p.texture_sets[0].layers.push(l);
    let a = GpuEvaluator::new(context())
        .unwrap()
        .evaluate_set(&p, 1, [100, 32], &|| false)
        .unwrap();
    let c = &a.maps[&Channel::BaseColor];
    capture("surface-seam.png", c);
    assert!(c.pixel(39, 16)[0] > 0.99, "left side of seam");
    assert!(c.pixel(60, 16)[0] > 0.99, "right side of seam");
    assert!(
        (c.pixel(50, 16)[0] - 0.5).abs() < 0.001,
        "opposite facing side"
    );
}
#[test]
fn height_normal_uses_geometry_scale_and_signed_metres() {
    let mut p = project();
    let img = image::RgbaImage::from_fn(16, 2, |x, _| {
        image::Rgba([((x as f32 / 15.) * 255.) as u8, 0, 0, 255])
    });
    resource(&mut p, "ramp", img);
    let mut l = fill(2, 0.);
    l.channels = [(Channel::Height, [0.; 4])].into();
    l.operation = MaterialOperation::Projection {
        images: [(Channel::Height, "ramp".into())].into(),
        offset: [0.; 2],
        scale: [1.; 2],
        rotation: 0.,
        repeat: false,
    };
    p.texture_sets[0].layers.push(l);
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    let n = a.maps[&Channel::Normal].pixel(16, 8);
    assert!(n[0] < 0.2);
    assert!((n[1] - 0.5).abs() < 0.001);
    let mut mesh = (*p.mesh).clone();
    for v in &mut mesh.vertices {
        v.position[0] *= 10.;
    }
    p.mesh = std::sync::Arc::new(mesh);
    let b = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert!(b.maps[&Channel::Normal].pixel(16, 8)[0] > 0.4);
    let mut h = fill(3, 0.);
    h.channels = [(Channel::Height, [-0.25, -0.25, -0.25, 1.])].into();
    p.texture_sets[0].layers.push(h);
    let c = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    assert_eq!(c.maps[&Channel::Height].pixel(16, 8)[0], -0.25);
}

#[test]
fn stroke_opacity_is_per_stroke_and_reference_resolution_is_stable() {
    let mut p = project();
    let mut s = stroke(PaintMode::Paint, 1.);
    s.brush.opacity = 0.5;
    s.brush.flow = 1.;
    s.brush.radius = 6.;
    s.path = StrokePath::Uv {
        points: vec![[0.25, 0.5, 1.], [0.75, 0.5, 1.]],
    };
    let mut l = fill(2, 0.);
    l.operation = MaterialOperation::Paint { strokes: vec![s] };
    p.texture_sets[0].layers.push(l);
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    let b = e.evaluate_set(&p, 1, [64, 32], &|| false).unwrap();
    let color = a.maps[&Channel::BaseColor].pixel(16, 8);
    assert!(
        (color[0] - 0.801881).abs() < 0.001,
        "overlapping stamps must not accumulate brush opacity"
    );
    assert!((b.maps[&Channel::BaseColor].pixel(32, 16)[0] - color[0]).abs() < 0.001);
    let checks = std::cell::Cell::new(0);
    let result = e.evaluate_set(&p, 1, [520, 260], &|| {
        let n = checks.get() + 1;
        checks.set(n);
        n > 40
    });
    assert!(result.is_err());
}
#[test]
fn alpha_image_and_painted_mask_multiply_and_projection_filters_linear() {
    let mut p = project();
    resource(
        &mut p,
        "alpha",
        image::RgbaImage::from_pixel(1, 1, image::Rgba([128, 128, 128, 255])),
    );
    let mut s = stroke(PaintMode::Paint, 1.);
    s.brush.alpha = Some("alpha".into());
    let mut l = fill(2, 0.);
    l.operation = MaterialOperation::Paint { strokes: vec![s] };
    let mut mask = stroke(PaintMode::Paint, 1.);
    mask.brush.channels = [(Channel::BaseColor, [0., 0., 0., 1.])].into();
    mask.brush.opacity = 0.5;
    l.mask.strokes.push(mask);
    p.texture_sets[0].layers.push(l);
    let mut e = evaluator();
    let a = e.evaluate_set(&p, 1, [32, 16], &|| false).unwrap();
    let red = a.maps[&Channel::BaseColor].pixel(16, 8)[0];
    assert!(red > 0.67 && red < 0.68);
    let mut image = image::RgbaImage::new(2, 1);
    image.put_pixel(0, 0, image::Rgba([0, 0, 0, 255]));
    image.put_pixel(1, 0, image::Rgba([255, 255, 255, 255]));
    resource(&mut p, "contrast", image);
    let mut layer = fill(3, 1.);
    layer.operation = MaterialOperation::Projection {
        images: [(Channel::BaseColor, "contrast".into())].into(),
        offset: [0.; 2],
        scale: [1.; 2],
        rotation: 0.,
        repeat: false,
    };
    p.texture_sets[0].layers = vec![layer];
    let b = e.evaluate_set(&p, 1, [1, 1], &|| false).unwrap();
    assert!((b.maps[&Channel::BaseColor].pixel(0, 0)[0] - 0.735357).abs() < 0.001);
}
// Opt-in diagnostics go only to a caller-supplied fresh test evidence directory.
fn capture(name: &str, pixels: &texture_workshop::pixels::Pixels) {
    if let Some(root) = std::env::var_os("TEXTURE_WORKSHOP_GPU_EVIDENCE") {
        let image = image::RgbaImage::from_fn(pixels.width as u32, pixels.height as u32, |x, y| {
            let p = pixels.pixel(x as usize, y as usize);
            image::Rgba([
                (p[0].clamp(0., 1.) * 255.).round() as u8,
                (p[1].clamp(0., 1.) * 255.).round() as u8,
                (p[2].clamp(0., 1.) * 255.).round() as u8,
                255,
            ])
        });
        image::imageops::resize(
            &image,
            image.width() * 8,
            image.height() * 8,
            image::imageops::FilterType::Nearest,
        )
        .save(std::path::PathBuf::from(root).join(name))
        .unwrap();
    }
}

```