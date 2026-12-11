//! Shared hardware mesh presentation. All coordinates and camera rays are Y-up.
use super::evaluator::resident::{ResidentMaterial, ResidentReadback};
use super::{AssetProject, Channel, mesh::MeshAsset, runtime::MaterialMaps};
use crate::{
    app::material_view::MipGenerator,
    gpu::{GpuContext, wgpu},
    presentation::DisplayImage,
};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use wgpu::util::DeviceExt;
// Current + staged scene coexist for atomic replacement. Together with the
// 192 MiB viewport/readback reserve, presentation remains bounded to 640 MiB.
const SCENE_REPLACEMENT_BYTES: u64 = 448 * 1024 * 1024;
pub(crate) use super::picking::PickSnapshot;
use super::picking::sample_opacity;
impl PickSnapshot {
    pub(crate) fn pick_cancellable(
        &self,
        pixel: [f32; 2],
        size: [u32; 2],
        settings: &ViewSettings,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Option<super::mesh::SurfacePoint>, String> {
        settings.validate()?;
        self.pick_with_hidden_geometry(
            pixel,
            size,
            &settings.camera,
            &settings.hidden_parts,
            &settings.hidden_faces,
            cancel,
        )
    }
}

fn map_resident_bytes(mut size: [u32; 2]) -> u64 {
    let mut bytes = 0;
    loop {
        bytes += u64::from(size[0]) * u64::from(size[1]) * 8;
        if size == [1, 1] {
            return bytes;
        }
        size = [(size[0] / 2).max(1), (size[1] / 2).max(1)];
    }
}
pub use super::geometry::Camera;
use super::geometry::validate_size;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "channel", rename_all = "snake_case")]
pub enum ViewMode {
    Lit,
    Unlit,
    Channel(Channel),
    PartId,
    Normal,
    Depth,
    Uv,
    Polygroups,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewSettings {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_parts: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_faces: Vec<u32>,
    pub camera: Camera,
    pub mode: ViewMode,
    pub light_direction: [f32; 3],
    pub light_color: [f32; 3],
    pub light_intensity: f32,
    pub ambient: f32,
    pub exposure: f32,
}
impl ViewSettings {
    pub fn framed(mesh: &MeshAsset) -> Self {
        Self {
            hidden_parts: Vec::new(),
            hidden_faces: Vec::new(),
            camera: Camera::framed(mesh),
            mode: ViewMode::Lit,
            light_direction: [0.4, 0.8, 0.6],
            light_color: [1.; 3],
            light_intensity: 3.,
            ambient: 0.2,
            exposure: 0.,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        self.camera.validate()?;
        if self.hidden_parts.len() > 4096
            || self.hidden_parts.windows(2).any(|p| p[0] >= p[1])
            || self.hidden_faces.len() > 4096
            || self.hidden_faces.windows(2).any(|p| p[0] >= p[1])
        {
            return Err(
                "Hidden parts/faces must be sorted and unique, with at most 4096 entries each"
                    .into(),
            );
        }
        let d = Vec3::from(self.light_direction);
        if !d.is_finite()
            || d.length_squared() < 1e-12
            || !d.length_squared().is_finite()
            || self
                .light_color
                .iter()
                .any(|x| !x.is_finite() || !(0.0..=64.).contains(x))
            || !self.light_intensity.is_finite()
            || !(0.0..=64.).contains(&self.light_intensity)
            || !self.ambient.is_finite()
            || !(0.0..=4.).contains(&self.ambient)
            || !self.exposure.is_finite()
            || !(-16.0..=16.).contains(&self.exposure)
        {
            return Err("Invalid mesh lighting: direction must be nonzero, colors/intensity 0–64, ambient 0–4, exposure -16–16".into());
        }
        Ok(())
    }
}
/// All inspection RGB values are display encoded directly, not lit or tone mapped.
pub fn inspection_encoding() -> serde_json::Value {
    serde_json::json!({"origin":"top_left","uv":"R=u, G=v, B=0; canonical lower-left UV","normal":"world shading normal * 0.5 + 0.5; backfaces flipped","depth":"linear camera-forward distance: (distance-near)/(far-near), grayscale","part_id":"24-bit little-endian RGB of part index + 1; zero background","scalar_channels":"linear grayscale clamped 0..1; height mapped -1..1 to 0..1","background":"RGBA 0,0,0,0","opacity":"continuous alpha; opaque depth pass then transparent triangles sorted by camera-space centroid; inspections resolve nearest alpha > 1/255 surface"})
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    tangent: [f32; 4],
    uv: [f32; 2],
    part: u32,
    triangle: u32,
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    matrix: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    eye: [f32; 4],
    light: [f32; 4],
    color: [f32; 4],
    config: [f32; 4],
    output: [f32; 4],
}
struct Batch {
    material: u32,
    vertices: wgpu::Buffer,
    count: u32,
    bind: wgpu::BindGroup,
    views: Vec<wgpu::TextureView>,
    transparent: bool,
    centers: Vec<Vec3>,
}
struct TransparentOrder {
    indices: wgpu::Buffer,
    runs: Vec<(usize, std::ops::Range<u32>)>,
}
struct Target {
    size: [u32; 2],
    color: wgpu::Texture,
    depth: wgpu::Texture,
    blit: wgpu::BindGroup,
}
pub struct MeshRenderer {
    gpu: GpuContext,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    transparent_pipeline: wgpu::RenderPipeline,
    transparent_order: Option<TransparentOrder>,
    sort_camera: Option<Camera>,
    mode_lit: bool,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    visibility: wgpu::Buffer,
    polygroup_colors: Option<wgpu::Buffer>,
    hidden_parts: Vec<u32>,
    hidden_faces: Vec<u32>,
    sampler: wgpu::Sampler,
    mips: MipGenerator,
    batches: Vec<Batch>,
    scene: Option<(Arc<AssetProject>, Arc<MaterialMaps>)>,
    resident_scene: Option<Arc<ResidentMaterial>>,
    target: Option<Target>,
    blit_pipeline: wgpu::RenderPipeline,
    pub last_error: Option<String>,
    native_ready: bool,
    /// A valid prior target may still be drawn while new scene maps await encoding.
    native_dirty: bool,
    /// Rejected replacement diagnostic; the last accepted scene stays usable.
    pub replacement_error: Option<String>,
    pub native_busy: bool,
    resident_bytes: u64,
    pick_epoch: u64,
}
impl MeshRenderer {
    pub fn new(gpu: GpuContext, format: wgpu::TextureFormat) -> Result<Self, String> {
        if !matches!(
            format,
            wgpu::TextureFormat::Rgba8Unorm
                | wgpu::TextureFormat::Rgba8UnormSrgb
                | wgpu::TextureFormat::Bgra8Unorm
                | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            return Err("Mesh rendering requires RGBA8/BGRA8 output".into());
        }
        let d = &gpu.device;
        let scope = gpu.error_scope("Mesh pipeline")?;
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        for binding in 1..=8 {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            })
        }
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 9,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
        entries.extend([10, 11].map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }));
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mesh maps"),
            entries: &entries,
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mesh PBR"),
            source: wgpu::ShaderSource::Wgsl(include_str!("render.wgsl").into()),
        });
        let attrs = wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x4,3=>Float32x2,4=>Uint32,5=>Uint32];
        let descriptor = wgpu::RenderPipelineDescriptor {
            label: Some("mesh native/capture"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        };
        let pipeline = d.create_render_pipeline(&descriptor);
        let mut transparent_descriptor = descriptor.clone();
        transparent_descriptor.label = Some("mesh sorted transparency");
        let mut fragment = transparent_descriptor
            .fragment
            .clone()
            .ok_or("Missing mesh shader")?;
        let targets = [Some(wgpu::ColorTargetState {
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        fragment.targets = &targets;
        transparent_descriptor.fragment = Some(fragment);
        if let Some(depth) = &mut transparent_descriptor.depth_stencil {
            depth.depth_write_enabled = false;
        }
        let transparent_pipeline = d.create_render_pipeline(&transparent_descriptor);
        let blit_shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mesh composite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("composite.wgsl").into()),
        });
        let blit_pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mesh composite"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &blit_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &blit_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh camera"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mesh maps"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let mips = MipGenerator::new(d);
        let visibility = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("view-only hidden mesh geometry"),
            contents: bytemuck::cast_slice(&vec![0u32; 8194]),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        scope.finish()?;
        Ok(Self {
            gpu,
            format,
            pipeline,
            transparent_pipeline,
            transparent_order: None,
            sort_camera: None,
            mode_lit: true,
            layout,
            uniform,
            visibility,
            polygroup_colors: None,
            hidden_parts: Vec::new(),
            hidden_faces: Vec::new(),
            sampler,
            mips,
            batches: vec![],
            scene: None,
            target: None,
            blit_pipeline,
            last_error: None,
            native_ready: false,
            native_dirty: true,
            replacement_error: None,
            native_busy: false,
            resident_bytes: 0,
            pick_epoch: 0,
            resident_scene: None,
        })
    }
    pub fn set_scene(
        &mut self,
        project: Arc<AssetProject>,
        maps: Arc<MaterialMaps>,
    ) -> Result<(), String> {
        let result = self.replace_scene(project, maps, None);
        self.replacement_error = result.as_ref().err().cloned();
        if result.is_ok() {
            self.last_error = None;
            self.native_dirty = true;
            self.native_busy = false;
        } else if self.scene.is_none() {
            self.last_error = self.replacement_error.clone();
            self.native_ready = false;
        }
        // Rejection leaves any accepted native image and operational status intact.
        result
    }
    /// Bind worker-prepared display textures directly, preserving the accepted scene on failure.
    pub fn set_resident_scene(
        &mut self,
        project: Arc<AssetProject>,
        snapshot: Arc<ResidentMaterial>,
    ) -> Result<(), String> {
        let result = self.replace_scene(project, Arc::new(BTreeMap::new()), Some(snapshot));
        self.replacement_error = result.as_ref().err().cloned();
        if result.is_ok() {
            self.last_error = None;
            self.native_dirty = true;
            self.native_busy = false;
        } else if self.scene.is_none() {
            self.last_error = self.replacement_error.clone();
            self.native_ready = false;
        }
        result
    }

    fn replace_scene(
        &mut self,
        project: Arc<AssetProject>,
        maps: Arc<MaterialMaps>,
        resident: Option<Arc<ResidentMaterial>>,
    ) -> Result<(), String> {
        if self
            .scene
            .as_ref()
            .is_some_and(|(p, m)| Arc::ptr_eq(p, &project) && Arc::ptr_eq(m, &maps))
        {
            return Ok(());
        }
        let next_pick_epoch = self
            .pick_epoch
            .checked_add(1)
            .ok_or("Mesh pick scene identity limit reached")?;
        project.validate(u64::MAX)?;
        if project.mesh.parts.len() > 0x00ff_ffff {
            return Err("Mesh part count exceeds the 24-bit inspection identity range".into());
        }
        for vertex in &project.mesh.vertices {
            let n = Vec3::from(vertex.normal);
            let t = Vec3::new(vertex.tangent[0], vertex.tangent[1], vertex.tangent[2]);
            if vertex.position.iter().any(|v| v.abs() > 1e10)
                || n.length_squared() < 1e-12
                || t.length_squared() < 1e-12
                || n.normalize().cross(t.normalize()).length_squared() < 1e-8
                || vertex.tangent[3].abs() < 0.5
            {
                return Err("Mesh has an invalid normal/tangent basis or exceeds presentation coordinate bounds".into());
            }
        }
        let bytes = project
            .mesh
            .triangles
            .len()
            .checked_mul(3 * std::mem::size_of::<Vertex>() + 24)
            .ok_or("Mesh allocation overflow")?;
        let mut total = bytes as u64;
        let same_mesh = self
            .scene
            .as_ref()
            .is_some_and(|(p, _)| p.mesh == project.mesh);
        let mut additional = if same_mesh { 0 } else { total };
        if total > 256 * 1024 * 1024 {
            return Err("Expanded mesh exceeds 256 MiB GPU geometry limit".into());
        }
        let reuse_polygroups = same_mesh
            && self.scene.as_ref().is_some_and(|(prior, _)| {
                prior.selections == project.selections
            });
        let color_bytes = (project.mesh.triangles.len().max(1) * size_of::<u32>()) as u64;
        total += color_bytes;
        if !reuse_polygroups {
            additional += color_bytes;
        }
        for set in &project.texture_sets {
            if let Some(snapshot) = &resident {
                let evaluated = snapshot
                    .sets
                    .get(&set.id)
                    .ok_or("Missing resident texture set")?;
                if evaluated.resolution.contains(&0)
                    || evaluated.resolution.iter().any(|x| *x > 8192)
                {
                    return Err("Invalid resident texture dimensions".into());
                }
                for channel in Channel::ALL {
                    let map = evaluated
                        .channels
                        .get(&channel)
                        .ok_or("Missing resident channel")?;
                    if map.display_view.is_none() {
                        return Err("Resident display channel is not prepared".into());
                    }
                    // Canonical/display storage is budgeted by the resident snapshot.
                    // This renderer allocates only geometry and bind groups here.
                }
                continue;
            }
            let evaluated = maps.get(&set.id).ok_or("Missing evaluated texture set")?;
            if evaluated.texture_set_id != set.id
                || evaluated.resolution.contains(&0)
                || evaluated.resolution.iter().any(|x| *x > 8192)
            {
                return Err("Invalid evaluated texture set binding or dimensions".into());
            }
            for channel in Channel::ALL {
                let pixels = evaluated
                    .maps
                    .get(&channel)
                    .ok_or("Missing evaluated material channel")?;
                let n = u64::from(evaluated.resolution[0]) * u64::from(evaluated.resolution[1]);
                if pixels.width != evaluated.resolution[0] as usize
                    || pixels.height != evaluated.resolution[1] as usize
                    || pixels.channels != 4
                    || pixels.data.len() as u64 != n * 4
                    || (!self.reuses_map(set.id, set.material, channel, pixels)
                        && pixels.data.iter().any(|v| !v.is_finite()))
                {
                    return Err("Invalid evaluated RGBA map".into());
                }
                total = total.saturating_add(map_resident_bytes(evaluated.resolution));
                if !self.reuses_map(set.id, set.material, channel, pixels) {
                    additional =
                        additional.saturating_add(map_resident_bytes(evaluated.resolution));
                }
            }
        }
        if additional.saturating_add(self.resident_bytes) > SCENE_REPLACEMENT_BYTES {
            return Err("Scene replacement exceeds GPU storage budget: 448 MiB including current scene; 192 MiB reserved for bounded viewport/readback".into());
        }
        let polygroup_colors = if reuse_polygroups {
            self.polygroup_colors.as_ref().expect("accepted scene colours").clone()
        } else {
            let scope = self.gpu.error_scope("Mesh polygroup colours")?;
            let buffer = self.gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh polygroup colours"),
                contents: bytemuck::cast_slice(&super::polygroups::packed_colors(&project)),
                usage: wgpu::BufferUsages::STORAGE,
            });
            scope.finish()?;
            buffer
        };
        let mut geometry: BTreeMap<u32, Vec<Vertex>> = BTreeMap::new();
        for (triangle, t) in project.mesh.triangles.iter().enumerate() {
            if same_mesh && self.batches.iter().any(|b| b.material == t.material) {
                continue;
            }
            let vertices = geometry.entry(t.material).or_default();
            for &index in &t.vertices {
                let v = &project.mesh.vertices[index as usize];
                vertices.push(Vertex {
                    position: v.position,
                    normal: v.normal,
                    tangent: v.tangent,
                    uv: v.uv,
                    part: t.part,
                    triangle: triangle as u32,
                });
            }
        }

        let mut batches = vec![];
        for set in &project.texture_sets {
            let prior = self.batches.iter().find(|b| b.material == set.material);
            let reused_geometry = prior.filter(|_| same_mesh);
            let vertices = geometry.get(&set.material);
            if vertices.is_none() && reused_geometry.is_none() {
                continue;
            }
            let mut views = vec![];
            for (channel_index, c) in Channel::ALL.into_iter().enumerate() {
                if let Some(snapshot) = &resident {
                    views.push(
                        snapshot.sets[&set.id].channels[&c]
                            .display_view
                            .as_ref()
                            .unwrap()
                            .clone(),
                    );
                    continue;
                }
                let p = &maps[&set.id].maps[&c];
                if self.reuses_map(set.id, set.material, c, p)
                    && let Some(prior) = prior
                {
                    views.push(prior.views[channel_index].clone());
                    continue;
                }
                let mut data = Vec::with_capacity(p.data.len() * 2);
                for (i, &v) in p.data.iter().enumerate() {
                    let linear = if c.is_color() && i % 4 != 3 {
                        if v <= 0.04045 {
                            v / 12.92
                        } else {
                            ((v + 0.055) / 1.055).powf(2.4)
                        }
                    } else {
                        v
                    };
                    data.extend_from_slice(&to_half(linear).to_le_bytes())
                }
                let scope = self.gpu.error_scope("Mesh material map upload")?;
                let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("linear asset map"),
                    size: wgpu::Extent3d {
                        width: p.width as u32,
                        height: p.height as u32,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: p.width.max(p.height).ilog2() + 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                self.gpu.queue.write_texture(
                    texture.as_image_copy(),
                    &data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(p.width as u32 * 8),
                        rows_per_image: Some(p.height as u32),
                    },
                    texture.size(),
                );
                self.mips.generate(&self.gpu, &texture, false);
                views.push(texture.create_view(&Default::default()));
                scope.finish()?;
            }
            let scope = self.gpu.error_scope("Mesh batch upload")?;
            let mut entries = vec![wgpu::BindGroupEntry {
                binding: 0,
                resource: self.uniform.as_entire_binding(),
            }];
            for (i, v) in views.iter().enumerate() {
                entries.push(wgpu::BindGroupEntry {
                    binding: i as u32 + 1,
                    resource: wgpu::BindingResource::TextureView(v),
                })
            }
            entries.push(wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::Sampler(&self.sampler),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: 10,
                resource: self.visibility.as_entire_binding(),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: 11,
                resource: polygroup_colors.as_entire_binding(),
            });
            let bind = self
                .gpu
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("mesh material"),
                    layout: &self.layout,
                    entries: &entries,
                });
            let buffer = if let Some(prior) = reused_geometry {
                prior.vertices.clone()
            } else {
                self.gpu
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("mesh geometry"),
                        contents: bytemuck::cast_slice(vertices.expect("new geometry")),
                        usage: wgpu::BufferUsages::VERTEX,
                    })
            };
            scope.finish()?;
            let transparent = if let Some(snapshot) = &resident {
                snapshot.sets[&set.id].transparent
            } else {
                maps[&set.id].maps[&Channel::Opacity]
                    .data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|v| v[0] < 1.)
            };
            let centers = if transparent && reused_geometry.is_some_and(|b| b.transparent) {
                reused_geometry.unwrap().centers.clone()
            } else if transparent {
                // Opacity may newly make unchanged geometry transparent. Derive
                // centroids from authored topology without rebuilding vertices.
                project
                    .mesh
                    .triangles
                    .iter()
                    .filter(|t| t.material == set.material)
                    .map(|t| {
                        t.vertices
                            .map(|i| Vec3::from(project.mesh.vertices[i as usize].position))
                    })
                    .map(|v| (v[0] + v[1] + v[2]) / 3.)
                    .collect()
            } else {
                vec![]
            };
            let count = reused_geometry
                .map(|b| b.count)
                .unwrap_or_else(|| vertices.unwrap().len() as u32);
            batches.push(Batch {
                material: set.material,
                vertices: buffer,
                count,
                bind,
                views,
                transparent,
                centers,
            });
        }
        self.batches = batches;
        self.polygroup_colors = Some(polygroup_colors);
        self.sort_camera = None;
        self.transparent_order = None;
        self.resident_bytes = total;
        self.scene = Some((project, maps));
        self.pick_epoch = next_pick_epoch;
        self.resident_scene = resident;
        Ok(())
    }
    fn reuses_map(
        &self,
        set_id: u64,
        material: u32,
        channel: Channel,
        pixels: &Arc<crate::pixels::Pixels>,
    ) -> bool {
        self.scene
            .as_ref()
            .and_then(|(project, maps)| {
                let set = project.texture_set(set_id).ok()?;
                if set.material != material {
                    return None;
                }
                if !self
                    .batches
                    .iter()
                    .any(|batch| batch.material == set.material)
                {
                    return None;
                }
                maps.get(&set_id)?.maps.get(&channel)
            })
            .is_some_and(|old| Arc::ptr_eq(old, pixels))
    }
    pub(crate) fn pick_snapshot(&self) -> Result<Arc<PickSnapshot>, String> {
        let (project, maps) = self.scene.as_ref().ok_or("No evaluated mesh scene")?;
        let opaque = self
            .resident_scene
            .as_ref()
            .is_some_and(|snapshot| snapshot.sets.values().all(|set| !set.transparent));
        PickSnapshot::from_scene(project, maps, opaque, self.pick_epoch)?
            .with_hidden_geometry(&self.hidden_parts, &self.hidden_faces)
    }
    pub(crate) fn pick_scene_epoch(&self) -> Option<u64> {
        self.scene.as_ref().map(|_| self.pick_epoch)
    }
    pub(crate) fn pick_resident_source(&self) -> Option<Arc<ResidentMaterial>> {
        self.resident_scene.clone()
    }
    /// Pick the nearest nonzero-opacity surface using this scene and camera.
    /// Full-resolution bilinear opacity sampling; raster inspection uses mip filtering.
    pub fn pick(
        &self,
        pixel: [f32; 2],
        size: [u32; 2],
        settings: &ViewSettings,
    ) -> Result<Option<super::mesh::SurfacePoint>, String> {
        let (project, maps) = self.scene.as_ref().ok_or("No evaluated mesh scene")?;
        if self
            .resident_scene
            .as_ref()
            .is_some_and(|snapshot| snapshot.sets.values().all(|set| !set.transparent))
        {
            return pick_surface_with_opacity(project, pixel, size, settings, &|_, _| Ok(1.));
        }
        // Scene acceptance and the canonical worker already validated these maps.
        // Avoid rescanning every opacity texel on each pointer frame.
        pick_surface_with_opacity(project, pixel, size, settings, &|set, uv| {
            let opacity = maps
                .get(&set)
                .and_then(|set| set.maps.get(&Channel::Opacity))
                .ok_or("Surface picking is awaiting its opacity observation")?;
            if opacity.width == 0
                || opacity.height == 0
                || opacity.channels != 4
                || opacity.data.len() != opacity.width * opacity.height * 4
            {
                return Err("Invalid picked opacity map".into());
            }
            Ok(sample_opacity(opacity, uv))
        })
    }
    /// Attach an explicit opacity observation only to its exact accepted GPU snapshot.
    pub fn install_pick_maps(
        &mut self,
        snapshot: &Arc<ResidentMaterial>,
        maps: Arc<MaterialMaps>,
    ) -> bool {
        if !self
            .resident_scene
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, snapshot))
        {
            return false;
        }
        if let Some((_, current)) = &mut self.scene {
            *current = maps;
        }
        true
    }

    fn prepare(&mut self, size: [u32; 2], s: &ViewSettings) -> Result<(), String> {
        let gpu = self.gpu.clone();
        let scope = gpu.error_scope("Mesh viewport preparation")?;
        let result = self.prepare_unscoped(size, s);
        let gpu_result = scope.finish();
        if gpu_result.is_err() {
            self.target = None;
            self.sort_camera = None;
            self.transparent_order = None;
        }
        result.and(gpu_result)
    }
    // Caller owns the context scope across these bounded frame resources.
    fn prepare_unscoped(&mut self, size: [u32; 2], s: &ViewSettings) -> Result<(), String> {
        validate_size(size)?;
        s.validate()?;
        if self.scene.is_none() {
            return Err("No evaluated mesh scene".into());
        }
        let mode = match s.mode {
            ViewMode::Lit => 0,
            ViewMode::Unlit => 1,
            ViewMode::PartId => 2,
            ViewMode::Normal => 3,
            ViewMode::Depth => 4,
            ViewMode::Uv => 5,
            ViewMode::Polygroups => 6,
            ViewMode::Channel(c) => 10 + Channel::ALL.iter().position(|x| *x == c).unwrap_or(0),
        };
        if let Some((project, _)) = &self.scene {
            super::picking::validate_hidden_geometry(
                &project.mesh,
                &s.hidden_parts,
                &s.hidden_faces,
            )?;
        }
        if self.hidden_parts != s.hidden_parts || self.hidden_faces != s.hidden_faces {
            let mut encoded = Vec::with_capacity(s.hidden_parts.len() + s.hidden_faces.len() + 2);
            encoded.push(s.hidden_parts.len() as u32);
            encoded.push(s.hidden_faces.len() as u32);
            encoded.extend_from_slice(&s.hidden_parts);
            encoded.extend_from_slice(&s.hidden_faces);
            self.gpu
                .queue
                .write_buffer(&self.visibility, 0, bytemuck::cast_slice(&encoded));
            self.hidden_parts = s.hidden_parts.clone();
            self.hidden_faces = s.hidden_faces.clone();
        }
        let u = Uniform {
            matrix: s.camera.matrix(size).to_cols_array_2d(),
            view: Mat4::look_at_rh(
                s.camera.eye.into(),
                s.camera.target.into(),
                s.camera.up.into(),
            )
            .to_cols_array_2d(),
            eye: [s.camera.eye[0], s.camera.eye[1], s.camera.eye[2], 1.],
            light: [
                s.light_direction[0],
                s.light_direction[1],
                s.light_direction[2],
                s.light_intensity,
            ],
            color: [
                s.light_color[0],
                s.light_color[1],
                s.light_color[2],
                s.ambient,
            ],
            config: [s.exposure, mode as f32, s.camera.near, s.camera.far],
            output: [1., 0., 0., 0.],
        };
        self.gpu
            .queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        self.ensure_target(size);
        self.mode_lit = matches!(s.mode, ViewMode::Lit | ViewMode::Unlit);
        let result = self.sort_transparency(&s.camera);
        if let Err(error) = result {
            self.target = None;
            self.sort_camera = None;
            self.transparent_order = None;
            return Err(error);
        }
        Ok(())
    }
    fn ensure_target(&mut self, size: [u32; 2]) {
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let texture = |format, usage| {
                self.gpu.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("mesh viewport"),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
            };
            let color = texture(
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::TEXTURE_BINDING,
            );
            let depth = texture(
                wgpu::TextureFormat::Depth32Float,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            );
            let view = color.create_view(&Default::default());
            let transfer = self
                .gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("mesh display transfer"),
                    contents: bytemuck::cast_slice(&[
                        if self.format.is_srgb() { 1.0f32 } else { 0. },
                        0.,
                        0.,
                        0.,
                    ]),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let blit = self
                .gpu
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &self.blit_pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: transfer.as_entire_binding(),
                        },
                    ],
                });
            self.target = Some(Target {
                size,
                color,
                depth,
                blit,
            });
        }
    }
    fn sort_transparency(&mut self, camera: &Camera) -> Result<(), String> {
        if self.mode_lit && self.sort_camera.as_ref() != Some(camera) {
            let view = Mat4::look_at_rh(camera.eye.into(), camera.target.into(), camera.up.into());
            let mut triangles = vec![];
            for (batch, b) in self.batches.iter().enumerate() {
                for (index, center) in b.centers.iter().enumerate() {
                    triangles.push((batch, index as u32 * 3, view.transform_point3(*center).z));
                }
            }
            triangles.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)));
            if !triangles.is_empty() {
                let mut indices = Vec::with_capacity(triangles.len() * 3);
                let mut runs: Vec<(usize, std::ops::Range<u32>)> = vec![];
                for (batch, start, _) in triangles {
                    let offset = indices.len() as u32;
                    indices.extend([start, start + 1, start + 2]);
                    if let Some((previous, range)) = runs.last_mut()
                        && *previous == batch
                    {
                        range.end += 3;
                    } else {
                        runs.push((batch, offset..offset + 3));
                    }
                }
                let indices =
                    self.gpu
                        .device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("camera sorted transparent triangles"),
                            contents: bytemuck::cast_slice(&indices),
                            usage: wgpu::BufferUsages::INDEX,
                        });
                self.transparent_order = Some(TransparentOrder { indices, runs });
            }
            self.sort_camera = Some(camera.clone());
        }
        Ok(())
    }
    fn encode(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(t) = &self.target {
            let color = t.color.create_view(&Default::default());
            let depth = t.depth.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mesh scene shared draw"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            for b in &self.batches {
                if self.mode_lit && b.transparent {
                    continue;
                }
                pass.set_bind_group(0, &b.bind, &[]);
                pass.set_vertex_buffer(0, b.vertices.slice(..));
                pass.draw(0..b.count, 0..1);
            }
            if self.mode_lit
                && let Some(order) = &self.transparent_order
            {
                pass.set_pipeline(&self.transparent_pipeline);
                pass.set_index_buffer(order.indices.slice(..), wgpu::IndexFormat::Uint32);
                for (batch, range) in &order.runs {
                    let b = &self.batches[*batch];
                    pass.set_bind_group(0, &b.bind, &[]);
                    pass.set_vertex_buffer(0, b.vertices.slice(..));
                    pass.draw_indexed(range.clone(), 0, 0..1);
                }
            }
        }
    }
    /// Returns false when another GPU operation owns scopes; accepted image is retained.
    pub fn prepare_native(
        &mut self,
        size: [u32; 2],
        s: &ViewSettings,
        _encoder: &mut wgpu::CommandEncoder,
    ) -> Result<bool, String> {
        let gpu = self.gpu.clone();
        let Some(scope) = gpu.try_error_scope("Mesh native frame")? else {
            self.native_busy = true;
            return Ok(false);
        };
        self.native_busy = false;
        self.native_ready = false;
        let result = self.prepare_unscoped(size, s).map(|()| {
            // Submit material rendering here so its reservation can be attached to
            // this exact submission. egui's later blit uses only the target image.
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            self.encode(&mut encoder);
            gpu.queue.submit([encoder.finish()]);
            self.retain_scene_for_submission();
        });
        let gpu_result = scope.finish();
        if gpu_result.is_err() {
            self.target = None;
            self.sort_camera = None;
            self.transparent_order = None;
        }
        let result = result.and(gpu_result);
        self.last_error = result.as_ref().err().cloned();
        result?;
        self.native_ready = true;
        self.native_dirty = false;
        Ok(true)
    }
    fn submission_retirement(&self) -> impl FnOnce() + Send + 'static {
        let snapshot = self.resident_scene.clone();
        move || drop(snapshot)
    }
    fn retain_scene_for_submission(&self) {
        self.gpu
            .queue
            .on_submitted_work_done(self.submission_retirement());
    }
    pub fn native_is_ready(&self) -> bool {
        self.native_ready && !self.native_dirty && !self.native_busy && self.last_error.is_none()
    }
    pub fn draw_native(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.native_ready
            && self.last_error.is_none()
            && let Some(t) = &self.target
        {
            pass.set_pipeline(&self.blit_pipeline);
            pass.set_bind_group(0, &t.blit, &[]);
            pass.draw(0..3, 0..1);
        }
    }
    pub fn capture(
        &mut self,
        size: [u32; 2],
        settings: &ViewSettings,
    ) -> Result<DisplayImage, String> {
        self.capture_with_allocator(size, settings, |device, bytes| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mesh bounded readback"),
                size: bytes,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        })
    }
    // Private allocation seam permits deterministic rejection tests without exhausting VRAM.
    fn capture_with_allocator(
        &mut self,
        size: [u32; 2],
        settings: &ViewSettings,
        allocate: impl FnOnce(&wgpu::Device, u64) -> wgpu::Buffer,
    ) -> Result<DisplayImage, String> {
        self.prepare(size, settings)?;
        let t = self.target.as_ref().ok_or("Missing render target")?;
        let stride = (size[0] * 4).div_ceil(256) * 256;
        // prepare() drains its scopes before readback allocation. Scope this entire
        // GPU submission separately, with no early returns until both scopes drain.
        let scope = self
            .gpu
            .error_scope("Mesh capture allocation/encoding/submission")?;
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder);
        let buffer = allocate(&self.gpu.device, u64::from(stride) * u64::from(size[1]));
        encoder.copy_texture_to_buffer(
            t.color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(size[1]),
                },
            },
            t.color.size(),
        );
        let submission = self.gpu.queue.submit([encoder.finish()]);
        self.retain_scene_for_submission();
        scope.finish()?;
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.gpu
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(std::time::Duration::from_secs(30)),
            })
            .map_err(|e| format!("Mesh capture wait: {e}"))?;
        rx.recv_timeout(std::time::Duration::from_secs(1))
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("Mesh readback: {e}"))?;
        let mapped = buffer.slice(..).get_mapped_range();
        let mut rgba = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
        for row in mapped.chunks_exact(stride as usize) {
            rgba.extend_from_slice(&row[..size[0] as usize * 4]);
        }
        drop(mapped);
        buffer.unmap(); // Convert linear-premultiplied GPU output to straight-alpha display bytes.
        for pixel in rgba.as_chunks_mut::<4>().0 {
            if pixel[3] > 0 && pixel[3] < 255 {
                let alpha = pixel[3] as f32 / 255.;
                for c in &mut pixel[..3] {
                    let v = *c as f32 / 255.;
                    let l = if v <= 0.04045 {
                        v / 12.92
                    } else {
                        ((v + 0.055) / 1.055).powf(2.4)
                    };
                    let l = (l / alpha).clamp(0., 1.);
                    let v = if l <= 0.0031308 {
                        l * 12.92
                    } else {
                        1.055 * l.powf(1. / 2.4) - 0.055
                    };
                    *c = (v * 255.).round() as u8;
                }
            }
        }
        Ok(DisplayImage {
            size: [size[0] as usize, size[1] as usize],
            rgba,
        })
    }
}
// Finite f32 -> IEEE binary16, rounded to nearest; presentation maps stay linear.
fn to_half(v: f32) -> u16 {
    let b = v.clamp(-65504., 65504.).to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 255) as i32 - 127 + 15;
    let mant = b & 0x7fffff;
    if exp <= 0 {
        if exp < -10 {
            return sign;
        }
        return sign | (((mant | 0x800000) + (1 << (13 - exp))) >> (14 - exp)) as u16;
    }
    sign | (((exp as u32) << 10) + ((mant + 0x1000) >> 13)) as u16
}

/// Explicit CPU observation for native UV display and alpha-aware picking. Worker only.
pub(crate) fn read_resident_channel(
    readback: &ResidentReadback,
    snapshot: Arc<ResidentMaterial>,
    set_id: u64,
    channel: Channel,
) -> Result<Arc<crate::pixels::Pixels>, String> {
    let size = snapshot
        .sets
        .get(&set_id)
        .ok_or("Missing resident texture set")?
        .resolution;
    let pitch = (size[0] * 16).div_ceil(256) * 256;
    let rows = (8 * 1024 * 1024 / pitch).max(1);
    let mut data = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
    let mut top = 0;
    while top < size[1] {
        let bottom = (top + rows).min(size[1]);
        let result = readback
            .request(
                snapshot.clone(),
                set_id,
                &[channel],
                [0, top, size[0], bottom],
            )?
            .wait(std::time::Duration::from_secs(60))?;
        data.extend_from_slice(&result.maps[&channel].data);
        top = bottom;
    }
    Ok(Arc::new(crate::pixels::Pixels {
        width: size[0] as usize,
        height: size[1] as usize,
        channels: 4,
        bits: 8,
        data,
    }))
}

/// Match camera clipping and full-resolution bilinear opacity without GPU upload.
/// Raster inspection uses mip-filtered opacity, so minified coverage edges can differ.
pub fn pick_surface(
    project: &AssetProject,
    maps: &MaterialMaps,
    pixel: [f32; 2],
    size: [u32; 2],
    settings: &ViewSettings,
) -> Result<Option<super::mesh::SurfacePoint>, String> {
    settings.validate()?;
    project.mesh.validate()?;
    for set in &project.texture_sets {
        let opacity = maps
            .get(&set.id)
            .ok_or("Missing picked maps")?
            .maps
            .get(&Channel::Opacity)
            .ok_or("Missing picked opacity")?;
        if opacity.width == 0
            || opacity.height == 0
            || opacity.width > 8192
            || opacity.height > 8192
            || opacity.channels != 4
            || opacity.data.len() != opacity.width * opacity.height * 4
            || opacity.data.iter().any(|v| !v.is_finite())
        {
            return Err("Invalid picked opacity map".into());
        }
    }
    pick_surface_with_opacity(project, pixel, size, settings, &|set, uv| {
        Ok(sample_opacity(&maps[&set].maps[&Channel::Opacity], uv))
    })
}

fn pick_surface_with_opacity(
    project: &AssetProject,
    pixel: [f32; 2],
    size: [u32; 2],
    settings: &ViewSettings,
    opacity: &dyn Fn(u64, [f32; 2]) -> Result<f32, String>,
) -> Result<Option<super::mesh::SurfacePoint>, String> {
    pick_geometry_with_opacity(
        &project.mesh,
        &|material| {
            project
                .texture_sets
                .iter()
                .find(|set| set.material == material)
                .map(|set| set.id)
        },
        pixel,
        size,
        settings,
        opacity,
    )
}

fn pick_geometry_with_opacity(
    mesh: &MeshAsset,
    set_for_material: &dyn Fn(u32) -> Option<u64>,
    pixel: [f32; 2],
    size: [u32; 2],
    settings: &ViewSettings,
    opacity: &dyn Fn(u64, [f32; 2]) -> Result<f32, String>,
) -> Result<Option<super::mesh::SurfacePoint>, String> {
    pick_geometry_with_opacity_cancellable(
        mesh,
        set_for_material,
        pixel,
        size,
        settings,
        opacity,
        &|| false,
    )
}

fn pick_geometry_with_opacity_cancellable(
    mesh: &MeshAsset,
    set_for_material: &dyn Fn(u32) -> Option<u64>,
    pixel: [f32; 2],
    size: [u32; 2],
    settings: &ViewSettings,
    opacity: &dyn Fn(u64, [f32; 2]) -> Result<f32, String>,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<super::mesh::SurfacePoint>, String> {
    settings.validate()?;
    super::picking::pick_geometry_with_opacity_cancellable(
        mesh,
        set_for_material,
        pixel,
        size,
        &settings.camera,
        &settings.hidden_parts,
        &settings.hidden_faces,
        opacity,
        cancel,
    )
}

#[cfg(test)]
mod capture_allocation_tests {
    use super::*;
    use crate::{asset::evaluator::EvaluatedSet, pixels::Pixels};

    #[test]
    fn polygroups_use_face_ids_and_refresh_after_membership_changes() {
        use crate::asset::{Selection, polygroups::{OVERLAP, UNASSIGNED, color}};
        let mesh = super::super::mesh::from_obj(
            b"v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/2 4/3\n",
            "shared UVs",
        ).unwrap();
        let mut project = AssetProject::new(mesh, [16, 16]).unwrap();
        let hash = project.mesh.sha256.clone();
        project.selections.push(Selection {
            id: 2,
            name: "Bevel".into(),
            mesh_hash: hash.clone(),
            triangles: vec![0, 0],
        });
        let gpu = GpuContext::headless().unwrap();
        let mut evaluator = super::super::evaluator::GpuEvaluator::new(gpu.clone()).unwrap();
        let set = evaluator.evaluate_set(&project, 1, [16, 16], &|| false).unwrap();
        let maps: Arc<MaterialMaps> = Arc::new([(1, Arc::new(set))].into());
        let mut renderer = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8UnormSrgb).unwrap();
        renderer.set_scene(Arc::new(project.clone()), maps.clone()).unwrap();
        let mut settings = ViewSettings::framed(&project.mesh);
        let lit = renderer.capture([64, 64], &settings).unwrap();
        settings.mode = ViewMode::Polygroups;
        let pixels = |image: DisplayImage, swatch| {
            image.rgba.as_chunks::<4>().0.iter()
                .filter(|pixel| pixel[3] == 255 && pixel[..3] == swatch)
                .count()
        };
        assert!(pixels(renderer.capture([64, 64], &settings).unwrap(), color(2)) > 10);
        assert!(pixels(renderer.capture([64, 64], &settings).unwrap(), UNASSIGNED) > 10);
        assert_eq!(pixels(renderer.capture([64, 64], &settings).unwrap(), OVERLAP), 0);
        project.selections.push(Selection {
            id: 3,
            name: "Plate".into(),
            mesh_hash: hash,
            triangles: vec![0, 1],
        });
        renderer.set_scene(Arc::new(project), maps).unwrap();
        assert!(pixels(renderer.capture([64, 64], &settings).unwrap(), color(3)) > 10);
        assert!(pixels(renderer.capture([64, 64], &settings).unwrap(), OVERLAP) > 10);
        settings.mode = ViewMode::Lit;
        assert_eq!(renderer.capture([64, 64], &settings).unwrap().rgba, lit.rgba);
    }

    #[test]
    fn geometry_exclusion_hides_parts_in_capture_and_picking_without_editing_maps() {
        let mesh=super::super::mesh::from_obj(b"v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n","hidden").unwrap();
        let project = Arc::new(AssetProject::new(mesh, [32, 16]).unwrap());
        let gpu = GpuContext::headless().unwrap();
        let mut evaluator = super::super::evaluator::GpuEvaluator::new(gpu.clone()).unwrap();
        let maps = Arc::new(
            [(
                1,
                Arc::new(
                    evaluator
                        .evaluate_set(&project, 1, [32, 16], &|| false)
                        .unwrap(),
                ),
            )]
            .into(),
        );
        let mut renderer = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8UnormSrgb).unwrap();
        renderer.set_scene(project.clone(), maps).unwrap();
        let normal = ViewSettings::framed(&project.mesh);
        let visible = renderer.capture([64, 64], &normal).unwrap();
        assert!(visible.rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        assert!(
            pick_surface_with_opacity(&project, [32., 32.], [64, 64], &normal, &|_, _| Ok(1.))
                .unwrap()
                .is_some()
        );
        let mut value = serde_json::to_value(&normal).unwrap();
        value["hidden_parts"] = serde_json::json!([project.mesh.triangles[0].part]);
        for hidden_value in [value, {
            let mut value = serde_json::to_value(&normal).unwrap();
            value["hidden_faces"] = serde_json::json!([0, 1]);
            value
        }] {
            let hidden: ViewSettings = serde_json::from_value(hidden_value).unwrap();
            assert!(
                pick_surface_with_opacity(&project, [32., 32.], [64, 64], &hidden, &|_, _| Ok(1.))
                    .unwrap()
                    .is_none()
            );
            let image = renderer.capture([64, 64], &hidden).unwrap();
            assert!(image.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0));
        }
        assert_eq!(
            renderer.capture([64, 64], &normal).unwrap().rgba,
            visible.rgba
        );
    }

    #[test]
    fn resident_native_submission_retains_replaced_snapshot_until_fence() {
        let gpu = GpuContext::headless().unwrap();
        let mesh = super::super::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "retirement",
        )
        .unwrap();
        let project = Arc::new(AssetProject::new(mesh, [8, 8]).unwrap());
        let mut evaluator = crate::asset::evaluator::GpuEvaluator::new(gpu.clone()).unwrap();
        let old = Arc::new(
            evaluator
                .evaluate_resident(&project, 1, 1, &|| false)
                .unwrap(),
        );
        let next = Arc::new(
            evaluator
                .evaluate_resident(&project, 2, 2, &|| false)
                .unwrap(),
        );
        let weak = Arc::downgrade(&old);
        let both_scenes_bytes = evaluator.resident_bytes();
        assert!(both_scenes_bytes > 0);
        let mut renderer = MeshRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
        renderer
            .set_resident_scene(project.clone(), old.clone())
            .unwrap();
        // Hold a completion callback explicitly so driver speed cannot make the
        // in-flight reservation assertion timing-dependent.
        let completion = renderer.submission_retirement();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        assert!(
            renderer
                .prepare_native([16, 16], &ViewSettings::framed(&project.mesh), &mut encoder)
                .unwrap()
        );
        renderer.set_resident_scene(project, next).unwrap();
        drop(old);
        assert_eq!(evaluator.resident_bytes(), both_scenes_bytes);
        assert!(
            weak.upgrade().is_some(),
            "submitted scene must keep its snapshot reservation alive across replacement"
        );
        gpu.queue.submit([encoder.finish()]);
        gpu.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .unwrap();
        assert_eq!(evaluator.resident_bytes(), both_scenes_bytes);
        completion();
        assert_eq!(evaluator.resident_bytes(), both_scenes_bytes / 2);
        assert!(
            weak.upgrade().is_none(),
            "completed submission must retire its replaced snapshot"
        );
    }

    #[test]
    fn resident_scene_binds_prepared_views_and_preserves_snapshot_picking() {
        use crate::asset::{MaterialLayer, MaterialOperation, evaluator::GpuEvaluator};
        let gpu = GpuContext::headless().unwrap();
        let mesh = super::super::mesh::from_obj(
            b"v -1 -1 0\nv 1 -1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0.5 1\nf 1/1 2/2 3/3\n",
            "resident triangle",
        )
        .unwrap();
        let mut project = AssetProject::new(mesh, [32, 17]).unwrap();
        let mut fill = MaterialLayer::new(2, "color", MaterialOperation::Fill);
        fill.channels
            .insert(Channel::BaseColor, [0.31, 0.57, 0.73, 1.]);
        project.texture_sets[0].layers.push(fill);
        let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
        let snapshot = Arc::new(
            evaluator
                .evaluate_resident(&project, 1, 1, &|| false)
                .unwrap(),
        );
        let maps = Arc::new(BTreeMap::from([(
            1,
            Arc::new(
                evaluator
                    .evaluate_set(&project, 1, [32, 17], &|| false)
                    .unwrap(),
            ),
        )]));
        let project = Arc::new(project);
        let mut direct = MeshRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
        let mut reference =
            MeshRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
        direct
            .set_resident_scene(project.clone(), snapshot.clone())
            .unwrap();
        assert!(
            direct.scene.as_ref().unwrap().1.is_empty(),
            "acceptance must not materialize CPU maps"
        );
        assert_eq!(
            direct.batches[0].views[0],
            *snapshot.sets[&1].channels[&Channel::BaseColor]
                .display_view
                .as_ref()
                .unwrap()
        );
        reference.set_scene(project.clone(), maps.clone()).unwrap();
        let view = ViewSettings {
            mode: ViewMode::Unlit,
            ..ViewSettings::framed(&project.mesh)
        };
        let accepted = direct.capture([48, 48], &view).unwrap();
        assert_eq!(
            accepted.rgba,
            reference.capture([48, 48], &view).unwrap().rgba
        );
        assert!(
            direct.pick([24., 24.], [48, 48], &view).unwrap().is_some(),
            "GPU-verified opaque scenes pick without readback"
        );
        let readback = ResidentReadback::new(gpu);
        let opacity =
            read_resident_channel(&readback, snapshot.clone(), 1, Channel::Opacity).unwrap();
        let picking = Arc::new(BTreeMap::from([(
            1,
            Arc::new(EvaluatedSet {
                texture_set_id: 1,
                resolution: [32, 17],
                maps: BTreeMap::from([(Channel::Opacity, opacity)]),
            }),
        )]));
        assert!(direct.install_pick_maps(&snapshot, picking.clone()));
        assert_eq!(
            serde_json::to_value(direct.pick([24., 24.], [48, 48], &view).unwrap()).unwrap(),
            serde_json::to_value(reference.pick([24., 24.], [48, 48], &view).unwrap()).unwrap()
        );
        let mut transparent_project = (*project).clone();
        transparent_project.texture_sets[0].layers[0]
            .channels
            .insert(Channel::Opacity, [0., 0., 0., 1.]);
        let project = Arc::new(transparent_project);
        let next = Arc::new(
            evaluator
                .evaluate_resident(&project, 2, 2, &|| false)
                .unwrap(),
        );
        direct
            .set_resident_scene(project.clone(), next.clone())
            .unwrap();
        assert!(!direct.install_pick_maps(&snapshot, picking));
        assert!(next.sets[&1].transparent);
        let opacity = read_resident_channel(&readback, next.clone(), 1, Channel::Opacity).unwrap();
        let transparent_picking = Arc::new(BTreeMap::from([(
            1,
            Arc::new(EvaluatedSet {
                texture_set_id: 1,
                resolution: [32, 17],
                maps: BTreeMap::from([(Channel::Opacity, opacity)]),
            }),
        )]));
        assert!(direct.install_pick_maps(&next, transparent_picking));
        assert!(direct.pick([24., 24.], [48, 48], &view).unwrap().is_none());
        let accepted = direct.capture([48, 48], &view).unwrap();

        let mut invalid = evaluator
            .evaluate_resident(&project, 3, 3, &|| false)
            .unwrap();
        invalid.sets.remove(&1);
        assert!(
            direct
                .set_resident_scene(project, Arc::new(invalid))
                .is_err()
        );
        assert!(Arc::ptr_eq(direct.resident_scene.as_ref().unwrap(), &next));
        assert_eq!(accepted.rgba, direct.capture([48, 48], &view).unwrap().rgba);
    }

    #[test]
    fn reused_geometry_tracks_opacity_and_rebound_material_identity() {
        let gpu = GpuContext::headless().unwrap();
        let mesh = super::super::mesh::from_obj(
            b"v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl A\nf 1/1 2/2 3/3\nusemtl B\nf 1/1 3/3 4/4\n", "rebound maps").unwrap();
        let mut project = AssetProject::new(mesh, [8, 4]).unwrap();
        let pixels = |value: [f32; 4]| {
            Arc::new(Pixels {
                width: 8,
                height: 4,
                channels: 4,
                bits: 8,
                data: value.repeat(32),
            })
        };
        let mut maps: MaterialMaps = project
            .texture_sets
            .iter()
            .map(|set| {
                let channels = Channel::ALL
                    .into_iter()
                    .map(|channel| {
                        let value = match channel {
                            Channel::BaseColor => {
                                if set.id == 1 {
                                    [0.8, 0.1, 0.1, 1.]
                                } else {
                                    [0.1, 0.8, 0.1, 1.]
                                }
                            }
                            Channel::Normal => [0.5, 0.5, 1., 1.],
                            _ => channel.default_value(),
                        };
                        (channel, pixels(value))
                    })
                    .collect();
                (
                    set.id,
                    Arc::new(EvaluatedSet {
                        texture_set_id: set.id,
                        resolution: [8, 4],
                        maps: channels,
                    }),
                )
            })
            .collect();
        let view = ViewSettings {
            mode: ViewMode::Unlit,
            ..ViewSettings::framed(&project.mesh)
        };
        let mut renderer = MeshRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
        renderer
            .set_scene(Arc::new(project.clone()), Arc::new(maps.clone()))
            .unwrap();
        let initial = renderer.capture([32, 32], &view).unwrap();
        for step in 0..4 {
            if step < 2 {
                let set = &maps[&1];
                let mut channels = set.maps.clone();
                channels.insert(
                    Channel::Opacity,
                    pixels([if step == 0 { 0.4 } else { 1. }; 4]),
                );
                maps.insert(
                    1,
                    Arc::new(EvaluatedSet {
                        texture_set_id: 1,
                        resolution: [8, 4],
                        maps: channels,
                    }),
                );
            } else if step == 2 {
                project.texture_sets[0].material = 1;
                project.texture_sets[1].material = 0;
            } else {
                for set in &mut project.texture_sets {
                    let old = maps.remove(&set.id).unwrap();
                    set.id += 10;
                    maps.insert(
                        set.id,
                        Arc::new(EvaluatedSet {
                            texture_set_id: set.id,
                            resolution: old.resolution,
                            maps: old.maps.clone(),
                        }),
                    );
                }
            }
            let project = Arc::new(project.clone());
            let maps = Arc::new(maps.clone());
            renderer.set_scene(project.clone(), maps.clone()).unwrap();
            let actual = renderer.capture([32, 32], &view).unwrap();
            let mut fresh =
                MeshRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
            fresh.set_scene(project, maps).unwrap();
            assert!(
                actual.rgba == fresh.capture([32, 32], &view).unwrap().rgba,
                "cached scene must match independent upload after opacity/rebinding step {step}"
            );
            if step == 0 {
                assert!(actual.rgba != initial.rgba);
            }
            if step == 1 {
                assert!(actual.rgba == initial.rgba);
            }
            if step == 2 {
                assert!(actual.rgba != initial.rgba);
            }
        }
    }

    #[test]
    fn two_k_single_channel_replacement_shares_accepted_gpu_maps() {
        let gpu = GpuContext::headless().unwrap();
        let mesh = super::super::mesh::from_obj(
            b"v -1 -1 0\nv 1 -1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0.5 1\nf 1/1 2/2 3/3\n",
            "shared maps",
        )
        .unwrap();
        let project = Arc::new(AssetProject::new(mesh, [2048, 2048]).unwrap());
        let pixels = |v| {
            Arc::new(Pixels {
                width: 2048,
                height: 2048,
                channels: 4,
                bits: 8,
                data: vec![v; 2048 * 2048 * 4],
            })
        };
        let shared = pixels(0.25);
        let mut set = EvaluatedSet {
            texture_set_id: 1,
            resolution: [2048, 2048],
            maps: Channel::ALL
                .into_iter()
                .map(|c| (c, shared.clone()))
                .collect(),
        };
        let mut renderer = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
        renderer
            .set_scene(
                project.clone(),
                Arc::new(BTreeMap::from([(
                    1,
                    Arc::new(EvaluatedSet {
                        texture_set_id: 1,
                        resolution: [2048, 2048],
                        maps: set.maps.clone(),
                    }),
                )])),
            )
            .unwrap();
        let view = ViewSettings {
            mode: ViewMode::Unlit,
            ..ViewSettings::framed(&project.mesh)
        };
        let before = renderer.capture([32, 32], &view).unwrap();
        set.maps.insert(Channel::BaseColor, pixels(0.75));
        renderer
            .set_scene(
                project.clone(),
                Arc::new(BTreeMap::from([(1, Arc::new(set))])),
            )
            .expect("a 2K color edit must fit by retaining the seven accepted GPU maps");
        let after = renderer.capture([32, 32], &view).unwrap();
        assert!(
            before.rgba != after.rgba,
            "the changed map must reach the rendered scene"
        );
    }

    #[test]
    fn two_1024_texture_sets_replace_without_losing_valid_scene() {
        let gpu = GpuContext::headless().unwrap();
        let mesh=super::super::mesh::from_obj(b"v -1 -1 0\nv 1 -1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0.5 1\nusemtl A\nf 1/1 2/2 3/3\nusemtl B\nf 1/1 2/2 3/3\n","two material replacement").unwrap();
        let project = Arc::new(AssetProject::new(mesh, [1024, 1024]).unwrap());
        assert_eq!(project.texture_sets.len(), 2);
        let make_maps = |value: f32| {
            let shared = Arc::new(Pixels {
                width: 1024,
                height: 1024,
                channels: 4,
                bits: 8,
                data: vec![value; 1024 * 1024 * 4],
            });
            Arc::new(
                project
                    .texture_sets
                    .iter()
                    .map(|s| {
                        (
                            s.id,
                            Arc::new(EvaluatedSet {
                                texture_set_id: s.id,
                                resolution: [1024, 1024],
                                maps: Channel::ALL
                                    .into_iter()
                                    .map(|c| (c, shared.clone()))
                                    .collect(),
                            }),
                        )
                    })
                    .collect::<MaterialMaps>(),
            )
        };
        let mut renderer = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
        renderer
            .set_scene(project.clone(), make_maps(0.25))
            .unwrap();
        renderer
            .set_scene(project.clone(), make_maps(0.75))
            .expect("normal two-set preview edit must replace the current scene");
        let accepted = renderer.scene.as_ref().unwrap().1.clone();
        assert!(
            renderer
                .set_scene(project.clone(), Arc::new(BTreeMap::new()))
                .is_err()
        );
        assert!(
            Arc::ptr_eq(&renderer.scene.as_ref().unwrap().1, &accepted),
            "invalid replacement preserves existing GPU scene"
        );
        let view = ViewSettings::framed(&project.mesh);
        assert!(
            renderer.capture([32, 32], &view).is_ok(),
            "accepted scene must render immediately after rejected replacement"
        );
        assert!(
            renderer.replacement_error.is_some(),
            "replacement diagnostic remains available"
        );
        let mut encoder = renderer
            .gpu
            .device
            .create_command_encoder(&Default::default());
        renderer
            .prepare_native([32, 32], &view, &mut encoder)
            .unwrap();
        assert!(renderer.native_ready);
        assert!(
            renderer
                .set_scene(project.clone(), Arc::new(BTreeMap::new()))
                .is_err()
        );
        assert!(
            renderer.native_is_ready(),
            "rejection must not invalidate accepted native image"
        );
        assert!(
            renderer.last_error.is_none(),
            "replacement diagnostic is distinct from native preparation errors"
        );
        assert!(renderer.pick([16., 16.], [32, 32], &view).is_ok());
        assert!(
            renderer.replacement_error.is_some(),
            "successful rendering must not erase replacement diagnostic"
        );
    }
    #[test]
    fn capture_allocation_failure_returns_error_and_preserves_scene() {
        let gpu = GpuContext::headless().unwrap();
        let mesh = super::super::mesh::from_obj(
            b"v -1 -1 0\nv 1 -1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0.5 1\nf 1/1 2/2 3/3\n",
            "allocation regression",
        )
        .unwrap();
        let project = Arc::new(AssetProject::new(mesh, [1, 1]).unwrap());
        let set = &project.texture_sets[0];
        let maps = Arc::new(BTreeMap::from([(
            set.id,
            Arc::new(EvaluatedSet {
                texture_set_id: set.id,
                resolution: [1, 1],
                maps: Channel::ALL
                    .into_iter()
                    .map(|channel| {
                        let value = if channel == Channel::Normal {
                            [0.5, 0.5, 1., 1.]
                        } else {
                            channel.default_value()
                        };
                        (
                            channel,
                            Arc::new(Pixels {
                                width: 1,
                                height: 1,
                                channels: 4,
                                bits: 8,
                                data: value.to_vec(),
                            }),
                        )
                    })
                    .collect(),
            }),
        )]));
        let settings = ViewSettings::framed(&project.mesh);
        let mut renderer = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
        renderer.set_scene(project.clone(), maps.clone()).unwrap();
        let before = renderer.capture([32, 24], &settings).unwrap();
        let error = renderer
            .capture_with_allocator([32, 24], &settings, |device, _| {
                // Deterministic validation rejection, before allocation: do not exhaust VRAM.
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("injected oversized capture readback"),
                    size: device.limits().max_buffer_size + 4,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
            .err()
            .expect("allocation failure must return an error");
        assert!(
            error.contains("Mesh capture allocation/encoding/submission"),
            "{error}"
        );
        let (retained_project, retained_maps) = renderer.scene.as_ref().unwrap();
        assert!(Arc::ptr_eq(retained_project, &project));
        assert!(Arc::ptr_eq(retained_maps, &maps));
        let after = renderer.capture([32, 24], &settings).unwrap();
        assert_eq!(before.rgba, after.rgba);

        // An intentional error after recovery must reach the uncaptured handler:
        // a leaked validation scope would silently intercept this probe.
        let uncaptured = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = uncaptured.clone();
        renderer.gpu.device.on_uncaptured_error(Arc::new(move |_| {
            observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        let _probe = renderer.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post-capture scope drainage probe"),
            size: renderer.gpu.device.limits().max_buffer_size + 4,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        assert_eq!(uncaptured.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}

#[cfg(test)]
mod pick_snapshot_cpu_tests {
    use super::*;
    #[test]
    fn snapshot_keeps_original_opacity_geometry_and_reports_shared_lease() {
        let mesh = super::super::mesh::from_obj(
            b"v -1 -1 0\nv 1 -1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt .5 1\nf 1/1 2/2 3/3\n",
            "snapshot",
        )
        .unwrap();
        let mut project = AssetProject::new(mesh, [8, 8]).unwrap();
        let pixels = Arc::new(crate::pixels::Pixels::new(8, 8, 4, vec![1.; 256]).unwrap());
        let maps = MaterialMaps::from([(
            1,
            Arc::new(super::super::evaluator::EvaluatedSet {
                texture_set_id: 1,
                resolution: [8, 8],
                maps: BTreeMap::from([(Channel::Opacity, pixels.clone())]),
            }),
        )]);
        let snapshot = PickSnapshot::from_scene(&project, &maps, false, 0).unwrap();
        let settings = ViewSettings::framed(&project.mesh);
        let point = snapshot
            .pick_cancellable([50., 50.], [100, 100], &settings, &|| false)
            .unwrap()
            .expect("original opacity remains pickable");
        assert_eq!(point.triangle, 0);
        assert_eq!(
            snapshot.opacity_leases(),
            vec![(Arc::as_ptr(&pixels) as usize, 1024)]
        );
        project.texture_sets[0]
            .layers
            .push(super::super::MaterialLayer::new(
                2,
                "not retained",
                super::super::MaterialOperation::Paint {
                    base: None,
                    strokes: vec![],
                },
            ));
        drop(project);
        drop(maps);
        assert!(
            snapshot
                .pick_cancellable([50., 50.], [100, 100], &settings, &|| false)
                .unwrap()
                .is_some()
        );
        let opaque = PickSnapshot::from_scene(
            &AssetProject::new((**snapshot.mesh()).clone(), [8, 8]).unwrap(),
            &MaterialMaps::new(),
            true,
            0,
        )
        .unwrap();
        assert!(opaque.opacity_leases().is_empty());
        assert!(
            opaque
                .pick_cancellable([50., 50.], [100, 100], &settings, &|| false)
                .unwrap()
                .is_some()
        );
    }
    #[test]
    fn cancellation_is_checked_during_a_single_long_ray_traversal() {
        let obj = format!(
            "v -1 -1 0\nv 1 -1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt .5 1\n{}",
            "f 1/1 2/2 3/3\n".repeat(600)
        );
        let project = AssetProject::new(
            super::super::mesh::from_obj(obj.as_bytes(), "cancel-ray").unwrap(),
            [8, 8],
        )
        .unwrap();
        let snapshot = PickSnapshot::from_scene(&project, &MaterialMaps::new(), true, 0).unwrap();
        let count = std::cell::Cell::new(0);
        let result = snapshot.pick_cancellable(
            [50., 50.],
            [100, 100],
            &ViewSettings::framed(&project.mesh),
            &|| {
                let calls = count.get() + 1;
                count.set(calls);
                calls >= 2
            },
        );
        assert!(result.is_err());
        assert_eq!(count.get(), 2);
    }
}
