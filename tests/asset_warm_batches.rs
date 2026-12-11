//! Distinct tile params and bounded submissions must preserve canonical pixels.
use std::{
    io::Cursor,
    sync::Arc,
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};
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

fn fixture(size: [u32; 2]) -> AssetProject {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
        "nonuniform warm tiles",
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, size).unwrap();
    let image = image::RgbaImage::from_fn(8, 8, |x, y| {
        image::Rgba([
            20 + x as u8 * 29,
            25 + y as u8 * 27,
            31 + (x + y) as u8 * 11,
            255,
        ])
    });
    let mut encoded = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut encoded, image::ImageFormat::Png)
        .unwrap();
    let encoded = encoded.into_inner();
    let hash = format!("{:x}", Sha256::digest(&encoded));
    project.resources.insert(
        hash.clone(),
        Arc::new(Resource {
            name: "two-axis gradient".into(),
            sha256: hash.clone(),
            provenance: None,
            bytes: Arc::new(encoded),
        }),
    );
    let mut projection = MaterialLayer::new(
        2,
        "Gradient",
        MaterialOperation::Projection {
            mapping: Default::default(),
            images: [(Channel::BaseColor, hash)].into(),
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
            repeat: false,
        },
    );
    projection.channels = [(Channel::BaseColor, [1.; 4])].into();
    let mut paint = MaterialLayer::new(
        3,
        "Warm source remains enabled",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![Stroke {
                protection: None,
                particles: None,
                sampling: None,
                projector: None,
                evaluator_version: 2,
                reference_resolution: size,
                mode: PaintMode::Paint,
                clone_offset: [0.; 2],
                brush: Brush {
                    radius: 12.,
                    hardness: 0.65,
                    opacity: 0.75,
                    flow: 0.5,
                    spacing: 0.5,
                    size_jitter: 0.15,
                    angle_jitter: 0.2,
                    seed: 731,
                    channels: [(Channel::BaseColor, [0.9, 0.12, 0.4, 1.])].into(),
                    ..Default::default()
                },
                path: StrokePath::Uv {
                    points: vec![[0.05, 0.5, 0.2], [0.95, 0.5, 1.]],
                },
            }],
        },
    );
    paint.channels = [(Channel::BaseColor, [1.; 4])].into();
    let mut overlay = MaterialLayer::new(4, "Toggle this overlay", MaterialOperation::Fill);
    overlay.channels = [(Channel::BaseColor, [0.1, 0.85, 0.15, 1.])].into();
    overlay.opacity = 0.3;
    project.texture_sets[0].layers = vec![projection, paint, overlay];
    project.validate(u64::MAX).unwrap();
    project
}

fn completed(worker: &AssetWorker, generation: u64, revision: u64) -> Arc<ResidentMaterial> {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(result) = worker.poll() {
            assert_eq!((result.generation, result.revision), (generation, revision));
            result.result.unwrap();
            return result.resident.unwrap();
        }
        assert!(Instant::now() < deadline, "resident worker timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn assert_full(
    evaluator: &mut GpuEvaluator,
    reader: &ResidentReadback,
    snapshot: Arc<ResidentMaterial>,
    project: &AssetProject,
) {
    let set = &project.texture_sets[0];
    let [width, height] = set.resolution;
    assert_eq!(snapshot.sets[&set.id].resolution, set.resolution);
    let expected = evaluator
        .evaluate_set(project, set.id, set.resolution, &|| false)
        .unwrap();
    // Keep all eight channel strips well below the explicit 8 MiB readback bound.
    for y in (0..height).step_by(32) {
        let bottom = (y + 32).min(height);
        let actual = reader
            .request(
                snapshot.clone(),
                set.id,
                &Channel::ALL,
                [0, y, width, bottom],
            )
            .unwrap()
            .wait(Duration::from_secs(60))
            .unwrap();
        assert_eq!(
            (actual.generation, actual.revision),
            (snapshot.generation, snapshot.revision)
        );
        for channel in Channel::ALL {
            let range = y as usize * width as usize * 4..bottom as usize * width as usize * 4;
            let expected = &expected.maps[&channel].data[range];
            let actual = &actual.maps[&channel].data;
            assert_eq!(actual.len(), expected.len());
            if let Some(index) = actual
                .iter()
                .zip(expected)
                .position(|(a, b)| a.to_bits() != b.to_bits())
            {
                panic!(
                    "canonical mismatch {channel:?} ({}, {}) component {}: {:08x} != {:08x}",
                    index / 4 % width as usize,
                    y as usize + index / 4 / width as usize,
                    index % 4,
                    actual[index].to_bits(),
                    expected[index].to_bits()
                );
            }
        }
    }
}

fn probe(reader: &ResidentReadback, snapshot: Arc<ResidentMaterial>) -> Vec<f32> {
    reader
        .request(snapshot, 1, &[Channel::BaseColor], [10, 10, 11, 11])
        .unwrap()
        .wait(Duration::from_secs(60))
        .unwrap()
        .maps[&Channel::BaseColor]
        .data
        .clone()
}

#[test]
fn warm_single_tile_uses_one_submission_and_matches_scalar() {
    let gpu = GpuContext::headless().unwrap();
    let mut project = fixture([64, 64]);
    let worker = AssetWorker::new_resident(gpu.clone());
    let generation = worker.submit(Arc::new(project.clone()), 1, 2048);
    let old = completed(&worker, generation, 1);
    let original = project.clone();
    project.texture_sets[0].layers[2].enabled = false;
    let generation = worker.submit(Arc::new(project.clone()), 2, 2048);
    let next = completed(&worker, generation, 2);
    assert_eq!(next.stats.reused_channels, 7);
    let reader = ResidentReadback::new(gpu.clone());
    let mut reference = GpuEvaluator::new(gpu).unwrap();
    assert_ne!(probe(&reader, old.clone()), probe(&reader, next.clone()));
    assert_full(&mut reference, &reader, old, &original);
    assert_full(&mut reference, &reader, next.clone(), &project);
    assert_eq!(
        next.stats.tile_submissions, 1,
        "one warm tile should copy sources, compose and publish in one submission"
    );
}

#[test]
fn warm_tiles_keep_distinct_params_and_reduce_submissions() {
    let gpu = GpuContext::headless().unwrap();
    // Four columns/rows at 256, with 3px clipped right and bottom edges.
    let mut project = fixture([771, 771]);
    let worker = AssetWorker::new_resident(gpu.clone());
    let generation = worker.submit(Arc::new(project.clone()), 1, 2048);
    let old = completed(&worker, generation, 1);
    let original = project.clone();
    project.texture_sets[0].layers[2].enabled = false;
    let generation = worker.submit(Arc::new(project.clone()), 2, 2048);
    let next = completed(&worker, generation, 2);
    assert_eq!(next.stats.reused_channels, 7);
    let reader = ResidentReadback::new(gpu.clone());
    let mut reference = GpuEvaluator::new(gpu).unwrap();
    let original_probe = probe(&reader, old.clone());
    assert_ne!(original_probe, probe(&reader, next.clone()));
    assert_full(&mut reference, &reader, next.clone(), &project);
    assert_full(&mut reference, &reader, old, &original);
    assert_eq!(
        next.stats.tile_submissions, 2,
        "sixteen warm tiles should publish in two bounded groups"
    );
    project.texture_sets[0].layers[2].enabled = true;
    let generation = worker.submit(Arc::new(project.clone()), 3, 2048);
    let restored = completed(&worker, generation, 3);
    assert_eq!(restored.stats.tile_submissions, 2);
    assert_eq!(restored.stats.reused_channels, 7);
    assert_eq!(probe(&reader, restored.clone()), original_probe);
    assert_full(&mut reference, &reader, restored, &project);
}
