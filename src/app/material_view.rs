//! Shared GPU ray-cast material inspection, used by native egui and capture.
use crate::{
    gpu::{GpuContext, wgpu},
    presentation::DisplayImage,
    preview::{MapSlot, PreviewSettings, Shape},
};
use eframe::{egui, egui_wgpu};
use std::sync::{Arc, Mutex};

pub struct MaterialRenderer {
    gpu: GpuContext,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    views: [wgpu::TextureView; 6],
    mips: MipGenerator,
    bind_group: Option<wgpu::BindGroup>,
    pub base: Option<Arc<DisplayImage>>,
    pending: [Option<Arc<DisplayImage>>; 6],
    pub identities: [String; 5],
    pub present: [bool; 5],
    pub generated_geometry: bool,
    pub relief_scale: f32,
    pub clay: bool,
    /// Most recent native callback preparation failure; cleared after a successful frame.
    pub last_error: Option<String>,
    pub native_busy: bool,
}
impl MaterialRenderer {
    pub fn new(gpu: GpuContext, format: wgpu::TextureFormat) -> Result<Self, String> {
        let device = &gpu.device;
        let scope = gpu.error_scope("Material GPU resources")?;
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        for binding in 1..=6 {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
        }
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 7,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("material maps"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("material"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("material WGSL"),
            source: wgpu::ShaderSource::Wgsl(include_str!("material.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("material shared capture/native"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("material view parameters"),
            size: 96,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("material repeat"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let mips = MipGenerator::new(device);
        let views = std::array::from_fn(|i| {
            Self::upload(
                &gpu,
                &mips,
                i,
                &DisplayImage {
                    size: [1, 1],
                    rgba: Self::neutral(i).to_vec(),
                },
            )
        });
        scope.finish()?;
        Ok(Self {
            gpu,
            format,
            pipeline,
            layout,
            uniform,
            sampler,
            views,
            mips,
            bind_group: None,
            base: None,
            pending: std::array::from_fn(|_| None),
            identities: Default::default(),
            present: [false; 5],
            generated_geometry: false,
            relief_scale: 0.02,
            clay: false,
            last_error: None,
            native_busy: false,
        })
    }
    fn neutral(i: usize) -> [u8; 4] {
        match i {
            0 | 4 => [128, 128, 128, 255],
            1 => [128, 128, 255, 255],
            3 => [0, 0, 0, 255],
            _ => [255; 4],
        }
    }
    fn upload(
        gpu: &GpuContext,
        mips: &MipGenerator,
        i: usize,
        image: &DisplayImage,
    ) -> wgpu::TextureView {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bounded material map"),
            size: wgpu::Extent3d {
                width: image.size[0] as u32,
                height: image.size[1] as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: image.size[0].max(image.size[1]).ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if i == 0 {
                wgpu::TextureFormat::Rgba8UnormSrgb
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        gpu.queue.write_texture(
            texture.as_image_copy(),
            &image.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(image.size[0] as u32 * 4),
                rows_per_image: Some(image.size[1] as u32),
            },
            texture.size(),
        );
        mips.generate(gpu, &texture, i == 0);
        texture.create_view(&Default::default())
    }
    pub fn colour(&mut self, image: Arc<DisplayImage>) {
        self.base = Some(image.clone());
        self.pending[0] = Some(image);
    }
    pub fn map(&mut self, slot: MapSlot, image: Option<Arc<DisplayImage>>, identity: String) {
        let i = MapSlot::ALL.iter().position(|s| *s == slot).unwrap();
        self.present[i] = image.is_some();
        self.identities[i] = identity;
        self.pending[i + 1] = Some(image.unwrap_or_else(|| {
            Arc::new(DisplayImage {
                size: [1, 1],
                rgba: Self::neutral(i + 1).to_vec(),
            })
        }));
    }
    fn prepare(&mut self, aspect: f32, s: &PreviewSettings) -> Result<(), String> {
        let gpu = self.gpu.clone();
        let scope = gpu.error_scope("Material preview upload")?;
        self.prepare_scoped(aspect, s, scope)
    }
    fn prepare_native(&mut self, aspect: f32, s: &PreviewSettings) -> Result<bool, String> {
        let gpu = self.gpu.clone();
        let Some(scope) = gpu.try_error_scope("Material native upload")? else {
            self.native_busy = true;
            return Ok(false);
        };
        self.native_busy = false;
        self.prepare_scoped(aspect, s, scope)?;
        Ok(true)
    }
    fn prepare_scoped(
        &mut self,
        aspect: f32,
        s: &PreviewSettings,
        scope: crate::gpu::GpuErrorScope<'_>,
    ) -> Result<(), String> {
        s.validate()?;
        // Validate every upload before consuming any pending slot.
        for image in self.pending.iter().flatten() {
            if image.size.contains(&0)
                || image.size.iter().any(|n| *n > 2048)
                || image.rgba.len() != image.size[0] * image.size[1] * 4
            {
                return Err(
                    "Material display maps require valid RGBA data bounded to 2048 pixels".into(),
                );
            }
        }
        let mut views = self.views.clone();
        let mut bind_group = self.bind_group.clone();
        let mut changed = bind_group.is_none();
        for (i, image) in self.pending.iter().enumerate() {
            if let Some(image) = image {
                views[i] = Self::upload(&self.gpu, &self.mips, i, image);
                changed = true;
            }
        }
        if changed {
            let mut entries = vec![wgpu::BindGroupEntry {
                binding: 0,
                resource: self.uniform.as_entire_binding(),
            }];
            for (i, view) in views.iter().enumerate() {
                entries.push(wgpu::BindGroupEntry {
                    binding: i as u32 + 1,
                    resource: wgpu::BindingResource::TextureView(view),
                });
            }
            entries.push(wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::Sampler(&self.sampler),
            });
            bind_group = Some(
                self.gpu
                    .device
                    .create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("material instance maps"),
                        layout: &self.layout,
                        entries: &entries,
                    }),
            );
        }
        let flag = |b: bool| if b { 1. } else { 0. };
        let values: [[f32; 4]; 6] = [
            [aspect, s.yaw, s.pitch, s.distance],
            [s.tiling, s.light_angle, s.exposure, s.roughness],
            [
                s.metallic,
                s.normal_strength,
                crate::preview::effective_height_strength(s, self.generated_geometry),
                if self.generated_geometry {
                    self.relief_scale * 2.3 / s.tiling
                } else {
                    s.height_strength
                },
            ],
            [
                match s.shape {
                    Shape::Sphere => 0.,
                    Shape::Plane => 1.,
                    Shape::Cube => 2.,
                    Shape::Relief => 3.,
                },
                flag(s.unlit),
                flag(self.clay),
                s.light as f32,
            ],
            [
                s.pan[0],
                s.pan[1],
                flag(self.present[0]),
                flag(self.present[1]),
            ],
            [
                flag(self.present[2]),
                flag(self.present[3]),
                flag(self.present[4]),
                flag(self.format.is_srgb()),
            ],
        ];
        self.gpu
            .queue
            .write_buffer(&self.uniform, 0, bytemuck::cast_slice(&values));
        scope.finish()?;
        self.views = views;
        self.bind_group = bind_group;
        self.pending.fill(None);
        Ok(())
    }
    fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(bind) = &self.bind_group {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }
    /// Captures the same pipeline as the native callback. Synchronous bounded readback;
    /// call from a worker for automation. Returns top-to-bottom RGBA display bytes.
    pub fn capture(
        &mut self,
        size: [u32; 2],
        settings: &PreviewSettings,
    ) -> Result<DisplayImage, String> {
        if size.contains(&0) || size.iter().any(|n| *n > 4096) {
            return Err("Capture dimensions must be 1..4096".into());
        }
        if !matches!(
            self.format,
            wgpu::TextureFormat::Rgba8Unorm
                | wgpu::TextureFormat::Rgba8UnormSrgb
                | wgpu::TextureFormat::Bgra8Unorm
                | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            return Err("Capture requires an RGBA8 or BGRA8 target".into());
        }
        self.prepare(size[0] as f32 / size[1] as f32, settings)?;
        let scope = self.gpu.error_scope("Material capture submission")?;
        let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("material capture"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let stride = (size[0] * 4).div_ceil(256) * 256;
        let buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bounded capture readback"),
            size: stride as u64 * size[1] as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("material capture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.draw(&mut pass);
        }
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(size[1]),
                },
            },
            texture.size(),
        );
        let submission = self.gpu.queue.submit([encoder.finish()]);
        scope.finish()?;
        let (send, recv) = std::sync::mpsc::sync_channel(1);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = send.send(result);
            });
        self.gpu
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(std::time::Duration::from_secs(30)),
            })
            .map_err(|e| format!("GPU capture wait: {e}"))?;
        recv.recv_timeout(std::time::Duration::from_secs(1))
            .map_err(|e| format!("GPU capture callback: {e}"))?
            .map_err(|e| format!("GPU capture mapping: {e}"))?;
        let mapped = buffer.slice(..).get_mapped_range();
        let mut rgba = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
        for row in mapped.chunks_exact(stride as usize) {
            rgba.extend_from_slice(&row[..size[0] as usize * 4]);
        }
        drop(mapped);
        buffer.unmap();
        if matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            for px in rgba.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
        }
        Ok(DisplayImage {
            size: [size[0] as usize, size[1] as usize],
            rgba,
        })
    }
}
/// Two reusable GPU downsample pipelines keep colour mips linear-light and data mips linear.
pub(crate) struct MipGenerator {
    pipelines: [wgpu::RenderPipeline; 3],
    sampler: wgpu::Sampler,
}
impl MipGenerator {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("material mip WGSL"),
            source: wgpu::ShaderSource::Wgsl(include_str!("material_mips.wgsl").into()),
        });
        let pipelines = [
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            wgpu::TextureFormat::Rgba16Float,
        ]
        .map(|format| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("material mip downsample"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        });
        Self {
            pipelines,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
        }
    }
    pub(crate) fn generate(&self, gpu: &GpuContext, texture: &wgpu::Texture, colour: bool) {
        if texture.mip_level_count() == 1 {
            return;
        }
        let index = if texture.format() == wgpu::TextureFormat::Rgba16Float {
            2
        } else {
            usize::from(colour)
        };
        let pipeline = &self.pipelines[index];
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        for level in 1..texture.mip_level_count() {
            let source = texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level - 1,
                mip_level_count: Some(1),
                ..Default::default()
            });
            let target = texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            });
            let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("material mip"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("material mip"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}
struct MaterialCallback {
    renderer: Arc<Mutex<MaterialRenderer>>,
    settings: PreviewSettings,
    aspect: f32,
    ctx: egui::Context,
}
impl egui_wgpu::CallbackTrait for MaterialCallback {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        _resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Ok(mut renderer) = self.renderer.lock() {
            let error = renderer.prepare_native(self.aspect, &self.settings).err();
            if renderer.native_busy {
                self.ctx
                    .request_repaint_after(std::time::Duration::from_millis(16));
                return Vec::new();
            }
            if error != renderer.last_error {
                renderer.last_error = error;
                self.ctx.request_repaint();
            }
        }
        Vec::new()
    }
    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _resources: &egui_wgpu::CallbackResources,
    ) {
        if let Ok(renderer) = self.renderer.lock()
            && renderer.last_error.is_none()
        {
            renderer.draw(pass);
        }
    }
}

fn wrapped_angle(value: f32) -> f32 {
    (value + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

pub fn canvas(
    ui: &mut egui::Ui,
    renderer: &Option<Arc<Mutex<MaterialRenderer>>>,
    size: egui::Vec2,
    settings: &mut PreviewSettings,
) -> egui::Rect {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    if response.dragged() {
        let d = ui.input(|i| i.pointer.delta());
        if ui.input(|i| i.modifiers.shift) {
            settings.light_angle = wrapped_angle(settings.light_angle + d.x * 0.01);
        } else if response.dragged_by(egui::PointerButton::Secondary) {
            settings.pan[0] = (settings.pan[0] + d.x * 0.004).clamp(-10., 10.);
            settings.pan[1] = (settings.pan[1] - d.y * 0.004).clamp(-10., 10.);
        } else {
            settings.yaw = wrapped_angle(settings.yaw - d.x * 0.01);
            settings.pitch = (settings.pitch + d.y * 0.01).clamp(-1.45, 1.45);
        }
    }
    if response.hovered() {
        let d = ui.input(|i| i.smooth_scroll_delta.y);
        settings.distance = (settings.distance * (-d * 0.002).exp()).clamp(1.6, 8.);
    }
    if response.double_clicked() {
        settings.reset_camera();
    }
    if let Some(renderer) = renderer {
        let error = renderer
            .lock()
            .ok()
            .and_then(|renderer| renderer.last_error.clone());
        let renderer = renderer.clone();
        let settings = settings.clone();
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            rect,
            MaterialCallback {
                renderer,
                settings,
                aspect: rect.width() / rect.height().max(1.),
                ctx: ui.ctx().clone(),
            },
        ));
        if let Some(error) = error {
            ui.painter()
                .rect_filled(rect, 0., egui::Color32::from_rgb(20, 24, 29));
            let text = format!(
                "3D preview unavailable: {error}. Correct the preview values or maps to resume."
            );
            let galley = ui.painter().layout(
                text,
                egui::FontId::proportional(14.),
                egui::Color32::LIGHT_RED,
                (rect.width() - 24.).max(1.),
            );
            ui.painter().galley(
                rect.min + egui::vec2(12., 12.),
                galley,
                egui::Color32::LIGHT_RED,
            );
        }
    } else {
        ui.painter()
            .rect_filled(rect, 0., egui::Color32::from_rgb(20, 24, 29));
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "3D preview needs a wgpu device",
            egui::FontId::proportional(14.),
            egui::Color32::GRAY,
        );
    }
    rect
}

#[cfg(test)]
mod gpu_tests {
    use super::*;
    fn drag(
        settings: &mut PreviewSettings,
        button: egui::PointerButton,
        shift: bool,
        delta: egui::Vec2,
    ) {
        let ctx = egui::Context::default();
        let modifiers = egui::Modifiers {
            shift,
            ..Default::default()
        };
        let start = egui::pos2(80., 80.);
        let mut frame = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(500., 500.),
                    )),
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        canvas(ui, &None, egui::vec2(400., 400.), settings);
                    });
                },
            );
        };
        frame(vec![]);
        frame(vec![egui::Event::PointerMoved(start)]);
        frame(vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button,
                pressed: true,
                modifiers,
            },
        ]);
        frame(vec![egui::Event::PointerMoved(start + egui::vec2(8., 0.))]);
        frame(vec![egui::Event::PointerMoved(start + delta)]);
        frame(vec![egui::Event::PointerButton {
            pos: start + delta,
            button,
            pressed: false,
            modifiers,
        }]);
    }
    #[test]
    fn native_navigation_stays_renderable_after_long_drags() {
        let gpu = crate::gpu::GpuContext::headless().unwrap();
        let mut renderer = MaterialRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
        let mut settings = PreviewSettings::default();
        drag(
            &mut settings,
            egui::PointerButton::Secondary,
            false,
            egui::vec2(5000., -5000.),
        );
        settings.validate().expect("long pan stays valid");
        assert!(settings.pan.iter().all(|v| v.abs() <= 10.));
        settings.reset_camera();
        settings.yaw = 99.9;
        drag(
            &mut settings,
            egui::PointerButton::Primary,
            false,
            egui::vec2(-16000., 0.),
        );
        settings.validate().expect("long orbit stays valid");
        settings.light_angle = 99.9;
        drag(
            &mut settings,
            egui::PointerButton::Primary,
            true,
            egui::vec2(16000., 0.),
        );
        settings.validate().expect("long light drag stays valid");
        let before = renderer.capture([96, 80], &settings).unwrap();
        drag(
            &mut settings,
            egui::PointerButton::Primary,
            true,
            egui::vec2(80., 0.),
        );
        let after = renderer.capture([96, 80], &settings).unwrap();
        assert!(
            before.rgba != after.rgba,
            "light continues updating after boundary crossing"
        );
        renderer.colour(Arc::new(DisplayImage {
            size: [1, 1],
            rgba: vec![220, 30, 15, 255],
        }));
        assert_ne!(
            after.rgba,
            renderer.capture([96, 80], &settings).unwrap().rgba,
            "pending maps continue uploading"
        );
    }
    #[test]
    fn native_callback_errors_are_visible_and_recover() {
        use egui_wgpu::CallbackTrait;
        let gpu = crate::gpu::GpuContext::headless().unwrap();
        let renderer = Arc::new(Mutex::new(
            MaterialRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap(),
        ));
        let ctx = egui::Context::default();
        let mut callback = MaterialCallback {
            renderer: renderer.clone(),
            settings: PreviewSettings::default(),
            aspect: 1.,
            ctx: ctx.clone(),
        };
        callback.settings.pan[0] = 11.;
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [400, 400],
            pixels_per_point: 1.,
        };
        let mut resources = egui_wgpu::CallbackResources::default();
        callback.prepare(
            &gpu.device,
            &gpu.queue,
            &screen,
            &mut encoder,
            &mut resources,
        );
        assert!(renderer.lock().unwrap().last_error.is_some());
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                canvas(
                    ui,
                    &Some(renderer.clone()),
                    egui::vec2(400., 400.),
                    &mut PreviewSettings::default(),
                );
            });
        });
        assert!(output.shapes.iter().any(|shape|matches!(&shape.shape,egui::Shape::Text(text) if text.galley.job.text.contains("3D preview unavailable"))),"diagnostic must be visible");
        callback.settings.pan[0] = 0.;
        callback.prepare(
            &gpu.device,
            &gpu.queue,
            &screen,
            &mut encoder,
            &mut resources,
        );
        assert!(
            renderer.lock().unwrap().last_error.is_none(),
            "successful frame clears error"
        );
        assert!(
            renderer
                .lock()
                .unwrap()
                .capture([32, 32], &callback.settings)
                .is_ok()
        );
    }
    #[test]
    fn native_callback_defers_while_scope_held_and_recovers() {
        use egui_wgpu::CallbackTrait;
        let gpu = crate::gpu::GpuContext::headless().unwrap();
        let mut renderer =
            MaterialRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
        let settings = PreviewSettings::default();
        let before = renderer.capture([32, 32], &settings).unwrap();
        renderer.colour(Arc::new(DisplayImage {
            size: [1, 1],
            rgba: vec![220, 30, 15, 255],
        }));
        let renderer = Arc::new(Mutex::new(renderer));
        let callback = MaterialCallback {
            renderer: renderer.clone(),
            settings: settings.clone(),
            aspect: 1.,
            ctx: egui::Context::default(),
        };
        let scope = gpu.error_scope("held worker fixture").unwrap();
        let child_gpu = gpu.clone();
        let (send, recv) = std::sync::mpsc::channel();
        let child = std::thread::spawn(move || {
            let mut encoder = child_gpu.device.create_command_encoder(&Default::default());
            callback.prepare(
                &child_gpu.device,
                &child_gpu.queue,
                &egui_wgpu::ScreenDescriptor {
                    size_in_pixels: [32, 32],
                    pixels_per_point: 1.,
                },
                &mut encoder,
                &mut egui_wgpu::CallbackResources::default(),
            );
            assert!(send.send(callback).is_ok());
        });
        // Ownership stays held until callback completion; no elapsed-time assertion
        // or race with a release timer determines the expected result.
        let result = recv.recv_timeout(std::time::Duration::from_secs(5));
        scope.finish().unwrap();
        child.join().unwrap();
        let callback = result.expect("native callback must complete before worker releases scopes");
        {
            let r = renderer.lock().unwrap();
            assert!(r.native_busy);
            assert!(r.last_error.is_none());
            assert!(r.pending[0].is_some());
        }
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        callback.prepare(
            &gpu.device,
            &gpu.queue,
            &egui_wgpu::ScreenDescriptor {
                size_in_pixels: [32, 32],
                pixels_per_point: 1.,
            },
            &mut encoder,
            &mut egui_wgpu::CallbackResources::default(),
        );
        let mut r = renderer.lock().unwrap();
        assert!(!r.native_busy);
        assert!(r.pending[0].is_none());
        assert!(before.rgba != r.capture([32, 32], &settings).unwrap().rgba);
    }
    #[test]
    fn rejected_gpu_upload_retains_pending_maps_for_recovery() {
        let gpu = crate::gpu::GpuContext::headless().unwrap();
        let mut renderer =
            MaterialRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
        let settings = PreviewSettings::default();
        let before = renderer.capture([32, 32], &settings).unwrap();
        renderer.colour(Arc::new(DisplayImage {
            size: [1, 1],
            rgba: vec![220, 30, 15, 255],
        }));
        let bad_uniform = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("safe rejected upload fixture"),
            size: 96,
            usage: wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let valid_uniform = std::mem::replace(&mut renderer.uniform, bad_uniform);
        assert!(
            renderer
                .prepare(1., &settings)
                .unwrap_err()
                .contains("Material preview upload")
        );
        assert!(
            renderer.pending[0].is_some(),
            "rejected resource transaction must remain retryable"
        );
        renderer.uniform = valid_uniform;
        let after = renderer.capture([32, 32], &settings).unwrap();
        assert!(before.rgba != after.rgba);
    }
    #[test]
    fn hardware_capture_shapes_and_material_lighting() {
        let gpu = crate::gpu::GpuContext::headless().expect("hardware GPU required");
        eprintln!("GPU capture adapter: {:?}", gpu.adapter_info);
        let mut renderer =
            MaterialRenderer::new(gpu, eframe::egui_wgpu::wgpu::TextureFormat::Rgba8Unorm).unwrap();
        let mut settings = PreviewSettings::default();
        let sphere = renderer.capture([96, 80], &settings).unwrap();
        assert_eq!(sphere.size, [96, 80]);
        assert_eq!(sphere.rgba.len(), 96 * 80 * 4);
        assert_ne!(
            &sphere.rgba[(40 * 96 + 48) * 4..(40 * 96 + 48) * 4 + 3],
            &sphere.rgba[0..3]
        );
        settings.shape = Shape::Plane;
        let plane = renderer.capture([96, 80], &settings).unwrap();
        assert_ne!(sphere.rgba, plane.rgba);
        settings.light_angle += 2.;
        let light = renderer.capture([96, 80], &settings).unwrap();
        assert_ne!(plane.rgba, light.rgba);
        renderer.colour(Arc::new(DisplayImage {
            size: [1, 1],
            rgba: vec![220, 30, 15, 255],
        }));
        let red = renderer.capture([96, 80], &settings).unwrap();
        assert_ne!(red.rgba, light.rgba);
        assert_ne!(
            &plane.rgba[(40 * 96 + 48) * 4..(40 * 96 + 48) * 4 + 3],
            &plane.rgba[0..3]
        );
        settings.unlit = true;
        let unlit = renderer.capture([96, 80], &settings).unwrap();
        let center = (40 * 96 + 48) * 4;
        for (actual, expected) in unlit.rgba[center..center + 3].iter().zip([220i16, 30, 15]) {
            assert!(
                (*actual as i16 - expected).abs() <= 1,
                "sRGB colour roundtrip"
            );
        }
        settings.unlit = false;
        settings.shape = Shape::Relief;
        renderer.generated_geometry = true;
        renderer.map(
            MapSlot::Height,
            Some(Arc::new(DisplayImage {
                size: [2, 1],
                rgba: vec![80, 80, 80, 255, 190, 190, 190, 255],
            })),
            "fixture".into(),
        );
        let relief = renderer.capture([96, 80], &settings).unwrap();
        settings.height_strength = 0.15;
        assert_eq!(
            relief.rgba,
            renderer.capture([96, 80], &settings).unwrap().rgba,
            "physical geometry must not apply bump gain twice"
        );
        if let Ok(path) = std::env::var("TEXTURE_WORKSHOP_GPU_EVIDENCE") {
            let path = std::path::Path::new(&path);
            std::fs::create_dir_all(path).unwrap();
            for (name, image) in [
                ("sphere", sphere),
                ("plane", plane),
                ("light", light),
                ("red", red),
                ("unlit", unlit),
                ("relief", relief),
            ] {
                image::save_buffer(
                    path.join(format!("{name}.png")),
                    &image.rgba,
                    image.size[0] as u32,
                    image.size[1] as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
        assert!(renderer.capture([4097, 1], &settings).is_err());
    }
}
