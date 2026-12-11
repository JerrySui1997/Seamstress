use super::*;

struct Fixture {
    gpu: GpuContext,
    pipeline: wgpu::ComputePipeline,
    dummy: wgpu::Buffer,
    output: wgpu::Buffer,
    scratch: wgpu::Buffer,
    arena: wgpu::Buffer,
    texture: wgpu::Texture,
}
impl Fixture {
    fn new() -> Self {
        let gpu = GpuContext::headless().unwrap();
        let scope = gpu.error_scope("batch test setup").unwrap();
        let module=gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label:None,source:wgpu::ShaderSource::Wgsl("struct Params {size:vec4<u32>,tile:vec4<u32>,info:vec4<u32>} @group(0) @binding(0) var<uniform> p:Params; @group(0) @binding(6) var<storage,read_write> output:array<vec4<f32>>; @compute @workgroup_size(8,8) fn main(@builtin(global_invocation_id) q:vec3<u32>) {if q.x>=p.tile.z || q.y>=p.tile.w {return;} output[q.y*p.tile.z+q.x]=vec4(f32(p.tile.x+q.x),f32(p.tile.y+q.y),0.,1.);}".into()),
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
        let group = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &entries,
            });
        let layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[&group],
                push_constant_ranges: &[],
            });
        let pipeline = gpu
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: Some(&layout),
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            });
        let buffer = |label, size, usage| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let dummy = buffer("inputs", 256, wgpu::BufferUsages::STORAGE);
        let output = buffer(
            "tile",
            16 * 16 * 16,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let scratch = buffer(
            "sources",
            4096,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        );
        let arena = buffer(
            "params",
            4096,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 32,
                height: 16,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        scope.finish().unwrap();
        Self {
            gpu,
            pipeline,
            dummy,
            output,
            scratch,
            arena,
            texture,
        }
    }
    fn resources(&self) -> Resources<'_> {
        Resources {
            pipeline: &self.pipeline,
            buffers: [
                &self.dummy,
                &self.dummy,
                &self.dummy,
                &self.dummy,
                &self.dummy,
                &self.output,
                &self.dummy,
                &self.scratch,
            ],
            target: &self.texture,
        }
    }
}
fn params(x: u32) -> Params {
    Params {
        size: [32, 16, 0, 1],
        tile: [x, 0, 16, 16],
        info: [0, 0, 0, 32],
    }
}

#[test]
fn cancellation_during_encoding_never_queues_an_arena_upload() {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    let fixture = Fixture::new();
    let events = Rc::new(RefCell::new(Vec::new()));
    let cancelled = Rc::new(Cell::new(false));
    let observed = events.clone();
    let flag = cancelled.clone();
    EVENTS.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |event| {
            observed.borrow_mut().push(event);
            if event == Event::Encoding {
                flag.set(true);
            }
        }))
    });
    let mut cache = layer_tiles::LayerTileCache::default();
    let mut batch = Batch::new(
        cache.warm_lease(),
        Limits::new(&fixture.gpu.device.limits()).unwrap(),
    );
    assert!(matches!(
        batch.push(params(0), &[], 256, &|| false).unwrap(),
        Push::Queued
    ));
    let result = batch.flush(
        &fixture.gpu,
        &fixture.resources(),
        &fixture.arena,
        &mut EvaluationStats::default(),
        &|| cancelled.get(),
    );
    EVENTS.with(|hook| *hook.borrow_mut() = None);
    // Retire the pre-fix pending write as well, keeping this diagnostic isolated.
    let drain = fixture.gpu.queue.submit([]);
    fixture
        .gpu
        .device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(drain),
            timeout: None,
        })
        .unwrap();
    assert!(result.unwrap_err().contains("cancelled"));
    assert_eq!(
        &*events.borrow(),
        &[Event::Encoding],
        "cancelled encoding must not leave an arena upload queued"
    );
}

#[test]
fn rejected_batch_drains_upload_and_preserves_scoped_error() {
    use std::{cell::RefCell, rc::Rc};
    let fixture = Fixture::new();
    let events = Rc::new(RefCell::new(Vec::new()));
    let observed = events.clone();
    EVENTS.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |event| observed.borrow_mut().push(event)))
    });
    let mut cache = layer_tiles::LayerTileCache::default();
    // Inject an actual invalid uniform binding offset for the second tile.
    //104 upload bytes are valid Queue-write alignment; offset52 is invalid
    // for uniform binding alignment, so rejection follows a valid upload.
    let mut batch = Batch::new(
        cache.warm_lease(),
        Limits {
            stride: 52,
            tiles: 2,
        },
    );
    for x in [0, 16] {
        assert!(matches!(
            batch.push(params(x), &[], 256, &|| false).unwrap(),
            Push::Queued
        ));
    }
    let mut stats = EvaluationStats::default();
    let result = batch.flush(
        &fixture.gpu,
        &fixture.resources(),
        &fixture.arena,
        &mut stats,
        &|| false,
    );
    EVENTS.with(|hook| *hook.borrow_mut() = None);
    let cleanup = fixture.gpu.queue.submit([]);
    fixture
        .gpu
        .device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(cleanup),
            timeout: None,
        })
        .unwrap();
    let error = result.unwrap_err();
    assert!(
        error.starts_with("Cached paint source copies:"),
        "original error lost: {error}"
    );
    assert!(
        events.borrow().contains(&Event::Drained),
        "rejected upload was not explicitly drained: {:?}",
        events.borrow()
    );
    assert_eq!(events.borrow().last(), Some(&Event::Retired));
    assert_eq!(
        stats.tile_submissions, 2,
        "failed attempt and actual empty drain both count"
    );
}

#[test]
fn cancellation_after_submit_retires_before_source_admission() {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };
    let fixture = Fixture::new();
    let cancelled = Rc::new(Cell::new(false));
    let events = Rc::new(RefCell::new(Vec::new()));
    let observed = events.clone();
    let flag = cancelled.clone();
    EVENTS.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |event| {
            observed.borrow_mut().push(event);
            if event == Event::Submitted {
                flag.set(true);
            }
        }))
    });
    let mut cache = layer_tiles::LayerTileCache::default();
    cache.begin(8192);
    let buffer = fixture
        .gpu
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("charged warm source"),
            contents: &[0; 4096],
            usage: wgpu::BufferUsages::COPY_SRC,
        });
    let key = layer_tiles::Key([1; 32], 0, [0, 0, 16, 16]);
    cache.insert(key.clone(), buffer, 4096);
    let mut batch = Batch::new(
        cache.warm_lease(),
        Limits::new(&fixture.gpu.device.limits()).unwrap(),
    );
    batch.push(params(0), &[(0, key)], 256, &|| false).unwrap();
    let mut stats = EvaluationStats::default();
    let result = batch.flush(
        &fixture.gpu,
        &fixture.resources(),
        &fixture.arena,
        &mut stats,
        &|| cancelled.get(),
    );
    EVENTS.with(|hook| *hook.borrow_mut() = None);
    assert!(result.unwrap_err().contains("cancelled"));
    assert_eq!(
        &*events.borrow(),
        &[
            Event::Encoding,
            Event::Upload,
            Event::Submitted,
            Event::Retired
        ]
    );
    assert_eq!(stats.tile_submissions, 1);
    assert_eq!(cache.stats.resident_bytes, 4096);
    // Admission/budget mutation is only available again after flush's fence.
    cache.set_budget(0);
    assert_eq!(cache.stats.resident_bytes, 0);
}

fn mask_program_project(alpha: bool) -> AssetProject {
    let mut mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "overlapping clone mask",
    )
    .unwrap();
    mesh.triangles = vec![mesh.triangles[0].clone(); 64];
    let mut project = AssetProject::new(mesh, [256, 256]).unwrap();
    let mut mark = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [256, 256],
        mode: PaintMode::Paint,
        clone_offset: [0.; 2],
        path: StrokePath::Uv {
            points: vec![[0.5, 0.5, 1.]],
        },
        brush: Brush {
            radius: 1.,
            channels: [(Channel::BaseColor, [1.; 4])].into(),
            ..Default::default()
        },
    };
    if alpha {
        use sha2::{Digest, Sha256};
        let mut data = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(8, 8, image::Rgba([255; 4])))
            .write_to(&mut data, image::ImageFormat::Png)
            .unwrap();
        let bytes = data.into_inner();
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
        mark.brush.alpha = Some(hash);
    }
    let mut clone = mark.clone();
    clone.mode = PaintMode::Clone;
    clone.clone_offset = [0.1, 0.];
    let mut fill = MaterialLayer::new(2, "mask", MaterialOperation::Fill);
    fill.channels = [(Channel::BaseColor, [1.; 4])].into();
    fill.mask.strokes = vec![mark, clone];
    project.texture_sets[0].layers.push(fill);
    project
}

#[test]
fn geometry_heavy_uv_mask_clone_is_not_batched_as_no_surface_work() {
    for alpha in [false, true] {
        let project = mask_program_project(alpha);
        let mut decoded = HashMap::new();
        let mut program = Program::new(&project, &|| false, &mut decoded).unwrap();
        program
            .children(&project.texture_sets[0], None, &|| false)
            .unwrap();
        assert!(program.strokes.iter().any(|s| s.range[2] == 2));
        assert!(!program.nodes.iter().any(|n| n.mask[2] != 0));
        assert!(!program.stamps.iter().any(|s| s.uv[3] > 0.5));
        // Two one-stamp mask operations expand to six visits, each potentially
        // following a clone source through all64 overlapping geometry candidates.
        let minimum = if alpha { 479 } else { 455 };
        let work = program.warm_work(0, false);
        assert!(
            work >= minimum,
            "mask clone work{work} below required{minimum}"
        );
        let mut cache = layer_tiles::LayerTileCache::default();
        let mut batch = Batch::new(
            cache.warm_lease(),
            Limits::new(&wgpu::Limits::default()).unwrap(),
        );
        assert!(matches!(
            batch
                .push(
                    Params {
                        size: [256, 256, 0, 1],
                        tile: [0, 0, 256, 256],
                        info: [0, 0, 0, 32]
                    },
                    &[],
                    work * 65_536,
                    &|| false
                )
                .unwrap(),
            Push::Cold
        ));
    }
}

#[test]
fn warm_cold_warm_flushes_before_forced_eviction_and_matches_full() {
    use std::{cell::RefCell, rc::Rc, time::Duration};
    let gpu = GpuContext::headless().unwrap();
    let mut project = mask_program_project(false);
    project.mesh = Arc::new(
        mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "mixed warm tiles",
        )
        .unwrap(),
    );
    project.texture_sets[0].resolution = [771, 35];
    let stroke = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        reference_resolution: [771, 35],
        evaluator_version: 2,
        mode: PaintMode::Paint,
        clone_offset: [0.; 2],
        path: StrokePath::Uv {
            points: vec![[0.5, 0.5, 1.]],
        },
        brush: Brush {
            radius: 4.,
            channels: [(Channel::BaseColor, [0.9, 0.1, 0.3, 1.])].into(),
            ..Default::default()
        },
    };
    let mut paint = MaterialLayer::new(
        2,
        "paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![stroke],
        },
    );
    paint.channels = [(Channel::BaseColor, [1.; 4])].into();
    let mut overlay = MaterialLayer::new(3, "overlay", MaterialOperation::Fill);
    overlay.channels = [(Channel::BaseColor, [0.2, 0.7, 0.1, 1.])].into();
    overlay.opacity = 0.3;
    project.texture_sets[0].layers = vec![paint, overlay];
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let mut cache = resident::incremental::ResidentPreviewCache::default();
    let old_project = project.clone();
    let old = cache
        .evaluate(
            &mut evaluator,
            Arc::new(project.clone()),
            1,
            1,
            2048,
            &|| false,
        )
        .unwrap();
    let identities = layer_tiles::identities(
        &project,
        &project.texture_sets[0],
        [771, 35],
        &[2, 3],
        1,
        &|| false,
    )
    .unwrap();
    let identity = identities[0].unwrap();
    let key = |x, w| layer_tiles::Key(identity, 0, [x, 0, w, 35]);
    let bytes = 256 * 35 * 16;
    let duplicate = gpu
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("evictable dummy source"),
            contents: &vec![0; bytes as usize],
            usage: wgpu::BufferUsages::COPY_SRC,
        });
    let dummy = layer_tiles::Key([255; 32], 0, [0, 0, 256, 35]);
    assert!(evaluator.layer_tiles.admit(bytes));
    evaluator
        .layer_tiles
        .insert(dummy.clone(), duplicate, bytes);
    for (x, w) in [(0, 256), (512, 256), (768, 3)] {
        evaluator.layer_tiles.get(&key(x, w)).unwrap();
    }
    let arena = Limits::new(&gpu.device.limits()).unwrap().bytes();
    // Keep three real source tiles plus the older dummy. The next cold admission
    // must retire that dummy only after queued warm tile zero has completed.
    let budget = 2 * u64::from(TILE * TILE) * 16 + 48 + arena + (771 * 35 * 16) as u64;
    evaluator.set_layer_cache_budget(budget);
    assert!(evaluator.layer_tiles.get(&key(256, 256)).is_none());
    let misses = evaluator.layer_cache_stats().misses;
    let evictions = evaluator.layer_cache_stats().evictions;
    let events = Rc::new(RefCell::new(Vec::new()));
    let observed = events.clone();
    EVENTS.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |event| observed.borrow_mut().push(event)))
    });
    project.texture_sets[0].layers[1].opacity = 0.6;
    let next = cache
        .evaluate(
            &mut evaluator,
            Arc::new(project.clone()),
            2,
            2,
            2048,
            &|| false,
        )
        .unwrap();
    EVENTS.with(|hook| *hook.borrow_mut() = None);
    assert_eq!(
        &events.borrow()[..9],
        &[
            Event::Encoding,
            Event::Upload,
            Event::Submitted,
            Event::Retired,
            Event::Encoding,
            Event::Encoding,
            Event::Upload,
            Event::Submitted,
            Event::Retired
        ]
    );
    assert_eq!(evaluator.layer_cache_stats().misses, misses + 1);
    assert_eq!(evaluator.layer_cache_stats().evictions, evictions + 1);
    assert!(evaluator.layer_tiles.get(&dummy).is_none());
    let reader = resident::ResidentReadback::new(gpu);
    for (snapshot, project) in [(old, &old_project), (next, &project)] {
        let expected = evaluator
            .evaluate_set(project, 1, [771, 35], &|| false)
            .unwrap();
        let actual = reader
            .request(snapshot, 1, &Channel::ALL, [0, 0, 771, 35])
            .unwrap()
            .wait(Duration::from_secs(60))
            .unwrap();
        for channel in Channel::ALL {
            for (index, (a, b)) in actual.maps[&channel]
                .data
                .iter()
                .zip(&expected.maps[&channel].data)
                .enumerate()
            {
                assert_eq!(
                    a.to_bits(),
                    b.to_bits(),
                    "mixed path {channel:?} component{index}"
                );
            }
        }
    }
}
