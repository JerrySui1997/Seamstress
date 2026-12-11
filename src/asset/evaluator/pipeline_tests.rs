use super::*;

#[test]
fn channel_mixing_groups_adjustments_and_cache_match_general_interpretation() {
    let mut project = project();
    let mut base = MaterialLayer::new(2, "Base", MaterialOperation::Fill);
    base.channels = [
        (Channel::Roughness, [0.2, 0.2, 0.2, 1.]),
        (Channel::BaseColor, [0.5, 0.5, 0.5, 1.]),
    ]
    .into();
    let mut group = MaterialLayer::new(3, "Group", MaterialOperation::Group);
    group.opacity = 0.5;
    group.channel_mixing.insert(
        Channel::Roughness,
        ChannelMixing {
            opacity: 0.4,
            blend: Some(BlendMode::Maximum),
            ..Default::default()
        },
    );
    let mut child = MaterialLayer::new(4, "Child", MaterialOperation::Fill);
    child.parent = Some(3);
    child.channels = [(Channel::Roughness, [0.8, 0.8, 0.8, 1.])].into();
    let mut adjustment = MaterialLayer::new(
        5,
        "Adjustment",
        MaterialOperation::Adjustment {
            exposure: 1.,
            saturation: 1.,
        },
    );
    adjustment.channel_mixing.insert(
        Channel::BaseColor,
        ChannelMixing {
            opacity: 0.,
            ..Default::default()
        },
    );
    project.texture_sets[0].layers = vec![base, group, child, adjustment];
    let mut specialized = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let mut cache = incremental::PreviewCache::default();
    let first = cache
        .evaluate(&mut specialized, Arc::new(project.clone()), 31, &|| false)
        .unwrap();
    assert!((first[&1].maps[&Channel::Roughness].data[0] - 0.32).abs() < 1e-6);
    assert!((first[&1].maps[&Channel::BaseColor].data[0] - 0.5).abs() < 1e-6);
    let mut general = GpuEvaluator::new(specialized.gpu.clone()).unwrap();
    general.force_general = true;
    let reference = general
        .evaluate_set(&project, 1, [31, 17], &|| false)
        .unwrap();
    for channel in Channel::ALL {
        assert!(
            reference.maps[&channel]
                .data
                .iter()
                .zip(&first[&1].maps[&channel].data)
                .all(|(a, b)| (a - b).abs() < 2e-6),
            "{channel:?}"
        );
    }
    project.texture_sets[0].layers[1]
        .channel_mixing
        .get_mut(&Channel::Roughness)
        .unwrap()
        .opacity = 0.8;
    let changed = cache
        .evaluate(&mut specialized, Arc::new(project), 31, &|| false)
        .unwrap();
    assert!((changed[&1].maps[&Channel::Roughness].data[0] - 0.44).abs() < 1e-6);
    assert_eq!(
        changed[&1].maps[&Channel::BaseColor],
        first[&1].maps[&Channel::BaseColor]
    );
}

fn project() -> AssetProject {
    let mesh = mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", "variants").unwrap();
    AssetProject::new(mesh, [31, 17]).unwrap()
}
fn stroke() -> Stroke {
    Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [31, 17],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 4.,
            channels: [(Channel::BaseColor, [0.7, 0.1, 0.3, 1.])].into(),
            ..Default::default()
        },
        path: StrokePath::Uv {
            points: vec![[0.2, 0.3, 0.5], [0.8, 0.6, 1.]],
        },
        clone_offset: [0.; 2],
    }
}
fn features(project: &AssetProject, height: bool) -> pipelines::Features {
    let mut decoded = HashMap::new();
    let mut program = Program::new(project, &|| false, &mut decoded).unwrap();
    program
        .children(&project.texture_sets[0], None, &|| false)
        .unwrap();
    let surface = program.nodes.iter().any(|node| node.mask[2] != 0)
        || program.stamps.iter().any(|stamp| stamp.uv[3] > 0.5);
    pipelines::Features::for_program(&program, surface, height)
}

#[test]
fn variant_features_include_mask_only_clone_selection_surface_and_relief() {
    let mut project = project();
    let plain = features(&project, false);
    assert!(!plain.paint && !plain.clone && !plain.surface && !plain.height);
    let mut fill = MaterialLayer::new(2, "masked", MaterialOperation::Fill);
    fill.mask.strokes.push(stroke());
    project.texture_sets[0].layers.push(fill);
    let masked = features(&project, false);
    assert!(masked.paint && !masked.clone && !masked.surface);
    project.texture_sets[0].layers[0].mask.strokes[0].mode = PaintMode::Clone;
    assert!(features(&project, false).clone);
    project.texture_sets[0].layers[0].mask.strokes.clear();
    project.selections.push(Selection {
        id: 3,
        name: "part".into(),
        mesh_hash: project.mesh.sha256.clone(),
        triangles: vec![0],
    });
    project.texture_sets[0].layers[0].mask.selection = Some(3);
    let selected = features(&project, false);
    assert!(selected.surface && !selected.paint);
    project.texture_sets[0].layers[0].mask.selection = None;
    let relief = features(&project, true);
    assert!(relief.height && relief.surface && !relief.paint);
    let mut surface = stroke();
    surface.path = StrokePath::Surface {
        mesh_hash: project.mesh.sha256.clone(),
        radius_world: 0.1,
        points: vec![SurfaceSample {
            triangle: 0,
            barycentric: [0.3, 0.3, 0.4],
            pressure: 1.,
        }],
    };
    project.texture_sets[0].layers[0].mask.strokes.push(surface);
    assert!(features(&project, false).surface);
}

#[test]
fn lazy_variants_match_general_and_bound_pipeline_retention() {
    let gpu = GpuContext::headless().unwrap();
    let mut specialized = GpuEvaluator::new(gpu.clone()).unwrap();
    assert_eq!(specialized.pipeline_stats().compilations, 0);
    let mut general = GpuEvaluator::new(gpu).unwrap();
    general.force_general = true;
    let mut project = project();
    for step in 0..7 {
        match step {
            1 => {
                project.texture_sets[0].layers.push(MaterialLayer::new(
                    2,
                    "paint",
                    MaterialOperation::Paint {
                        base: None,
                        strokes: vec![stroke()],
                    },
                ));
            }
            2 => {
                project.texture_sets[0].layers[0]
                    .mask
                    .strokes
                    .push(stroke());
            }
            3 => {
                if let MaterialOperation::Paint { strokes, .. } =
                    &mut project.texture_sets[0].layers[0].operation
                {
                    strokes[0].mode = PaintMode::Clone;
                }
            }
            4 => {
                project.texture_sets[0].layers.push(MaterialLayer::new(
                    3,
                    "height",
                    MaterialOperation::Fill,
                ));
                project.texture_sets[0].layers[1].channels = [(Channel::Height, [0.002; 4])].into();
            }
            5 => {
                project.texture_sets[0].layers.remove(0);
            }
            6 => {
                project.texture_sets[0].layers.clear();
            }
            _ => (),
        }
        let expected = general
            .evaluate_set(&project, 1, [31, 17], &|| false)
            .unwrap();
        let actual = specialized
            .evaluate_set(&project, 1, [31, 17], &|| false)
            .unwrap();
        for channel in Channel::ALL {
            assert_canonical_equal(
                &actual.maps[&channel].data,
                &expected.maps[&channel].data,
                &format!("step {step} channel {channel:?}"),
            );
        }
        assert!(specialized.pipeline_stats().retained <= 4);
        if step == 0 {
            assert_eq!(specialized.pipeline_stats().compilations, 1);
        }
        if step == 2 {
            assert_eq!(specialized.pipeline_stats().compilations, 2);
        }
    }
    let before = specialized.pipeline_stats().compilations;
    assert!(
        specialized
            .evaluate_set(&project, 1, [31, 17], &|| true)
            .is_err()
    );
    assert_eq!(specialized.pipeline_stats().compilations, before);
    let mask_only = pipelines::Features {
        object_projection: false,
        mesh_generators: false,
        mixing: false,
        effects: false,
        spatial: false,
        protection: false,
        procedural: false,
        sampling: false,
        projector: false,
        paint: false,
        paint_base: false,
        clone: false,
        surface: true,
        height: false,
    };
    specialized.pipelines.reject_entry_once = true;
    assert!(
        specialized
            .pipelines
            .get(&specialized.gpu, mask_only, &|| false)
            .is_err()
    );
    assert_eq!(specialized.pipeline_stats().compilations, before);
    let checks = std::cell::Cell::new(0u32);
    assert!(
        specialized
            .pipelines
            .get(&specialized.gpu, mask_only, &|| {
                checks.set(checks.get() + 1);
                checks.get() >= 4
            })
            .is_err()
    );
    assert_eq!(specialized.pipeline_stats().compilations, before + 1);
    assert!(specialized.pipeline_stats().retained <= 4);
    specialized
        .pipelines
        .get(&specialized.gpu, mask_only, &|| false)
        .unwrap();
    assert_eq!(specialized.pipeline_stats().compilations, before + 1);
    assert!(specialized.pipeline_stats().evictions > 0);
}

#[test]
fn optimized_canonical_maps_match_general_for_masks_surface_height_and_resident() {
    use sha2::{Digest, Sha256};
    let gpu = GpuContext::headless().unwrap();
    let reader = resident::ResidentReadback::new(gpu.clone());
    let mut specialized = GpuEvaluator::new(gpu.clone()).unwrap();
    let mut general = GpuEvaluator::new(gpu).unwrap();
    general.force_general = true;
    let mut base = project();
    let image = image::ImageBuffer::from_fn(4, 4, |x, y| {
        image::Rgba([x as u8 * 60, y as u8 * 60, 128, 64 + x as u8 * 40])
    });
    let mut encoded = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut encoded, image::ImageFormat::Png)
        .unwrap();
    let bytes = encoded.into_inner();
    base.resources.insert(
        "alpha".into(),
        Arc::new(Resource {
            name: "alpha".into(),
            sha256: format!("{:x}", Sha256::digest(&bytes)),
            provenance: None,
            bytes: Arc::new(bytes),
        }),
    );
    let mut pigment = stroke();
    pigment.brush.alpha = Some("alpha".into());
    pigment.brush.size_jitter = 0.3;
    pigment.brush.angle_jitter = 0.2;
    pigment.brush.seed = 47;
    let mut erased = pigment.clone();
    erased.mode = PaintMode::Erase;
    erased.brush.radius = 2.;
    let mut cloned = pigment.clone();
    cloned.mode = PaintMode::Clone;
    cloned.clone_offset = [0.1, -0.1];
    let mut fixtures = Vec::new();
    for version in [1, 2] {
        let mut p = base.clone();
        let mut strokes = vec![pigment.clone(), erased.clone()];
        for stroke in &mut strokes {
            stroke.evaluator_version = version;
        }
        p.texture_sets[0].layers.push(MaterialLayer::new(
            2,
            "alpha paint",
            MaterialOperation::Paint {
                strokes,
                base: None,
            },
        ));
        fixtures.push(p);
    }
    let mut painted_normal = base.clone();
    let mut normal_stroke = pigment.clone();
    normal_stroke.brush.channels = [(Channel::Normal, [0.65, 0.35, 0.95, 1.])].into();
    painted_normal.texture_sets[0]
        .layers
        .push(MaterialLayer::new(
            2,
            "painted normal",
            MaterialOperation::Paint {
                base: None,
                strokes: vec![normal_stroke],
            },
        ));
    fixtures.push(painted_normal);
    let mut mask_only = base.clone();
    let mut fill = MaterialLayer::new(2, "mask only", MaterialOperation::Fill);
    fill.channels = [(Channel::BaseColor, [0.8, 0.2, 0.1, 1.])].into();
    fill.mask.strokes = vec![pigment.clone(), erased.clone()];
    mask_only.texture_sets[0].layers.push(fill);
    fixtures.push(mask_only.clone());
    mask_only.texture_sets[0].layers[0]
        .mask
        .strokes
        .push(cloned.clone());
    fixtures.push(mask_only);
    let mut clone_uv = base.clone();
    clone_uv.texture_sets[0].layers.push(MaterialLayer::new(
        2,
        "clone UV",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![pigment.clone(), erased.clone(), cloned.clone()],
        },
    ));
    fixtures.push(clone_uv.clone());
    let mut selected = base.clone();
    selected.selections.push(Selection {
        id: 3,
        name: "selected".into(),
        mesh_hash: selected.mesh.sha256.clone(),
        triangles: vec![0],
    });
    let mut fill = MaterialLayer::new(2, "selection", MaterialOperation::Fill);
    fill.mask.selection = Some(3);
    selected.texture_sets[0].layers.push(fill);
    fixtures.push(selected);
    let mut height = base.clone();
    let mut projection = MaterialLayer::new(
        2,
        "physical height",
        MaterialOperation::Projection {
            mapping: Default::default(),
            images: [(Channel::Height, "alpha".into())].into(),
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
            repeat: false,
        },
    );
    projection.channels = [(Channel::Height, [1.; 4])].into();
    height.texture_sets[0].layers.push(projection.clone());
    fixtures.push(height);
    let mut surface = pigment.clone();
    surface.path = StrokePath::Surface {
        mesh_hash: base.mesh.sha256.clone(),
        radius_world: 0.2,
        points: vec![SurfaceSample {
            triangle: 0,
            barycentric: [0.3, 0.4, 0.3],
            pressure: 0.7,
        }],
    };
    let mut surface_paint = base.clone();
    surface_paint.texture_sets[0]
        .layers
        .push(MaterialLayer::new(
            2,
            "clone-free surface paint",
            MaterialOperation::Paint {
                base: None,
                strokes: vec![surface.clone()],
            },
        ));
    fixtures.push(surface_paint);
    let mut height_paint = base.clone();
    let mut height_stroke = stroke();
    height_stroke.brush.channels = [(Channel::Height, [0.001; 4])].into();
    height_stroke.brush.alpha = Some("alpha".into());
    height_paint.texture_sets[0].layers.push(MaterialLayer::new(
        2,
        "clone-free height paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![height_stroke],
        },
    ));
    fixtures.push(height_paint);
    clone_uv.texture_sets[0].layers[0]
        .mask
        .strokes
        .push(surface);
    projection.id = 3;
    clone_uv.texture_sets[0].layers.push(projection);
    fixtures.push(clone_uv.clone());
    let mut group = MaterialLayer::new(4, "disabled advanced parent", MaterialOperation::Group);
    group.enabled = false;
    for layer in &mut clone_uv.texture_sets[0].layers {
        layer.parent = Some(4);
    }
    clone_uv.texture_sets[0].layers.push(group);
    fixtures.push(clone_uv);
    let mut procedural = base.clone();
    let mut alpha_stroke = pigment.clone();
    alpha_stroke.evaluator_version = 2;
    alpha_stroke.brush.procedural_alpha = Some(crate::asset::procedural_alpha::AlphaGraph::grain(
        0xffff_fffd,
    ));
    let mut layer = MaterialLayer::new(
        2,
        "procedural bitmap/mask",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![alpha_stroke.clone(), erased.clone()],
        },
    );
    layer.mask.strokes.push(alpha_stroke.clone());
    procedural.texture_sets[0].layers.push(layer);
    fixtures.push(procedural);
    let mut particle = base.clone();
    alpha_stroke.path = StrokePath::Surface {
        mesh_hash: particle.mesh.sha256.clone(),
        radius_world: 0.05,
        points: vec![SurfaceSample {
            triangle: 0,
            barycentric: [0.5, 0.2, 0.3],
            pressure: 0.8,
        }],
    };
    let settings = crate::asset::particles::ParticleSettings {
        count: 1,
        steps: 4,
        duration: 0.3,
        spread_world: 0.,
        radius_world: 0.08,
        ..Default::default()
    };
    let capture =
        crate::asset::particles::simulate(&particle, 1, &alpha_stroke, &settings, &|| false)
            .unwrap();
    alpha_stroke.particles = Some(crate::asset::particles::ParticleStroke {
        settings,
        capture: Some(capture),
    });
    particle.texture_sets[0].layers.push(MaterialLayer::new(
        2,
        "particle general/resident",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![alpha_stroke],
        },
    ));
    fixtures.push(particle);
    // Reuse the same raw alpha-paint source across simple/general/simple keys.
    let transition_start = fixtures.len();
    let unchanged = fixtures[1].clone();
    let mut with_clone = unchanged.clone();
    let mut invisible_clone = MaterialLayer::new(
        9,
        "zero-opacity clone",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![cloned],
        },
    );
    invisible_clone.opacity = 0.;
    with_clone.texture_sets[0].layers.push(invisible_clone);
    fixtures.extend([unchanged.clone(), with_clone, unchanged]);
    for (index, fixture) in fixtures.iter().enumerate() {
        let expected = general
            .evaluate_set(fixture, 1, [31, 17], &|| false)
            .unwrap();
        let direct = specialized
            .evaluate_set(fixture, 1, [31, 17], &|| false)
            .unwrap();
        let cache_hits = specialized.layer_cache_stats().hits;
        let snapshot = Arc::new(
            specialized
                .evaluate_resident(fixture, index as u64, index as u64, &|| false)
                .unwrap(),
        );
        if index >= transition_start {
            assert!(
                specialized.layer_cache_stats().hits > cache_hits,
                "transition {index} must reuse the unchanged paint source"
            );
        }
        let observed = reader
            .request(snapshot, 1, &Channel::ALL, [0, 0, 31, 17])
            .unwrap()
            .wait(std::time::Duration::from_secs(30))
            .unwrap();
        for channel in Channel::ALL {
            assert_canonical_equal(
                &direct.maps[&channel].data,
                &expected.maps[&channel].data,
                &format!("direct fixture {index} {channel:?}"),
            );
            assert_canonical_equal(
                &observed.maps[&channel].data,
                &expected.maps[&channel].data,
                &format!("resident fixture {index} {channel:?}"),
            );
        }
        assert!(specialized.pipeline_stats().retained <= 4);
    }
    assert_eq!(general.pipeline_stats().compilations, 2); // ordinary and procedural graphs
}

pub(super) fn assert_canonical_equal(actual: &[f32], expected: &[f32], context: &str) {
    assert_eq!(actual.len(), expected.len(), "{context}");
    let mismatches: Vec<_> = actual
        .iter()
        .zip(expected)
        .enumerate()
        .filter(|(_, (a, b))| a.to_bits() != b.to_bits())
        .collect();
    if let Some((index, (actual, expected))) = mismatches.first() {
        let maximum = mismatches
            .iter()
            .map(|(_, (a, b))| (*a - *b).abs())
            .fold(0.0f32, f32::max);
        panic!(
            "{context}: {} differing components, first component {index}, actual {actual:?}, expected {expected:?}, maximum absolute error {maximum}",
            mismatches.len()
        );
    }
}

#[test]
fn procedural_graph_general_clone_and_mask_share_invocation_scratch_without_leaks() {
    use crate::asset::procedural_alpha::{AlphaGraph, AlphaNode};
    let gpu = GpuContext::headless().unwrap();
    let mut general = GpuEvaluator::new(gpu.clone()).unwrap();
    general.force_general = true;
    let mut specialized = GpuEvaluator::new(gpu).unwrap();
    let mut p = project();
    let mut first = stroke();
    first.brush.procedural_alpha = Some(AlphaGraph::grain(17));
    let mut second = stroke();
    second.path = StrokePath::Uv {
        points: vec![[0.7, 0.5, 1.]],
    };
    second.brush.procedural_alpha = Some(AlphaGraph {
        version: 1,
        nodes: vec![AlphaNode::Constant { value: 0.25 }],
        output: 0,
    });
    let mut cloned = second.clone();
    cloned.mode = PaintMode::Clone;
    cloned.clone_offset = [-0.25, 0.];
    let mut layer = MaterialLayer::new(
        2,
        "graph scratch",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![first, second.clone(), cloned],
        },
    );
    layer.mask.strokes = vec![second];
    p.texture_sets[0].layers.push(layer);
    let flags = features(&p, false);
    assert!(flags.procedural && flags.clone && flags.paint);
    let expected = general.evaluate_set(&p, 1, [31, 17], &|| false).unwrap();
    let actual = specialized
        .evaluate_set(&p, 1, [31, 17], &|| false)
        .unwrap();
    for channel in Channel::ALL {
        assert_canonical_equal(
            &expected.maps[&channel].data,
            &actual.maps[&channel].data,
            "shared procedural scratch",
        );
    }
}
