//! Bounded, lazily compiled material interpreter variants.
use super::*;
use std::time::Instant;

const CAPACITY: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Features {
    pub(super) paint: bool,
    pub(super) paint_base: bool,
    pub(super) clone: bool,
    pub(super) surface: bool,
    pub(super) height: bool,
    pub(super) projector: bool,
    pub(super) sampling: bool,
    pub(super) procedural: bool,
    pub(super) effects: bool,
    pub(super) spatial: bool,
    pub(super) protection: bool,
    pub(super) mixing: bool,
    pub(super) object_projection: bool,
    pub(super) mesh_generators: bool,
}
impl Features {
    pub fn for_program(program: &Program<'_>, surface: bool, height: bool) -> Self {
        Self {
            paint: !program.strokes.is_empty(),
            paint_base: program
                .nodes
                .iter()
                .any(|n| n.kind[0] == 1 && n.kind[3] >> 1 != 0),
            clone: program.strokes.iter().any(|stroke| stroke.range[2] == 2),
            surface: surface || height || program.object_tangents.is_some(),
            height,
            effects: program
                .nodes
                .iter()
                .any(|n| n.effects[1] != 0 || n.effects[3] != 0),
            spatial: program.spatial_effects,
            mixing: program.nodes.iter().any(|n| n.kind[1] > 4),
            object_projection: program.object_tangents.is_some(),
            mesh_generators: program.mesh_generators,
            protection: program.strokes.iter().any(|s| {
                s.protection[0] != NONE
                    || s.protection[2] != 0
                    || s.protection[3] != 0
                    || s.excluded[1] != 0
                    || s.excluded[3] != 0
            }),
            procedural: program.strokes.iter().any(|s| s.source[3] != 0),
            sampling: program.strokes.iter().any(|s| s.source[0] != 0),
            projector: program
                .strokes
                .iter()
                .any(|stroke| stroke.clone_data[2] > 0. || stroke.clone_data[3] > 0.),
        }
    }
    pub const GENERAL: Self = Self {
        paint: true,
        paint_base: false,
        clone: true,
        surface: true,
        height: true,
        projector: false,
        sampling: false,
        procedural: false,
        effects: false,
        spatial: false,
        protection: false,
        mixing: false,
        object_projection: false,
        mesh_generators: false,
    };
    fn constants(self) -> [(&'static str, f64); 14] {
        [
            ("HAS_PAINT", u8::from(self.paint) as f64),
            ("HAS_PAINT_BASE", u8::from(self.paint_base) as f64),
            ("HAS_CLONE", u8::from(self.clone) as f64),
            ("NEEDS_SURFACE", u8::from(self.surface) as f64),
            ("NEEDS_HEIGHT", u8::from(self.height) as f64),
            ("HAS_PROJECTOR", u8::from(self.projector) as f64),
            ("HAS_SAMPLING", u8::from(self.sampling) as f64),
            ("HAS_PROCEDURAL", u8::from(self.procedural) as f64),
            ("HAS_EFFECTS", u8::from(self.effects) as f64),
            ("HAS_SPATIAL", u8::from(self.spatial) as f64),
            ("HAS_PROTECTION", u8::from(self.protection) as f64),
            ("HAS_MIXING", u8::from(self.mixing) as f64),
            ("HAS_MESH_GENERATORS", u8::from(self.mesh_generators) as f64),
            (
                "HAS_OBJECT_PROJECTION",
                u8::from(self.object_projection) as f64,
            ),
        ]
    }
}

#[derive(Default, Clone, Debug)]
pub struct PipelineStats {
    pub compilations: u64,
    pub hits: u64,
    pub evictions: u64,
    pub retained: usize,
}

#[derive(Default)]
pub(super) struct Pipelines {
    module: Option<wgpu::ShaderModule>,
    layout: Option<wgpu::PipelineLayout>,
    effect_stage: Option<wgpu::ComputePipeline>,
    variants: HashMap<Features, (u64, wgpu::ComputePipeline)>,
    clock: u64,
    pub stats: PipelineStats,
    #[cfg(test)]
    pub reject_entry_once: bool,
}
impl Pipelines {
    /// Narrow ping-pong pass using the same immutable program and bindings.
    pub(super) fn effect_stage(
        &mut self,
        gpu: &GpuContext,
        cancel: &dyn Fn() -> bool,
    ) -> Result<wgpu::ComputePipeline, String> {
        if cancel() {
            return Err("Filter pipeline preparation cancelled".into());
        }
        if let Some(pipeline) = &self.effect_stage {
            return Ok(pipeline.clone());
        }
        let scope = gpu.error_scope_cancellable("Mask filter pipeline", cancel)?;
        let pipeline = gpu
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Ordered mask filter stage"),
                layout: self.layout.as_ref(),
                module: self
                    .module
                    .as_ref()
                    .ok_or("Material pipeline must be prepared first")?,
                entry_point: Some("effect_stage"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });
        scope.finish()?;
        self.effect_stage = Some(pipeline.clone());
        if cancel() {
            return Err("Filter pipeline preparation cancelled".into());
        }
        Ok(pipeline)
    }
    pub fn get(
        &mut self,
        gpu: &GpuContext,
        features: Features,
        cancel: &dyn Fn() -> bool,
    ) -> Result<wgpu::ComputePipeline, String> {
        if cancel() {
            return Err("Material pipeline preparation cancelled".into());
        }
        // Optimized UV-clone variants differed by one canonical f32 ULP from
        // the general interpreter. Keep its complete optimization context.
        let features = if features.clone {
            Features {
                procedural: features.procedural,
                paint_base: features.paint_base,
                sampling: features.sampling,
                projector: features.projector,
                effects: features.effects,
                spatial: features.spatial,
                protection: features.protection,
                mixing: features.mixing,
                object_projection: features.object_projection,
                mesh_generators: features.mesh_generators,
                ..Features::GENERAL
            }
        } else {
            features
        };
        self.clock += 1;
        if let Some((used, pipeline)) = self.variants.get_mut(&features) {
            *used = self.clock;
            self.stats.hits += 1;
            return Ok(pipeline.clone());
        }
        if self.variants.len() == CAPACITY {
            let oldest = *self
                .variants
                .iter()
                .min_by_key(|(_, value)| value.0)
                .unwrap()
                .0;
            self.variants.remove(&oldest);
            self.stats.evictions += 1;
            self.stats.retained = self.variants.len();
        }
        let started = Instant::now();
        let scope = gpu.error_scope_cancellable("Material pipeline preparation", cancel)?;
        trace("scope_wait", features, started.elapsed());
        if self.module.is_none() {
            let started = Instant::now();
            let module = gpu
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Asset material interpreter variants"),
                    source: wgpu::ShaderSource::Wgsl(include_str!("../evaluate.wgsl").into()),
                });
            let entries: Vec<_> = (0..9)
                .map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: if binding == 0 {
                            wgpu::BufferBindingType::Uniform
                        } else {
                            wgpu::BufferBindingType::Storage {
                                read_only: binding != 6,
                            }
                        },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect();
            let bind = gpu
                .device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("Stable material variant resources"),
                    entries: &entries,
                });
            let layout = gpu
                .device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("Material variant layout"),
                    bind_group_layouts: &[&bind],
                    push_constant_ranges: &[],
                });
            trace("module_layout", features, started.elapsed());
            // Keep candidate handles local until their error scope validates.
            let started = Instant::now();
            let status = scope.finish();
            trace("module_scope_drain", features, started.elapsed());
            status?;
            self.module = Some(module);
            self.layout = Some(layout);
        } else {
            scope.finish()?;
        }
        let started = Instant::now();
        let scope = gpu.error_scope_cancellable("Material pipeline compilation", cancel)?;
        trace("compile_scope_wait", features, started.elapsed());
        let entry_point = "main";
        #[cfg(test)]
        let entry_point = if std::mem::take(&mut self.reject_entry_once) {
            "missing_test_entry"
        } else {
            entry_point
        };
        let started = Instant::now();
        let pipeline = gpu
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Asset feature-specialized tiles"),
                layout: self.layout.as_ref(),
                module: self.module.as_ref().unwrap(),
                entry_point: Some(entry_point),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &features.constants(),
                    ..Default::default()
                },
                cache: None,
            });
        trace("create_compute_pipeline", features, started.elapsed());
        let started = Instant::now();
        let status = scope.finish();
        trace("pipeline_scope_drain", features, started.elapsed());
        status?;
        self.variants
            .insert(features, (self.clock, pipeline.clone()));
        self.stats.compilations += 1;
        self.stats.retained = self.variants.len();
        // Driver compilation is synchronous. A superseded request may retain
        // this derived handle, but cannot submit material work after it returns.
        if cancel() {
            return Err("Material pipeline preparation cancelled".into());
        }
        Ok(pipeline)
    }
}

fn trace(stage: &str, features: Features, elapsed: std::time::Duration) {
    if std::env::var_os("TEXTURE_WORKSHOP_PERF_TRACE").is_some() {
        eprintln!(
            "TW_PIPELINE {}",
            serde_json::json!({"stage":stage,"paint":features.paint,"clone":features.clone,"surface":features.surface,"height":features.height,"milliseconds":elapsed.as_secs_f64()*1000.})
        );
    }
}
