use super::*;
use crate::asset::effects::{
    CurveInterpolation, EffectOperation, LayerEffect, MaskCombine, MaskSource,
};

#[test]
fn content_blur_filters_linear_premultiplied_colour_without_transparent_colour_bleed() {
    use sha2::{Digest, Sha256};
    let mesh=mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n","colour blur").unwrap();
    let mut project = AssetProject::new(mesh, [8, 8]).unwrap();
    let data = (0..64)
        .flat_map(|i| {
            if i % 8 < 4 {
                [1., 0., 0., 1.]
            } else {
                [0., 0., 1., 0.]
            }
        })
        .collect();
    let bytes = crate::pixels::Pixels::new(8, 8, 4, data)
        .unwrap()
        .png()
        .unwrap();
    let key = format!("{:x}", Sha256::digest(&bytes));
    project.resources.insert(
        key.clone(),
        Arc::new(Resource {
            name: "Red beside invisible blue".into(),
            sha256: key.clone(),
            provenance: None,
            bytes: Arc::new(bytes),
        }),
    );
    let mut layer = MaterialLayer::new(
        2,
        "Colour",
        MaterialOperation::Projection {
            mapping: Default::default(),
            images: [(Channel::BaseColor, key)].into(),
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
            repeat: false,
        },
    );
    layer.channels = [(Channel::BaseColor, [1.; 4])].into();
    layer.effects = vec![LayerEffect::new(
        3,
        EffectOperation::Blur {
            radius_uv: [0.01, 0.],
        },
    )];
    project.texture_sets[0].layers.push(layer);
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let background = ((0.5_f32 + 0.055) / 1.055).powf(2.4);
    let encode = |v: f32| 1.055 * v.powf(1. / 2.4) - 0.055;
    for strength in [1., 0.5] {
        project.texture_sets[0].layers[0].effects[0].opacity = strength;
        let result = evaluator
            .evaluate_set(&project, 1, [8, 8], &|| false)
            .unwrap();
        for (x, coverage) in [(3, 1. - strength / 3.), (4, strength / 3.)] {
            let expected = [
                encode(coverage + background * (1. - coverage)),
                encode(background * (1. - coverage)),
                encode(background * (1. - coverage)),
                1.,
            ];
            let index = (3 * 8 + x) * 4;
            assert!(
                result.maps[&Channel::BaseColor].data[index..index + 4]
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| (*a - b).abs() < 2e-6),
                "strength={strength} x={x}"
            );
        }
    }
}

#[test]
fn content_blur_sharpen_and_warp_keep_signed_units_height_normals_and_seeded_replay() {
    use sha2::{Digest, Sha256};
    const WIDTH: usize = 272;
    let mesh=mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n","content filters").unwrap();
    let mut project = AssetProject::new(mesh, [WIDTH as u32, 8]).unwrap();
    let mut image = |name: &str, width: usize, rgba: Vec<f32>| {
        let bytes = crate::pixels::Pixels::new(width, 8, 4, rgba)
            .unwrap()
            .png()
            .unwrap();
        let key = format!("{:x}", Sha256::digest(&bytes));
        project.resources.insert(
            key.clone(),
            Arc::new(Resource {
                name: name.into(),
                sha256: key.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        key
    };
    let input: Vec<f32> = (0..WIDTH)
        .map(|x| {
            if (126..134).contains(&x) || x >= 254 {
                1.
            } else {
                0.
            }
        })
        .collect();
    let source = image(
        "Data",
        WIDTH,
        (0..8)
            .flat_map(|_| input.iter().flat_map(|v| [*v, *v, *v, 1.]))
            .collect(),
    );
    let displacement = image("Right displacement", 8, [1., 1., 0., 1.].repeat(64));
    let mut layer = MaterialLayer::new(
        2,
        "Projected data",
        MaterialOperation::Projection {
            mapping: Default::default(),
            images: [
                (Channel::Roughness, source.clone()),
                (Channel::Height, source),
            ]
            .into(),
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
            repeat: false,
        },
    );
    layer.channels = [
        (Channel::Roughness, [0., 0., 0., 1.]),
        (Channel::Height, [0., 0., 0., 1.]),
    ]
    .into();
    let mut height = LayerEffect::new(
        3,
        EffectOperation::Contrast {
            contrast: 2.,
            pivot: 0.,
            brightness: -0.5,
        },
    );
    height.channels = [Channel::Height].into();
    let mut blur = LayerEffect::new(
        4,
        EffectOperation::Blur {
            radius_uv: [1. / WIDTH as f32, 0.],
        },
    );
    blur.channels = [Channel::Roughness, Channel::Height].into();
    let mut sharpen = LayerEffect::new(
        5,
        EffectOperation::Sharpen {
            radius_uv: [1. / WIDTH as f32, 0.],
            amount: 1.,
        },
    );
    sharpen.channels = blur.channels.clone();
    sharpen.opacity = 0.5;
    let mut warp = LayerEffect::new(
        6,
        EffectOperation::Warp {
            displacement_uv: [1. / WIDTH as f32, 0.],
            frequency: 8.,
            seed: u32::MAX,
            image: Some(displacement),
        },
    );
    warp.channels = blur.channels.clone();
    layer.effects = vec![height, blur, sharpen, warp];
    layer.mask.effects = vec![effect(7, Channel::BaseColor, 1., [0.5, 0.5])];
    project.texture_sets[0].layers.push(layer);
    project.validate(8).unwrap();
    let average = |values: &[f32]| -> Vec<f32> {
        (0..WIDTH)
            .map(|x| {
                (values[x.saturating_sub(1)] + values[x] + values[(x + 1).min(WIDTH - 1)]) / 3.
            })
            .collect()
    };
    let blurred = average(&input);
    let second = average(&blurred);
    let sharpened: Vec<f32> = blurred
        .iter()
        .zip(second)
        .map(|(a, b)| a + (a - b) * 0.5)
        .collect();
    let expected: Vec<f32> = (0..WIDTH)
        .map(|x| sharpened[(x + 1).min(WIDTH - 1)])
        .collect();
    let gpu = GpuContext::headless().unwrap();
    let mut evaluator = GpuEvaluator::new(gpu).unwrap();
    let output = evaluator
        .evaluate_set(&project, 1, [WIDTH as u32, 8], &|| false)
        .unwrap();
    for (channel, scale, offset) in [
        (Channel::Roughness, 0.5, 0.325),
        (Channel::Height, 1., -0.25),
    ] {
        for (i, pixel) in output.maps[&channel]
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            let value = scale * expected[i % WIDTH] + offset;
            assert!(
                (pixel[0] - value).abs() < 2e-5,
                "{channel:?} x={} {} vs {value}",
                i % WIDTH,
                pixel[0]
            );
        }
    }
    for x in 1..WIDTH - 1 {
        let derivative = (expected[x + 1] - expected[x - 1]) * (WIDTH as f32 / 2.);
        let length = (derivative * derivative + 1.).sqrt();
        let normal = [0.5 - derivative / length * 0.5, 0.5, 0.5 + 0.5 / length, 1.];
        let index = (3 * WIDTH + x) * 4;
        assert!(
            output.maps[&Channel::Normal].data[index..index + 4]
                .iter()
                .zip(normal)
                .all(|(a, b)| (*a - b).abs() < 5e-4),
            "height normal x={x}"
        );
    }
    let EffectOperation::Warp {
        image,
        displacement_uv,
        frequency,
        ..
    } = &mut project.texture_sets[0].layers[0].effects[3].operation
    else {
        panic!("warp")
    };
    *image = None;
    *displacement_uv = [3. / WIDTH as f32, 0.];
    *frequency = 16.;
    let mut capture = || {
        evaluator
            .evaluate_source_window(
                &project,
                1,
                [WIDTH as u32, 8],
                [0, 0, WIDTH as u32, 8],
                &[Channel::Roughness],
                &|| false,
            )
            .unwrap()
    };
    let a = capture();
    let b = capture();
    assert_eq!(
        a.maps[&Channel::Roughness].data,
        b.maps[&Channel::Roughness].data
    );
    let EffectOperation::Warp { seed, .. } =
        &mut project.texture_sets[0].layers[0].effects[3].operation
    else {
        panic!("warp")
    };
    *seed = 0;
    let c = evaluator
        .evaluate_source_window(
            &project,
            1,
            [WIDTH as u32, 8],
            [0, 0, WIDTH as u32, 8],
            &[Channel::Roughness],
            &|| false,
        )
        .unwrap();
    assert!(
        a.maps[&Channel::Roughness]
            .data
            .iter()
            .zip(&c.maps[&Channel::Roughness].data)
            .any(|(a, b)| (*a - b).abs() > 1e-4)
    );
}

#[test]
fn spatial_masks_apply_in_order_with_strength_clamped_edges_and_no_tile_seams() {
    use sha2::{Digest, Sha256};
    const SIDE: usize = 272;
    let mesh=mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n","spatial masks").unwrap();
    let mut project = AssetProject::new(mesh, [SIDE as u32; 2]).unwrap();
    let input: Vec<f32> = (0..SIDE * SIDE)
        .map(|i| {
            let (x, y) = (i % SIDE, i / SIDE);
            if x < 3
                || y == 0
                || x == SIDE - 1
                || ((253..260).contains(&x) && (250..265).contains(&y))
                || ((120..136).contains(&x) && (110..129).contains(&y))
            {
                1.
            } else {
                0.
            }
        })
        .collect();
    let rgba = input.iter().flat_map(|v| [*v, *v, *v, 1.]).collect();
    let bytes = crate::pixels::Pixels::new(SIDE, SIDE, 4, rgba)
        .unwrap()
        .png()
        .unwrap();
    let key = format!("{:x}", Sha256::digest(&bytes));
    project.resources.insert(
        key.clone(),
        Arc::new(Resource {
            name: "Boundary mask".into(),
            sha256: key.clone(),
            provenance: None,
            bytes: Arc::new(bytes),
        }),
    );
    let mut layer = MaterialLayer::new(2, "Material", MaterialOperation::Fill);
    layer.channels = [(Channel::Roughness, [0.25, 0.25, 0.25, 1.])].into();
    layer.mask.image = Some(key);
    let radius = |x: f32, y: f32| [x / SIDE as f32, y / SIDE as f32];
    layer.mask.effects = vec![
        LayerEffect::new(
            3,
            EffectOperation::Blur {
                radius_uv: radius(1., 2.),
            },
        ),
        LayerEffect::new(
            4,
            EffectOperation::Dilate {
                radius_uv: radius(2., 1.),
            },
        ),
        effect(5, Channel::BaseColor, 2., [0., 1.]),
        LayerEffect::new(
            6,
            EffectOperation::Erode {
                radius_uv: radius(1., 2.),
            },
        ),
    ];
    layer.mask.effects[1].opacity = 0.5;
    layer.mask.effects[3].opacity = 0.75;
    project.texture_sets[0].layers.push(layer);
    project.validate(7).unwrap();
    // Independent full-image rectangular kernels, deliberately unlike the GPU's
    // two separable passes and cropped halo. These cover both internal tile edges.
    let filter = |source: &[f32], rx: isize, ry: isize, kind: u8, strength: f32| -> Vec<f32> {
        (0..SIDE * SIDE)
            .map(|i| {
                let (x, y) = ((i % SIDE) as isize, (i / SIDE) as isize);
                let mut value = if kind == 2 { 1_f32 } else { 0_f32 };
                for dy in -ry..=ry {
                    for dx in -rx..=rx {
                        let sample = source[(y + dy).clamp(0, SIDE as isize - 1) as usize * SIDE
                            + (x + dx).clamp(0, SIDE as isize - 1) as usize];
                        value = match kind {
                            0 => value + sample,
                            1 => value.max(sample),
                            _ => value.min(sample),
                        };
                    }
                }
                if kind == 0 {
                    value /= ((2 * rx + 1) * (2 * ry + 1)) as f32;
                }
                source[i] * (1. - strength) + value * strength
            })
            .collect()
    };
    let blurred = filter(&input, 1, 2, 0, 1.);
    let grown: Vec<f32> = filter(&blurred, 2, 1, 1, 0.5)
        .into_iter()
        .map(f32::sqrt)
        .collect();
    let expected = filter(&grown, 1, 2, 2, 0.75);
    let gpu = GpuContext::headless().unwrap();
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let result = evaluator
        .evaluate_set(&project, 1, [SIDE as u32; 2], &|| false)
        .unwrap();
    for (i, pixel) in result.maps[&Channel::Roughness]
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
    {
        let value = 0.65 - 0.4 * expected[i];
        assert!(
            (pixel[0] - value).abs() < 2e-5,
            "({},{}) {} vs {value}",
            i % SIDE,
            i / SIDE,
            pixel[0]
        );
    }
    let resident = Arc::new(
        evaluator
            .evaluate_resident(&project, 1, 1, &|| false)
            .unwrap(),
    );
    let read = resident::ResidentReadback::new(gpu)
        .request(
            resident,
            1,
            &[Channel::Roughness],
            [0, 0, SIDE as u32, SIDE as u32],
        )
        .unwrap()
        .wait(std::time::Duration::from_secs(30))
        .unwrap();
    pipeline_tests::assert_canonical_equal(
        &result.maps[&Channel::Roughness].data,
        &read.maps[&Channel::Roughness].data,
        "resident spatial mask",
    );
    for budget in [0, 65536] {
        evaluator.set_layer_cache_budget(budget);
        let uncached = evaluator
            .evaluate_set(&project, 1, [SIDE as u32; 2], &|| false)
            .unwrap();
        for channel in Channel::ALL {
            pipeline_tests::assert_canonical_equal(
                &result.maps[&channel].data,
                &uncached.maps[&channel].data,
                "spatial output without optional cache",
            );
        }
        assert_eq!(evaluator.layer_tiles.budget(), budget);
        assert!(evaluator.layer_cache_stats().peak_bytes <= layer_tiles::BUDGET);
    }
}

#[test]
fn live_mask_combination_tracks_selection_changes_and_matches_all_source_comparison_modes() {
    use sha2::{Digest, Sha256};
    let mesh=mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n","live masks").unwrap();
    let mut project = AssetProject::new(mesh, [4, 4]).unwrap();
    let bytes = crate::pixels::Pixels::new(8, 8, 4, [0.2, 0.2, 0.2, 1.].repeat(64))
        .unwrap()
        .png()
        .unwrap();
    let key = format!("{:x}", Sha256::digest(&bytes));
    project.resources.insert(
        key.clone(),
        Arc::new(Resource {
            name: "Mask".into(),
            sha256: key.clone(),
            provenance: None,
            bytes: Arc::new(bytes),
        }),
    );
    project.selections.push(Selection {
        id: 3,
        name: "Live faces".into(),
        mesh_hash: project.mesh.sha256.clone(),
        triangles: vec![0],
    });
    let mut layer = MaterialLayer::new(2, "Roughness", MaterialOperation::Fill);
    layer.channels = [(Channel::Roughness, [0.25, 0.25, 0.25, 1.])].into();
    layer.mask.effects = vec![
        effect(4, Channel::BaseColor, 1., [0.4, 0.4]),
        LayerEffect::new(
            5,
            EffectOperation::Combine {
                source: MaskSource::Image { image: key },
                mode: MaskCombine::Difference,
                inverted: false,
            },
        ),
        LayerEffect::new(
            6,
            EffectOperation::Combine {
                source: MaskSource::Selection { selection_id: 3 },
                mode: MaskCombine::Maximum,
                inverted: false,
            },
        ),
    ];
    project.texture_sets[0].layers.push(layer);
    project.validate(7).unwrap();
    let gpu = GpuContext::headless().unwrap();
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let mut cache = incremental::PreviewCache::default();
    let initial = cache
        .evaluate(&mut evaluator, Arc::new(project.clone()), 4, &|| false)
        .unwrap();
    let verify_faces = |output: &EvaluatedSet, selected: u32| {
        for (i, pixel) in output.maps[&Channel::Roughness]
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            // Both triangles share the diagonal; ray tie-breaking owns it as face 0.
            let face = u32::from(i % 4 + i / 4 < 3);
            let expected = if face == selected { 0.25 } else { 0.57 };
            assert!(
                (pixel[0] - expected).abs() < 2e-6,
                "pixel {i}: {} expected {expected}",
                pixel[0]
            );
        }
    };
    verify_faces(&initial[&1], 0);
    let mut general = GpuEvaluator::new(gpu).unwrap();
    general.force_general = true;
    let reference = general
        .evaluate_set(&project, 1, [4, 4], &|| false)
        .unwrap();
    for channel in Channel::ALL {
        pipeline_tests::assert_canonical_equal(
            &initial[&1].maps[&channel].data,
            &reference.maps[&channel].data,
            "live source general",
        );
    }
    project.selections[0].triangles = vec![1];
    let changed = cache
        .evaluate(&mut evaluator, Arc::new(project.clone()), 4, &|| false)
        .unwrap();
    verify_faces(&changed[&1], 1);
    assert_eq!(cache.stats().reused_sets, 0);
    project.texture_sets[0].layers[0].mask.effects.pop();
    for (mode, coverage) in MaskCombine::ALL
        .into_iter()
        .zip([0.2, 0.08, 0.6, 0.2, 0.2, 0.4, 0.2])
    {
        let EffectOperation::Combine { mode: target, .. } =
            &mut project.texture_sets[0].layers[0].mask.effects[1].operation
        else {
            panic!("combine")
        };
        *target = mode;
        let result = evaluator
            .evaluate_set(&project, 1, [4, 4], &|| false)
            .unwrap();
        scalar(&result, Channel::Roughness, 0.65 - 0.4 * coverage);
    }
    let image = &mut project.texture_sets[0].layers[0].mask.effects[1];
    image.opacity = 0.5;
    let EffectOperation::Combine { mode, inverted, .. } = &mut image.operation else {
        panic!("combine")
    };
    *mode = MaskCombine::Replace;
    *inverted = true;
    // Half-strength .8 source over .4 gives .6 coverage.
    scalar(
        &evaluator
            .evaluate_set(&project, 1, [4, 4], &|| false)
            .unwrap(),
        Channel::Roughness,
        0.41,
    );
}

fn effect(id: u64, channel: Channel, gamma: f32, output: [f32; 2]) -> LayerEffect {
    let mut effect = LayerEffect::new(
        id,
        EffectOperation::Levels {
            input: [0., 1.],
            gamma,
            output,
        },
    );
    effect.channels = [channel].into();
    effect
}
fn scalar(result: &EvaluatedSet, channel: Channel, expected: f32) {
    let pixels = &result.maps[&channel];
    assert_eq!((pixels.width, pixels.height, pixels.channels), (4, 4, 4));
    for rgba in pixels.data.as_chunks::<4>().0 {
        assert!(
            (rgba[0] - expected).abs() < 2e-6,
            "{channel:?}: {} versus {expected}",
            rgba[0]
        );
        assert!((rgba[1] - expected).abs() < 2e-6 && (rgba[2] - expected).abs() < 2e-6);
        assert_eq!(rgba[3], 1.);
    }
}
#[test]
fn hue_contrast_and_mask_strength_preserve_colour_data_and_signed_height_semantics() {
    let mesh=mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n","colour effects").unwrap();
    let mut project = AssetProject::new(mesh, [4, 4]).unwrap();
    let mut layer = MaterialLayer::new(2, "Colour", MaterialOperation::Fill);
    layer.channels = [
        (Channel::BaseColor, [1., 0., 0., 1.]),
        (Channel::Roughness, [0.25, 0.25, 0.25, 1.]),
        (Channel::Height, [-0.005, -0.005, -0.005, 1.]),
    ]
    .into();
    let mut hue = LayerEffect::new(
        3,
        EffectOperation::Hsl {
            hue_degrees: 120.,
            saturation: 1.,
            lightness: 0.,
        },
    );
    hue.opacity = 0.5;
    let mut contrast = LayerEffect::new(
        4,
        EffectOperation::Contrast {
            contrast: 2.,
            pivot: 0.5,
            brightness: 0.1,
        },
    );
    contrast.channels = [Channel::Roughness].into();
    let mut height = LayerEffect::new(
        5,
        EffectOperation::Contrast {
            contrast: 2.,
            pivot: 0.,
            brightness: 0.,
        },
    );
    height.channels = [Channel::Height].into();
    layer.effects = vec![hue, contrast, height];
    layer.mask.effects = vec![LayerEffect::new(
        6,
        EffectOperation::Contrast {
            contrast: 0.,
            pivot: 0.5,
            brightness: 0.,
        },
    )];
    project.texture_sets[0].layers.push(layer);
    project.validate(7).unwrap();
    let gpu = GpuContext::headless().unwrap();
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let output = evaluator
        .evaluate_set(&project, 1, [4, 4], &|| false)
        .unwrap();
    // Half the red→green rotation is yellow (.5,.5,0), then half layer coverage
    // over the sRGB .5 background. Evaluation returns encoded colour maps.
    let background = ((0.5_f32 + 0.055) / 1.055).powf(2.4);
    let encode = |v: f32| 1.055 * v.powf(1. / 2.4) - 0.055;
    let colour = [
        encode((0.5 + background) * 0.5),
        encode((0.5 + background) * 0.5),
        encode(background * 0.5),
        1.,
    ];
    for pixel in output.maps[&Channel::BaseColor].data.as_chunks::<4>().0 {
        assert!(
            pixel.iter().zip(colour).all(|(a, b)| (*a - b).abs() < 2e-6),
            "{pixel:?} vs {colour:?}"
        );
    }
    scalar(&output, Channel::Roughness, 0.375);
    scalar(&output, Channel::Height, -0.005);
    let mut general = GpuEvaluator::new(gpu).unwrap();
    general.force_general = true;
    let reference = general
        .evaluate_set(&project, 1, [4, 4], &|| false)
        .unwrap();
    for channel in Channel::ALL {
        pipeline_tests::assert_canonical_equal(
            &output.maps[&channel].data,
            &reference.maps[&channel].data,
            "colour effects general",
        );
    }
}
#[test]
fn curves_keep_mixed_descriptor_offsets_strength_and_order_in_scalar_maps() {
    let mesh=mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n","curves").unwrap();
    let mut project = AssetProject::new(mesh, [4, 4]).unwrap();
    let mut layer = MaterialLayer::new(2, "Material", MaterialOperation::Fill);
    layer.channels = [(Channel::Roughness, [0.25, 0.25, 0.25, 1.])].into();
    let mut curve = LayerEffect::new(
        3,
        EffectOperation::Curves {
            points: vec![[0., 0.], [0.5, 1.], [1., 1.]],
            interpolation: CurveInterpolation::Smooth,
        },
    );
    curve.channels = [Channel::Roughness].into();
    layer.effects = vec![curve, effect(5, Channel::Roughness, 1., [0., 0.5])];
    layer.mask.effects = vec![LayerEffect::new(
        4,
        EffectOperation::Curves {
            points: vec![[0., 0.], [1., 0.5]],
            interpolation: CurveInterpolation::Linear,
        },
    )];
    project.texture_sets[0].layers.push(layer);
    project.validate(6).unwrap();
    let gpu = GpuContext::headless().unwrap();
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let output = evaluator
        .evaluate_set(&project, 1, [4, 4], &|| false)
        .unwrap();
    // Smooth first interval is -0.5*t^3 + 1.5*t. At x=.25 it gives .6875;
    // then half output and half mask coverage over .65 give .496875.
    scalar(&output, Channel::Roughness, 0.496875);
    let mut general = GpuEvaluator::new(gpu).unwrap();
    general.force_general = true;
    let reference = general
        .evaluate_set(&project, 1, [4, 4], &|| false)
        .unwrap();
    for channel in Channel::ALL {
        pipeline_tests::assert_canonical_equal(
            &output.maps[&channel].data,
            &reference.maps[&channel].data,
            "curves specialized/general",
        );
    }
    project.texture_sets[0].layers[0].effects[0].opacity = 0.5;
    scalar(
        &evaluator
            .evaluate_set(&project, 1, [4, 4], &|| false)
            .unwrap(),
        Channel::Roughness,
        0.4421875,
    );
    project.texture_sets[0].layers[0].effects.swap(0, 1);
    scalar(
        &evaluator
            .evaluate_set(&project, 1, [4, 4], &|| false)
            .unwrap(),
        Channel::Roughness,
        0.448_046_86,
    );
}
#[test]
fn levels_apply_to_owned_sources_before_masks_and_preserve_order_height_and_normals() {
    let mesh=mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n","levels").unwrap();
    let mut project = AssetProject::new(mesh, [4, 4]).unwrap();
    let mut layer = MaterialLayer::new(2, "Material", MaterialOperation::Fill);
    layer.channels = [(Channel::Roughness, [0.25, 0.25, 0.25, 1.])].into();
    layer
        .effects
        .push(effect(3, Channel::Roughness, 2., [0., 1.]));
    layer
        .mask
        .effects
        .push(effect(4, Channel::BaseColor, 1., [0., 0.5]));
    project.texture_sets[0].layers.push(layer);
    project.validate(5).unwrap();
    let gpu = GpuContext::headless().unwrap();
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let mut general = GpuEvaluator::new(gpu).unwrap();
    general.force_general = true;
    // Roughness .25 -> sqrt(.25) = .5; half coverage over .65 gives .575.
    let output = evaluator
        .evaluate_set(&project, 1, [4, 4], &|| false)
        .unwrap();
    scalar(&output, Channel::Roughness, 0.575);
    let reference = general
        .evaluate_set(&project, 1, [4, 4], &|| false)
        .unwrap();
    for channel in Channel::ALL {
        pipeline_tests::assert_canonical_equal(
            &output.maps[&channel].data,
            &reference.maps[&channel].data,
            "levels specialized/general",
        );
    }
    let layer = &mut project.texture_sets[0].layers[0];
    layer.mask.effects.clear();
    layer
        .effects
        .push(effect(4, Channel::Roughness, 1., [0., 0.5]));
    scalar(
        &evaluator
            .evaluate_set(&project, 1, [4, 4], &|| false)
            .unwrap(),
        Channel::Roughness,
        0.25,
    );
    project.texture_sets[0].layers[0].effects.swap(0, 1);
    scalar(
        &evaluator
            .evaluate_set(&project, 1, [4, 4], &|| false)
            .unwrap(),
        Channel::Roughness,
        0.35355338,
    );
    let layer = &mut project.texture_sets[0].layers[0];
    layer.channels = [(Channel::Height, [-0.005, -0.005, -0.005, 1.])].into();
    let mut height = effect(3, Channel::Height, 1., [-0.02, 0.02]);
    height.operation = EffectOperation::Levels {
        input: [-0.01, 0.01],
        gamma: 1.,
        output: [-0.02, 0.02],
    };
    layer.effects = vec![height];
    let output = evaluator
        .evaluate_set(&project, 1, [4, 4], &|| false)
        .unwrap();
    scalar(&output, Channel::Height, -0.01);
    for rgba in output.maps[&Channel::Normal].data.as_chunks::<4>().0 {
        assert_eq!(rgba, &[0.5, 0.5, 1., 1.]);
    }
    let mesh_hash = project.mesh.sha256.clone();
    let layer = &mut project.texture_sets[0].layers[0];
    layer.channels = [(Channel::Roughness, [0.25, 0.25, 0.25, 1.])].into();
    layer.effects = vec![effect(3, Channel::Roughness, 2., [0., 1.])];
    let brush = Brush {
        radius: 16.,
        hardness: 1.,
        channels: [(Channel::Roughness, [0.25, 0.25, 0.25, 1.])].into(),
        ..Brush::default()
    };
    layer.operation = MaterialOperation::Paint {
        base: None,
        strokes: vec![Stroke {
            evaluator_version: 2,
            reference_resolution: [4, 4],
            mode: PaintMode::Paint,
            brush,
            path: StrokePath::Uv {
                points: vec![[0.5, 0.5, 1.]],
            },
            clone_offset: [0.; 2],
            particles: None,
            sampling: None,
            projector: None,
            protection: Some(protection::StrokeProtection {
                mesh_hash,
                triangles: Some(vec![0]),
                image: None,
                inverted: false,
                excluded_parts: vec![],
                excluded_faces: vec![],
            }),
        }],
    };
    let output = evaluator
        .evaluate_set(&project, 1, [4, 4], &|| false)
        .unwrap();
    // First triangle is v <= u: top-left image rows satisfy x+y >= 3.
    for (index, rgba) in output.maps[&Channel::Roughness]
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
    {
        let expected = if index % 4 + index / 4 >= 3 {
            0.5
        } else {
            0.65
        };
        assert!(
            (rgba[0] - expected).abs() < 2e-6,
            "protected pixel {index}: {}",
            rgba[0]
        );
    }
    let reference = general
        .evaluate_set(&project, 1, [4, 4], &|| false)
        .unwrap();
    for channel in Channel::ALL {
        pipeline_tests::assert_canonical_equal(
            &output.maps[&channel].data,
            &reference.maps[&channel].data,
            "protected levels specialized/general",
        );
    }
    let mut blur = LayerEffect::new(
        4,
        EffectOperation::Blur {
            radius_uv: [0.01; 2],
        },
    );
    blur.channels = [Channel::Roughness].into();
    project.texture_sets[0].layers[0].effects.push(blur);
    let blurred = evaluator
        .evaluate_set(&project, 1, [4, 4], &|| false)
        .unwrap();
    for (index, pixel) in blurred.maps[&Channel::Roughness]
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
    {
        let x = (index % 4) as i32;
        let y = (index / 4) as i32;
        let mut covered = 0;
        for dy in -1..=1 {
            for dx in -1..=1 {
                if (x + dx).clamp(0, 3) + (y + dy).clamp(0, 3) >= 3 {
                    covered += 1;
                }
            }
        }
        let expected = 0.65 - 0.15 * covered as f32 / 9.;
        assert!(
            (pixel[0] - expected).abs() < 2e-6,
            "protected blur {index}: {} vs {expected}",
            pixel[0]
        );
    }
}
