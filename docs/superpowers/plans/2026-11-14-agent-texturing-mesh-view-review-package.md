## New file src/asset/render.rs
```
//! Shared hardware mesh presentation. All coordinates and camera rays are Y-up.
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    pub vertical_fov_degrees: f32,
    pub near: f32,
    pub far: f32,
}
impl Camera {
    pub fn framed(mesh: &MeshAsset) -> Self {
        let (lo, hi) = mesh.bounds();
        let center = (Vec3::from(lo) + Vec3::from(hi)) * 0.5;
        let radius = (Vec3::from(hi) - Vec3::from(lo)).length().max(0.01) * 0.5;
        Self {
            eye: (center + Vec3::new(0.8, 0.5, 1.8).normalize() * radius * 3.).to_array(),
            target: center.to_array(),
            up: [0., 1., 0.],
            vertical_fov_degrees: 45.,
            near: radius * 0.01,
            far: radius * 10.,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        let eye = Vec3::from(self.eye);
        let delta = Vec3::from(self.target) - eye;
        let up = Vec3::from(self.up);
        if !eye.is_finite()
            || !delta.is_finite()
            || !up.is_finite()
            || delta.length_squared() < 1e-12
            || delta
                .normalize()
                .cross(up.normalize_or_zero())
                .length_squared()
                < 1e-8
            || !self.vertical_fov_degrees.is_finite()
            || !(1.0..=170.).contains(&self.vertical_fov_degrees)
            || !self.near.is_finite()
            || !self.far.is_finite()
            || self.near < 1e-6
            || self.far > 1e12
            || self.far <= self.near
            || self.far / self.near > 1e7
        {
            return Err("Camera needs finite eye/target, independent up, 1–170 degree field of view and positive near < far (ratio <= 1e7)".into());
        }
        Ok(())
    }
    fn matrix(&self, size: [u32; 2]) -> Mat4 {
        Mat4::perspective_rh(
            self.vertical_fov_degrees.to_radians(),
            size[0] as f32 / size[1] as f32,
            self.near,
            self.far,
        ) * Mat4::look_at_rh(self.eye.into(), self.target.into(), self.up.into())
    }
    /// Pixel-edge coordinates: (0,0) is top-left; use x+0.5,y+0.5 for pixel centers.
    pub fn ray(&self, pixel: [f32; 2], size: [u32; 2]) -> Result<([f32; 3], [f32; 3]), String> {
        self.validate()?;
        validate_size(size)?;
        if pixel.iter().any(|v| !v.is_finite())
            || pixel[0] < 0.
            || pixel[1] < 0.
            || pixel[0] > size[0] as f32
            || pixel[1] > size[1] as f32
        {
            return Err("Ray pixel lies outside viewport".into());
        }
        let inv = self.matrix(size).inverse();
        let world = inv.project_point3(Vec3::new(
            2. * pixel[0] / size[0] as f32 - 1.,
            1. - 2. * pixel[1] / size[1] as f32,
            0.,
        ));
        let direction = (world - Vec3::from(self.eye)).normalize();
        if !direction.is_finite() {
            return Err("Camera precision cannot resolve a finite ray; move the camera nearer the mesh scale".into());
        }
        Ok((self.eye, direction.to_array()))
    }
}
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
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewSettings {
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
fn validate_size(s: [u32; 2]) -> Result<(), String> {
    if s.contains(&0)
        || s.iter().any(|v| *v > 4096)
        || u64::from(s[0]) * u64::from(s[1]) > 16_000_000
    {
        Err("Viewport must be 1–4096 per axis and at most 16 million pixels".into())
    } else {
        Ok(())
    }
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    tangent: [f32; 4],
    uv: [f32; 2],
    part: u32,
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
    vertices: wgpu::Buffer,
    count: u32,
    bind: wgpu::BindGroup,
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
    sampler: wgpu::Sampler,
    mips: MipGenerator,
    batches: Vec<Batch>,
    scene: Option<(Arc<AssetProject>, Arc<MaterialMaps>)>,
    target: Option<Target>,
    blit_pipeline: wgpu::RenderPipeline,
    pub last_error: Option<String>,
    native_ready: bool,
    scene_error: Option<String>,
    resident_bytes: u64,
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
        d.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        d.push_error_scope(wgpu::ErrorFilter::Validation);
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
        let attrs =
            wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x4,3=>Float32x2,4=>Uint32];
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
        finish_gpu_scopes(d, "Mesh pipeline")?;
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
            sampler,
            mips,
            batches: vec![],
            scene: None,
            target: None,
            blit_pipeline,
            last_error: None,
            native_ready: false,
            scene_error: None,
            resident_bytes: 0,
        })
    }
    pub fn set_scene(
        &mut self,
        project: Arc<AssetProject>,
        maps: Arc<MaterialMaps>,
    ) -> Result<(), String> {
        let result = self.replace_scene(project, maps);
        self.last_error = result.as_ref().err().cloned();
        self.scene_error = self.last_error.clone();
        self.native_ready = false;
        result
    }
    fn replace_scene(
        &mut self,
        project: Arc<AssetProject>,
        maps: Arc<MaterialMaps>,
    ) -> Result<(), String> {
        if self
            .scene
            .as_ref()
            .is_some_and(|(p, m)| Arc::ptr_eq(p, &project) && Arc::ptr_eq(m, &maps))
        {
            return Ok(());
        }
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
        if total > 256 * 1024 * 1024 {
            return Err("Expanded mesh exceeds 256 MiB GPU geometry limit".into());
        }
        for set in &project.texture_sets {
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
                    || pixels.data.iter().any(|v| !v.is_finite())
                {
                    return Err("Invalid evaluated RGBA map".into());
                }
                total = total.saturating_add(n * 8 * 2);
            }
        }
        if total.saturating_add(self.resident_bytes) > 320 * 1024 * 1024 {
            return Err("Scene replacement exceeds GPU storage budget: 320 MiB including current scene; 192 MiB reserved for bounded viewport/readback".into());
        }
        let mut geometry: BTreeMap<u32, Vec<Vertex>> = BTreeMap::new();
        for t in &project.mesh.triangles {
            let vertices = geometry.entry(t.material).or_default();
            for &index in &t.vertices {
                let v = &project.mesh.vertices[index as usize];
                vertices.push(Vertex {
                    position: v.position,
                    normal: v.normal,
                    tangent: v.tangent,
                    uv: v.uv,
                    part: t.part,
                });
            }
        }
        self.gpu
            .device
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        self.gpu
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut batches = vec![];
        for set in &project.texture_sets {
            let Some(vertices) = geometry.get(&set.material) else {
                continue;
            };
            let evaluated = &maps[&set.id];
            let mut views = vec![];
            for c in Channel::ALL {
                let p = &evaluated.maps[&c];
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
            }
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
            let bind = self
                .gpu
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("mesh material"),
                    layout: &self.layout,
                    entries: &entries,
                });
            let buffer = self
                .gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("mesh geometry"),
                    contents: bytemuck::cast_slice(vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            let transparent = evaluated.maps[&Channel::Opacity]
                .data
                .chunks_exact(4)
                .any(|v| v[0] < 1.);
            let centers = if transparent {
                vertices
                    .chunks_exact(3)
                    .map(|v| {
                        (Vec3::from(v[0].position)
                            + Vec3::from(v[1].position)
                            + Vec3::from(v[2].position))
                            / 3.
                    })
                    .collect()
            } else {
                vec![]
            };
            batches.push(Batch {
                vertices: buffer,
                count: vertices.len() as u32,
                bind,
                transparent,
                centers,
            });
        }
        finish_gpu_scopes(&self.gpu.device, "Mesh scene upload")?;
        self.batches = batches;
        self.sort_camera = None;
        self.transparent_order = None;
        self.resident_bytes = total;
        self.scene = Some((project, maps));
        Ok(())
    }
    /// Pick the nearest nonzero-opacity surface using this scene and camera.
    /// Full-resolution bilinear opacity sampling; raster inspection uses mip filtering.
    pub fn pick(
        &self,
        pixel: [f32; 2],
        size: [u32; 2],
        settings: &ViewSettings,
    ) -> Result<Option<super::mesh::SurfacePoint>, String> {
        if let Some(error) = &self.scene_error {
            return Err(error.clone());
        }
        let (project, maps) = self.scene.as_ref().ok_or("No evaluated mesh scene")?;
        pick_surface(project, maps, pixel, size, settings)
    }
    fn prepare(&mut self, size: [u32; 2], s: &ViewSettings) -> Result<(), String> {
        validate_size(size)?;
        s.validate()?;
        if let Some(error) = &self.scene_error {
            return Err(error.clone());
        }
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
            ViewMode::Channel(c) => 10 + Channel::ALL.iter().position(|x| *x == c).unwrap_or(0),
        };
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
        self.gpu
            .device
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        self.gpu
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        self.ensure_target(size);
        self.mode_lit = matches!(s.mode, ViewMode::Lit | ViewMode::Unlit);
        self.sort_transparency(&s.camera);
        if let Err(error) = finish_gpu_scopes(&self.gpu.device, "Mesh viewport preparation") {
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
    fn sort_transparency(&mut self, camera: &Camera) {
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
    pub fn prepare_native(
        &mut self,
        size: [u32; 2],
        s: &ViewSettings,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), String> {
        self.native_ready = false;
        let result = self.prepare(size, s);
        if let Err(e) = &result {
            self.last_error = Some(e.clone());
            return result;
        }
        self.last_error = None;
        self.encode(encoder);
        self.native_ready = true;
        Ok(())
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
        self.prepare(size, settings)?;
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder);
        let t = self.target.as_ref().ok_or("Missing render target")?;
        let stride = (size[0] * 4).div_ceil(256) * 256;
        let buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh bounded readback"),
            size: u64::from(stride) * u64::from(size[1]),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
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
        for pixel in rgba.chunks_exact_mut(4) {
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

fn sample_opacity(p: &crate::pixels::Pixels, uv: [f32; 2]) -> f32 {
    let x = uv[0] * p.width as f32 - 0.5;
    let y = (1. - uv[1]) * p.height as f32 - 0.5;
    let left = x.floor();
    let top = y.floor();
    let tx = x - left;
    let ty = y - top;
    let at = |x: f32, y: f32| {
        p.data[(y.clamp(0., (p.height - 1) as f32) as usize * p.width
            + x.clamp(0., (p.width - 1) as f32) as usize)
            * 4]
    };
    let a = at(left, top) * (1. - tx) + at(left + 1., top) * tx;
    let b = at(left, top + 1.) * (1. - tx) + at(left + 1., top + 1.) * tx;
    a * (1. - ty) + b * ty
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
    let (origin, direction) = settings.camera.ray(pixel, size)?;
    let origin = Vec3::from(origin);
    let direction = Vec3::from(direction);
    let forward = (Vec3::from(settings.camera.target) - origin).normalize();
    let mut nearest = f32::INFINITY;
    let mut hit = None;
    for (index, triangle) in project.mesh.triangles.iter().enumerate() {
        let [a, b, c] = triangle
            .vertices
            .map(|i| Vec3::from(project.mesh.vertices[i as usize].position));
        let e1 = b - a;
        let e2 = c - a;
        let cross = direction.cross(e2);
        let determinant = e1.dot(cross);
        if determinant.abs() < 1e-8 {
            continue;
        }
        let inverse = determinant.recip();
        let offset = origin - a;
        let u = offset.dot(cross) * inverse;
        let q = offset.cross(e1);
        let v = direction.dot(q) * inverse;
        let distance = e2.dot(q) * inverse;
        let depth = distance * direction.dot(forward);
        if u < 0.
            || v < 0.
            || u + v > 1.
            || distance < 0.
            || distance >= nearest
            || depth < settings.camera.near
            || depth > settings.camera.far
        {
            continue;
        }
        let point =
            project
                .mesh
                .surface_point(&project.mesh.sha256, index as u32, [1. - u - v, u, v])?;
        let set = project
            .texture_sets
            .iter()
            .find(|set| set.material == point.material)
            .ok_or("Missing picked material")?;
        let opacity = maps
            .get(&set.id)
            .ok_or("Missing picked maps")?
            .maps
            .get(&Channel::Opacity)
            .ok_or("Missing picked opacity")?;
        if sample_opacity(opacity, point.uv) <= 1. / 255. {
            continue;
        }
        nearest = distance;
        hit = Some(point);
    }
    Ok(hit)
}

/// Pop both scopes even when validation fails; errors never escape as a wgpu panic.
fn finish_gpu_scopes(device: &wgpu::Device, context: &str) -> Result<(), String> {
    let validation = pollster::block_on(device.pop_error_scope());
    let memory = pollster::block_on(device.pop_error_scope());
    if let Some(error) = validation.or(memory) {
        return Err(format!("{context}: {error}"));
    }
    Ok(())
}
```

## New file src/asset/render.wgsl
```
struct Params {
    matrix:mat4x4<f32>, view:mat4x4<f32>, eye:vec4<f32>, light:vec4<f32>, color:vec4<f32>, config:vec4<f32>, output:vec4<f32>
}
@group(0) @binding(0) var<uniform> p:Params;
@group(0) @binding(1) var base:texture_2d<f32>;
@group(0) @binding(2) var rough:texture_2d<f32>;
@group(0) @binding(3) var metal:texture_2d<f32>;
@group(0) @binding(4) var normal:texture_2d<f32>;
@group(0) @binding(5) var height:texture_2d<f32>;
@group(0) @binding(6) var ao:texture_2d<f32>;
@group(0) @binding(7) var emission:texture_2d<f32>;
@group(0) @binding(8) var opacity:texture_2d<f32>;
@group(0) @binding(9) var smp:sampler;
struct Out {
    @builtin(position) clip:vec4<f32>, @location(0) world:vec3<f32>, @location(1) normal:vec3<f32>, @location(2) tangent:vec4<f32>, @location(3) uv:vec2<f32>, @location(4) @interpolate(flat) part:u32
}
@vertex fn vs_main(@location(0) position:vec3<f32>,@location(1) n:vec3<f32>,@location(2) t:vec4<f32>,@location(3) uv:vec2<f32>,@location(4) part:u32)->Out {
    return Out(p.matrix*vec4(position,1.),position,n,t,uv,part);
}
fn srgb(c:vec3<f32>)->vec3<f32> {
    return select(1.055*pow(max(c,vec3(0.)),vec3(1./2.4))-vec3(0.055),12.92*c,c<=vec3(0.0031308));
}
fn linear(c:vec3<f32>)->vec3<f32> {
    return select(pow((c+vec3(0.055))/1.055,vec3(2.4)),c/12.92,c<=vec3(0.04045));
}
// Opposing normal-map texels can average to zero at a mip level.
fn safe_normalize(value:vec3<f32>, fallback:vec3<f32>)->vec3<f32> {
    let magnitude=dot(value,value);
    if magnitude<1e-12 { return fallback; }
    return value*inverseSqrt(magnitude);
}
@fragment fn fs_main(i:Out,@builtin(front_facing) front:bool)->@location(0) vec4<f32> {
    let uv=vec2(i.uv.x,1.-i.uv.y);
    let b=textureSample(base,smp,uv).rgb;
    let r=clamp(textureSample(rough,smp,uv).r,0.045,1.);
    let m=clamp(textureSample(metal,smp,uv).r,0.,1.);
    let nm=safe_normalize(textureSample(normal,smp,uv).rgb*2.-vec3(1.),vec3(0.,0.,1.));
    let h=textureSample(height,smp,uv).r;
    let occ=textureSample(ao,smp,uv).r;
    let e=textureSample(emission,smp,uv).rgb;
    let alpha=textureSample(opacity,smp,uv).r;
    if alpha<=1./255. {
        discard;
    }
    var n=normalize(i.normal);
    let t=normalize(i.tangent.xyz-n*dot(n,i.tangent.xyz));
    let bitangent=cross(n,t)*i.tangent.w;
    n=normalize(t*nm.x+bitangent*nm.y+n*nm.z);
    if !front {
        n = -n;
    }
    let mode=u32(p.config.y);
    var c=b;
    var inspection=false;
    if mode==0u {
        let l=normalize(p.light.xyz);
        let v=normalize(p.eye.xyz-i.world);
        let hv=safe_normalize(l+v,n);
        let ndl=max(dot(n,l),0.);
        let ndv=max(dot(n,v),0.001);
        let ndh=max(dot(n,hv),0.);
        let vdh=max(dot(v,hv),0.);
        let a=r*r;
        let a2=a*a;
        let denom=ndh*ndh*(a2-1.)+1.;
        let distribution=a2/(3.14159265*denom*denom);
        let k=(r+1.)*(r+1.)/8.;
        let geometry=ndv/(ndv*(1.-k)+k)*ndl/(ndl*(1.-k)+k);
        let f0=mix(vec3(0.04),b,m);
        let fresnel=f0+(vec3(1.)-f0)*pow(1.-vdh,5.);
        let spec=distribution*geometry*fresnel/max(4.*ndv*ndl,0.001);
        let diffuse=(vec3(1.)-fresnel)*(1.-m)*b/3.14159265;
        c=(diffuse+spec)*p.light.w*p.color.rgb*ndl+b*(1.-m)*occ*p.color.a+f0*occ*p.color.a*0.25+e;
        c=c*exp2(p.config.x);
        c=c/(vec3(1.)+c);
    }
    else if mode==2u {
        let id=i.part+1u;
        c=vec3(f32(id&255u),f32((id>>8u)&255u),f32((id>>16u)&255u))/255.;
        inspection=true;
    }
    else if mode==3u {
        c=n*0.5+vec3(0.5);
        inspection=true;
    }
    else if mode==4u {
        let distance=-(p.view*vec4(i.world,1.)).z;
        c=vec3(clamp((distance-p.config.z)/(p.config.w-p.config.z),0.,1.));
        inspection=true;
    }
    else if mode==5u {
        c=vec3(i.uv,0.);
        inspection=true;
    }
    else if mode>=10u {
        inspection=true;
        switch mode {
            case 10u: {
                c=srgb(b);
            }
            case 11u: {
                c=vec3(textureSample(rough,smp,uv).r);
            }
            case 12u: {
                c=vec3(m);
            }
            case 13u: {
                c=nm*0.5+vec3(0.5);
            }
            case 14u: {
                c=vec3(h*0.5+0.5);
            }
            case 15u: {
                c=vec3(occ);
            }
            case 16u: {
                c=srgb(e);
            }
            default: {
                c=vec3(alpha);
            }
        }
    }
    if inspection {
        c=clamp(c,vec3(0.),vec3(1.));
        if p.output.x>0.5 {
            c=linear(c);
        }
    }
    else if p.output.x<0.5 {
        c=srgb(c);
    }
    return vec4(c,select(1.,clamp(alpha,0.,1.),mode<=1u));
}
```

## New file src/asset/composite.wgsl
```
struct Out {
    @builtin(position) pos:vec4<f32>, @location(0) uv:vec2<f32>
}
@vertex fn vs_main(@builtin(vertex_index) id:u32)->Out {
    let q=vec2(f32((id<<1u)&2u),f32(id&2u));
    return Out(vec4(q*2.-1.,0.,1.),vec2(q.x,1.-q.y));
}
@group(0) @binding(0) var source:texture_2d<f32>;
@group(0) @binding(1) var smp:sampler;
@group(0) @binding(2) var<uniform> transfer:vec4<f32>;
@fragment fn fs_main(i:Out)->@location(0) vec4<f32> {
    let c=textureSampleLevel(source,smp,i.uv,0.);
    if transfer.x>0.5 {
        return c;
    }
    let straight=c.rgb/max(c.a,0.00001);
    let encoded=select(1.055*pow(max(straight,vec3(0.)),vec3(1./2.4))-vec3(0.055),12.92*straight,straight<=vec3(0.0031308));
    return vec4(encoded*c.a,c.a);
}
```

## New file src/app/asset_view.rs
```
//! Native adapter renders the shared scene with private depth, then composites in egui.
use crate::{
    asset::render::{MeshRenderer, ViewSettings},
    gpu::wgpu,
};
use eframe::{egui, egui_wgpu};
use std::sync::{Arc, Mutex};
struct Callback {
    renderer: Arc<Mutex<MeshRenderer>>,
    settings: ViewSettings,
    rect: egui::Rect,
    ctx: egui::Context,
}
impl egui_wgpu::CallbackTrait for Callback {
    fn prepare(
        &self,
        _: &wgpu::Device,
        _: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        _: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Ok(mut r) = self.renderer.lock() {
            let size = [
                (self.rect.width() * screen.pixels_per_point)
                    .round()
                    .max(1.) as u32,
                (self.rect.height() * screen.pixels_per_point)
                    .round()
                    .max(1.) as u32,
            ];
            if r.prepare_native(size, &self.settings, encoder).is_err() {
                self.ctx.request_repaint();
            }
        }
        Vec::new()
    }
    fn paint(
        &self,
        _: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _: &egui_wgpu::CallbackResources,
    ) {
        if let Ok(r) = self.renderer.lock() {
            r.draw_native(pass)
        }
    }
}
pub fn canvas(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    renderer: Arc<Mutex<MeshRenderer>>,
    settings: ViewSettings,
) -> Result<(), String> {
    settings.validate()?;
    let error = renderer
        .lock()
        .map_err(|_| "Mesh renderer lock was poisoned")?
        .last_error
        .clone();
    ui.painter()
        .rect_filled(rect, 0., egui::Color32::from_rgb(20, 24, 29));
    ui.painter().add(egui_wgpu::Callback::new_paint_callback(
        rect,
        Callback {
            renderer,
            settings,
            rect,
            ctx: ui.ctx().clone(),
        },
    ));
    if let Some(error) = error {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            &error,
            egui::FontId::proportional(14.),
            egui::Color32::LIGHT_RED,
        );
        return Err(error);
    }
    Ok(())
}
```

## New file tests/asset_render.rs
```
use std::sync::Arc;
use texture_workshop::{
    asset::{
        AssetProject, Channel,
        evaluator::EvaluatedSet,
        mesh::from_obj,
        render::{Camera, MeshRenderer, ViewMode, ViewSettings},
        runtime::MaterialMaps,
    },
    gpu::{GpuContext, wgpu},
    pixels::Pixels,
    presentation::DisplayImage,
};
fn project() -> Arc<AssetProject> {
    let mesh=from_obj(b"v -1 -1 0\nv 0 -1 0\nv 0 1 0\nv -1 1 0\nv 1 -1 0\nv 1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\no Left\nusemtl A\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\no Right\nusemtl B\nf 2/1 5/2 6/3\nf 2/1 6/3 3/4\n", "two panels").unwrap();
    Arc::new(AssetProject::new(mesh, [8, 8]).unwrap())
}
fn maps(p: &AssetProject) -> Arc<MaterialMaps> {
    Arc::new(
        p.texture_sets
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let maps = Channel::ALL
                    .into_iter()
                    .map(|c| {
                        let value = match c {
                            Channel::BaseColor => {
                                if i == 0 {
                                    [0.5, 0.1, 0.05, 1.]
                                } else {
                                    [0.05, 0.5, 0.1, 1.]
                                }
                            }
                            Channel::Normal => [0.5, 0.5, 1., 1.],
                            Channel::Roughness => [0.5; 4],
                            Channel::Occlusion | Channel::Opacity => [1.; 4],
                            _ => [0., 0., 0., 1.],
                        };
                        (
                            c,
                            Arc::new(Pixels {
                                width: 8,
                                height: 8,
                                channels: 4,
                                bits: 8,
                                data: value.repeat(64),
                            }),
                        )
                    })
                    .collect();
                (
                    s.id,
                    Arc::new(EvaluatedSet {
                        texture_set_id: s.id,
                        resolution: [8, 8],
                        maps,
                    }),
                )
            })
            .collect(),
    )
}
fn settings(p: &AssetProject) -> ViewSettings {
    let mut s = ViewSettings::framed(&p.mesh);
    s.camera = Camera {
        eye: [0., 0., 4.],
        target: [0., 0., 0.],
        up: [0., 1., 0.],
        vertical_fov_degrees: 45.,
        near: 0.1,
        far: 10.,
    };
    s
}
fn pixel(i: &DisplayImage, x: usize, y: usize) -> [u8; 4] {
    i.rgba[(y * i.size[0] + x) * 4..][..4].try_into().unwrap()
}
#[test]
fn camera_rays_match_top_left_nonsquare() {
    let p = project();
    let c = settings(&p).camera;
    let (_, center) = c.ray([100., 50.], [200, 100]).unwrap();
    assert!((center[2] + 1.).abs() < 1e-6);
    let (_, corner) = c.ray([0., 0.], [200, 100]).unwrap();
    assert!(corner[0] < 0. && corner[1] > 0.);
    let mut bad = c;
    bad.up = [0., 0., 1.];
    assert!(bad.validate().is_err());
}
#[test]
fn hardware_render_material_ids_depth_uv_and_gamma() {
    let gpu = GpuContext::headless().unwrap();
    let p = project();
    let mut r = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    r.set_scene(p.clone(), maps(&p)).unwrap();
    let mut s = settings(&p);
    s.mode = ViewMode::Unlit;
    let i = r.capture([200, 100], &s).unwrap();
    let a = pixel(&i, 80, 50);
    let b = pixel(&i, 120, 50);
    assert!((a[0] as i32 - 128).abs() < 3, "{a:?}");
    assert!(b[1] > 120 && b[0] < 20, "{b:?}");
    s.mode = ViewMode::PartId;
    let ids = r.capture([200, 100], &s).unwrap();
    assert_ne!(pixel(&ids, 80, 50), pixel(&ids, 120, 50));
    s.mode = ViewMode::Depth;
    let d = r.capture([200, 100], &s).unwrap();
    assert!((pixel(&d, 80, 50)[0] as i32 - 100).abs() < 3);
    s.mode = ViewMode::Uv;
    let uv = r.capture([200, 100], &s).unwrap();
    assert!(pixel(&uv, 80, 40)[1] > pixel(&uv, 80, 60)[1]);
    s.mode = ViewMode::Lit;
    let lit = r.capture([200, 100], &s).unwrap();
    assert!(pixel(&lit, 80, 50)[0] > 20);
    if let Ok(dir) = std::env::var("ASSET_RENDER_EVIDENCE") {
        std::fs::create_dir_all(&dir).unwrap();
        for (name, img) in [
            ("unlit", i),
            ("part", ids),
            ("depth", d),
            ("uv", uv),
            ("lit", lit),
        ] {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("{name}.png")),
                &img.rgba,
                img.size[0] as u32,
                img.size[1] as u32,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
    assert!(r.capture([4096, 4096], &s).is_err());
    let mut invalid = (*maps(&p)).clone();
    invalid.remove(&p.texture_sets[0].id);
    assert!(r.set_scene(p.clone(), Arc::new(invalid)).is_err());
}
#[test]
fn gpu_transfer_normal_handedness_and_failure_recovery() {
    let gpu = GpuContext::headless().unwrap();
    let p = project();
    let mut s = settings(&p);
    s.mode = ViewMode::Unlit;
    let capture = |format| {
        let mut r = MeshRenderer::new(gpu.clone(), format).unwrap();
        r.set_scene(p.clone(), maps(&p)).unwrap();
        r.capture([101, 73], &s).unwrap()
    };
    let linear = capture(wgpu::TextureFormat::Rgba8Unorm);
    let srgb = capture(wgpu::TextureFormat::Bgra8UnormSrgb);
    for (a, b) in linear.rgba.iter().zip(&srgb.rgba) {
        assert!(
            (*a as i32 - *b as i32).abs() <= 1,
            "target transfer mismatch"
        );
    }
    let mut project = (*p).clone();
    let mesh = Arc::make_mut(&mut project.mesh);
    for v in &mut mesh.vertices {
        v.tangent = [1., 0., 0., -1.];
    }
    let project = Arc::new(project);
    let mut evaluated = (*maps(&project)).clone();
    for set in evaluated.values_mut() {
        let set = Arc::get_mut(set).unwrap();
        set.maps.insert(
            Channel::Normal,
            Arc::new(Pixels {
                width: 8,
                height: 8,
                channels: 4,
                bits: 8,
                data: [0.5, 1., 0.5, 1.].repeat(64),
            }),
        );
    }
    let mut r = MeshRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let evaluated = Arc::new(evaluated);
    r.set_scene(project.clone(), evaluated.clone()).unwrap();
    s.mode = ViewMode::Normal;
    let image = r.capture([200, 100], &s).unwrap();
    let n = pixel(&image, 80, 50);
    assert!(n[1] < 2 && n[0] > 125 && n[2] > 125, "{n:?}");
    // The same surface is visible and normal-flipped from its back.
    s.camera.eye = [0., 0., -4.];
    let back = r.capture([200, 100], &s).unwrap();
    assert!(pixel(&back, 80, 50)[1] > 253);
    // Failed native preparation blocks native paint, then valid settings recover.
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let mut bad = s.clone();
    bad.camera.near = -1.;
    assert!(r.prepare_native([200, 100], &bad, &mut encoder).is_err());
    assert!(r.last_error.is_some());
    r.prepare_native([200, 100], &s, &mut encoder).unwrap();
    assert!(r.last_error.is_none());
    gpu.queue.submit([encoder.finish()]);
    assert!(
        r.set_scene(project.clone(), Arc::new(MaterialMaps::new()))
            .is_err()
    );
    assert!(r.capture([200, 100], &s).is_err());
    r.set_scene(project, evaluated).unwrap();
    assert!(r.capture([200, 100], &s).is_ok());
}
#[test]
fn gpu_uv_color_orientation_and_linear_light_mips() {
    let gpu = GpuContext::headless().unwrap();
    let p = project();
    let mut m = (*maps(&p)).clone();
    for set in m.values_mut() {
        let set = Arc::get_mut(set).unwrap();
        let mut data = vec![];
        for y in 0..8 {
            for _x in 0..8 {
                data.extend(if y < 4 {
                    [1., 0., 0., 1.]
                } else {
                    [0., 0., 1., 1.]
                });
            }
        }
        set.maps.insert(
            Channel::BaseColor,
            Arc::new(Pixels {
                width: 8,
                height: 8,
                channels: 4,
                bits: 8,
                data,
            }),
        );
    }
    let mut r = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    r.set_scene(p.clone(), Arc::new(m)).unwrap();
    let mut s = settings(&p);
    s.mode = ViewMode::Unlit;
    let image = r.capture([200, 100], &s).unwrap();
    assert!(pixel(&image, 80, 35)[0] > 250);
    assert!(pixel(&image, 80, 65)[2] > 250);
    // A distant black/white checker must converge toward sRGB188, not sRGB128.
    let mut m = (*maps(&p)).clone();
    for set in m.values_mut() {
        let set = Arc::get_mut(set).unwrap();
        let mut data = vec![];
        for y in 0..8 {
            for x in 0..8 {
                let v = ((x + y) % 2) as f32;
                data.extend([v, v, v, 1.]);
            }
        }
        set.maps.insert(
            Channel::BaseColor,
            Arc::new(Pixels {
                width: 8,
                height: 8,
                channels: 4,
                bits: 8,
                data,
            }),
        );
    }
    r.set_scene(p.clone(), Arc::new(m)).unwrap();
    let image = r.capture([12, 8], &s).unwrap();
    let c = pixel(&image, 5, 4);
    assert!((c[0] as i32 - 188).abs() < 4, "linear-light mip {c:?}");
}
#[test]
fn gpu_continuous_transparency_blends_and_inspects_front_surface() {
    let gpu = GpuContext::headless().unwrap();
    let mut p = (*project()).clone();
    let mesh = Arc::make_mut(&mut p.mesh);
    let right_part = mesh.triangles.last().unwrap().part;
    let right: std::collections::HashSet<_> = mesh
        .triangles
        .iter()
        .filter(|t| t.part == right_part)
        .flat_map(|t| t.vertices)
        .collect();
    for index in right {
        let v = &mut mesh.vertices[index as usize];
        v.position[0] -= 1.;
        v.position[2] -= 0.3;
    }
    let p = Arc::new(p);
    let mut m = (*maps(&p)).clone();
    for (index, set) in p.texture_sets.iter().enumerate() {
        let e = Arc::get_mut(m.get_mut(&set.id).unwrap()).unwrap();
        let color = if index == 0 {
            [1., 0., 0., 1.]
        } else {
            [0., 0., 1., 1.]
        };
        e.maps.insert(
            Channel::BaseColor,
            Arc::new(Pixels {
                width: 8,
                height: 8,
                channels: 4,
                bits: 8,
                data: color.repeat(64),
            }),
        );
        let alpha = if index == 0 { 0.25 } else { 1. };
        e.maps.insert(
            Channel::Opacity,
            Arc::new(Pixels {
                width: 8,
                height: 8,
                channels: 4,
                bits: 8,
                data: [alpha, alpha, alpha, 1.].repeat(64),
            }),
        );
    }
    let mut r = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    r.set_scene(p.clone(), Arc::new(m)).unwrap();
    let mut s = settings(&p);
    s.mode = ViewMode::Unlit;
    let image = r.capture([200, 100], &s).unwrap();
    let c = pixel(&image, 80, 50);
    assert!(
        (c[0] as i32 - 137).abs() < 3 && (c[2] as i32 - 225).abs() < 3 && c[3] == 255,
        "continuous linear-light alpha: {c:?}"
    );
    s.mode = ViewMode::PartId;
    let ids = r.capture([200, 100], &s).unwrap();
    assert_eq!(pixel(&ids, 80, 50), [1, 0, 0, 255]);
    s.mode = ViewMode::Depth;
    let depth = r.capture([200, 100], &s).unwrap();
    assert!((pixel(&depth, 80, 50)[0] as i32 - 100).abs() < 3);
}
#[test]
fn hardware_reference_fixture_capture() {
    let Ok(path) = std::env::var("ASSET_RENDER_FIXTURE") else {
        return;
    };
    let directory = std::env::var("ASSET_RENDER_EVIDENCE").unwrap();
    std::fs::create_dir_all(&directory).unwrap();
    let mesh = from_obj(&std::fs::read(path).unwrap(), "reference washer").unwrap();
    let p = Arc::new(AssetProject::new(mesh, [8, 8]).unwrap());
    let mut evaluated = (*maps(&p)).clone();
    for (index, set) in p.texture_sets.iter().enumerate() {
        let e = Arc::get_mut(evaluated.get_mut(&set.id).unwrap()).unwrap();
        for channel in [
            Channel::BaseColor,
            Channel::Metallic,
            Channel::Roughness,
            Channel::Opacity,
        ] {
            let value = match (channel, index) {
                (Channel::BaseColor, 0) => [0.72, 0.78, 0.83, 1.],
                (Channel::BaseColor, _) => [0.08, 0.14, 0.18, 1.],
                (Channel::Metallic, 0) => [0.55; 4],
                (Channel::Roughness, 0) => [0.28; 4],
                (Channel::Roughness, _) => [0.13; 4],
                (Channel::Opacity, 0) => [1.; 4],
                (Channel::Opacity, _) => [0.35, 0.35, 0.35, 1.],
                _ => [0.; 4],
            };
            e.maps.insert(
                channel,
                Arc::new(Pixels {
                    width: 8,
                    height: 8,
                    channels: 4,
                    bits: 8,
                    data: value.repeat(64),
                }),
            );
        }
    }
    let gpu = GpuContext::headless().unwrap();
    std::fs::write(
        std::path::Path::new(&directory).join("adapter.txt"),
        format!("{:?}", gpu.adapter_info),
    )
    .unwrap();
    let mut r = MeshRenderer::new(gpu, wgpu::TextureFormat::Bgra8Unorm).unwrap();
    r.set_scene(p.clone(), Arc::new(evaluated)).unwrap();
    let mut s = ViewSettings::framed(&p.mesh);
    for (name, mode) in [
        ("washer-lit", ViewMode::Lit),
        ("washer-unlit", ViewMode::Unlit),
        ("washer-ids", ViewMode::PartId),
        ("washer-uv", ViewMode::Uv),
        ("washer-depth", ViewMode::Depth),
    ] {
        s.mode = mode;
        let image = r.capture([640, 640], &s).unwrap();
        assert!(image.rgba.chunks_exact(4).any(|v| v[3] > 0));
        image::save_buffer(
            std::path::Path::new(&directory).join(format!("{name}.png")),
            &image.rgba,
            640,
            640,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}
#[test]
fn picking_matches_pixel_center_and_clipping() {
    let gpu = GpuContext::headless().unwrap();
    let p = project();
    let mut r = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    r.set_scene(p.clone(), maps(&p)).unwrap();
    let mut s = settings(&p);
    let hit = r.pick([80.5, 40.5], [200, 100], &s).unwrap().unwrap();
    s.mode = ViewMode::Uv;
    let image = r.capture([200, 100], &s).unwrap();
    let uv = pixel(&image, 80, 40);
    assert!((uv[0] as f32 / 255. - hit.uv[0]).abs() < 0.01);
    assert!((uv[1] as f32 / 255. - hit.uv[1]).abs() < 0.01);
    s.camera.far = 3.;
    assert!(r.pick([80.5, 40.5], [200, 100], &s).unwrap().is_none());
}
#[test]
fn hardware_native_composite_matches_capture_and_callback_builds() {
    let gpu = GpuContext::headless().unwrap();
    let p = project();
    let mut renderer = MeshRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
    renderer.set_scene(p.clone(), maps(&p)).unwrap();
    let mut s = settings(&p);
    s.mode = ViewMode::Unlit;
    let capture = renderer.capture([200, 100], &s).unwrap();
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("native composite regression"),
        size: wgpu::Extent3d {
            width: 200,
            height: 100,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 1024 * 100,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer
        .prepare_native([200, 100], &s, &mut encoder)
        .unwrap();
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("egui-compatible pass with no depth"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        renderer.draw_native(&mut pass);
    }
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(1024),
                rows_per_image: Some(100),
            },
        },
        target.size(),
    );
    let submission = gpu.queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(std::time::Duration::from_secs(30)),
        })
        .unwrap();
    rx.recv_timeout(std::time::Duration::from_secs(1))
        .unwrap()
        .unwrap();
    let data = readback.slice(..).get_mapped_range();
    let expected = pixel(&capture, 80, 50);
    for c in 0..4 {
        assert!((data[50 * 1024 + 80 * 4 + c] as i32 - expected[c] as i32).abs() <= 1);
    }
    drop(data);
    readback.unmap();
    let renderer = Arc::new(std::sync::Mutex::new(renderer));
    let ctx = eframe::egui::Context::default();
    let _output = ctx.run(Default::default(), |ctx| {
        eframe::egui::CentralPanel::default().show(ctx, |ui| {
            texture_workshop::app::asset_view::canvas(
                ui,
                eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::vec2(200., 100.),
                ),
                renderer.clone(),
                s.clone(),
            )
            .unwrap();
        });
    });
}
```

