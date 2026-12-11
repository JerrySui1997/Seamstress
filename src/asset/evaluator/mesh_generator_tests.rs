use super::*;
use crate::asset::{
    effects::{EffectOperation, LayerEffect, MaskCombine, MaskSource},
    mesh_generators::Generator,
    mesh_maps::{
        self, MeshMapBinding, MeshMapKind, MeshMapProvenance, MeshMapSettings, MeshMapSource,
    },
};

fn fixture() -> AssetProject {
    let mesh = mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", "generator oracle").unwrap();
    let mut project = AssetProject::new(mesh, [4, 4]).unwrap();
    let mut base = MaterialLayer::new(2, "Signed base", MaterialOperation::Fill);
    base.channels = [(Channel::Height, [-0.02, -0.02, -0.02, 1.])].into();
    let mut finish = MaterialLayer::new(3, "Masked finish", MaterialOperation::Fill);
    finish.channels = [
        (Channel::Roughness, [0.25, 0.25, 0.25, 1.]),
        (Channel::Height, [0.03, 0.03, 0.03, 1.]),
    ]
    .into();
    project.texture_sets[0].layers = vec![base, finish];
    project
}

fn map(project: &mut AssetProject, kind: MeshMapKind, resolution: [u32; 2], pixels: &[[f32; 4]]) {
    use sha2::{Digest, Sha256};
    let bytes = mesh_maps::encode_blob(kind, resolution, pixels, &|| false).unwrap();
    let key = format!("{:x}", Sha256::digest(&bytes));
    project.resources.insert(
        key.clone(),
        Arc::new(Resource {
            name: kind.label().into(),
            sha256: key.clone(),
            provenance: None,
            bytes: Arc::new(bytes),
        }),
    );
    let (bounds_min, bounds_max) = project.mesh.bounds();
    let settings = MeshMapSettings {
        resolution,
        roles: vec![kind],
        ..Default::default()
    };
    let binding = MeshMapBinding {
        resource: key,
        mesh_hash: project.mesh.sha256.clone(),
        texture_set_id: 1,
        material: 0,
        uv_set: 0,
        resolution,
        bounds_min,
        bounds_max,
        selection_sha256: None,
        provenance: MeshMapProvenance::Generated {
            algorithm_version: 1,
            source_revision: 0,
            settings: settings.clone(),
        },
    };
    let mut layer = MaterialLayer::new(
        10 + kind as u64,
        kind.label(),
        MaterialOperation::MeshMaps(MeshMapSource {
            settings,
            bindings: [(kind, binding)].into(),
        }),
    );
    layer.channels.clear();
    project.texture_sets[0]
        .layers
        .retain(|layer| layer.id != 10 + kind as u64);
    project.texture_sets[0].layers.push(layer);
}

fn generator(project: &mut AssetProject, value: serde_json::Value) {
    project.texture_sets[0].layers[1].mask.effects = vec![LayerEffect::new(
        4,
        EffectOperation::Combine {
            source: MaskSource::MeshGenerator {
                generator: serde_json::from_value::<Generator>(value).unwrap(),
            },
            mode: MaskCombine::Replace,
            inverted: false,
        },
    )];
}

fn assert_mask(output: &EvaluatedSet, expected: f32) {
    for (channel, value) in [
        (Channel::Roughness, 0.65 - 0.4 * expected),
        (Channel::Height, -0.02 + 0.05 * expected),
    ] {
        for pixel in output.maps[&channel].data.as_chunks::<4>().0 {
            assert!(
                (pixel[0] - value).abs() < 3e-6,
                "{channel:?}: {} vs {value}",
                pixel[0]
            );
            assert_eq!(pixel[3], 1.);
        }
    }
}

#[test]
fn typed_generators_match_independent_scalar_oracles_with_fractional_coverage_and_signed_height() {
    let mut project = fixture();
    map(
        &mut project,
        MeshMapKind::Ao,
        [1, 1],
        &[[0.25, 0.25, 0.25, 0.75]],
    );
    map(
        &mut project,
        MeshMapKind::Curvature,
        [1, 1],
        &[[-0.5, -0.5, -0.5, 0.5]],
    );
    map(
        &mut project,
        MeshMapKind::ObjectNormal,
        [1, 1],
        &[[0., 0.6, 0.8, 0.75]],
    );
    map(
        &mut project,
        MeshMapKind::Position,
        [1, 1],
        &[[0., 0.25, 0.5, 0.5]],
    );
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    for (settings, expected) in [
        (
            serde_json::json!({"kind":"cavity_dirt","ao_weight":0.5,"curvature_weight":0.5,"threshold":0,"softness":1}),
            0.341796875,
        ),
        (
            serde_json::json!({"kind":"cavity_dirt","threshold":0,"softness":1}),
            0.6328125,
        ),
        (serde_json::json!({"kind":"cavity_dirt","ao_weight":0}), 0.),
        (
            serde_json::json!({"kind":"convex_edges","threshold":0,"softness":1}),
            0.,
        ),
        (
            serde_json::json!({"kind":"direction","direction":[0,10,0],"threshold":0,"softness":1}),
            0.486,
        ),
        (
            serde_json::json!({"kind":"position","mode":"above","range":[0,1]}),
            0.078125,
        ),
        (
            serde_json::json!({"kind":"position","mode":"below","range":[0,1]}),
            0.421875,
        ),
        (
            serde_json::json!({"kind":"position","mode":"band","range":[0.2,0.4],"softness":0.2}),
            0.5,
        ),
    ] {
        generator(&mut project, settings);
        project.validate(20).unwrap();
        assert_mask(
            &evaluator
                .evaluate_set(&project, 1, [4, 4], &|| false)
                .unwrap(),
            expected,
        );
    }
    map(
        &mut project,
        MeshMapKind::Curvature,
        [1, 1],
        &[[0.5, 0.5, 0.5, 0.5]],
    );
    generator(
        &mut project,
        serde_json::json!({"kind":"convex_edges","threshold":0,"softness":1}),
    );
    assert_mask(
        &evaluator
            .evaluate_set(&project, 1, [4, 4], &|| false)
            .unwrap(),
        0.25,
    );
}

#[test]
fn typed_map_interpolation_preserves_covered_values_and_unused_roles_are_not_loaded() {
    let mut project = fixture();
    // Uncovered zero is absence, not an occluded neighbour. At u=.375 the
    // coverage is .75, while covered AO remains exactly1 (fully open).
    map(
        &mut project,
        MeshMapKind::Ao,
        [2, 1],
        &[[1., 1., 1., 1.], [0., 0., 0., 0.]],
    );
    generator(
        &mut project,
        serde_json::json!({"kind":"cavity_dirt","threshold":0,"softness":1}),
    );
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    assert_mask(
        &evaluator
            .evaluate_set(&project, 1, [4, 4], &|| false)
            .unwrap(),
        0.,
    );
    let mut decoded = HashMap::new();
    let mut program = Program::new(&project, &|| false, &mut decoded).unwrap();
    program
        .children(&project.texture_sets[0], None, &|| false)
        .unwrap();
    assert_eq!(
        program.images.len(),
        1,
        "AO-only defaults need no curvature or position"
    );
}

#[test]
fn typed_map_admission_precedes_decode_and_counts_uploaded_header_once() {
    let mut project = fixture();
    map(&mut project, MeshMapKind::Ao, [1, 1], &[[1.; 4]]);
    let key = project.resources.keys().next().unwrap().clone();
    let mut decoded = HashMap::new();
    let mut program = Program::new(&project, &|| false, &mut decoded).unwrap();
    let initial_data = program.data.len();
    program.mesh_map_bytes = MAX_RESOURCE_BYTES - 16;
    assert!(
        program
            .image_controlled(Some(&key), &|| false)
            .unwrap_err()
            .contains("128 MiB")
    );
    assert!(program.decoded.is_empty());
    assert!(program.images.is_empty());
    assert_eq!(program.data.len(), initial_data);
    program.mesh_map_bytes = 0;
    program.resource_limit = initial_data * 16 + 16;
    assert!(
        program
            .image_controlled(Some(&key), &|| false)
            .unwrap_err()
            .contains("remaining GPU")
    );
    assert!(program.decoded.is_empty());
    program.resource_limit = MAX_RESOURCE_BYTES;
    let address = program.image_controlled(Some(&key), &|| false).unwrap();
    assert_eq!(
        program.mesh_map_bytes, 32,
        "one RGBA-f32 texel and one image descriptor"
    );
    assert_eq!(
        program.image_controlled(Some(&key), &|| false).unwrap(),
        address
    );
    assert_eq!(
        program.mesh_map_bytes, 32,
        "shared role resources upload only once"
    );
}

#[test]
fn typed_breakup_matches_cpu_reference_for_full_seed_range_and_never_adds_coverage() {
    use crate::asset::mesh_generators::{Samples, sample};
    let mut project = fixture();
    map(
        &mut project,
        MeshMapKind::Ao,
        [1, 1],
        &[[0.25, 0.25, 0.25, 1.]],
    );
    map(
        &mut project,
        MeshMapKind::Position,
        [1, 1],
        &[[0.25, 0.75, 0.5, 0.7]],
    );
    let samples = Samples {
        ao: Some([0.25, 0.25, 0.25, 1.]),
        position: Some([0.25, 0.75, 0.5, 0.7]),
        position_scale: [1., 1., 0.],
        ..Default::default()
    };
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let mut values = Vec::new();
    for seed in [0, 1, u32::MAX, 0x80000001] {
        let settings = serde_json::json!({"kind":"cavity_dirt","threshold":0,"softness":1,"breakup":{"amount":0.2,"frequency":7.5,"seed":seed}});
        let reference: Generator = serde_json::from_value(settings.clone()).unwrap();
        let expected = sample(&reference, &samples).unwrap();
        assert!((0.84375 * 0.7 * 0.8..=0.84375 * 0.7).contains(&expected));
        generator(&mut project, settings);
        let output = evaluator
            .evaluate_set(&project, 1, [4, 4], &|| false)
            .unwrap();
        assert_mask(&output, expected);
        values.push(output.maps[&Channel::Roughness].data[0]);
    }
    assert!(values.windows(2).all(|pair| pair[0] != pair[1]));
}

#[test]
fn typed_generator_and_object_projection_compose_once_with_physical_height() {
    use crate::asset::object_projection::{HeightTransfer, Mapping, Transform};
    use sha2::{Digest, Sha256};
    let mut project = fixture();
    map(
        &mut project,
        MeshMapKind::Ao,
        [1, 1],
        &[[0.25, 0.25, 0.25, 0.75]],
    );
    let mut image = |channel, value| {
        let bytes = sampling::encode_map(
            &Pixels::new(8, 8, 4, [value, value, value, 1.].repeat(64)).unwrap(),
            channel,
            &|| false,
        )
        .unwrap();
        let key = format!("{:x}", Sha256::digest(&bytes));
        project.resources.insert(
            key.clone(),
            Arc::new(Resource {
                name: "Physical projection".into(),
                sha256: key.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        key
    };
    let roughness = image(Channel::Roughness, 0.25);
    let height = image(Channel::Height, 0.75);
    generator(
        &mut project,
        serde_json::json!({"kind":"cavity_dirt","threshold":0,"softness":1}),
    );
    project.texture_sets[0].layers[1].mask.effects[0].opacity = 0.4;
    project.texture_sets[0].layers[1].opacity = 0.6;
    let transform = Transform {
        origin: [0.; 3],
        rotation_degrees: [15., -20., 35.],
        tile_size: [0.6, 1.1, 1.7],
    };
    let transfer = HeightTransfer {
        scale_metres: 0.04,
        midlevel: 0.,
    };
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    for mapping in [
        Mapping::ObjectPlanar {
            axis: crate::asset::object_projection::Axis::Z,
            transform: transform.clone(),
            height: transfer,
        },
        Mapping::Triplanar {
            transform,
            blend_sharpness: 4.,
            height: transfer,
        },
    ] {
        project.texture_sets[0].layers[1].operation = MaterialOperation::Projection {
            images: [
                (Channel::Roughness, roughness.clone()),
                (Channel::Height, height.clone()),
            ]
            .into(),
            mapping,
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
            repeat: true,
        };
        project.validate(20).unwrap();
        let output = evaluator
            .evaluate_set(&project, 1, [4, 4], &|| false)
            .unwrap();
        assert_mask(&output, 0.6 * (0.6 + 0.4 * 0.6328125));
        for pixel in output.maps[&Channel::Normal].data.as_chunks::<4>().0 {
            assert!(
                pixel
                    .iter()
                    .zip([0.5, 0.5, 1., 1.])
                    .all(|(actual, expected)| (*actual - expected).abs() < 3e-6)
            );
        }
    }
}

#[test]
fn typed_generator_mask_clone_and_blur_keep_general_and_filter_stage_coverage() {
    use crate::asset::object_projection::{HeightTransfer, Mapping, Transform};
    use sha2::{Digest, Sha256};

    let mut project = fixture();
    map(
        &mut project,
        MeshMapKind::Ao,
        [1, 1],
        &[[0.25, 0.25, 0.25, 0.75]],
    );
    let paint = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [8, 8],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 2.,
            channels: [(Channel::BaseColor, [0.25, 0.25, 0.25, 1.])].into(),
            ..Default::default()
        },
        path: StrokePath::Uv {
            points: vec![[0.375, 0.375, 1.]],
        },
        clone_offset: [0.; 2],
    };
    let mut cloned = paint.clone();
    cloned.mode = PaintMode::Clone;
    cloned.clone_offset = [-0.25, 0.];
    cloned.path = StrokePath::Uv {
        points: vec![[0.625, 0.375, 1.]],
    };
    project.texture_sets[0].layers[1].mask.strokes = vec![paint, cloned];
    // A radius of two in the 8×8 reference equals one 4×4 texel.
    // Both centres are exact pixel centres (x=1,2, y=2), other centres
    // are outside or on the zero-coverage rim, and clone samples the first
    // centre from its immutable prefix, so each mark produces mask 0.25.
    let mut prior = [1.; 16];
    prior[9..11].fill(0.25);
    generator(
        &mut project,
        serde_json::json!({"kind":"cavity_dirt","threshold":0,"softness":1}),
    );
    let EffectOperation::Combine { mode, .. } =
        &mut project.texture_sets[0].layers[1].mask.effects[0].operation
    else {
        unreachable!()
    };
    *mode = MaskCombine::Multiply;
    let pixels = Pixels::new(8, 8, 4, [0.5, 0.5, 1., 1.].repeat(64)).unwrap();
    let bytes = sampling::encode_map(&pixels, Channel::Normal, &|| false).unwrap();
    let key = format!("{:x}", Sha256::digest(&bytes));
    project.resources.insert(
        key.clone(),
        Arc::new(Resource {
            name: "Projected normal".into(),
            sha256: key.clone(),
            provenance: None,
            bytes: Arc::new(bytes),
        }),
    );
    project.texture_sets[0].layers.push(MaterialLayer::new(
        6,
        "Projected normal",
        MaterialOperation::Projection {
            images: [(Channel::Normal, key)].into(),
            mapping: Mapping::Triplanar {
                transform: Transform::for_mesh(&project.mesh),
                blend_sharpness: 4.,
                height: HeightTransfer::default(),
            },
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
            repeat: true,
        },
    ));
    let mut group = MaterialLayer::new(7, "Unfiltered sibling mask", MaterialOperation::Group);
    let mut group_effect = project.texture_sets[0].layers[1].mask.effects[0].clone();
    group_effect.id = 9;
    group_effect.opacity = 0.5;
    let EffectOperation::Combine { inverted, .. } = &mut group_effect.operation else {
        unreachable!()
    };
    *inverted = true;
    group.mask.effects.push(group_effect);
    let mut metallic = MaterialLayer::new(8, "Metallic sibling", MaterialOperation::Fill);
    metallic.parent = Some(group.id);
    metallic.channels = [(Channel::Metallic, [0.4, 0.4, 0.4, 1.])].into();
    project.texture_sets[0].layers.extend([group, metallic]);
    project.texture_sets[0].layers[1]
        .mask
        .effects
        .push(LayerEffect::new(
            5,
            EffectOperation::Blur {
                radius_uv: [1. / 32., 0.],
            },
        ));
    project.validate(20).unwrap();
    // Full nonresident evaluation has no reusable layer tiles or warm batches.
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let output = evaluator
        .evaluate_set(&project, 1, [4, 4], &|| false)
        .unwrap();
    let coverage = std::array::from_fn::<_, 16, _>(|i| {
        let x = (i % 4) as isize;
        let y = i / 4;
        (-1..=1)
            .map(|dx| prior[y * 4 + (x + dx).clamp(0, 3) as usize])
            .sum::<f32>()
            / 3.
            * 0.6328125
    });
    let height = coverage.map(|mask| -0.02 + 0.05 * mask);
    for (i, mask) in coverage.into_iter().enumerate() {
        for (channel, expected) in [
            (Channel::Roughness, 0.65 - 0.4 * mask),
            (Channel::Height, height[i]),
            (Channel::Metallic, 0.4 * (1. - 0.5 * 0.6328125)),
        ] {
            let v = output.maps[&channel].data[i * 4];
            assert!(
                (v - expected).abs() < 3e-6,
                "{channel:?} pixel{i}: {v} vs {expected}"
            );
        }
    }
    for i in [5, 6, 9, 10] {
        let dx = (height[i + 1] - height[i - 1]) * 2.;
        let dy = (height[i - 4] - height[i + 4]) * 2.;
        let expected = glam::Vec3::new(-dx, -dy, 1.).normalize() * 0.5 + 0.5;
        let normal = &output.maps[&Channel::Normal].data[i * 4..i * 4 + 3];
        assert!(
            normal
                .iter()
                .zip(expected.to_array())
                .all(|(a, b)| (*a - b).abs() < 3e-6),
            "normal pixel{i}: {normal:?} vs {expected:?}"
        );
    }
}
