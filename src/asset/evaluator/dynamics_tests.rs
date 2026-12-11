use super::*;

fn project() -> AssetProject {
    AssetProject::new(mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", "dynamics").unwrap(), [64,32]).unwrap()
}
fn stroke() -> Stroke {
    Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [64, 32],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 4.,
            ..Default::default()
        },
        path: StrokePath::Uv {
            points: vec![[0.2, 0.2, 0.5], [0.4, 0.6, 1.]],
        },
        clone_offset: [0.; 2],
    }
}

#[test]
fn follow_direction_uses_texel_metric_and_projected_surface_frame() {
    let project = project();
    let mut decoded = HashMap::new();
    let mut program = Program::new(&project, &|| false, &mut decoded).unwrap();
    let mut s = stroke();
    s.brush.angle = 0.2;
    s.brush.dynamics.follow_direction = true;
    program.stroke(&s, &|| false).unwrap();
    for stamp in &program.stamps {
        assert!((stamp.normal[0] - (std::f32::consts::FRAC_PI_4 + 0.2)).abs() < 1e-6);
    }
    program.stamps.clear();
    s.path = StrokePath::Surface {
        mesh_hash: project.mesh.sha256.clone(),
        radius_world: 0.1,
        points: vec![
            SurfaceSample {
                triangle: 0,
                barycentric: [0.7, 0.2, 0.1],
                pressure: 1.,
            },
            SurfaceSample {
                triangle: 0,
                barycentric: [0.3, 0.6, 0.1],
                pressure: 1.,
            },
        ],
    };
    program.stroke(&s, &|| false).unwrap();
    // +Z normal gives tangent +Y and bitangent -X. +X path points at -pi/2.
    for stamp in &program.stamps {
        assert!((stamp.uv[0] - (-std::f32::consts::FRAC_PI_2 + 0.2)).abs() < 1e-6);
    }
    program.stamps.clear();
    s.path = StrokePath::Uv {
        points: vec![[0.5, 0.5, 1.]],
    };
    program.stroke(&s, &|| false).unwrap();
    assert_eq!(program.stamps[0].normal[0], 0.2);
}

#[test]
fn v1_pixels_match_frozen_legacy_shader_and_v2_matches_full_replay() {
    let mut project = project();
    let mut s = stroke();
    s.evaluator_version = 1;
    s.brush.flow = 0.6;
    s.brush.size_jitter = 0.4;
    s.brush.angle_jitter = 0.3;
    s.brush.seed = 829;
    s.brush.channels = [
        (Channel::BaseColor, [0.8, 0.1, 0.2, 1.]),
        (Channel::Height, [0.001; 4]),
    ]
    .into();
    let mut erase = s.clone();
    erase.mode = PaintMode::Erase;
    erase.path = StrokePath::Uv {
        points: vec![[0.3, 0.4, 0.7]],
    };
    let mut clone = s.clone();
    clone.mode = PaintMode::Clone;
    clone.clone_offset = [-0.1, 0.];
    let mut layer = MaterialLayer::new(
        2,
        "paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![s, erase, clone],
        },
    );
    let mut legacy_surface = stroke();
    legacy_surface.evaluator_version = 1;
    legacy_surface.reference_resolution = [67, 35];
    legacy_surface.brush.hardness = 0.3;
    legacy_surface.brush.flow = 0.6;
    legacy_surface.brush.opacity = 0.75;
    legacy_surface.brush.size_jitter = 0.25;
    legacy_surface.brush.angle_jitter = 0.2;
    legacy_surface.brush.seed = 81;
    legacy_surface
        .brush
        .channels
        .insert(Channel::Height, [0.002, 0.002, 0.002, 1.]);
    legacy_surface.path = StrokePath::Surface {
        mesh_hash: project.mesh.sha256.clone(),
        radius_world: 0.12,
        points: vec![
            SurfaceSample {
                triangle: 0,
                barycentric: [0.4, 0.3, 0.3],
                pressure: 0.4,
            },
            SurfaceSample {
                triangle: 1,
                barycentric: [0.3, 0.4, 0.3],
                pressure: 0.9,
            },
        ],
    };
    if let MaterialOperation::Paint { strokes, .. } = &mut layer.operation {
        strokes.push(legacy_surface);
    }
    layer.mask.strokes.push(stroke());
    layer.mask.strokes[0].evaluator_version = 1;
    project.texture_sets[0].layers.push(layer);
    let gpu = GpuContext::headless().unwrap();
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let current = evaluator
        .evaluate_set(&project, 1, [64, 32], &|| false)
        .unwrap();
    // This fixture is the pre-dynamics shader. Only its storage stride grows;
    // every legacy coverage/pressure expression remains frozen.
    let old_source = include_str!("../../../tests/fixtures/asset_evaluate_v1.wgsl")
        .replace(
            "mask:vec4<u32>,strokes:vec4<u32>",
            "mask:vec4<u32>,strokes:vec4<u32>,reserved_effects:vec4<u32>",
        )
        .replace(
            "point:vec4<f32>,normal:vec4<f32>,uv:vec4<f32>",
            "point:vec4<f32>,normal:vec4<f32>,uv:vec4<f32>,reserved:vec4<f32>,reserved_plane:array<vec4<f32>,3>",
        )
        .replace(
            "clone_data:vec4<f32>,channels:vec4<u32>",
            "clone_data:vec4<f32>,channels:vec4<u32>,reserved_reach:vec4<f32>,reserved_source:vec4<u32>,reserved_protection:array<vec4<u32>,2>",
        );
    let module = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Frozen v1 reference"),
            source: wgpu::ShaderSource::Wgsl(old_source.into()),
        });
    let mut legacy = GpuEvaluator::new(gpu.clone()).unwrap();
    legacy.legacy_bindings = true;
    legacy.pipeline_override = Some(gpu.device.create_compute_pipeline(
        &wgpu::ComputePipelineDescriptor {
            label: Some("Frozen v1 reference"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        },
    ));
    let old = legacy
        .evaluate_set(&project, 1, [64, 32], &|| false)
        .unwrap();
    for channel in Channel::ALL {
        super::pipeline_tests::assert_canonical_equal(
            &current.maps[&channel].data,
            &old.maps[&channel].data,
            &format!("frozen v1 {channel:?}"),
        );
    }
    if let MaterialOperation::Paint { strokes, .. } =
        &mut project.texture_sets[0].layers[0].operation
    {
        for s in strokes {
            s.evaluator_version = 2;
            s.brush.dynamics.flow_pressure.enabled = false;
            s.brush.dynamics.position_jitter = 0.8;
            s.brush.dynamics.flow_jitter = 0.6;
            s.brush.dynamics.follow_direction = true;
        }
    }
    project.texture_sets[0].layers[0].mask.strokes[0].evaluator_version = 2;
    project.texture_sets[0].layers[0].mask.strokes[0]
        .brush
        .dynamics
        .flow_pressure
        .minimum = 0.3;
    let indexed = evaluator
        .evaluate_set(&project, 1, [64, 32], &|| false)
        .unwrap();
    evaluator.reference_replay = true;
    let full = evaluator
        .evaluate_set(&project, 1, [64, 32], &|| false)
        .unwrap();
    for channel in Channel::ALL {
        super::pipeline_tests::assert_canonical_equal(
            &indexed.maps[&channel].data,
            &full.maps[&channel].data,
            &format!("indexed v2 {channel:?}"),
        );
    }
    let resident = Arc::new(
        evaluator
            .evaluate_resident(&project, 1, 2, &|| false)
            .unwrap(),
    );
    let readback = resident::ResidentReadback::new(gpu)
        .request(resident, 1, &Channel::ALL, [0, 0, 64, 32])
        .unwrap()
        .wait(std::time::Duration::from_secs(60))
        .unwrap();
    for channel in Channel::ALL {
        super::pipeline_tests::assert_canonical_equal(
            &indexed.maps[&channel].data,
            &readback.maps[&channel].data,
            &format!("resident v2 {channel:?}"),
        );
    }
}

#[test]
fn directional_alpha_pixels_match_explicit_uv_and_surface_orientations() {
    use sha2::{Digest, Sha256};
    let mut project = project();
    let alpha = image::GrayImage::from_fn(9, 9, |x, y| {
        image::Luma([if (3..6).contains(&y) && x < 7 { 255 } else { 0 }])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    alpha.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    let bytes = bytes.into_inner();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    project.resources.insert(
        hash.clone(),
        Arc::new(Resource {
            name: "directional alpha".into(),
            sha256: hash.clone(),
            provenance: None,
            bytes: Arc::new(bytes),
        }),
    );
    let mut s = stroke();
    s.brush.alpha = Some(hash);
    s.brush.radius = 6.;
    s.brush.channels = [(Channel::Roughness, [1.; 4])].into();
    s.brush.dynamics.follow_direction = true;
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let surface = StrokePath::Surface {
        mesh_hash: project.mesh.sha256.clone(),
        radius_world: 0.12,
        points: vec![
            SurfaceSample {
                triangle: 0,
                barycentric: [0.7, 0.2, 0.1],
                pressure: 1.,
            },
            SurfaceSample {
                triangle: 0,
                barycentric: [0.3, 0.6, 0.1],
                pressure: 1.,
            },
        ],
    };
    for (name, path, angle) in [
        ("follow-uv", s.path.clone(), std::f32::consts::FRAC_PI_4),
        ("follow-surface", surface, -std::f32::consts::FRAC_PI_2),
    ] {
        s.path = path;
        let mut draw = |stroke: Stroke| {
            project.texture_sets[0].layers = vec![MaterialLayer::new(
                2,
                "alpha",
                MaterialOperation::Paint {
                    base: None,
                    strokes: vec![stroke],
                },
            )];
            evaluator
                .evaluate_set(&project, 1, [64, 32], &|| false)
                .unwrap()
                .maps
                .remove(&Channel::Roughness)
                .unwrap()
        };
        let followed = draw(s.clone());
        let mut fixed = s.clone();
        fixed.brush.dynamics.follow_direction = false;
        fixed.brush.angle = angle;
        let expected = draw(fixed.clone());
        assert!(
            followed
                .data
                .iter()
                .zip(&expected.data)
                .all(|(a, b)| (a - b).abs() < 1e-5)
        );
        fixed.brush.angle = 0.;
        assert_ne!(followed.data, draw(fixed).data);
        if let Some(directory) = std::env::var_os("TEXTURE_WORKSHOP_DYNAMICS_EVIDENCE") {
            let path = std::path::PathBuf::from(directory).join(format!("{name}.png"));
            image::RgbaImage::from_raw(
                followed.width as u32,
                followed.height as u32,
                followed.rgba8(),
            )
            .unwrap()
            .save(path)
            .unwrap();
        }
    }
}
