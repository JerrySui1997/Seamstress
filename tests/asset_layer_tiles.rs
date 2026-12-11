use std::{sync::Arc, time::Duration};
use texture_workshop::{
    asset::{
        evaluator::{GpuEvaluator, resident::ResidentReadback},
        *,
    },
    gpu::GpuContext,
};

#[test]
fn visibility_reuses_layer_sources_and_matches_full_replay() {
    let gpu = GpuContext::headless().unwrap();
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "triangle",
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, [259, 17]).unwrap();
    let stroke = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [31, 17],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 5.,
            hardness: 0.7,
            channels: [
                (Channel::BaseColor, [0.9, 0.1, 0.3, 1.]),
                (Channel::Height, [0.001; 4]),
            ]
            .into(),
            ..Brush::default()
        },
        path: StrokePath::Uv {
            points: vec![[0.2, 0.3, 0.8], [0.7, 0.6, 1.]],
        },
        clone_offset: [0.; 2],
    };
    let mut clone = stroke.clone();
    clone.mode = PaintMode::Clone;
    clone.clone_offset = [0.15, 0.];
    let mut erase = stroke.clone();
    erase.mode = PaintMode::Erase;
    erase.brush.radius = 2.;
    let mut paint = MaterialLayer::new(
        2,
        "paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![stroke, clone, erase],
        },
    );
    paint.channels = [(Channel::BaseColor, [1.; 4]), (Channel::Height, [1.; 4])].into();
    let mut child = paint.clone();
    child.id = 4;
    child.parent = Some(3);
    if let MaterialOperation::Paint { strokes, .. } = &mut child.operation {
        for stroke in strokes {
            stroke.evaluator_version = 1;
        }
    }
    let mut group = MaterialLayer::new(3, "group", MaterialOperation::Group);
    group.opacity = 0.6;
    project.texture_sets[0].layers = vec![paint, group, child];
    let original = project.clone();
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let reader = ResidentReadback::new(gpu);
    for step in 0..13 {
        match step {
            1 => project.texture_sets[0].layers[0].enabled = false,
            2 => project.texture_sets[0].layers[0].enabled = true,
            3 => project.texture_sets[0].layers[1].enabled = false,
            4 => project.texture_sets[0].layers[1].enabled = true,
            5 => project.texture_sets[0].layers[1].opacity = 0.2,
            6 => project.texture_sets[0].layers[0].mask.inverted = true,
            7 => project.texture_sets[0].layers.swap(0, 1),
            8 => {
                if let MaterialOperation::Paint { strokes, .. } =
                    &mut project.texture_sets[0].layers[1].operation
                {
                    strokes[0]
                        .brush
                        .channels
                        .insert(Channel::BaseColor, [0.1, 0.8, 0.7, 1.]);
                }
            }
            9 => project = original.clone(),
            10 => evaluator.set_layer_cache_budget(4 * 1024 * 1024 + 70000),
            11 => evaluator.set_layer_cache_budget(0),
            12 => evaluator.set_layer_cache_budget(1024 * 1024 * 1024),
            _ => (),
        }
        let misses_before = evaluator.layer_cache_stats().misses;
        let resident = Arc::new(
            evaluator
                .evaluate_resident(&project, 1, 1, &|| false)
                .unwrap(),
        );
        if step == 2 {
            assert_eq!(
                evaluator.layer_cache_stats().misses,
                misses_before,
                "restoring visibility must replay no cached paint source"
            );
        }
        let expected = evaluator
            .evaluate_set(&project, 1, [259, 17], &|| false)
            .unwrap();
        let actual = reader
            .request(resident, 1, &Channel::ALL, [0, 0, 259, 17])
            .unwrap()
            .wait(Duration::from_secs(60))
            .unwrap();
        for channel in Channel::ALL {
            assert_eq!(
                actual.maps[&channel].data, expected.maps[&channel].data,
                "step {step}, channel {channel:?}"
            );
        }
    }
    let checks = std::cell::Cell::new(0usize);
    let accepted = Arc::new(
        evaluator
            .evaluate_resident(&project, 20, 20, &|| {
                checks.set(checks.get() + 1);
                false
            })
            .unwrap(),
    );
    let threshold = checks.get().saturating_sub(3);
    checks.set(0);
    let hits = evaluator.layer_cache_stats().hits;
    assert!(
        evaluator
            .evaluate_resident(&project, 21, 21, &|| {
                checks.set(checks.get() + 1);
                checks.get() > threshold
            })
            .is_err()
    );
    assert!(evaluator.layer_cache_stats().hits > hits);
    let retained = reader
        .request(accepted, 1, &Channel::ALL, [0, 0, 259, 17])
        .unwrap()
        .wait(Duration::from_secs(60))
        .unwrap();
    assert_eq!((retained.generation, retained.revision), (20, 20));
    let reference = evaluator
        .evaluate_set(&project, 1, [259, 17], &|| false)
        .unwrap();
    for channel in Channel::ALL {
        assert_eq!(retained.maps[&channel].data, reference.maps[&channel].data);
    }
    println!("Layer tile cache {:?}", evaluator.layer_cache_stats());
    assert!(evaluator.layer_cache_stats().hits > 0);
    assert!(evaluator.layer_cache_stats().evictions > 0);
    assert!(evaluator.layer_cache_stats().peak_bytes <= 1024 * 1024 * 1024);
    assert!(evaluator.layer_cache_stats().resident_bytes <= 1024 * 1024 * 1024);
}
