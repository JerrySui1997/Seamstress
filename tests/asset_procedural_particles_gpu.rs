use std::sync::Arc;
use texture_workshop::{
    asset::{evaluator::GpuEvaluator, particles::*, procedural_alpha::*, *},
    document::Document,
    gpu::GpuContext,
};

fn fixture() -> AssetProject {
    let mesh=mesh::from_obj(b"v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n","particle replay").unwrap();
    let mut p = AssetProject::new(mesh, [64, 64]).unwrap();
    let mut base = MaterialLayer::new(2, "base", MaterialOperation::Fill);
    base.channels = [(Channel::Roughness, [0., 0., 0., 1.])].into();
    let mut paint = MaterialLayer::new(
        3,
        "paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![],
        },
    );
    paint.channels = [(Channel::Roughness, [1.; 4])].into();
    p.texture_sets[0].layers = vec![base, paint];
    p
}
fn stroke() -> Stroke {
    Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [64, 64],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 32.,
            hardness: 1.,
            opacity: 1.,
            flow: 1.,
            channels: [(Channel::Roughness, [1.; 4])].into(),
            ..Default::default()
        },
        path: StrokePath::Uv {
            points: vec![[0.5, 0.5, 1.]],
        },
        clone_offset: [0.; 2],
    }
}
fn set_stroke(p: &mut AssetProject, s: Stroke) {
    let MaterialOperation::Paint { strokes, .. } = &mut p.texture_sets[0].layers[1].operation
    else {
        panic!()
    };
    *strokes = vec![s];
}

#[test]
fn procedural_gpu_matches_scalar_oracle_for_shapes_noise_levels_and_all_compositions() {
    let gpu = GpuContext::headless().unwrap();
    let mut evaluator = GpuEvaluator::new(gpu).unwrap();
    let mut p = fixture();
    let mut graphs = vec![
        AlphaGraph::soft_spot(),
        AlphaGraph::grain(0xffff_fffe),
        AlphaGraph::stripes(),
        AlphaGraph {
            version: 1,
            nodes: vec![AlphaNode::Rectangle {
                center: [0.48, 0.51],
                half_size: [0.28, 0.16],
                rotation_degrees: 23.,
                feather: 0.,
            }],
            output: 0,
        },
    ];
    graphs.push(AlphaGraph {
        version: 1,
        nodes: vec![AlphaNode::Rectangle {
            center: [0.5, 0.5],
            half_size: [0.2578125, 0.2578125],
            rotation_degrees: 0.,
            feather: 1e-20,
        }],
        output: 0,
    });
    for operation in [
        Combine::Multiply,
        Combine::Add,
        Combine::Subtract,
        Combine::Minimum,
        Combine::Maximum,
        Combine::Average,
    ] {
        let mut graph = AlphaGraph::grain(32);
        graph.nodes.push(AlphaNode::Constant { value: 0.35 });
        graph.nodes.push(AlphaNode::Combine {
            a: 3,
            b: 4,
            operation,
        });
        graph.output = 5;
        graphs.push(graph);
    }
    for graph in graphs {
        let mut s = stroke();
        s.brush.procedural_alpha = Some(graph.clone());
        set_stroke(&mut p, s);
        p.validate(8).unwrap();
        let rendered = evaluator.evaluate_set(&p, 1, [64, 64], &|| false).unwrap();
        for y in 12..52 {
            for x in 12..52 {
                let uv = [(x as f32 + 0.5) / 64., 1. - (y as f32 + 0.5) / 64.];
                let expected = graph.sample(uv).unwrap();
                let actual = rendered.maps[&Channel::Roughness].pixel(x, y)[0];
                assert!(actual.is_finite() && (0. ..=1.).contains(&actual));
                // A hard edge can land on either side after GPU reciprocal rounding.
                if let [
                    AlphaNode::Rectangle {
                        center,
                        half_size,
                        rotation_degrees: 0.,
                        feather,
                    },
                ] = graph.nodes.as_slice()
                {
                    let distance = ((uv[0] - center[0]) / half_size[0])
                        .abs()
                        .max(((uv[1] - center[1]) / half_size[1]).abs());
                    if *feather < 1e-6 && (distance - 1.).abs() < 2e-6 {
                        continue;
                    }
                }
                assert!(
                    (expected - actual).abs() < 0.0002,
                    "oracle {x},{y}: {expected} vs {actual}; {graph:?}"
                );
            }
        }
    }
}

#[test]
fn particles_replay_after_archive_and_invalidate_beyond_the_emitter() {
    use texture_workshop::asset::evaluator::incremental::PreviewCache;
    let gpu = GpuContext::headless().unwrap();
    let mut cached = GpuEvaluator::new(gpu.clone()).unwrap();
    let mut fresh = GpuEvaluator::new(gpu).unwrap();
    let mut p = fixture();
    let mut s = stroke();
    s.path = StrokePath::Surface {
        mesh_hash: p.mesh.sha256.clone(),
        radius_world: 0.01,
        points: vec![SurfaceSample {
            triangle: 0,
            barycentric: [0.5, 0.25, 0.25],
            pressure: 1.,
        }],
    };
    s.brush.radius = 4.;
    s.brush.procedural_alpha = Some(AlphaGraph::soft_spot());
    let settings = ParticleSettings {
        count: 1,
        steps: 16,
        duration: 1.,
        acceleration: [0., 0.6, 0.],
        drag: 0.,
        initial_speed: 0.,
        spread_world: 0.,
        radius_world: 0.1,
        fade: 0.,
        ..Default::default()
    };
    let capture = simulate(&p, 1, &s, &settings, &|| false).unwrap();
    s.particles = Some(ParticleStroke {
        settings,
        capture: Some(capture),
    });
    set_stroke(&mut p, s.clone());
    let first = cached.evaluate_set(&p, 1, [64, 64], &|| false).unwrap();
    // The source point is (1,.5), the trail ends at y=.81875.
    assert!(first.maps[&Channel::Roughness].pixel(32, 39)[0] > 0.2);
    assert_eq!(first.maps[&Channel::Roughness].pixel(8, 39)[0], 0.);
    let mut doc = Document::default();
    doc.set_asset(p.clone()).unwrap();
    let reopened = archive::decode(&archive::encode(&doc).unwrap()).unwrap();
    let reopened = reopened.asset.unwrap();
    assert_eq!(reopened.as_ref(), &p);
    let replay = fresh
        .evaluate_set(&reopened, 1, [64, 64], &|| false)
        .unwrap();
    assert_eq!(
        first.maps[&Channel::Roughness].data,
        replay.maps[&Channel::Roughness].data
    );
    let mut preview = PreviewCache::default();
    let _ = preview
        .evaluate(&mut cached, Arc::new(p.clone()), 64, &|| false)
        .unwrap();
    s.particles.as_mut().unwrap().settings.acceleration = [0., -0.6, 0.];
    let settings = &s.particles.as_ref().unwrap().settings;
    let capture = simulate(&p, 1, &s, settings, &|| false).unwrap();
    s.particles.as_mut().unwrap().capture = Some(capture);
    set_stroke(&mut p, s);
    let updated = preview
        .evaluate(&mut cached, Arc::new(p.clone()), 64, &|| false)
        .unwrap();
    let reference = fresh.evaluate_set(&p, 1, [64, 64], &|| false).unwrap();
    for channel in Channel::ALL {
        assert_eq!(
            updated[&1].maps[&channel].data, reference.maps[&channel].data,
            "{channel:?}"
        );
    }
    assert!(updated[&1].maps[&Channel::Roughness].pixel(32, 39)[0] < 0.01);
}
