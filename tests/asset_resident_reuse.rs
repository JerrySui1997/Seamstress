use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use texture_workshop::{
    asset::{
        evaluator::{
            GpuEvaluator,
            resident::{ResidentMaterial, ResidentReadback},
        },
        runtime::AssetWorker,
        *,
    },
    gpu::GpuContext,
};

fn two_sets(size: [u32; 2]) -> AssetProject {
    let mesh = mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nusemtl first\nf 1/1 2/2 3/3\nusemtl second\nf 1/1 2/2 3/3\n", "reuse").unwrap();
    let mut project = AssetProject::new(mesh, size).unwrap();
    for (index, set) in project.texture_sets.iter_mut().enumerate() {
        let mut layer = MaterialLayer::new(3 + index as u64, "Colour", MaterialOperation::Fill);
        layer.channels = [(Channel::BaseColor, [0.7 - index as f32 * 0.3, 0.2, 0.1, 1.])].into();
        set.layers.push(layer);
    }
    project
}

fn completed(worker: &AssetWorker, generation: u64, revision: u64) -> Arc<ResidentMaterial> {
    let until = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(result) = worker.poll() {
            assert_eq!((result.generation, result.revision), (generation, revision));
            result.result.unwrap();
            return result.resident.expect("resident worker result");
        }
        assert!(Instant::now() < until, "resident worker timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn assert_full(
    evaluator: &mut GpuEvaluator,
    readback: &ResidentReadback,
    snapshot: Arc<ResidentMaterial>,
    project: &AssetProject,
) {
    for set in &project.texture_sets {
        let size = snapshot.sets[&set.id].resolution;
        let expected = evaluator
            .evaluate_set(project, set.id, size, &|| false)
            .unwrap();
        let actual = readback
            .request(
                snapshot.clone(),
                set.id,
                &Channel::ALL,
                [0, 0, size[0], size[1]],
            )
            .unwrap()
            .wait(Duration::from_secs(60))
            .unwrap();
        assert_eq!(
            (actual.generation, actual.revision),
            (snapshot.generation, snapshot.revision)
        );
        for channel in Channel::ALL {
            let a = &actual.maps[&channel].data;
            let b = &expected.maps[&channel].data;
            assert_eq!(a.len(), b.len());
            if let Some(index) = a
                .iter()
                .zip(b)
                .position(|(a, b)| a.to_bits() != b.to_bits())
            {
                panic!(
                    "set {} channel {channel:?} component {index}: {:08x} != {:08x}",
                    set.id,
                    a[index].to_bits(),
                    b[index].to_bits()
                );
            }
        }
    }
}

#[test]
fn resident_worker_reuses_clean_channels_and_tags_current_revision() {
    let gpu = GpuContext::headless().unwrap();
    let mut project = two_sets([259, 17]);
    let worker = AssetWorker::new_resident(gpu.clone());
    let generation = worker.submit(Arc::new(project.clone()), 1, 2048);
    let old = completed(&worker, generation, 1);
    project.texture_sets[0].layers[0].enabled = false;
    let generation = worker.submit(Arc::new(project.clone()), 2, 2048);
    let next = completed(&worker, generation, 2);
    assert!(next.matches(generation, 2));
    assert!(!Arc::ptr_eq(&old, &next));
    assert_eq!(next.stats.reused_sets, 1);
    assert_eq!(next.stats.reused_channels, 15);
    assert!(!Arc::ptr_eq(
        &old.sets[&1].channels[&Channel::BaseColor],
        &next.sets[&1].channels[&Channel::BaseColor]
    ));
    for channel in Channel::ALL {
        if channel != Channel::BaseColor {
            assert!(Arc::ptr_eq(
                &old.sets[&1].channels[&channel],
                &next.sets[&1].channels[&channel]
            ));
        }
        assert!(Arc::ptr_eq(
            &old.sets[&2].channels[&channel],
            &next.sets[&2].channels[&channel]
        ));
    }
    let readback = ResidentReadback::new(gpu.clone());
    assert_full(
        &mut GpuEvaluator::new(gpu).unwrap(),
        &readback,
        next.clone(),
        &project,
    );
    project.texture_sets[0].layers[0].name = "Renamed".into();
    let generation = worker.submit(Arc::new(project.clone()), 3, 2048);
    let renamed = completed(&worker, generation, 3);
    assert_eq!(renamed.stats.tile_submissions, 0);
    assert_eq!(
        (renamed.stats.reused_sets, renamed.stats.reused_channels),
        (2, 16)
    );
    assert!(renamed.matches(generation, 3));
    for (id, set) in &next.sets {
        for channel in Channel::ALL {
            assert!(Arc::ptr_eq(
                &set.channels[&channel],
                &renamed.sets[id].channels[&channel]
            ));
        }
    }
}

fn mark(size: [u32; 2], x: f32, channel: Channel) -> Stroke {
    Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: size,
        mode: PaintMode::Paint,
        clone_offset: [0.; 2],
        brush: Brush {
            radius: 2.,
            hardness: 1.,
            channels: [(channel, [1.; 4])].into(),
            ..Default::default()
        },
        path: StrokePath::Uv {
            points: vec![[x / size[0] as f32, 0.5, 1.]],
        },
    }
}

#[test]
fn moved_mark_seeds_clean_texels_and_preserves_old_snapshot() {
    let gpu = GpuContext::headless().unwrap();
    let size = [1029, 35];
    let mut project = two_sets(size);
    let mut layer = MaterialLayer::new(
        5,
        "mark",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![mark(size, 50.5, Channel::BaseColor)],
        },
    );
    layer.channels = [(Channel::BaseColor, [1.; 4])].into();
    project.texture_sets[0].layers.push(layer);
    let original = project.clone();
    let worker = AssetWorker::new_resident(gpu.clone());
    let generation = worker.submit(Arc::new(project.clone()), 1, 2048);
    let old = completed(&worker, generation, 1);
    if let MaterialOperation::Paint { strokes, .. } =
        &mut project.texture_sets[0].layers[1].operation
    {
        strokes[0] = mark(size, 850.5, Channel::BaseColor);
    }
    let generation = worker.submit(Arc::new(project.clone()), 2, 2048);
    let next = completed(&worker, generation, 2);
    assert_eq!(next.stats.reused_channels, 15);
    assert!(next.stats.tile_submissions < old.stats.tile_submissions);
    let readback = ResidentReadback::new(gpu.clone());
    let mut evaluator = GpuEvaluator::new(gpu).unwrap();
    assert_full(&mut evaluator, &readback, next.clone(), &project);
    assert_full(&mut evaluator, &readback, old.clone(), &original);
    let before = readback
        .request(old, 1, &[Channel::BaseColor], [50, 17, 51, 18])
        .unwrap()
        .wait(Duration::from_secs(60))
        .unwrap();
    let after = readback
        .request(next, 1, &[Channel::BaseColor], [50, 17, 51, 18])
        .unwrap()
        .wait(Duration::from_secs(60))
        .unwrap();
    assert!(before.maps[&Channel::BaseColor].data[0] > after.maps[&Channel::BaseColor].data[0]);
}

#[test]
fn opacity_summary_survives_clean_reuse_and_clears_when_opaque() {
    let gpu = GpuContext::headless().unwrap();
    let mut project = two_sets([17, 19]);
    let mut opacity = MaterialLayer::new(5, "opacity", MaterialOperation::Fill);
    opacity.channels = [(Channel::Opacity, [0.4; 4])].into();
    project.texture_sets[0].layers.push(opacity);
    let worker = AssetWorker::new_resident(gpu.clone());
    let generation = worker.submit(Arc::new(project.clone()), 1, 2048);
    let first = completed(&worker, generation, 1);
    assert!(first.sets[&1].transparent);
    project.texture_sets[0].layers[0].enabled = false;
    let generation = worker.submit(Arc::new(project.clone()), 2, 2048);
    let next = completed(&worker, generation, 2);
    assert!(next.sets[&1].transparent);
    assert!(Arc::ptr_eq(
        &first.sets[&1].channels[&Channel::Opacity],
        &next.sets[&1].channels[&Channel::Opacity]
    ));
    project.texture_sets[0].layers[1]
        .channels
        .insert(Channel::Opacity, [1.; 4]);
    let generation = worker.submit(Arc::new(project.clone()), 3, 2048);
    let opaque = completed(&worker, generation, 3);
    assert!(!opaque.sets[&1].transparent);
    let readback = ResidentReadback::new(gpu.clone());
    assert_full(
        &mut GpuEvaluator::new(gpu).unwrap(),
        &readback,
        opaque,
        &project,
    );
}

#[test]
fn reset_retires_worker_baseline_and_superseded_results_stay_stale() {
    let gpu = GpuContext::headless().unwrap();
    let mut project = two_sets([17, 19]);
    let worker = AssetWorker::new_resident(gpu.clone());
    let generation = worker.submit(Arc::new(project.clone()), 1, 2048);
    let first = completed(&worker, generation, 1);
    let weak = Arc::downgrade(&first);
    drop(first);
    worker.cancel();
    let until = Instant::now() + Duration::from_secs(5);
    while weak.upgrade().is_some() {
        assert!(Instant::now() < until, "reset retained its baseline");
        std::thread::yield_now();
    }
    let generation = worker.submit(Arc::new(project.clone()), 2, 2048);
    let fresh = completed(&worker, generation, 2);
    assert_eq!(fresh.stats.reused_channels, 0);
    let before = project.clone();
    let mut generation = 0;
    for revision in 3..=14 {
        project.texture_sets[0].layers[0].enabled = revision % 2 == 0;
        generation = worker.submit(Arc::new(project.clone()), revision, 2048);
    }
    let latest = completed(&worker, generation, 14);
    let readback = ResidentReadback::new(gpu.clone());
    let mut evaluator = GpuEvaluator::new(gpu).unwrap();
    assert_full(&mut evaluator, &readback, latest, &project);
    assert_full(&mut evaluator, &readback, fresh, &before);
}

fn image_resource(project: &mut AssetProject, alpha: u8) {
    let image = image::RgbaImage::from_pixel(8, 8, image::Rgba([20, 30, 40, alpha]));
    let mut encoded = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut encoded, image::ImageFormat::Png)
        .unwrap();
    project.resources.insert(
        "alpha".into(),
        Arc::new(Resource {
            name: "alpha".into(),
            sha256: "alpha".into(),
            provenance: None,
            bytes: Arc::new(encoded.into_inner()),
        }),
    );
}

#[test]
fn conservative_fallbacks_match_full_after_clone_mask_order_resource_and_geometry_changes() {
    let gpu = GpuContext::headless().unwrap();
    let size = [33, 19];
    let mut project = two_sets(size);
    let mut paint = MaterialLayer::new(
        5,
        "paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![mark(size, 8.5, Channel::BaseColor)],
        },
    );
    paint.channels = [(Channel::BaseColor, [1.; 4])].into();
    project.texture_sets[0].layers.push(paint);
    let worker = AssetWorker::new_resident(gpu.clone());
    let generation = worker.submit(Arc::new(project.clone()), 1, 2048);
    completed(&worker, generation, 1);
    let readback = ResidentReadback::new(gpu.clone());
    let mut evaluator = GpuEvaluator::new(gpu).unwrap();
    let mut history = None;
    for step in 0..11 {
        match step {
            0 => {
                let mut clone = mark(size, 20.5, Channel::BaseColor);
                clone.mode = PaintMode::Clone;
                clone.clone_offset = [-0.35, 0.];
                if let MaterialOperation::Paint { strokes, .. } =
                    &mut project.texture_sets[0].layers[1].operation
                {
                    strokes.push(clone);
                }
            }
            1 => {
                if let MaterialOperation::Paint { strokes, .. } =
                    &mut project.texture_sets[0].layers[1].operation
                {
                    strokes[0] = mark(size, 11.5, Channel::BaseColor);
                }
            }
            2 => {
                if let MaterialOperation::Paint { strokes, .. } =
                    &mut project.texture_sets[0].layers[1].operation
                {
                    strokes.pop();
                }
            }
            3 => {
                let mut mask = mark(size, 11.5, Channel::BaseColor);
                mask.mode = PaintMode::Erase;
                project.texture_sets[0].layers[1].mask.strokes.push(mask);
            }
            4 => {
                let mut duplicate = project.texture_sets[0].layers[1].clone();
                duplicate.id = 6;
                project.texture_sets[0].layers.push(duplicate);
            }
            5 => {
                project.texture_sets[0].layers.swap(0, 2);
            }
            6 => {
                image_resource(&mut project, 127);
                project.texture_sets[0].layers[0].mask.image = Some("alpha".into());
            }
            7 => image_resource(&mut project, 255),
            8 => {
                project.selections.push(Selection {
                    id: 8,
                    name: "part".into(),
                    mesh_hash: project.mesh.sha256.clone(),
                    triangles: vec![0],
                });
                project.texture_sets[0].layers[0].mask.selection = Some(8);
            }
            9 => {
                history = Some(project.clone());
                Arc::make_mut(&mut project.mesh).vertices[0].position[0] -= 0.1;
            }
            _ => project = history.take().unwrap(),
        }
        let revision = step + 2;
        let generation = worker.submit(Arc::new(project.clone()), revision, 2048);
        let result = completed(&worker, generation, revision);
        assert!(
            result.stats.reused_channels <= 8,
            "step {step} must fully recompute changed set"
        );
        assert_full(&mut evaluator, &readback, result, &project);
    }
}

#[test]
fn height_stroke_moves_preserve_normal_halo_and_history() {
    let gpu = GpuContext::headless().unwrap();
    let size = [769, 7];
    let mut project = two_sets(size);
    let mut s = mark(size, 254.5, Channel::Height);
    s.brush.channels.insert(Channel::Height, [0.001; 4]);
    s.brush.dynamics.position_jitter = 0.3;
    let mut layer = MaterialLayer::new(
        5,
        "relief",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![s.clone()],
        },
    );
    layer.channels = [(Channel::Height, [0.001; 4])].into();
    project.texture_sets[0].layers.push(layer);
    let original = project.clone();
    let worker = AssetWorker::new_resident(gpu.clone());
    let generation = worker.submit(Arc::new(project.clone()), 1, 2048);
    let old = completed(&worker, generation, 1);
    if let StrokePath::Uv { points } = &mut s.path {
        points[0][0] = 510.5 / size[0] as f32;
    }
    if let MaterialOperation::Paint { strokes, .. } =
        &mut project.texture_sets[0].layers[1].operation
    {
        strokes[0] = s;
    }
    let generation = worker.submit(Arc::new(project.clone()), 2, 2048);
    let moved = completed(&worker, generation, 2);
    assert_eq!(moved.stats.reused_channels, 14);
    let readback = ResidentReadback::new(gpu.clone());
    let mut evaluator = GpuEvaluator::new(gpu).unwrap();
    assert_full(&mut evaluator, &readback, moved, &project);
    let generation = worker.submit(Arc::new(original.clone()), 3, 2048);
    assert_full(
        &mut evaluator,
        &readback,
        completed(&worker, generation, 3),
        &original,
    );
    assert_full(&mut evaluator, &readback, old, &original);
}

#[test]
fn clipped_edge_updates_on_one_pixel_axis_match_full() {
    let gpu = GpuContext::headless().unwrap();
    let size = [769, 1];
    let mut project = two_sets(size);
    let mut paint = MaterialLayer::new(
        5,
        "edge",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![mark(size, 767.5, Channel::BaseColor)],
        },
    );
    paint.channels = [(Channel::BaseColor, [1.; 4])].into();
    project.texture_sets[0].layers.push(paint);
    let worker = AssetWorker::new_resident(gpu.clone());
    let generation = worker.submit(Arc::new(project.clone()), 1, 2048);
    completed(&worker, generation, 1);
    if let MaterialOperation::Paint { strokes, .. } =
        &mut project.texture_sets[0].layers[1].operation
    {
        strokes[0] = mark(size, 0.5, Channel::BaseColor);
    }
    let generation = worker.submit(Arc::new(project.clone()), 2, 2048);
    let next = completed(&worker, generation, 2);
    assert_eq!(next.stats.reused_channels, 15);
    let readback = ResidentReadback::new(gpu.clone());
    assert_full(
        &mut GpuEvaluator::new(gpu).unwrap(),
        &readback,
        next,
        &project,
    );
}

#[test]
fn first_and_last_height_stroke_recompute_varied_normals_everywhere() {
    let gpu = GpuContext::headless().unwrap();
    for sixteen in [false, true] {
        let size = [769, 7];
        let mut project = two_sets(size);
        let grid = image::ImageBuffer::from_fn(8, 8, |x, y| {
            image::Rgba(if sixteen && x >= 4 {
                [32800u16, 32768, 0, 65535]
            } else {
                [
                    ((130 + (x * 37 + y * 11) % 120) * 257) as u16,
                    ((80 + (x * 17 + y * 23) % 150) * 257) as u16,
                    ((160 + (x * 7 + y * 5) % 80) * 257) as u16,
                    65535,
                ]
            })
        });
        let mut encoded = std::io::Cursor::new(Vec::new());
        let image = if sixteen {
            image::DynamicImage::ImageRgba16(grid)
        } else {
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_fn(8, 8, |x, y| {
                image::Rgba([
                    (130 + (x * 37 + y * 11) % 120) as u8,
                    (80 + (x * 17 + y * 23) % 150) as u8,
                    (160 + (x * 7 + y * 5) % 80) as u8,
                    255,
                ])
            }))
        };
        image
            .write_to(&mut encoded, image::ImageFormat::Png)
            .unwrap();
        project.resources.insert(
            "normal-grid".into(),
            Arc::new(Resource {
                name: "normal-grid".into(),
                sha256: "normal-grid".into(),
                provenance: None,
                bytes: Arc::new(encoded.into_inner()),
            }),
        );
        let mut normal = MaterialLayer::new(
            6,
            "varied normal",
            MaterialOperation::Projection {
                mapping: Default::default(),
                images: [(Channel::Normal, "normal-grid".into())].into(),
                offset: [0.; 2],
                scale: [1.; 2],
                rotation: 0.,
                repeat: false,
            },
        );
        normal.channels = [(Channel::Normal, [1.; 4])].into();
        let mut paint = MaterialLayer::new(
            5,
            "height",
            MaterialOperation::Paint {
                base: None,
                strokes: Vec::new(),
            },
        );
        paint.channels = [(Channel::Height, [0.001; 4])].into();
        project.texture_sets[0].layers.extend([normal, paint]);
        let worker = AssetWorker::new_resident(gpu.clone());
        let generation = worker.submit(Arc::new(project.clone()), 1, 2048);
        completed(&worker, generation, 1);
        let mut height = mark(size, 5.5, Channel::Height);
        height.brush.channels.insert(Channel::Height, [0.001; 4]);
        if let MaterialOperation::Paint { strokes, .. } =
            &mut project.texture_sets[0].layers[2].operation
        {
            strokes.push(height.clone());
        }
        let generation = worker.submit(Arc::new(project.clone()), 2, 2048);
        let added = completed(&worker, generation, 2);
        let readback = ResidentReadback::new(gpu.clone());
        let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
        assert_full(&mut evaluator, &readback, added, &project);
        if let MaterialOperation::Paint { strokes, .. } =
            &mut project.texture_sets[0].layers[2].operation
        {
            strokes.clear();
        }
        let generation = worker.submit(Arc::new(project.clone()), 3, 2048);
        assert_full(
            &mut evaluator,
            &readback,
            completed(&worker, generation, 3),
            &project,
        );
        let mut group = MaterialLayer::new(7, "colour-only group", MaterialOperation::Group);
        group.channels = [(Channel::BaseColor, [1.; 4])].into();
        project.texture_sets[0].layers[2].parent = Some(7);
        if let MaterialOperation::Paint { strokes, .. } =
            &mut project.texture_sets[0].layers[2].operation
        {
            strokes.push(height);
        }
        project.texture_sets[0].layers.push(group);
        let generation = worker.submit(Arc::new(project.clone()), 4, 2048);
        assert_full(
            &mut evaluator,
            &readback,
            completed(&worker, generation, 4),
            &project,
        );
        project.texture_sets[0].layers[3].enabled = false;
        let generation = worker.submit(Arc::new(project.clone()), 5, 2048);
        let hidden = completed(&worker, generation, 5);
        assert_eq!(hidden.stats.reused_channels, 14);
        assert_full(&mut evaluator, &readback, hidden, &project);
    }
}
