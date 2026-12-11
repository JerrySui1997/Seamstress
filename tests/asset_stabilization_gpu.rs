//! B14 rendering fixtures. GPU execution is scheduled serially by the root owner.
//! Expected rasters below are analytic, not replay of the changed stamp producer.
use glam::{DMat2, DVec2, DVec3};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use texture_workshop::{
    asset::{
        evaluator::{
            GpuEvaluator,
            incremental::PreviewCache,
            resident::{ResidentMaterial, ResidentReadback},
        },
        runtime::AssetWorker,
        stabilization::*,
        *,
    },
    gpu::GpuContext,
    pixels::Pixels,
};

const SIZE: [u32; 2] = [128, 128];

// A sheared, tilted plane: P(u,v)=(2u+v-1.5, 2v-1, u+.5v-.75).
// Its UV derivatives, normal and world location are independently known.
fn project() -> AssetProject {
    let obj = b"v -1.5 -1 -0.75\nv 0.5 -1 0.25\nv 1.5 1 0.75\nv -0.5 1 -0.25\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn -0.4472136 0 0.8944272\nf 1/1/1 2/2/1 3/3/1\nf 1/1/1 3/3/1 4/4/1\n";
    let mut p = AssetProject::new(mesh::from_obj(obj, "B14 tilted shear").unwrap(), SIZE).unwrap();
    let mut base = MaterialLayer::new(2, "zero roughness", MaterialOperation::Fill);
    base.channels = [(Channel::Roughness, [0., 0., 0., 1.])].into();
    let mut paint = MaterialLayer::new(
        3,
        "resolved dabs",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![],
        },
    );
    paint.channels = [(Channel::Roughness, [1.; 4])].into();
    p.texture_sets[0].layers = vec![base, paint];
    p
}
fn view() -> CapturedBrushView {
    CapturedBrushView {
        camera: geometry::Camera {
            eye: [0., 0., 4.],
            target: [0.; 3],
            up: [0., 1., 0.],
            vertical_fov_degrees: 60.,
            near: 0.1,
            far: 20.,
        },
        viewport: [400, 300],
    }
}
fn brush(radius: f32) -> Brush {
    Brush {
        radius,
        hardness: 1.,
        flow: 1.,
        opacity: 1.,
        channels: [(Channel::Roughness, [1.; 4])].into(),
        ..Default::default()
    }
}
fn uv(points: &[[f32; 3]]) -> Stroke {
    Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: SIZE,
        mode: PaintMode::Paint,
        brush: brush(9.),
        clone_offset: [0.; 2],
        path: StrokePath::UvStabilized(UvStabilizedPath {
            settings: LazyMouseSettings::default(),
            input: vec![InputPoint {
                position: [0.5; 2],
                pressure: 1.,
            }],
            dabs: points
                .iter()
                .map(|&point| UvDab {
                    point,
                    direction: [1., 0.],
                    source: SourceLocation::Initial { index: 0 },
                })
                .collect(),
        }),
    }
}
fn reach() -> SurfaceBrushReach {
    SurfaceBrushReach {
        same_component: false,
        normal_min_dot: 0.1,
        depth_radius: 8.,
    }
}
fn fixed() -> BrushAlignment {
    // Deliberately distinct from both the tilted mesh and the captured camera.
    let n = DVec3::new(0.3, 0.2, 1.).normalize();
    let t = (DVec3::X - n * n.x).normalize();
    BrushAlignment::FixedPlane {
        frame: ObjectPlaneFrame {
            tangent: t.as_vec3().to_array(),
            bitangent: n.cross(t).as_vec3().to_array(),
            normal: n.as_vec3().to_array(),
        },
    }
}
fn surface(p: &AssetProject, footprint: StabilizedFootprint, anchors: &[[f32; 2]]) -> Stroke {
    let radius = match &footprint {
        StabilizedFootprint::Legacy { radius_world, .. } => *radius_world,
        StabilizedFootprint::Explicit {
            sizing: BrushSizing::Object,
            ..
        } => 0.28,
        _ => 12.,
    };
    let dabs = anchors
        .iter()
        .enumerate()
        .map(|(i, &[u, v])| {
            // The two UV triangles meet along u=v; use the independently known barycentrics.
            let (triangle, barycentric) = if u >= v {
                (0, [1. - u, u - v, v])
            } else {
                (1, [1. - v, u, v - u])
            };
            SurfaceDab {
                point: SurfaceSample {
                    triangle,
                    barycentric,
                    pressure: 1.,
                },
                pixel: [200., 150.],
                direction: [1., 0., 0.5],
                source: SourceLocation::Initial { index: 0 },
                component_restart: i == 0,
            }
        })
        .collect();
    let mut s = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [100, 80],
        mode: PaintMode::Paint,
        brush: brush(radius),
        clone_offset: [0.; 2],
        path: StrokePath::SurfaceStabilized(SurfaceStabilizedPath {
            settings: LazyMouseSettings::default(),
            mesh_hash: p.mesh.sha256.clone(),
            view: view(),
            footprint,
            spacing_pixels: 1.,
            input: vec![InputPoint {
                position: [200., 150.],
                pressure: 1.,
            }],
            dabs,
        }),
    };
    refresh_spacing(p, &mut s);
    s
}
fn refresh_spacing(p: &AssetProject, s: &mut Stroke) {
    // Required serialized validation metadata only. Never used by the raster oracle.
    let spacing = brush_geometry::stabilized_spacing_pixels(p, s).unwrap();
    if let StrokePath::SurfaceStabilized(path) = &mut s.path {
        path.spacing_pixels = spacing;
    }
}
fn install(p: &mut AssetProject, strokes: Vec<Stroke>) {
    p.texture_sets[0].layers[1].operation = MaterialOperation::Paint {
        strokes,
        base: None,
    };
}
fn evidence(label: &str, pixels: &Pixels) {
    if let Some(root) = std::env::var_os("TEXTURE_WORKSHOP_STABILIZATION_GPU_FIXTURES") {
        let path = PathBuf::from(root).join(label);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = pixels.png().unwrap();
        std::fs::write(path.with_extension("png"), &bytes).unwrap();
        std::fs::write(
            path.with_extension("sha256"),
            format!("{:x}\n", Sha256::digest(&bytes)),
        )
        .unwrap();
    }
}
fn equal(label: &str, actual: &Pixels, expected: &Pixels, tolerance: f32) {
    assert_eq!(
        (actual.width, actual.height, actual.channels),
        (expected.width, expected.height, expected.channels),
        "{label} dimensions"
    );
    let mut count = 0;
    let mut maximum = 0f32;
    let mut first = None;
    for (i, (&a, &b)) in actual.data.iter().zip(&expected.data).enumerate() {
        let error = (a - b).abs();
        if !error.is_finite() || error > tolerance {
            count += 1;
            first.get_or_insert((i, a, b));
        }
        maximum = maximum.max(error);
    }
    evidence(&format!("{label}-actual"), actual);
    evidence(&format!("{label}-expected"), expected);
    assert!(
        count == 0,
        "{label}: mismatched={count}, max_error={maximum}, first_scalar={first:?}"
    );
}
fn scalar_oracle(f: impl Fn(u32, u32) -> f32) -> Pixels {
    Pixels {
        width: SIZE[0] as usize,
        height: SIZE[1] as usize,
        channels: 1,
        bits: 16,
        data: (0..SIZE[1])
            .flat_map(|y| (0..SIZE[0]).map(move |x| (x, y)))
            .map(|(x, y)| f(x, y))
            .collect(),
    }
}
fn rough_scalar(p: &Pixels) -> Pixels {
    Pixels {
        width: p.width,
        height: p.height,
        channels: 1,
        bits: 16,
        data: p
            .data
            .chunks_exact(p.channels as usize)
            .map(|v| v[0])
            .collect(),
    }
}

#[test]
fn saved_uv_and_surface_dabs_rasterize_once_with_duplicate_coverage_and_clear_midpoint() {
    let mut e = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    for surface_tag in [false, true] {
        let mut p = project();
        let anchors = [[0.23, 0.5], [0.23, 0.5], [0.77, 0.5]];
        let mut s = if surface_tag {
            surface(
                &p,
                StabilizedFootprint::Explicit {
                    alignment: BrushAlignment::CameraPlane,
                    sizing: BrushSizing::Object,
                    reach: reach(),
                },
                &anchors,
            )
        } else {
            uv(&anchors.map(|a| [a[0], a[1], 1.]))
        };
        s.brush.flow = 0.5;
        let radius = s.brush.radius as f64;
        install(&mut p, vec![s]);
        let result = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
        let expected = scalar_oracle(|x, y| {
            let u = (x as f64 + 0.5) / 128.;
            let v = 1. - (y as f64 + 0.5) / 128.;
            let mut coverage = 0.;
            for a in anchors {
                let du = u - a[0] as f64;
                let dv = v - a[1] as f64;
                let inside = if surface_tag {
                    (2. * du + dv).hypot(2. * dv) < radius
                } else {
                    (du * 128.).hypot(dv * 128.) < radius
                };
                if inside {
                    coverage += (1. - coverage) * 0.5;
                }
            }
            coverage as f32
        });
        let label = if surface_tag {
            "surface-direct"
        } else {
            "uv-direct"
        };
        equal(
            label,
            &rough_scalar(&result.maps[&Channel::Roughness]),
            &expected,
            2e-5,
        );
        assert!(
            result.maps[&Channel::Roughness].pixel(64, 64)[0] < 1e-6,
            "{label}: distant midpoint clear"
        );
        assert!(
            (result.maps[&Channel::Roughness].pixel(29, 64)[0] - 0.75).abs() < 2e-5,
            "{label}: repeated anchors remain distinct"
        );
    }
}

fn affine_alpha(p: &mut AssetProject) -> String {
    let alpha = Pixels {
        width: 64,
        height: 64,
        channels: 1,
        bits: 16,
        data: (0..64)
            .flat_map(|y| {
                (0..64).map(move |x| {
                    0.5 + 0.25 * ((x as f32 + 0.5) / 32. - 1.)
                        + 0.125 * (1. - (y as f32 + 0.5) / 32.)
                })
            })
            .collect(),
    };
    let bytes = alpha.png().unwrap();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    p.resources.insert(
        hash.clone(),
        Arc::new(Resource {
            name: "B14 asymmetric affine alpha".into(),
            sha256: hash.clone(),
            bytes: Arc::new(bytes),
            provenance: None,
        }),
    );
    hash
}
fn world(u: f64, v: f64) -> DVec3 {
    DVec3::new(2. * u + v - 1.5, 2. * v - 1., u + 0.5 * v - 0.75)
}
// Independent closed-form ellipse support and affine-alpha oracle. No FrameStamp fields.
fn plane_oracle(s: &Stroke, x: u32, y: u32) -> f32 {
    let StrokePath::SurfaceStabilized(path) = &s.path else {
        unreachable!()
    };
    let (alignment, sizing) = match &path.footprint {
        StabilizedFootprint::Legacy { .. } => (BrushAlignment::TangentPlane, BrushSizing::Object),
        StabilizedFootprint::Explicit {
            alignment, sizing, ..
        } => (alignment.clone(), *sizing),
    };
    let source_n = DVec3::new(-0.5, 0., 1.).normalize();
    let (t, n) = match alignment {
        BrushAlignment::TangentPlane => (source_n.cross(DVec3::X).normalize(), source_n),
        BrushAlignment::CameraPlane => (DVec3::X, DVec3::Z),
        BrushAlignment::FixedPlane { frame } => (
            DVec3::from(frame.tangent.map(f64::from)),
            DVec3::from(frame.normal.map(f64::from)),
        ),
    };
    let b = n.cross(t);
    let radius = s.brush.radius as f64;
    let c = match sizing {
        BrushSizing::Object => DMat2::IDENTITY * (radius * radius),
        BrushSizing::Viewport => {
            // Anchor at world origin; captured source camera depth is four, never target pixel depth.
            let r = radius * 8. * (std::f64::consts::PI / 6.).tan() / 300.;
            DMat2::IDENTITY * (r * r)
        }
        BrushSizing::Texture => {
            let du = DVec3::new(2., 0., 1.) / s.reference_resolution[0] as f64;
            let dv = DVec3::new(1., 2., 0.5) / s.reference_resolution[1] as f64;
            let j = DMat2::from_cols(
                DVec2::new(t.dot(du), b.dot(du)),
                DVec2::new(t.dot(dv), b.dot(dv)),
            );
            j * j.transpose() * (radius * radius)
        }
    };
    // C^-1/2 = sqrt(trace(C)+2sqrt(det(C))) * (C+sqrt(det(C))I)^-1.
    let det = c.determinant().sqrt();
    let inverse_root =
        (c + DMat2::IDENTITY * det).inverse() * (c.x_axis.x + c.y_axis.y + 2. * det).sqrt();
    let delta = world((x as f64 + 0.5) / 128., 1. - (y as f64 + 0.5) / 128.);
    let q = inverse_root * DVec2::new(t.dot(delta), b.dot(delta));
    if q.length() < 1. {
        (0.5 + 0.25 * q.x + 0.125 * q.y) as f32
    } else {
        0.
    }
}

#[test]
fn legacy_and_nine_plane_unit_cells_match_tilted_sheared_asymmetric_raster() {
    let mut e = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let mut cases = vec![(
        "legacy".to_string(),
        StabilizedFootprint::Legacy {
            radius_world: 0.28,
            reach: reach(),
        },
    )];
    for (name, alignment) in [
        ("tangent", BrushAlignment::TangentPlane),
        ("fixed", fixed()),
        ("camera", BrushAlignment::CameraPlane),
    ] {
        for sizing in [
            BrushSizing::Object,
            BrushSizing::Viewport,
            BrushSizing::Texture,
        ] {
            cases.push((
                format!("{name}-{sizing:?}"),
                StabilizedFootprint::Explicit {
                    alignment: alignment.clone(),
                    sizing,
                    reach: reach(),
                },
            ));
        }
    }
    for (label, footprint) in cases {
        let mut p = project();
        let alpha = affine_alpha(&mut p);
        let mut s = surface(&p, footprint, &[[0.5, 0.5]]);
        s.brush.alpha = Some(alpha);
        let expected = scalar_oracle(|x, y| plane_oracle(&s, x, y));
        install(&mut p, vec![s]);
        let result = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
        let actual = rough_scalar(&result.maps[&Channel::Roughness]);
        // Tolerance includes the sampler's half-texel clamp at the alpha edge.
        equal(&format!("cells/{label}"), &actual, &expected, 0.012);
    }
}

// Frozen SplitMix64 contract: this test-local implementation is deliberately
// independent of the changed planner and remains applicable to both saved tags.
fn frozen_draws(seed: u64, count: usize) -> Vec<f32> {
    let mut state = seed;
    (0..count)
        .map(|_| {
            state = state.wrapping_add(0x9e3779b97f4a7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
            ((z ^ (z >> 31)) >> 40) as f32 / 16777216.
        })
        .collect()
}

#[test]
fn five_draws_per_dab_include_zero_coverage_and_scatter_once_without_repicking() {
    let mut p = project();
    let alpha = affine_alpha(&mut p);
    let mut s = surface(
        &p,
        StabilizedFootprint::Explicit {
            alignment: BrushAlignment::CameraPlane,
            sizing: BrushSizing::Object,
            reach: reach(),
        },
        &[[0.25, 0.5], [0.5, 0.5], [0.75, 0.5]],
    );
    s.brush.seed = 917;
    s.brush.alpha = Some(alpha);
    s.brush.size_jitter = 0.3;
    s.brush.angle_jitter = 0.4;
    s.brush.dynamics.follow_direction = true;
    s.brush.dynamics.flow_jitter = 0.6;
    s.brush.dynamics.position_jitter = 0.45;
    if let StrokePath::SurfaceStabilized(path) = &mut s.path {
        for (i, dab) in path.dabs.iter_mut().enumerate() {
            dab.point.pressure = [1., 0., 0.6][i];
            dab.direction = [0., 1., 0.];
        }
    }
    let draws = frozen_draws(917, 15);
    let plan = brush_geometry::plan_stabilized_stroke(&p, &s, &|| false).unwrap();
    assert_eq!(
        plan.stamps.len(),
        3,
        "one stamp per saved dab, including zero size"
    );
    for (i, stamp) in plan.stamps.iter().enumerate() {
        let r = &draws[i * 5..i * 5 + 5];
        let pressure = [1., 0., 0.6][i];
        let angle = (2. * r[1] - 1.) * std::f32::consts::PI * 0.4 + std::f32::consts::FRAC_PI_2;
        let scatter = r[4].sqrt() * 0.45 * 0.28;
        let a = r[3] * std::f32::consts::TAU;
        let anchor = world([0.25, 0.5, 0.75][i], 0.5);
        assert!(
            (stamp.point[0] - anchor.x as f32 - scatter * a.cos()).abs() < 2e-6,
            "dab {i} scatter x"
        );
        assert!(
            (stamp.point[1] - scatter * a.sin()).abs() < 2e-6,
            "dab {i} scatter y"
        );
        assert!(
            (stamp.point[2] - anchor.z as f32).abs() < 2e-6,
            "dab {i} stays in selected plane; scattered centre not repicked"
        );
        assert!((stamp.uv[0] - angle).abs() < 2e-6, "dab {i} angle metadata");
        assert!(
            (stamp.dynamics[1] - pressure * (1. - 0.6 * r[2])).abs() < 2e-6,
            "dab {i} flow draw"
        );
        assert!(
            (stamp.normal[3] - 0.28 * (1. - 0.3 * r[0])).abs() < 2e-6,
            "dab {i} size draw"
        );
    }
    // Raster oracle independently consumes the frozen expected angle, not the
    // planner's metadata. Asymmetric alpha makes an ignored angle observable.
    let expected = scalar_oracle(|x, y| {
        let point = world((x as f64 + 0.5) / 128., 1. - (y as f64 + 0.5) / 128.);
        let mut coverage = 0f64;
        for i in 0..3 {
            let r = &draws[i * 5..i * 5 + 5];
            let pressure = [1., 0., 0.6][i] as f64;
            let radius = 0.28 * (1. - 0.3 * r[0] as f64) * pressure;
            let a = r[3] as f64 * std::f64::consts::TAU;
            let centre = world([0.25, 0.5, 0.75][i], 0.5)
                + DVec3::new(a.cos(), a.sin(), 0.) * (r[4] as f64).sqrt() * 0.45 * 0.28;
            if radius > 0. && (point.x - centre.x).hypot(point.y - centre.y) < radius {
                let d = DVec2::new(point.x - centre.x, point.y - centre.y) / radius;
                let angle = (2. * r[1] as f64 - 1.) * std::f64::consts::PI * 0.4
                    + std::f64::consts::FRAC_PI_2;
                let q = DVec2::new(
                    angle.cos() * d.x + angle.sin() * d.y,
                    -angle.sin() * d.x + angle.cos() * d.y,
                );
                let alpha = 0.5
                    + 0.25 * q.x.clamp(-0.984375, 0.984375)
                    + 0.125 * q.y.clamp(-0.984375, 0.984375);
                coverage += (1. - coverage) * pressure * (1. - 0.6 * r[2] as f64) * alpha;
            }
        }
        coverage as f32
    });
    install(&mut p, vec![s]);
    let mut e = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let actual = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
    equal(
        "dynamics-surface",
        &rough_scalar(&actual.maps[&Channel::Roughness]),
        &expected,
        0.001,
    );
}

fn completed(worker: &AssetWorker, generation: u64, revision: u64) -> Arc<ResidentMaterial> {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(result) = worker.poll() {
            assert_eq!((result.generation, result.revision), (generation, revision));
            result.result.unwrap();
            return result.resident.expect("resident material");
        }
        assert!(Instant::now() < deadline, "B14 resident worker timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn authored_mutations_match_full_incremental_resident_and_real_warm_cache() {
    let gpu = GpuContext::headless().unwrap();
    let readback = ResidentReadback::new(gpu.clone());
    let worker = AssetWorker::new_resident(gpu.clone());
    let mut warm = GpuEvaluator::new(gpu.clone()).unwrap();
    let mut cached = GpuEvaluator::new(gpu.clone()).unwrap();
    let mut full = GpuEvaluator::new(gpu).unwrap();
    full.set_layer_cache_budget(0);
    let mut cache = PreviewCache::default();
    let mut p = project();
    let alpha = affine_alpha(&mut p);
    let mut current = surface(
        &p,
        StabilizedFootprint::Explicit {
            alignment: fixed(),
            sizing: BrushSizing::Texture,
            reach: reach(),
        },
        &[[0.4, 0.5], [0.6, 0.5]],
    );
    current.brush.alpha = Some(alpha);
    let mut cases = vec![("initial", current.clone(), None)];
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        path.dabs[1].point.barycentric = [0.3, 0.2, 0.5];
    }
    cases.push(("anchor", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        path.dabs[1].point.pressure = 0.45;
    }
    cases.push(("pressure", current.clone(), None));
    current.brush.dynamics.follow_direction = true;
    cases.push(("follow", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        path.dabs[1].direction = [0., 1., 0.];
    }
    cases.push(("direction", current.clone(), None));
    current.brush.dynamics.position_jitter = 0.5;
    cases.push(("scatter", current.clone(), None));
    current.brush.dynamics.flow_jitter = 0.25;
    cases.push(("flow-jitter", current.clone(), None));
    current.reference_resolution = [140, 60];
    refresh_spacing(&p, &mut current);
    cases.push(("reference", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        path.footprint = StabilizedFootprint::Explicit {
            alignment: BrushAlignment::CameraPlane,
            sizing: BrushSizing::Viewport,
            reach: reach(),
        };
    }
    refresh_spacing(&p, &mut current);
    cases.push(("footprint", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        path.view.camera.eye = [0., 0., 6.];
    }
    refresh_spacing(&p, &mut current);
    cases.push(("camera", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        path.view.viewport = [500, 260];
    }
    refresh_spacing(&p, &mut current);
    cases.push(("viewport", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        if let StabilizedFootprint::Explicit { reach, .. } = &mut path.footprint {
            reach.depth_radius = 0.2;
        }
    }
    cases.push(("reach-depth", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        if let StabilizedFootprint::Explicit { reach, .. } = &mut path.footprint {
            reach.normal_min_dot = 0.8;
        }
    }
    cases.push(("reach-normal", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        if let StabilizedFootprint::Explicit { reach, .. } = &mut path.footprint {
            reach.same_component = true;
        }
    }
    refresh_spacing(&p, &mut current);
    cases.push(("reach-component", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        path.settings.distance = 24.;
    }
    cases.push(("settings-distance", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        path.settings.finish = FinishPolicy::Cursor;
    }
    cases.push(("settings-finish", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        path.input.push(InputPoint {
            position: [230., 160.],
            pressure: 0.7,
        });
    }
    cases.push(("input", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        path.dabs[1].source = SourceLocation::Input {
            segment: 0,
            fraction: 0.4,
        };
    }
    cases.push(("source", current.clone(), None));
    if let StrokePath::SurfaceStabilized(path) = &mut current.path {
        path.dabs[1].pixel = [231., 161.];
    }
    cases.push(("pixel", current.clone(), None));
    current.brush.seed = 45;
    cases.push(("seed", current.clone(), None));
    current.brush.opacity = 0.6;
    cases.push(("opacity", current.clone(), None));
    current.brush.angle = 0.4;
    cases.push(("angle", current.clone(), None));
    let mask = uv(&[[0.4, 0.5, 1.]]);
    cases.push(("mask", current.clone(), Some(mask)));
    cases.push(("mask-dab", current.clone(), Some(uv(&[[0.7, 0.5, 0.4]]))));
    let mut previous: Option<Arc<ResidentMaterial>> = None;
    for (i, (label, s, mask)) in cases.into_iter().enumerate() {
        install(&mut p, vec![s]);
        p.texture_sets[0].layers[1].mask.strokes = mask.into_iter().collect();
        let revision = i as u64 + 1;
        let source = Arc::new(p.clone());
        let cpu = cache
            .evaluate(&mut cached, source.clone(), 1024, &|| false)
            .unwrap();
        let generation = worker.submit(source, revision, 1024);
        let resident = completed(&worker, generation, revision);
        if let Some(old) = &previous {
            assert!(
                !Arc::ptr_eq(
                    &old.sets[&1].channels[&Channel::Roughness],
                    &resident.sets[&1].channels[&Channel::Roughness]
                ),
                "{label}: changed authored identity invalidates"
            );
            // Masks intentionally permit conservative full-channel invalidation.
            if !label.starts_with("mask") {
                assert!(
                    cache.stats().reused_channels >= 5,
                    "{label}: CPU PreviewCache retains clean channels"
                );
                assert!(
                    Arc::ptr_eq(
                        &old.sets[&1].channels[&Channel::BaseColor],
                        &resident.sets[&1].channels[&Channel::BaseColor]
                    ),
                    "{label}: real clean-channel retention"
                );
                assert!(
                    resident.stats.reused_channels >= 5,
                    "{label}: resident reuse"
                );
            }
        }
        let reference = full.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
        let actual = readback
            .request(resident.clone(), 1, &Channel::ALL, [0, 0, 128, 128])
            .unwrap()
            .wait(Duration::from_secs(60))
            .unwrap();
        warm.evaluate_resident(&p, revision, revision, &|| false)
            .unwrap();
        let hits = warm.layer_cache_stats().hits;
        let misses = warm.layer_cache_stats().misses;
        let warmed = Arc::new(
            warm.evaluate_resident(&p, revision + 100, revision, &|| false)
                .unwrap(),
        );
        assert!(
            warm.layer_cache_stats().hits > hits,
            "{label}: actual warm source consumption"
        );
        assert_eq!(
            warm.layer_cache_stats().misses,
            misses,
            "{label}: no repeat misses"
        );
        let warmed = readback
            .request(warmed, 1, &Channel::ALL, [0, 0, 128, 128])
            .unwrap()
            .wait(Duration::from_secs(60))
            .unwrap();
        for channel in Channel::ALL {
            for (route, map) in [
                ("incremental", &cpu[&1].maps[&channel]),
                ("resident", &actual.maps[&channel]),
                ("warm", &warmed.maps[&channel]),
            ] {
                equal(
                    &format!("cache/{label}-{route}-{channel:?}"),
                    map,
                    &reference.maps[&channel],
                    2e-5,
                );
            }
        }
        previous = Some(resident);
    }
    let unchanged_cpu = cache
        .evaluate(&mut cached, Arc::new(p.clone()), 1024, &|| false)
        .unwrap();
    assert_eq!(cache.stats().reused_sets, 1, "unchanged CPU set reused");
    assert_eq!(
        cache.stats().reused_channels,
        Channel::ALL.len(),
        "unchanged CPU channels reused"
    );
    assert_eq!(
        cache.stats().tile_submissions,
        0,
        "unchanged CPU path submits no tiles"
    );
    let unchanged_reference = full.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
    for channel in Channel::ALL {
        equal(
            &format!("cache/unchanged-cpu-{channel:?}"),
            &unchanged_cpu[&1].maps[&channel],
            &unchanged_reference.maps[&channel],
            2e-5,
        );
    }
    let generation = worker.submit(Arc::new(p), 1000, 1024);
    let unchanged = completed(&worker, generation, 1000);
    let old = previous.unwrap();
    for channel in Channel::ALL {
        assert!(
            Arc::ptr_eq(
                &old.sets[&1].channels[&channel],
                &unchanged.sets[&1].channels[&channel]
            ),
            "unchanged {channel:?} retains actual resident storage"
        );
    }
}

#[test]
fn uv_five_draw_contract_includes_zero_pressure_and_follow_scatter() {
    let mut p = project();
    let alpha = affine_alpha(&mut p);
    let points = [[0.25, 0.5, 1.], [0.5, 0.5, 0.], [0.75, 0.5, 0.6]];
    let mut s = uv(&points);
    s.brush.alpha = Some(alpha);
    s.brush.seed = 917;
    s.brush.size_jitter = 0.3;
    s.brush.angle_jitter = 0.4;
    s.brush.dynamics.flow_jitter = 0.6;
    s.brush.dynamics.position_jitter = 0.45;
    s.brush.dynamics.follow_direction = true;
    if let StrokePath::UvStabilized(path) = &mut s.path {
        for dab in &mut path.dabs {
            dab.direction = [0., 1.];
        }
    }
    let draws = frozen_draws(917, 15);
    let expected = scalar_oracle(|x, y| {
        let pixel = DVec2::new(x as f64 + 0.5, 127.5 - y as f64);
        let mut coverage = 0.;
        for i in 0..3 {
            let r = &draws[i * 5..i * 5 + 5];
            let pressure = points[i][2] as f64;
            let radius = 9. * (1. - 0.3 * r[0] as f64) * pressure;
            if radius == 0. {
                continue;
            }
            let scatter_angle = r[3] as f64 * std::f64::consts::TAU;
            let centre = DVec2::new(points[i][0] as f64 * 128., 64.)
                + DVec2::new(scatter_angle.cos(), scatter_angle.sin())
                    * (r[4] as f64).sqrt()
                    * 0.45
                    * 9.;
            let d = (pixel - centre) / radius;
            let angle =
                (2. * r[1] as f64 - 1.) * std::f64::consts::PI * 0.4 + std::f64::consts::FRAC_PI_2;
            let q = DVec2::new(
                angle.cos() * d.x + angle.sin() * d.y,
                -angle.sin() * d.x + angle.cos() * d.y,
            );
            if q.length() < 1. {
                let alpha = 0.5
                    + 0.25 * q.x.clamp(-0.984375, 0.984375)
                    + 0.125 * q.y.clamp(-0.984375, 0.984375);
                coverage += (1. - coverage) * pressure * (1. - 0.6 * r[2] as f64) * alpha;
            }
        }
        coverage as f32
    });
    install(&mut p, vec![s]);
    let mut e = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let actual = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
    equal(
        "dynamics-uv",
        &rough_scalar(&actual.maps[&Channel::Roughness]),
        &expected,
        0.001,
    );
}

#[test]
fn local_height_edit_updates_normal_samples_outside_its_authored_support() {
    let gpu = GpuContext::headless().unwrap();
    let readback = ResidentReadback::new(gpu.clone());
    let worker = AssetWorker::new_resident(gpu.clone());
    let mut full = GpuEvaluator::new(gpu).unwrap();
    full.set_layer_cache_budget(0);
    let mut p = project();
    p.texture_sets[0].layers[1]
        .channels
        .insert(Channel::Height, [0.05, 0., 0., 1.]);
    let generation = worker.submit(Arc::new(p.clone()), 1, 1024);
    let baseline = completed(&worker, generation, 1);
    let before = readback
        .request(baseline, 1, &Channel::ALL, [0, 0, 128, 128])
        .unwrap()
        .wait(Duration::from_secs(60))
        .unwrap();
    let mut mark = uv(&[[0.5, 0.5, 1.]]);
    mark.brush.hardness = 0.3;
    mark.brush.channels = [(Channel::Height, [0.05, 0., 0., 1.])].into();
    install(&mut p, vec![mark]);
    let generation = worker.submit(Arc::new(p.clone()), 2, 1024);
    let after = readback
        .request(
            completed(&worker, generation, 2),
            1,
            &Channel::ALL,
            [0, 0, 128, 128],
        )
        .unwrap()
        .wait(Duration::from_secs(60))
        .unwrap();
    let expected = full.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
    for channel in Channel::ALL {
        equal(
            &format!("height/{channel:?}"),
            &after.maps[&channel],
            &expected.maps[&channel],
            0.,
        );
    }
    let mut affected_outside = 0;
    for y in 0..128usize {
        for x in 0..128usize {
            let distance = (x as f64 + 0.5 - 64.).hypot(y as f64 + 0.5 - 64.);
            if distance >= 9. && distance < 10. {
                assert_eq!(
                    after.maps[&Channel::Height].pixel(x, y)[0],
                    0.,
                    "outside authored height support {x},{y}"
                );
                if after.maps[&Channel::Normal]
                    .pixel(x, y)
                    .iter()
                    .zip(before.maps[&Channel::Normal].pixel(x, y))
                    .any(|(a, b)| (a - b).abs() > 1e-6)
                {
                    affected_outside += 1;
                }
            }
        }
    }
    assert!(
        affected_outside > 0,
        "finite-difference normal update extends outside the edited height circle"
    );
}

#[test]
fn nearby_overlapping_sheets_and_reversed_fold_have_independent_support() {
    let mut p = project();
    let mut obj = String::new();
    // Three adjacent UV islands overlap in world XY: front, close parallel sheet,
    // and a reversed fold. Separate vertices create real seam/component boundaries.
    for (island, (z, nz)) in [(0., 1.), (0.04, 1.), (0.02, -1.)].into_iter().enumerate() {
        for ([x, y], [u, v]) in [
            ([-1., -1.], [0., 0.]),
            ([1., -1.], [1., 0.]),
            ([1., 1.], [1., 1.]),
            ([-1., 1.], [0., 1.]),
        ] {
            obj.push_str(&format!(
                "v {x} {y} {z}\nvt {} {v}\n",
                (island as f32 + u) / 3.
            ));
        }
        obj.push_str(&format!("vn 0 0 {nz}\n"));
        let a = island * 4 + 1;
        let n = island + 1;
        obj.push_str(&format!(
            "f {a}/{a}/{n} {b}/{b}/{n} {c}/{c}/{n}\nf {a}/{a}/{n} {c}/{c}/{n} {d}/{d}/{n}\n",
            b = a + 1,
            c = a + 2,
            d = a + 3
        ));
    }
    p.mesh =
        Arc::new(mesh::from_obj(obj.as_bytes(), "B14 nearby sheets and reversed fold").unwrap());
    let mut e = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    for (label, depth, same_component) in [
        ("tight", 0.1, false),
        ("wide", 0.2, false),
        ("component", 0.2, true),
    ] {
        let mut s = surface(
            &p,
            StabilizedFootprint::Explicit {
                alignment: BrushAlignment::CameraPlane,
                sizing: BrushSizing::Object,
                reach: SurfaceBrushReach {
                    depth_radius: depth,
                    same_component,
                    normal_min_dot: 0.1,
                },
            },
            &[[0.5, 0.5]],
        );
        s.brush.radius = 0.3;
        refresh_spacing(&p, &mut s);
        install(&mut p, vec![s]);
        let actual = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
        let expected = scalar_oracle(|x, y| {
            let u = (x as f64 + 0.5) / 128.;
            let island = (u * 3.).floor() as usize;
            let wx = (u * 3. - island as f64) * 2. - 1.;
            let wy = 1. - (y as f64 + 0.5) / 64.;
            let eligible = island == 0 || (island == 1 && !same_component && depth > 0.15);
            if eligible && wx.hypot(wy) < 0.3 {
                1.
            } else {
                0.
            }
        });
        equal(
            &format!("geometry/{label}"),
            &rough_scalar(&actual.maps[&Channel::Roughness]),
            &expected,
            2e-5,
        );
    }
}

#[test]
fn sequential_tangent_transport_uses_each_saved_anchor_without_chord_dabs() {
    let mut p = project();
    let obj=b"v -1.5 -1 -0.75\nv 0.5 -1 0.25\nv 1.5 1 0.75\nv -0.5 1 -0.25\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn 0 0 1\nvn 0.6 0 0.8\nvn 0 0.6 0.8\nf 1/1/1 2/2/2 3/3/3\nf 1/1/1 3/3/3 4/4/1\n";
    p.mesh = Arc::new(mesh::from_obj(obj, "B14 connected varying normals").unwrap());
    let alpha = affine_alpha(&mut p);
    let mut r = reach();
    r.normal_min_dot = -1.;
    let mut s = surface(
        &p,
        StabilizedFootprint::Explicit {
            alignment: BrushAlignment::TangentPlane,
            sizing: BrushSizing::Object,
            reach: r,
        },
        &[[0., 0.], [1., 0.], [1., 1.]],
    );
    s.brush.alpha = Some(alpha);
    let normals = [DVec3::Z, DVec3::new(0.6, 0., 0.8), DVec3::new(0., 0.6, 0.8)];
    let mut tangent = DVec3::Y;
    let mut bases = Vec::new();
    for i in 0..3 {
        if i > 0 {
            let v = normals[i - 1].cross(normals[i]);
            let c = normals[i - 1].dot(normals[i]);
            tangent =
                (tangent + v.cross(tangent) + v.cross(v.cross(tangent)) / (1. + c)).normalize();
        }
        bases.push((tangent, normals[i].cross(tangent)));
    }
    let plan = brush_geometry::plan_stabilized_stroke(&p, &s, &|| false).unwrap();
    assert_eq!(
        plan.stamps.len(),
        3,
        "three saved anchors, no chord interpolation"
    );
    for (i, stamp) in plan.stamps.iter().enumerate() {
        let actual = DVec3::new(
            stamp.plane_u[0] as f64,
            stamp.plane_u[1] as f64,
            stamp.plane_u[2] as f64,
        ) * 0.28;
        assert!(
            (actual - bases[i].0).length() < 2e-6,
            "transported tangent {i}: compact axis error={}",
            (actual - bases[i].0).length()
        );
    }
    let anchors = [world(0., 0.), world(1., 0.), world(1., 1.)];
    let expected = scalar_oracle(|x, y| {
        let position = world((x as f64 + 0.5) / 128., 1. - (y as f64 + 0.5) / 128.);
        let mut coverage = 0.;
        for i in 0..3 {
            let delta = position - anchors[i];
            let q = DVec2::new(delta.dot(bases[i].0), delta.dot(bases[i].1)) / 0.28;
            if q.length() < 1. && delta.dot(normals[i]).abs() < 8. * 0.28 {
                let alpha = 0.5
                    + 0.25 * q.x.clamp(-0.984375, 0.984375)
                    + 0.125 * q.y.clamp(-0.984375, 0.984375);
                coverage += (1. - coverage) * alpha;
            }
        }
        coverage as f32
    });
    install(&mut p, vec![s]);
    let mut e = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let actual = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
    equal(
        "geometry/sequential-transport",
        &rough_scalar(&actual.maps[&Channel::Roughness]),
        &expected,
        0.001,
    );
}

#[test]
fn captured_source_depth_and_mirrored_texture_metric_have_world_space_oracles() {
    let mut e = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    for u in [0.25f32, 0.75] {
        let mut p = project();
        let s = surface(
            &p,
            StabilizedFootprint::Explicit {
                alignment: BrushAlignment::CameraPlane,
                sizing: BrushSizing::Viewport,
                reach: reach(),
            },
            &[[u, 0.5]],
        );
        let anchor = world(u as f64, 0.5);
        let radius = 12. * 2. * (4. - anchor.z) * (std::f64::consts::PI / 6.).tan() / 300.;
        let expected = scalar_oracle(|x, y| {
            let d = world((x as f64 + 0.5) / 128., 1. - (y as f64 + 0.5) / 128.) - anchor;
            if d.x.hypot(d.y) < radius { 1. } else { 0. }
        });
        install(&mut p, vec![s]);
        let actual = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
        equal(
            &format!("capture/source-depth-{u}"),
            &rough_scalar(&actual.maps[&Channel::Roughness]),
            &expected,
            2e-5,
        );
    }
    let mut p = project();
    let obj=b"v -1.5 -1 -0.75\nv 0.5 -1 0.25\nv 1.5 1 0.75\nv -0.5 1 -0.25\nvt 1 0\nvt 0 0\nvt 0 1\nvt 1 1\nvn -0.4472136 0 0.8944272\nf 1/1/1 2/2/1 3/3/1\nf 1/1/1 3/3/1 4/4/1\n";
    p.mesh = Arc::new(mesh::from_obj(obj, "B14 mirrored sheared UVs").unwrap());
    let alpha = affine_alpha(&mut p);
    let mut s = surface(
        &p,
        StabilizedFootprint::Explicit {
            alignment: fixed(),
            sizing: BrushSizing::Texture,
            reach: reach(),
        },
        &[[0.5, 0.5]],
    );
    s.brush.alpha = Some(alpha);
    let expected = scalar_oracle(|x, y| plane_oracle(&s, 127 - x, y));
    install(&mut p, vec![s]);
    let actual = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
    equal(
        "geometry/mirrored-shear",
        &rough_scalar(&actual.maps[&Channel::Roughness]),
        &expected,
        0.012,
    );
}

#[test]
fn connected_fold_clips_depth_in_selected_plane_without_reanchoring() {
    let mut p = project();
    // The halves meet at x=0. Right half rises as z=x/2; both own UV half-islands.
    let obj=b"v -1 -1 0\nv 0 -1 0\nv 0 1 0\nv -1 1 0\nv 1 -1 0.5\nv 1 1 0.5\nvt 0 0\nvt 0.5 0\nvt 0.5 1\nvt 0 1\nvt 1 0\nvt 1 1\nvn 0 0 1\nvn -0.4472136 0 0.8944272\nf 1/1/1 2/2/1 3/3/1\nf 1/1/1 3/3/1 4/4/1\nf 2/2/2 5/5/2 6/6/2\nf 2/2/2 6/6/2 3/3/2\n";
    p.mesh = Arc::new(mesh::from_obj(obj, "B14 connected fold").unwrap());
    let mut s = surface(
        &p,
        StabilizedFootprint::Explicit {
            alignment: BrushAlignment::CameraPlane,
            sizing: BrushSizing::Object,
            reach: SurfaceBrushReach {
                same_component: false,
                normal_min_dot: 0.1,
                depth_radius: 0.2,
            },
        },
        &[[0.5, 0.5]],
    );
    s.brush.radius = 0.3;
    if let StrokePath::SurfaceStabilized(path) = &mut s.path {
        path.dabs[0].point = SurfaceSample {
            triangle: 0,
            barycentric: [0.1, 0.4, 0.5],
            pressure: 1.,
        };
    }
    refresh_spacing(&p, &mut s);
    let expected = scalar_oracle(|x, y| {
        let wx = (x as f64 + 0.5) / 64. - 1.;
        let wy = 1. - (y as f64 + 0.5) / 64.;
        let z = wx.max(0.) * 0.5;
        if (wx + 0.1).hypot(wy) < 0.3 && z <= 0.06 {
            1.
        } else {
            0.
        }
    });
    install(&mut p, vec![s]);
    let mut e = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let actual = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
    equal(
        "geometry/connected-fold",
        &rough_scalar(&actual.maps[&Channel::Roughness]),
        &expected,
        2e-5,
    );
}

#[test]
fn paint_erase_clone_and_mask_have_observable_pre_stroke_uv_results() {
    let mut e = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    for surface_tag in [false, true] {
        for mode in [PaintMode::Paint, PaintMode::Erase] {
            let mut p = project();
            let mark = |u| {
                if surface_tag {
                    surface(
                        &p,
                        StabilizedFootprint::Explicit {
                            alignment: BrushAlignment::CameraPlane,
                            sizing: BrushSizing::Object,
                            reach: reach(),
                        },
                        &[[u, 0.5]],
                    )
                } else {
                    uv(&[[u, 0.5, 1.]])
                }
            };
            let source = mark(0.25);
            let destination = mark(0.75);
            let mut edit = destination.clone();
            edit.mode = mode;
            edit.clone_offset = [-0.5, 0.];
            if mode == PaintMode::Erase {
                install(&mut p, vec![source, destination, edit]);
            } else {
                install(&mut p, vec![source, edit]);
            }
            let actual = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
            let expected = if mode == PaintMode::Erase { 0. } else { 1. };
            assert!(
                (actual.maps[&Channel::Roughness].pixel(96, 64)[0] - expected).abs() < 2e-5,
                "{mode:?} destination"
            );
            assert!(
                actual.maps[&Channel::Roughness].pixel(32, 64)[0] > 0.99,
                "{mode:?} source retained"
            );
            assert!(
                actual.maps[&Channel::Roughness].pixel(64, 64)[0] < 1e-6,
                "{mode:?} midpoint"
            );
            evidence(
                &format!("tools/surface-{surface_tag}-{mode:?}"),
                &actual.maps[&Channel::Roughness],
            );
        }
        // The first clone dab copies an asymmetric, partially covered source.
        // The second reads the first destination's PRE-STROKE empty region.
        // Paint (.95), or cascading reads within this one clone stroke, must fail.
        let mut p = project();
        let alpha = affine_alpha(&mut p);
        let make = |points: &[[f32; 2]]| {
            if surface_tag {
                surface(
                    &p,
                    StabilizedFootprint::Explicit {
                        alignment: BrushAlignment::CameraPlane,
                        sizing: BrushSizing::Object,
                        reach: reach(),
                    },
                    points,
                )
            } else {
                uv(&points.iter().map(|&[u, v]| [u, v, 1.]).collect::<Vec<_>>())
            }
        };
        let mut source = make(&[[0.15, 0.5]]);
        let mut clone = make(&[[0.45, 0.5], [0.75, 0.5]]);
        source.brush.alpha = Some(alpha);
        source.brush.channels = [(Channel::Roughness, [0.6, 0.6, 0.6, 1.])].into();
        clone.brush.channels = [(Channel::Roughness, [0.95, 0.95, 0.95, 1.])].into();
        clone.mode = PaintMode::Clone;
        clone.clone_offset = [-0.3, 0.];
        let local = |x: u32, y: u32, centre: f64| {
            let du = (x as f64 + 0.5) / 128. - centre;
            let dv = 1. - (y as f64 + 0.5) / 128. - 0.5;
            if surface_tag {
                DVec2::new(2. * du + dv, 2. * dv) / 0.28
            } else {
                DVec2::new(du, dv) * (128. / 9.)
            }
        };
        let source_value = |q: DVec2| {
            if q.length() < 1. {
                (0.6 * (0.5
                    + 0.25 * q.x.clamp(-0.984375, 0.984375)
                    + 0.125 * q.y.clamp(-0.984375, 0.984375))) as f32
            } else {
                0.
            }
        };
        let before_expected = scalar_oracle(|x, y| source_value(local(x, y, 0.15)));
        install(&mut p, vec![source.clone()]);
        let before = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
        equal(
            &format!("tools/surface-{surface_tag}-clone-before"),
            &rough_scalar(&before.maps[&Channel::Roughness]),
            &before_expected,
            0.001,
        );
        assert!(
            before.maps[&Channel::Roughness].pixel(57, 64)[0] < 1e-6,
            "later clone source initially empty"
        );
        assert!(
            before.maps[&Channel::Roughness].pixel(96, 64)[0] < 1e-6,
            "later clone destination initially empty"
        );
        let expected = scalar_oracle(|x, y| {
            let original = source_value(local(x, y, 0.15));
            // Identical affine footprint and UV offset copy the same source field
            // to .45. The .75 dab samples pre-stroke .45, which remains empty.
            let copied = source_value(local(x, y, 0.45));
            original + copied
        });
        install(&mut p, vec![source, clone]);
        let actual = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
        equal(
            &format!("tools/surface-{surface_tag}-clone-prestroke"),
            &rough_scalar(&actual.maps[&Channel::Roughness]),
            &expected,
            0.001,
        );
        let destination = actual.maps[&Channel::Roughness].pixel(57, 64)[0];
        assert!(
            destination > 0.15 && destination < 0.45,
            "clone differs from .95 Paint: {destination}"
        );
        assert!(
            actual.maps[&Channel::Roughness].pixel(96, 64)[0] < 1e-6,
            "same-stroke clone cannot cascade into later dab"
        );
        let mut p = project();
        let (content, mut mask) = if surface_tag {
            let footprint = StabilizedFootprint::Explicit {
                alignment: BrushAlignment::CameraPlane,
                sizing: BrushSizing::Object,
                reach: reach(),
            };
            (
                surface(&p, footprint.clone(), &[[0.25, 0.5], [0.75, 0.5]]),
                surface(&p, footprint, &[[0.25, 0.5]]),
            )
        } else {
            (
                uv(&[[0.25, 0.5, 1.], [0.75, 0.5, 1.]]),
                uv(&[[0.25, 0.5, 1.]]),
            )
        };
        install(&mut p, vec![content]);
        // Mask replay starts transparent; black BaseColor Paint hides content.
        // Erase of that recorded mask restores the base mask rather than hiding it.
        mask.mode = PaintMode::Paint;
        mask.brush.channels = [(Channel::BaseColor, [0., 0., 0., 1.])].into();
        p.texture_sets[0].layers[1].mask.strokes.push(mask.clone());
        let support = |x: u32, y: u32, centre: f64| {
            let du = (x as f64 + 0.5) / 128. - centre;
            let dv = 1. - (y as f64 + 0.5) / 128. - 0.5;
            if surface_tag {
                (2. * du + dv).hypot(2. * dv) < 0.28
            } else {
                (128. * du).hypot(128. * dv) < 9.
            }
        };
        let hidden_expected = scalar_oracle(|x, y| if support(x, y, 0.75) { 1. } else { 0. });
        let actual = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
        equal(
            &format!("tools/surface-{surface_tag}-mask-black-paint"),
            &rough_scalar(&actual.maps[&Channel::Roughness]),
            &hidden_expected,
            2e-5,
        );
        assert!(
            actual.maps[&Channel::Roughness].pixel(32, 64)[0] < 1e-6,
            "black Paint mask hides left contribution"
        );
        assert!(
            actual.maps[&Channel::Roughness].pixel(96, 64)[0] > 0.99,
            "mask keeps distant contribution"
        );
        mask.mode = PaintMode::Erase;
        p.texture_sets[0].layers[1].mask.strokes.push(mask);
        let restored_expected = scalar_oracle(|x, y| {
            if support(x, y, 0.25) || support(x, y, 0.75) {
                1.
            } else {
                0.
            }
        });
        let restored = e.evaluate_set(&p, 1, SIZE, &|| false).unwrap();
        equal(
            &format!("tools/surface-{surface_tag}-mask-erase-restores"),
            &rough_scalar(&restored.maps[&Channel::Roughness]),
            &restored_expected,
            2e-5,
        );
        assert!(
            restored.maps[&Channel::Roughness].pixel(32, 64)[0] > 0.99,
            "Erase restores previously black-painted mask"
        );
        assert!(
            restored.maps[&Channel::Roughness].pixel(96, 64)[0] > 0.99,
            "Erase leaves distant contribution intact"
        );
    }
}
