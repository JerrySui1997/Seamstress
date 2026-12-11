use texture_workshop::{
    asset::{evaluator::GpuEvaluator, *},
    gpu::GpuContext,
};

/// Two XY sheets share world XY coordinates and own separate half-width UV islands.
fn sheets() -> AssetProject {
    let mut obj = String::from("vn 0 0 1\n");
    for (island, z) in [0., 0.25].into_iter().enumerate() {
        let left = island as f32 * 0.5;
        for ([x, y], [u, v]) in [
            ([-1., -1.], [left, 0.]),
            ([1., -1.], [left + 0.5, 0.]),
            ([1., 1.], [left + 0.5, 1.]),
            ([-1., 1.], [left, 1.]),
        ] {
            obj.push_str(&format!("v {x} {y} {z}\nvt {u} {v}\n"));
        }
        let i = island * 4 + 1;
        obj.push_str(&format!(
            "f {i}/{i}/1 {j}/{j}/1 {k}/{k}/1\nf {i}/{i}/1 {k}/{k}/1 {l}/{l}/1\n",
            j = i + 1,
            k = i + 2,
            l = i + 3
        ));
    }
    let mesh = mesh::from_obj(obj.as_bytes(), "frame sheets").unwrap();
    let mut project = AssetProject::new(mesh, [128, 64]).unwrap();
    let mut fill = MaterialLayer::new(2, "base", MaterialOperation::Fill);
    fill.channels = [(Channel::Roughness, [0., 0., 0., 1.])].into();
    let mut paint = MaterialLayer::new(
        3,
        "paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![],
        },
    );
    paint.channels = [(Channel::Roughness, [1.; 4])].into();
    project.texture_sets[0].layers = vec![fill, paint];
    project
}
fn stroke(project: &AssetProject, alignment: BrushAlignment) -> Stroke {
    let camera = matches!(alignment, BrushAlignment::CameraPlane).then_some(CapturedBrushView {
        camera: geometry::Camera {
            eye: [0., 0., 3.],
            target: [0., 0., 0.],
            up: [0., 1., 0.],
            vertical_fov_degrees: 60.,
            near: 0.1,
            far: 10.,
        },
        viewport: [300, 200],
    });
    Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [128, 64],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 0.5,
            hardness: 1.,
            opacity: 1.,
            flow: 1.,
            channels: [(Channel::Roughness, [1.; 4])].into(),
            ..Default::default()
        },
        path: StrokePath::SurfaceBrushFrame(SurfaceBrushFramePath {
            mesh_hash: project.mesh.sha256.clone(),
            points: vec![SurfaceSample {
                triangle: 0,
                barycentric: [0.5, 0., 0.5],
                pressure: 1.,
            }],
            reach: SurfaceBrushReach {
                same_component: false,
                normal_min_dot: 0.1,
                depth_radius: 1.,
            },
            alignment,
            sizing: BrushSizing::Object,
            view: camera,
        }),
        clone_offset: [0.; 2],
    }
}
fn paint(project: &mut AssetProject, s: Stroke) {
    project.texture_sets[0].layers[1].operation = MaterialOperation::Paint {
        base: None,
        strokes: vec![s],
    };
}

#[test]
fn captured_camera_plane_has_equal_world_coverage_at_two_depths() {
    let mut project = sheets();
    let s = stroke(&project, BrushAlignment::CameraPlane);
    paint(&mut project, s);
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let rendered = evaluator
        .evaluate_set(&project, 1, [128, 64], &|| false)
        .unwrap();
    let map = &rendered.maps[&Channel::Roughness];
    for y in 0..64 {
        for x in 0..64 {
            let world_x = -1. + (x as f32 + 0.5) / 32.;
            let world_y = 1. - (y as f32 + 0.5) / 32.;
            let expected = if world_x * world_x + world_y * world_y < 0.25 {
                1.
            } else {
                0.
            };
            assert!(
                (map.pixel(x, y)[0] - expected).abs() < 1e-5,
                "oracle {x},{y}"
            );
            assert!(
                (map.pixel(x, y)[0] - map.pixel(x + 64, y)[0]).abs() < 1e-6,
                "depth {x},{y}"
            );
        }
    }
}

#[test]
fn selected_plane_depth_and_source_normal_culling_are_independent() {
    let mut project = sheets();
    let frame = ObjectPlaneFrame {
        tangent: [0., 1., 0.],
        bitangent: [0., 0., 1.],
        normal: [1., 0., 0.],
    };
    let mut s = stroke(&project, BrushAlignment::FixedPlane { frame });
    if let StrokePath::SurfaceBrushFrame(path) = &mut s.path {
        path.reach.depth_radius = 0.25;
    }
    paint(&mut project, s);
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let rendered = evaluator
        .evaluate_set(&project, 1, [128, 64], &|| false)
        .unwrap();
    let map = &rendered.maps[&Channel::Roughness];
    assert!(
        map.pixel(32, 32)[0] > 0.99,
        "source Z normal passes although plane normal is X"
    );
    assert!(
        map.pixel(37, 32)[0] < 0.01,
        "selected X plane depth clips x beyond 0.125m"
    );
    assert!(
        map.pixel(96, 32)[0] > 0.99,
        "second depth is inside fixed-plane circular footprint"
    );
}

#[test]
fn frame_changes_match_full_incremental_resident_and_warm_replay() {
    use sha2::{Digest, Sha256};
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };
    use texture_workshop::asset::{
        evaluator::{
            incremental::PreviewCache,
            resident::{ResidentMaterial, ResidentReadback},
        },
        runtime::AssetWorker,
    };

    fn completed(worker: &AssetWorker, generation: u64, revision: u64) -> Arc<ResidentMaterial> {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            if let Some(result) = worker.poll() {
                assert_eq!((result.generation, result.revision), (generation, revision));
                result.result.unwrap();
                return result.resident.expect("resident worker result");
            }
            assert!(Instant::now() < deadline, "resident frame worker timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    let gpu = GpuContext::headless().unwrap();
    let readback = ResidentReadback::new(gpu.clone());
    // This production worker retains ResidentPreviewCache across submissions.
    let worker = AssetWorker::new_resident(gpu.clone());
    let mut source_cache_evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let mut cpu_cache_evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let mut uncached_evaluator = GpuEvaluator::new(gpu).unwrap();
    uncached_evaluator.set_layer_cache_budget(0);
    let mut cpu_cache = PreviewCache::default();
    let mut project = sheets();
    project.texture_sets[0].resolution = [1024, 64];
    let bytes = include_bytes!("fixtures/brush_preset_v1/alpha16.png").to_vec();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    project.resources.insert(
        hash.clone(),
        Arc::new(Resource {
            name: "frame cache orientation oracle".into(),
            sha256: hash.clone(),
            bytes: Arc::new(bytes),
            provenance: None,
        }),
    );
    let mut current = stroke(&project, BrushAlignment::TangentPlane);
    current.brush.alpha = Some(hash);
    current
        .brush
        .channels
        .insert(Channel::Height, [0.002, 0.002, 0.002, 1.]);
    project.texture_sets[0].layers[1]
        .channels
        .insert(Channel::Height, [0.002, 0.002, 0.002, 1.]);
    let radius = current.brush.radius;
    let mut cases = vec![("initial tangent", current.clone(), false)];
    if let StrokePath::SurfaceBrushFrame(path) = &mut current.path {
        // Same plane basis as tangent mode. Only the authored alignment changes.
        path.alignment = BrushAlignment::FixedPlane {
            frame: ObjectPlaneFrame {
                tangent: [0., 1., 0.],
                bitangent: [-1., 0., 0.],
                normal: [0., 0., 1.],
            },
        };
    }
    cases.push(("alignment to fixed", current.clone(), false));
    if let StrokePath::SurfaceBrushFrame(path) = &mut current.path {
        path.alignment = BrushAlignment::FixedPlane {
            frame: ObjectPlaneFrame {
                tangent: [1., 0., 0.],
                bitangent: [0., 1., 0.],
                normal: [0., 0., 1.],
            },
        };
    }
    cases.push(("fixed axes only", current.clone(), true));
    if let StrokePath::SurfaceBrushFrame(path) = &mut current.path {
        path.alignment = BrushAlignment::CameraPlane;
        path.view = Some(CapturedBrushView {
            camera: geometry::Camera {
                eye: [0., 0., 3.],
                target: [0., 0., 0.],
                up: [0., 1., 0.],
                vertical_fov_degrees: 60.,
                near: 0.1,
                far: 10.,
            },
            viewport: [300, 200],
        });
    }
    cases.push(("alignment to camera", current.clone(), false));
    if let StrokePath::SurfaceBrushFrame(path) = &mut current.path {
        path.view.as_mut().unwrap().camera.eye = [1.2, 0., 3.];
    }
    cases.push(("captured camera eye only", current.clone(), true));
    if let StrokePath::SurfaceBrushFrame(path) = &mut current.path {
        path.view.as_mut().unwrap().viewport = [600, 400];
    }
    cases.push(("captured viewport only", current.clone(), false));
    if let StrokePath::SurfaceBrushFrame(path) = &mut current.path {
        path.sizing = BrushSizing::Viewport;
        path.view.as_mut().unwrap().viewport = [32, 16];
    }
    cases.push((
        "viewport unit and captured dimensions",
        current.clone(),
        true,
    ));
    if let StrokePath::SurfaceBrushFrame(path) = &mut current.path {
        path.sizing = BrushSizing::Texture;
    }
    current.reference_resolution = [8, 8];
    cases.push(("texture unit and saved reference", current.clone(), true));
    current.reference_resolution = [16, 8];
    cases.push(("texture reference anisotropy", current, true));

    let mut previous_resident: Option<Arc<ResidentMaterial>> = None;
    let mut previous_pixels: Option<Vec<f32>> = None;
    for (index, (label, changed, pixels_must_change)) in cases.into_iter().enumerate() {
        assert_eq!(
            changed.brush.radius, radius,
            "{label} holds radius constant"
        );
        paint(&mut project, changed);
        let revision = index as u64 + 1;
        let source = Arc::new(project.clone());
        let cached = cpu_cache
            .evaluate(&mut cpu_cache_evaluator, source.clone(), 2048, &|| false)
            .unwrap();
        let generation = worker.submit(source, revision, 2048);
        let resident = completed(&worker, generation, revision);
        if let Some(previous) = &previous_resident {
            assert!(
                !Arc::ptr_eq(
                    &previous.sets[&1].channels[&Channel::Roughness],
                    &resident.sets[&1].channels[&Channel::Roughness]
                ),
                "{label} invalidates changed stroke identity"
            );
            assert!(
                Arc::ptr_eq(
                    &previous.sets[&1].channels[&Channel::BaseColor],
                    &resident.sets[&1].channels[&Channel::BaseColor]
                ),
                "{label} retains a clean channel"
            );
            assert!(
                resident.stats.reused_channels >= 5,
                "{label} exercises resident incremental reuse"
            );
        }
        let actual = readback
            .request(resident.clone(), 1, &Channel::ALL, [0, 0, 1024, 64])
            .unwrap()
            .wait(Duration::from_secs(60))
            .unwrap();
        let full = uncached_evaluator
            .evaluate_set(&project, 1, [1024, 64], &|| false)
            .unwrap();
        if pixels_must_change {
            let previous = previous_pixels.as_ref().unwrap();
            assert!(
                previous
                    .iter()
                    .zip(&full.maps[&Channel::Roughness].data)
                    .any(|(a, b)| (a - b).abs() > 1e-5),
                "{label} is a visible independent mutation"
            );
        }
        for channel in Channel::ALL {
            assert_eq!(
                cached[&1].maps[&channel].data, full.maps[&channel].data,
                "CPU incremental {label} {channel:?}"
            );
            assert_eq!(
                actual.maps[&channel].data, full.maps[&channel].data,
                "resident incremental {label} {channel:?}"
            );
        }

        // Repeating the resident route actually consumes the cached paint source.
        source_cache_evaluator
            .evaluate_resident(&project, revision, revision, &|| false)
            .unwrap();
        let hits = source_cache_evaluator.layer_cache_stats().hits;
        let misses = source_cache_evaluator.layer_cache_stats().misses;
        let warm = Arc::new(
            source_cache_evaluator
                .evaluate_resident(&project, revision + 100, revision, &|| false)
                .unwrap(),
        );
        assert!(
            source_cache_evaluator.layer_cache_stats().hits > hits,
            "{label} records real warm source-cache hits"
        );
        assert_eq!(
            source_cache_evaluator.layer_cache_stats().misses,
            misses,
            "{label} repeated source has no new misses"
        );
        let warmed = readback
            .request(warm, 1, &Channel::ALL, [0, 0, 1024, 64])
            .unwrap()
            .wait(Duration::from_secs(60))
            .unwrap();
        for channel in Channel::ALL {
            assert_eq!(
                warmed.maps[&channel].data, full.maps[&channel].data,
                "warm source cache {label} {channel:?}"
            );
        }
        previous_pixels = Some(full.maps[&Channel::Roughness].data.clone());
        previous_resident = Some(resident);
    }

    // An unchanged revision still travels through the persistent resident owner.
    let generation = worker.submit(Arc::new(project.clone()), 50, 2048);
    let unchanged = completed(&worker, generation, 50);
    let previous = previous_resident.unwrap();
    assert_eq!(unchanged.stats.reused_channels, 8);
    for channel in Channel::ALL {
        assert!(Arc::ptr_eq(
            &previous.sets[&1].channels[&channel],
            &unchanged.sets[&1].channels[&channel]
        ));
    }
    // Composition changes reuse source tiles while producing different final pixels.
    project.texture_sets[0].layers[1].opacity = 0.5;
    let hits = source_cache_evaluator.layer_cache_stats().hits;
    let misses = source_cache_evaluator.layer_cache_stats().misses;
    let composed = Arc::new(
        source_cache_evaluator
            .evaluate_resident(&project, 200, 51, &|| false)
            .unwrap(),
    );
    assert!(source_cache_evaluator.layer_cache_stats().hits > hits);
    assert_eq!(source_cache_evaluator.layer_cache_stats().misses, misses);
    let composed = readback
        .request(composed, 1, &Channel::ALL, [0, 0, 1024, 64])
        .unwrap()
        .wait(Duration::from_secs(60))
        .unwrap();
    let full = uncached_evaluator
        .evaluate_set(&project, 1, [1024, 64], &|| false)
        .unwrap();
    for channel in Channel::ALL {
        assert_eq!(
            composed.maps[&channel].data, full.maps[&channel].data,
            "composition-only source reuse {channel:?}"
        );
    }
}

#[test]
fn asymmetric_alpha_frame_orientation_is_stable_across_depths() {
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    let mut project = sheets();
    let bytes = include_bytes!("fixtures/brush_preset_v1/alpha16.png").to_vec();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    project.resources.insert(
        hash.clone(),
        Arc::new(Resource {
            name: "asymmetric rake".into(),
            sha256: hash.clone(),
            bytes: Arc::new(bytes),
            provenance: None,
        }),
    );
    let mut camera = stroke(&project, BrushAlignment::CameraPlane);
    camera.brush.alpha = Some(hash);
    paint(&mut project, camera.clone());
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let baseline = evaluator
        .evaluate_set(&project, 1, [128, 64], &|| false)
        .unwrap();
    let mut fixed = camera;
    if let StrokePath::SurfaceBrushFrame(path) = &mut fixed.path {
        path.alignment = BrushAlignment::FixedPlane {
            frame: ObjectPlaneFrame {
                tangent: [1., 0., 0.],
                bitangent: [0., 1., 0.],
                normal: [0., 0., 1.],
            },
        };
        path.view = None;
    }
    paint(&mut project, fixed);
    let aligned = evaluator
        .evaluate_set(&project, 1, [128, 64], &|| false)
        .unwrap();
    let map = &aligned.maps[&Channel::Roughness];
    assert!(map.data.iter().any(|v| *v > 0.1));
    assert_eq!(map.data, baseline.maps[&Channel::Roughness].data);
    for y in 0..64 {
        for x in 0..64 {
            assert!((map.pixel(x, y)[0] - map.pixel(x + 64, y)[0]).abs() < 1e-6);
        }
    }
}

#[test]
fn frame_paint_erase_clone_and_mask_retain_shared_surface_predicates() {
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    for mode in [PaintMode::Paint, PaintMode::Erase, PaintMode::Clone] {
        for mask in [false, true] {
            let mut explicit = sheets();
            let mut framed = stroke(&explicit, BrushAlignment::TangentPlane);
            framed.mode = mode;
            framed.clone_offset = [-0.125, 0.];
            framed.brush.dynamics.size_pressure.enabled = true;
            framed.brush.dynamics.size_pressure.minimum = 0.2;
            framed.brush.dynamics.flow_pressure.enabled = true;
            if let StrokePath::SurfaceBrushFrame(path) = &mut framed.path {
                path.points[0].pressure = 0.5;
            }
            let mut old = framed.clone();
            old.brush.radius = 16.;
            if let StrokePath::SurfaceBrushFrame(path) = &framed.path {
                old.path = StrokePath::SurfaceBrush(SurfaceBrushPath {
                    mesh_hash: path.mesh_hash.clone(),
                    points: path.points.clone(),
                    radius_world: 0.5,
                    reach: path.reach,
                });
            }
            let initial = Stroke {
                protection: None,
                particles: None,
                sampling: None,
                projector: None,
                evaluator_version: 2,
                reference_resolution: [128, 64],
                mode: PaintMode::Paint,
                brush: Brush {
                    radius: 48.,
                    hardness: 1.,
                    opacity: 1.,
                    flow: 1.,
                    channels: [(Channel::Roughness, [1.; 4])].into(),
                    ..Default::default()
                },
                path: StrokePath::Uv {
                    points: vec![[0.2, 0.5, 1.]],
                },
                clone_offset: [0.; 2],
            };
            let mut legacy = explicit.clone();
            for (project, brush) in [(&mut explicit, framed), (&mut legacy, old)] {
                project.texture_sets[0].layers[1].operation = MaterialOperation::Paint {
                    base: None,
                    strokes: vec![initial.clone()],
                };
                if mask {
                    project.texture_sets[0].layers[1].mask.strokes.push(brush);
                } else if let MaterialOperation::Paint { strokes, .. } =
                    &mut project.texture_sets[0].layers[1].operation
                {
                    strokes.push(brush);
                }
            }
            let actual = evaluator
                .evaluate_set(&explicit, 1, [128, 64], &|| false)
                .unwrap();
            let reference = evaluator
                .evaluate_set(&legacy, 1, [128, 64], &|| false)
                .unwrap();
            for channel in Channel::ALL {
                for (a, b) in actual.maps[&channel]
                    .data
                    .iter()
                    .zip(&reference.maps[&channel].data)
                {
                    assert!(
                        (a - b).abs() < 2e-5,
                        "{mode:?} mask={mask} {channel:?}: {a} != {b}"
                    );
                }
            }
        }
    }
}

#[test]
fn pixel_and_texel_units_match_independent_world_boundary_oracles() {
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    for units in [BrushSizing::Viewport, BrushSizing::Texture] {
        let mut project = sheets();
        let mut s = stroke(&project, BrushAlignment::CameraPlane);
        s.brush.radius = 8.;
        if let StrokePath::SurfaceBrushFrame(path) = &mut s.path {
            path.sizing = units;
            path.reach.depth_radius = 8.;
        }
        let radius = if units == BrushSizing::Viewport {
            8. * 2. * 3. * (std::f64::consts::PI / 6.).tan() / 200.
        } else {
            8. / 32.
        };
        paint(&mut project, s);
        let rendered = evaluator
            .evaluate_set(&project, 1, [128, 64], &|| false)
            .unwrap();
        let map = &rendered.maps[&Channel::Roughness];
        for y in 0..64 {
            for x in 0..64 {
                let wx = -1. + (x as f64 + 0.5) / 32.;
                let wy = 1. - (y as f64 + 0.5) / 32.;
                let expected = if wx * wx + wy * wy < radius * radius {
                    1.
                } else {
                    0.
                };
                assert!(
                    (map.pixel(x, y)[0] - expected).abs() < 1e-5,
                    "{units:?} {x},{y}"
                );
                assert!(
                    (map.pixel(x + 64, y)[0] - expected).abs() < 1e-5,
                    "reachable second depth {units:?} {x},{y}"
                );
            }
        }
    }
}

#[test]
fn exported_texture_shear_and_mirror_preserve_asymmetric_alpha_in_world_space() {
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    use texture_workshop::pixels::Pixels;
    let evidence =
        std::env::var_os("TEXTURE_WORKSHOP_BRUSH_METRIC_FIXTURES").map(std::path::PathBuf::from);
    if let Some(root) = &evidence {
        std::fs::create_dir(root).expect("choose a fresh fixture export directory");
    }
    let alpha = Pixels {
        width: 64,
        height: 64,
        channels: 1,
        bits: 16,
        data: (0..64)
            .flat_map(|y| {
                (0..64).map(move |x| {
                    let local_x = (x as f32 + 0.5) / 32. - 1.;
                    let local_y = 1. - (y as f32 + 0.5) / 32.;
                    0.5 + 0.25 * local_x + 0.125 * local_y
                })
            })
            .collect(),
    };
    let bytes = alpha.png().unwrap();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    if let Some(root) = &evidence {
        std::fs::write(root.join("alpha-affine-asymmetric.png"), &bytes).unwrap();
    }
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let mut exported = Vec::new();
    let mut oracle = vec![0.; 256 * 256];
    let mut errors = Vec::new();
    for (name, uvs) in [
        ("shear", "vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n"),
        ("mirrored-u", "vt 1 0\nvt 0 0\nvt 0 1\nvt 1 1\n"),
    ] {
        let obj = format!(
            "v 0 0 0\nv 2 0 0\nv 3 1 0\nv 1 1 0\n{uvs}vn 0 0 1\nf 1/1/1 2/2/1 3/3/1\nf 1/1/1 3/3/1 4/4/1\n"
        );
        let mut project = sheets();
        project.mesh = Arc::new(mesh::from_obj(obj.as_bytes(), name).unwrap());
        project.texture_sets[0].resolution = [256, 256];
        project.resources.insert(
            hash.clone(),
            Arc::new(Resource {
                name: "affine asymmetric alpha".into(),
                sha256: hash.clone(),
                bytes: Arc::new(bytes.clone()),
                provenance: None,
            }),
        );
        let mut s = stroke(
            &project,
            BrushAlignment::FixedPlane {
                frame: ObjectPlaneFrame {
                    tangent: [1., 0., 0.],
                    bitangent: [0., 1., 0.],
                    normal: [0., 0., 1.],
                },
            },
        );
        s.reference_resolution = [100, 100];
        s.brush.radius = 20.;
        s.brush.alpha = Some(hash.clone());
        if let StrokePath::SurfaceBrushFrame(path) = &mut s.path {
            path.sizing = BrushSizing::Texture;
        }
        paint(&mut project, s);
        let result = evaluator
            .evaluate_set(&project, 1, [256, 256], &|| false)
            .unwrap();
        let packed = texture_workshop::asset::export::encode_maps(&result, false).unwrap();
        let decoded = Pixels::decode(&packed.files["roughness.png"]).unwrap();
        let mut maximum_error = 0f64;
        let mut checked = 0;
        for y in 0..256 {
            for x in 0..256 {
                let u = (x as f64 + 0.5) / 256.;
                let world_u = if name == "mirrored-u" { 1. - u } else { u };
                let v = 1. - (y as f64 + 0.5) / 256.;
                let qx = 2. * (world_u - 0.5) + (v - 0.5);
                let qy = v - 0.5;
                // For C=[[5,1],[1,1]]/10000 and radius20, the analytically
                // diagonalized inverse square root is sqrt(10)/4 * [[3,-1],[-1,7]].
                let local_x = 10f64.sqrt() / 4. * (3. * qx - qy);
                let local_y = 10f64.sqrt() / 4. * (-qx + 7. * qy);
                let distance = local_x.hypot(local_y);
                let expected = if distance < 1. {
                    0.5 + 0.25 * local_x + 0.125 * local_y
                } else {
                    0.
                };
                if name == "shear" {
                    oracle[y * 256 + x] = expected as f32;
                }
                // Interior affine interpolation is exact up to PNG quantization.
                // Skip the alpha sampler's outer half-texel clamp and the circle edge.
                if (distance - 1.).abs() > 0.002
                    && (distance > 1. || (local_x.abs() < 0.98 && local_y.abs() < 0.98))
                {
                    let error = (decoded.pixel(x, y)[0] as f64 - expected).abs();
                    maximum_error = maximum_error.max(error);
                    checked += 1;
                    assert!(
                        error <= 1. / 255. + 2e-5,
                        "{name} ({x},{y}) expected {expected}, got {}",
                        decoded.pixel(x, y)[0]
                    );
                }
            }
        }
        assert!(checked > 64000);
        errors.push(serde_json::json!({"variant":name,"checked_pixels":checked,"maximum_export_error":maximum_error}));
        if let Some(root) = &evidence {
            let destination = root.join(name);
            std::fs::create_dir(&destination).unwrap();
            for (file, data) in packed.files {
                std::fs::write(destination.join(file), data).unwrap();
            }
        }
        exported.push(decoded);
    }
    let mut asymmetric_difference = 0f64;
    let mut supported_pixels = 0;
    for y in 0..256 {
        for x in 0..256 {
            let original = exported[0].pixel(x, y)[0];
            let matched = exported[1].pixel(255 - x, y)[0];
            assert!(
                (original - matched).abs() <= 1. / 255. + 1e-6,
                "world-matched mirrored alpha {x},{y}"
            );
            if original > 0.01 {
                asymmetric_difference += (original - exported[1].pixel(x, y)[0]).abs() as f64;
                supported_pixels += 1;
            }
        }
    }
    assert!(supported_pixels > 5000);
    assert!(
        asymmetric_difference / supported_pixels as f64 > 0.05,
        "fixture must distinguish a mirrored alpha"
    );
    if let Some(root) = &evidence {
        let expected = Pixels {
            width: 256,
            height: 256,
            channels: 1,
            bits: 8,
            data: oracle,
        }
        .png()
        .unwrap();
        std::fs::write(root.join("independent-world-oracle.png"), expected).unwrap();
        std::fs::write(root.join("metrics.json"),serde_json::to_vec_pretty(&serde_json::json!({"cases":errors,"supported_pixels":supported_pixels,"unmatched_uv_mean_difference":asymmetric_difference/supported_pixels as f64})).unwrap()).unwrap();
    }
}
mod projector_contracts {
    use texture_workshop::asset::{CapturedBrushView, Channel, geometry::Camera, projector::*};
    fn settings() -> ProjectorSettings {
        ProjectorSettings {
            enabled: true,
            images: std::collections::BTreeMap::from([(Channel::BaseColor, "0".repeat(64))]),
            ..Default::default()
        }
    }
    fn view() -> CapturedBrushView {
        CapturedBrushView {
            camera: Camera {
                eye: [0., 0., 1.],
                target: [0., 0., 0.],
                up: [0., 1., 0.],
                vertical_fov_degrees: 90.,
                near: 0.1,
                far: 10.,
            },
            viewport: [800, 400],
        }
    }
    #[test]
    fn captured_projector_uses_perspective_and_clips_depth_and_backfaces() {
        let captured = settings()
            .capture(&"a".repeat(64), view())
            .unwrap()
            .unwrap();
        let uv = captured
            .project_uv([0.5, 0.25, 0.], [0., 0., 1.])
            .unwrap()
            .unwrap();
        assert!((uv[0] - 0.625).abs() < 1e-6 && (uv[1] - 0.625).abs() < 1e-6);
        assert!(
            captured
                .project_uv([0., 0., 2.], [0., 0., 1.])
                .unwrap()
                .is_none()
        );
        assert!(
            captured
                .project_uv([0., 0., 0.], [0., 0., -1.])
                .unwrap()
                .is_none()
        );
        assert!(
            captured
                .project_uv([5., 0., 0.], [0., 0., 1.])
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn projector_rotation_mirroring_and_clipped_repeat_use_image_uvs() {
        let mut p = settings();
        p.offset = [0.1, -0.2];
        p.scale = [-0.5, 0.25];
        p.rotation_degrees = 90.;
        let uv = p.image_uv([0.5375, 0.425]).unwrap().unwrap();
        assert!((uv[0] - 0.25).abs() < 1e-5 && (uv[1] - 0.75).abs() < 1e-5);
        p = settings();
        p.scale = [0.5, 0.5];
        assert!(p.image_uv([0., 0.]).unwrap().is_none());
        p.repeat = true;
        assert_eq!(p.image_uv([0., 0.]).unwrap(), Some([0.5, 0.5]));
        p.offset = [4096., -4096.];
        p.scale = [1. / 4096.; 2];
        assert_eq!(
            p.image_uv([0.50006104, 0.5]).unwrap(),
            Some([0.75, 0.5]),
            "retain repeat phase before converting to f32"
        );
        p.scale[0] = 0.;
        assert!(p.validate().is_err());
        p = settings();
        p.images.insert(Channel::Normal, "bad-hash".into());
        assert!(p.validate().is_err());
    }
    #[test]
    fn stencil_is_linear_coverage_with_explicit_alpha_and_inversion() {
        let mut s = StencilSettings {
            image: "0".repeat(64),
            ..Default::default()
        };
        assert!((s.coverage([0.25, 0.25, 0.25, 0.5]) - 0.125).abs() < 1e-6);
        assert_eq!(
            s.coverage([1., 1., 1., 0.]),
            0.,
            "transparent RGB has no stencil coverage"
        );
        s.inverted = true;
        assert!((s.coverage([0.25, 0.25, 0.25, 0.5]) - 0.375).abs() < 1e-6);
        s.channel = StencilChannel::Alpha;
        s.opacity = 0.5;
        assert_eq!(s.coverage([0., 0., 0., 0.]), 0.5);
    }
    #[test]
    fn projected_channels_stencil_and_height_roundtrip_and_invalidate_cache() {
        use super::*;
        use sha2::{Digest, Sha256};
        use std::{sync::Arc, time::Duration};
        use texture_workshop::{
            asset::evaluator::{incremental::PreviewCache, resident::ResidentReadback},
            document::Document,
        };
        fn resource(project: &mut AssetProject, value: [u8; 4]) -> String {
            let image = image::RgbaImage::from_pixel(2, 2, image::Rgba(value));
            let mut bytes = std::io::Cursor::new(Vec::new());
            image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
            let bytes = bytes.into_inner();
            let key = format!("{:x}", Sha256::digest(&bytes));
            project.resources.insert(
                key.clone(),
                Arc::new(Resource {
                    name: "projector oracle".into(),
                    sha256: key.clone(),
                    bytes: Arc::new(bytes),
                    provenance: None,
                }),
            );
            key
        }
        let gpu = GpuContext::headless().unwrap();
        let readback = ResidentReadback::new(gpu.clone());
        let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
        let mut reference = GpuEvaluator::new(gpu).unwrap();
        reference.set_layer_cache_budget(0);
        let mut cache = PreviewCache::default();
        let mut project = sheets();
        let key = resource(&mut project, [64, 128, 255, 255]);
        let stencil = resource(&mut project, [128, 128, 128, 255]);
        project.texture_sets[0].layers[0]
            .channels
            .insert(Channel::Height, [0., 0., 0., 1.]);
        project.texture_sets[0].layers[1]
            .channels
            .insert(Channel::Height, [1.; 4]);
        let mut mark = stroke(&project, BrushAlignment::TangentPlane);
        let mut settings = settings();
        settings.images = [(Channel::Roughness, key.clone()), (Channel::Height, key)].into();
        settings.height_scale_metres = 0.02;
        settings.stencil = Some(StencilSettings {
            image: stencil,
            ..Default::default()
        });
        let captured = CapturedBrushView {
            camera: Camera {
                eye: [0., 0., 3.],
                ..view().camera
            },
            viewport: [128, 64],
        };
        let mut previous = None;
        for pass in 0..5 {
            if let Some(stencil) = settings.stencil.as_mut() {
                stencil.inverted = pass == 1;
            }
            settings.offset = if pass == 2 { [0.4, 0.] } else { [0.; 2] };
            settings.scale = if pass == 2 { [0.25, 1.] } else { [1.; 2] };
            if pass == 3 {
                let image = image::RgbaImage::from_fn(512, 2, |x, _| {
                    image::Rgba([if x < 256 { 64 } else { 192 }, 0, 0, 255])
                });
                let mut bytes = std::io::Cursor::new(Vec::new());
                image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
                let bytes = bytes.into_inner();
                let key = format!("{:x}", Sha256::digest(&bytes));
                project.resources.insert(
                    key.clone(),
                    Arc::new(Resource {
                        name: "repeat boundary oracle".into(),
                        sha256: key.clone(),
                        bytes: Arc::new(bytes),
                        provenance: None,
                    }),
                );
                settings.images = [(Channel::Roughness, key)].into();
                settings.stencil = None;
                settings.repeat = true;
                settings.offset = [4096., -4096.];
                settings.scale = [1. / 4096.; 2];
            }
            if pass == 4 {
                let image = image::RgbaImage::from_fn(2, 2, |x, _| {
                    image::Rgba(if x == 0 {
                        [255, 255, 255, 0]
                    } else {
                        [0, 0, 0, 255]
                    })
                });
                let mut bytes = std::io::Cursor::new(Vec::new());
                image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
                let bytes = bytes.into_inner();
                let key = format!("{:x}", Sha256::digest(&bytes));
                project.resources.insert(
                    key.clone(),
                    Arc::new(Resource {
                        name: "transparent RGB stencil oracle".into(),
                        sha256: key.clone(),
                        bytes: Arc::new(bytes),
                        provenance: None,
                    }),
                );
                settings.repeat = false;
                settings.offset = [0.; 2];
                settings.scale = [1.; 2];
                settings.stencil = Some(StencilSettings {
                    image: key,
                    ..Default::default()
                });
            }
            mark.projector = settings
                .capture(&project.mesh.sha256, captured.clone())
                .unwrap();
            paint(&mut project, mark.clone());
            project.validate(4).unwrap();
            let full = reference
                .evaluate_set(&project, 1, [128, 64], &|| false)
                .unwrap();
            let cached = cache
                .evaluate(&mut evaluator, Arc::new(project.clone()), 2048, &|| false)
                .unwrap();
            for channel in Channel::ALL {
                assert_eq!(
                    cached[&1].maps[&channel].data, full.maps[&channel].data,
                    "incremental {pass} {channel:?}"
                );
            }
            let coverage = if pass == 0 { 128. / 255. } else { 127. / 255. };
            if pass < 2 {
                assert!(
                    (full.maps[&Channel::Roughness].pixel(32, 32)[0] - (64. / 255.) * coverage)
                        .abs()
                        < 1e-5,
                    "linear stencil and data"
                );
                assert!(
                    (full.maps[&Channel::Height].pixel(32, 32)[0]
                        - ((64. / 255.) - 0.5) * 0.02 * coverage)
                        .abs()
                        < 1e-6,
                    "physical height"
                );
            } else if pass == 2 {
                assert_eq!(
                    full.maps[&Channel::Roughness].pixel(32, 32)[0],
                    0.,
                    "clipped image cannot paint outside placement"
                );
            } else if pass == 3 {
                assert!(
                    (full.maps[&Channel::Roughness].pixel(32, 32)[0] - 192. / 255.).abs() < 1e-5,
                    "extreme repeating placement retains its fractional phase"
                );
                assert!(
                    (full.maps[&Channel::Roughness].pixel(31, 32)[0] - 64. / 255.).abs() < 1e-5,
                    "neighbouring repeated texels remain distinct"
                );
            } else {
                assert!(
                    full.maps[&Channel::Roughness]
                        .data
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .all(|pixel| pixel[0] == 0.),
                    "filter linear coverage before interpolation; transparent RGB never paints"
                );
            }
            if let Some(old) = previous {
                assert_ne!(
                    old,
                    full.maps[&Channel::Roughness].data,
                    "changed capture changes pixels"
                );
            }
            previous = Some(full.maps[&Channel::Roughness].data.clone());
            // A second resident evaluation exercises the warm raw paint cache.
            evaluator
                .evaluate_resident(&project, pass + 1, pass + 1, &|| false)
                .unwrap();
            let warm = Arc::new(
                evaluator
                    .evaluate_resident(&project, pass + 10, pass + 1, &|| false)
                    .unwrap(),
            );
            let actual = readback
                .request(warm, 1, &Channel::ALL, [0, 0, 128, 64])
                .unwrap()
                .wait(Duration::from_secs(60))
                .unwrap();
            for channel in Channel::ALL {
                assert_eq!(
                    actual.maps[&channel].data, full.maps[&channel].data,
                    "warm {pass} {channel:?}"
                );
            }
        }
        let mut doc = Document::default();
        doc.set_asset(project).unwrap();
        let bytes = archive::encode(&doc).unwrap();
        let reopened = archive::decode(&bytes).unwrap();
        assert_eq!(doc, reopened);
        let mut old = mark;
        old.projector = None;
        let json = serde_json::to_value(&old).unwrap();
        assert!(json.get("projector").is_none());
        assert_eq!(serde_json::from_value::<Stroke>(json).unwrap(), old);
    }
}
