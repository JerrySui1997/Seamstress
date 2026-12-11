use std::{sync::Arc, time::Duration};
use texture_workshop::{
    asset::{
        AssetProject, Channel, MaterialLayer, MaterialOperation,
        evaluator::{GpuEvaluator, resident::ResidentReadback},
        mesh,
    },
    gpu::GpuContext,
};

#[test]
fn resident_readback_preserves_exact_reference_and_captured_identity() {
    let gpu = GpuContext::headless().unwrap();
    let mesh = mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nusemtl first\nf 1/1 2/2 3/3\nusemtl second\nf 1/1 2/2 3/3\n", "triangle").unwrap();
    let mut project = AssetProject::new(mesh, [259, 17]).unwrap();
    let mut fill = MaterialLayer::new(3, "precise material", MaterialOperation::Fill);
    fill.channels = [
        (Channel::BaseColor, [0.1234567, 0.8765432, 0.5, 1.]),
        (Channel::Height, [0.00123; 4]),
        (Channel::Opacity, [0.4; 4]),
    ]
    .into();
    project.texture_sets[0].layers.push(fill);
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let reference = evaluator
        .evaluate_set(&project, 1, [259, 17], &|| false)
        .unwrap();
    let snapshot = Arc::new(
        evaluator
            .evaluate_resident(&project, 7, 12, &|| false)
            .unwrap(),
    );
    assert!(snapshot.matches(7, 12));
    assert_eq!(snapshot.sets.len(), 2);
    assert!(snapshot.sets[&1].transparent);
    assert!(!snapshot.sets[&2].transparent);
    assert!(!snapshot.matches(8, 13));
    let readback = ResidentReadback::new(gpu);
    assert!(
        readback
            .request(snapshot.clone(), 1, &Channel::ALL, [0, 0, 260, 17])
            .is_err()
    );
    let job = readback
        .request(snapshot.clone(), 1, &Channel::ALL, [3, 2, 259, 16])
        .unwrap();
    project.texture_sets[0].layers[0]
        .channels
        .insert(Channel::BaseColor, [0.9, 0.8, 0.7, 1.]);
    let next = Arc::new(
        evaluator
            .evaluate_resident(&project, 8, 13, &|| false)
            .unwrap(),
    );
    assert!(next.matches(8, 13));
    drop(snapshot);
    let result = job.wait(Duration::from_secs(60)).unwrap();
    assert_eq!((result.generation, result.revision), (7, 12));
    for channel in Channel::ALL {
        let actual = &result.maps[&channel];
        assert_eq!((actual.width, actual.height), (256, 14));
        for y in 0..14 {
            for x in 0..256 {
                assert_eq!(
                    actual.pixel(x, y),
                    reference.maps[&channel].pixel(x + 3, y + 2)
                );
            }
        }
    }
    assert!(
        evaluator
            .evaluate_resident(&project, 9, 14, &|| true)
            .is_err()
    );
    let retained = readback
        .request(next, 1, &[Channel::BaseColor], [0, 0, 1, 1])
        .unwrap()
        .wait(Duration::from_secs(60))
        .unwrap();
    assert!((retained.maps[&Channel::BaseColor].pixel(0, 0)[0] - 0.9).abs() < 0.00001);
    for set in &mut project.texture_sets {
        set.resolution = [4096, 4096];
    }
    assert!(
        evaluator
            .evaluate_resident(&project, 9, 14, &|| false)
            .err()
            .unwrap()
            .contains("budget")
    );
}
