use super::*;
use incremental::ResidentPreviewCache;
use std::sync::atomic::AtomicBool;

fn project(size: [u32; 2], paint: bool) -> AssetProject {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "resident reuse",
    )
    .unwrap();
    let mut p = AssetProject::new(mesh, size).unwrap();
    let operation = if paint {
        MaterialOperation::Paint {
            base: None,
            strokes: vec![stroke(size, 5.5)],
        }
    } else {
        MaterialOperation::Fill
    };
    let mut layer = MaterialLayer::new(2, "layer", operation);
    layer.channels = [(Channel::Roughness, [0.7; 4])].into();
    p.texture_sets[0].layers.push(layer);
    p
}
fn stroke(size: [u32; 2], x: f32) -> Stroke {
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
            channels: [(Channel::Roughness, [1.; 4])].into(),
            ..Brush::default()
        },
        path: StrokePath::Uv {
            points: vec![[x / size[0] as f32, 0.5, 1.]],
        },
    }
}
fn roughness(gpu: &GpuContext, snapshot: Arc<ResidentMaterial>) -> Vec<f32> {
    let [w, h] = snapshot.sets[&1].resolution;
    let result = ResidentReadback::new(gpu.clone())
        .request(snapshot, 1, &[Channel::Roughness], [0, 0, w, h])
        .unwrap()
        .wait(Duration::from_secs(60))
        .unwrap();
    result.maps[&Channel::Roughness].data.clone()
}
fn exact(actual: &[f32], expected: &[f32]) {
    assert_eq!(actual.len(), expected.len());
    if let Some(index) = actual
        .iter()
        .zip(expected)
        .position(|(a, b)| a.to_bits() != b.to_bits())
    {
        panic!(
            "component {index}: {:08x} != {:08x}",
            actual[index].to_bits(),
            expected[index].to_bits()
        );
    }
}

#[test]
fn channel_permits_conserve_bytes_and_replacements_plateau() {
    assert_eq!(channel_storage_bytes([8, 8]).unwrap(), 1704);
    assert_eq!(channel_storage_bytes([259, 17]).unwrap(), 116736);
    assert!(channel_storage_bytes([0, 1]).is_err());
    let ledger = Arc::new(AtomicU64::new(0));
    let mut stage = Reservation::acquire(&ledger, 16, 16).unwrap();
    let first = Arc::new(stage.split(8).unwrap());
    let pin = first.clone();
    let second = stage.split(8).unwrap();
    assert!(stage.split(1).is_err());
    drop(stage);
    assert_eq!(ledger.load(Ordering::Acquire), 16);
    assert!(Reservation::acquire(&ledger, 1, 16).is_err());
    drop(first);
    drop(second);
    assert_eq!(ledger.load(Ordering::Acquire), 8);
    drop(pin);
    assert_eq!(ledger.load(Ordering::Acquire), 0);

    let gpu = GpuContext::headless().unwrap();
    let mut evaluator = GpuEvaluator::new(gpu).unwrap();
    let mut cache = ResidentPreviewCache::default();
    let mut p = project([8, 8], false);
    let mut current = cache
        .evaluate(&mut evaluator, Arc::new(p.clone()), 1, 1, 2048, &|| false)
        .unwrap();
    assert_eq!(evaluator.resident_bytes(), 8 * 1704);
    for revision in 2..=101 {
        p.texture_sets[0].layers[0].enabled = !p.texture_sets[0].layers[0].enabled;
        let next = cache
            .evaluate(
                &mut evaluator,
                Arc::new(p.clone()),
                revision,
                revision,
                2048,
                &|| false,
            )
            .unwrap();
        assert_eq!(next.stats.reused_channels, 7);
        assert_eq!(
            evaluator.resident_bytes(),
            9 * 1704,
            "must charge only the distinct old/new channel"
        );
        assert!(!Arc::ptr_eq(
            &current.sets[&1].channels[&Channel::Roughness],
            &next.sets[&1].channels[&Channel::Roughness]
        ));
        current = next;
        assert_eq!(
            evaluator.resident_bytes(),
            8 * 1704,
            "historical frame charge must retire"
        );
    }
    cache.clear();
    assert_eq!(
        evaluator.resident_bytes(),
        8 * 1704,
        "external snapshot remains pinned"
    );
    drop(current);
    assert_eq!(evaluator.resident_bytes(), 0);
}

#[test]
fn seed_rejection_and_after_write_cancellation_leave_baseline_intact() {
    let gpu = GpuContext::headless().unwrap();
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let mut cache = ResidentPreviewCache::default();
    let original = project([769, 7], true);
    let mut changed = original.clone();
    if let MaterialOperation::Paint { strokes, .. } =
        &mut changed.texture_sets[0].layers[0].operation
    {
        strokes[0] = stroke([769, 7], 600.5);
    }
    let old = cache
        .evaluate(
            &mut evaluator,
            Arc::new(original.clone()),
            1,
            1,
            2048,
            &|| false,
        )
        .unwrap();
    let expected = roughness(&gpu, old.clone());
    let retained = evaluator.resident_bytes();
    evaluator.reject_resident_seed_once = true;
    let error = cache
        .evaluate(
            &mut evaluator,
            Arc::new(changed.clone()),
            2,
            2,
            2048,
            &|| false,
        )
        .err()
        .unwrap();
    assert!(error.contains("Resident seed submission"), "{error}");
    assert_eq!(evaluator.resident_bytes(), retained);
    exact(&roughness(&gpu, old.clone()), &expected);
    let cancelled = Arc::new(AtomicBool::new(false));
    let trigger = cancelled.clone();
    evaluator.resident_after_write = Some(Box::new(move || {
        trigger.store(true, Ordering::Release);
    }));
    assert!(
        cache
            .evaluate(&mut evaluator, Arc::new(changed), 3, 3, 2048, &|| cancelled
                .load(Ordering::Acquire))
            .is_err()
    );
    evaluator.resident_after_write = None;
    assert!(
        cancelled.load(Ordering::Acquire),
        "cancel must happen after actual GPU work"
    );
    assert_eq!(evaluator.resident_bytes(), retained);
    exact(&roughness(&gpu, old.clone()), &expected);
    let recovered = cache
        .evaluate(&mut evaluator, Arc::new(original), 4, 4, 2048, &|| false)
        .unwrap();
    assert_eq!(recovered.stats.tile_submissions, 0);
    assert_eq!(recovered.stats.reused_sets, 1);
    assert!(Arc::ptr_eq(
        &old.sets[&1].channels[&Channel::Roughness],
        &recovered.sets[&1].channels[&Channel::Roughness]
    ));
}

#[test]
fn over_budget_candidate_and_other_ledger_do_not_import_channels() {
    let gpu = GpuContext::headless().unwrap();
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let mut cache = ResidentPreviewCache::default();
    let original = Arc::new(project([8, 8], false));
    let old = cache
        .evaluate(&mut evaluator, original.clone(), 1, 1, 2048, &|| false)
        .unwrap();
    let retained = evaluator.resident_bytes();
    let mesh=mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nusemtl a\nf 1/1 2/2 3/3\nusemtl b\nf 1/1 2/2 3/3\nusemtl c\nf 1/1 2/2 3/3\n","budget").unwrap();
    let large = Arc::new(AssetProject::new(mesh, [2048, 2048]).unwrap());
    assert!(
        cache
            .evaluate(&mut evaluator, large, 2, 2, 2048, &|| false)
            .err()
            .unwrap()
            .contains("budget")
    );
    assert_eq!(evaluator.resident_bytes(), retained);
    let recovered = cache
        .evaluate(&mut evaluator, original.clone(), 3, 3, 2048, &|| false)
        .unwrap();
    assert_eq!(recovered.stats.tile_submissions, 0);
    let mut other = GpuEvaluator::new(gpu).unwrap();
    let fresh = cache
        .evaluate(&mut other, original, 4, 4, 2048, &|| false)
        .unwrap();
    assert_eq!(fresh.stats.reused_channels, 0);
    assert!(!Arc::ptr_eq(
        &old.sets[&1].channels[&Channel::Roughness],
        &fresh.sets[&1].channels[&Channel::Roughness]
    ));
    assert_eq!(other.resident_bytes(), retained);
}
