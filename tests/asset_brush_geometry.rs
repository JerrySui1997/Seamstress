use glam::Vec3;
use texture_workshop::asset::{brush_geometry::*, geometry::Camera, *};

#[path = "support/screen_selection.rs"]
mod screen_selection;

#[test]
fn texture_sizing_uses_saved_reference_derivatives() {
    let (project, mut stroke) = fixture();
    stroke.reference_resolution = [100, 200];
    stroke.brush.radius = 10.;
    let mut wire = serde_json::to_value(&stroke).unwrap();
    wire["path"]["sizing"] = serde_json::json!({"units":"texture"});
    let stroke: Stroke = serde_json::from_value(wire).expect("Texture units must be supported");
    let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    let stamp = &plan.stamps[0];
    assert!((stamp.plane_u[0] - 5.).abs() < 1e-5);
    assert!((stamp.plane_v[1] - 10.).abs() < 1e-5);
}

#[test]
fn viewport_sizing_captures_view_for_fixed_plane() {
    let (project, mut stroke) = fixture();
    stroke.brush.radius = 16.;
    let mut wire = serde_json::to_value(&stroke).unwrap();
    wire["path"]["sizing"] = serde_json::json!({"units":"viewport"});
    wire["path"]["view"] = serde_json::json!({"camera":{"eye":[0,0,1],"target":[0,0,0],"up":[0,1,0],"vertical_fov_degrees":90,"near":0.1,"far":10},"viewport":[800,400]});
    let stroke: Stroke = serde_json::from_value(wire).expect("Viewport units need captured view");
    let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    assert!((plan.stamps[0].plane_u[0] - 12.5).abs() < 1e-4);
}
fn fixture() -> (AssetProject, Stroke) {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 2 0 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "sheet",
    )
    .unwrap();
    let project = AssetProject::new(mesh, [128, 64]).unwrap();
    let stroke = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [128, 64],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 0.2,
            ..Brush::default()
        },
        path: StrokePath::SurfaceBrushFrame(SurfaceBrushFramePath {
            mesh_hash: project.mesh.sha256.clone(),
            points: vec![SurfaceSample {
                triangle: 0,
                barycentric: [0.5, 0.25, 0.25],
                pressure: 1.,
            }],
            reach: SurfaceBrushReach::default(),
            alignment: BrushAlignment::FixedPlane {
                frame: ObjectPlaneFrame {
                    tangent: [1., 0., 0.],
                    bitangent: [0., 1., 0.],
                    normal: [0., 0., 1.],
                },
            },
            sizing: BrushSizing::Object,
            view: None,
        }),
        clone_offset: [0.; 2],
    };
    (project, stroke)
}
#[test]
fn legacy_conversion_preserves_known_native_order_and_small_mesh() {
    assert_eq!(
        legacy_reference_radius_world(16., [1024, 512], ([0.; 3], [2., 1., 0.])).unwrap(),
        0.03125
    );
    assert_eq!(
        legacy_reference_radius_world(16., [1024, 512], ([0.; 3], [0.01, 0.01, 0.])).unwrap(),
        16_f32 / 1024. * 0.01
    );
    for bounds in [([0.; 3], [0.; 3]), ([f32::NAN, 0., 0.], [1.; 3])] {
        assert!(legacy_reference_radius_world(16., [1024, 512], bounds).is_err());
    }
}
#[test]
fn frame_known_answer_rows_bounds_and_independent_pressure() {
    let (project, mut stroke) = fixture();
    stroke.brush.dynamics.size_pressure.enabled = true;
    stroke.brush.dynamics.size_pressure.minimum = 0.;
    stroke.brush.dynamics.size_pressure.exponent = 1.;
    stroke.brush.dynamics.flow_pressure.enabled = false;
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.points[0].pressure = 0.5;
    }
    let result = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    let stamp = &result.stamps[0];
    assert_eq!(stamp.plane_u, [10., 0., 0., 0.]);
    assert_eq!(stamp.plane_v, [0., 10., 0., 0.]);
    assert_eq!(stamp.plane_depth, [0., 0., 1., 0.025]);
    assert_eq!(stamp.dynamics[0], 0.5);
    assert_eq!(stamp.dynamics[1], 1.);
    assert_eq!(stamp.bounds, ([0.4, 0.4, -0.025], [0.6, 0.6, 0.025]));
}
#[test]
fn stationary_samples_do_not_add_stamps_and_cancel_is_observed() {
    let (project, mut stroke) = fixture();
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.points.push(path.points[0].clone());
    }
    assert_eq!(
        plan_frame_stroke(&project, &stroke, &|| false)
            .unwrap()
            .stamps
            .len(),
        1
    );
    assert!(plan_frame_stroke(&project, &stroke, &|| true).is_err());
    stroke.brush.radius = 1e-20;
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.points[1].barycentric = [0., 1., 0.];
    }
    assert!(validate_frame_stroke(&project, &stroke).is_err());
}
#[test]
fn raw_degenerate_and_antipodal_source_normals_are_rejected() {
    let (mut project, mut stroke) = fixture();
    let mesh = std::sync::Arc::make_mut(&mut project.mesh);
    mesh.vertices[0].normal = [1., 0., 0.];
    mesh.vertices[1].normal = [-1., 0., 0.];
    mesh.vertices[2].normal = [0.; 3];
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.points[0].barycentric = [0.5, 0.5, 0.];
    }
    assert!(validate_frame_stroke(&project, &stroke).is_err());
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.points[0].barycentric = [1., 0., 0.];
        path.points.push(SurfaceSample {
            triangle: 0,
            barycentric: [0., 1., 0.],
            pressure: 1.,
        });
    }
    assert!(validate_frame_stroke(&project, &stroke).is_err());
}
#[test]
fn camera_projection_has_known_off_axis_pixel_edges_and_forward_depth() {
    let camera = Camera {
        eye: [0., 0., 2.],
        target: [0., 0., 0.],
        up: [0., 1., 0.],
        vertical_fov_degrees: 90.,
        near: 1.,
        far: 4.,
    };
    let (pixel, depth) = camera.project_pixel([1., 0.5, 0.], [400, 200]).unwrap();
    assert!((pixel[0] - 250.).abs() < 1e-4 && (pixel[1] - 75.).abs() < 1e-4);
    assert_eq!(depth, 2.);
    assert!(camera.project_pixel([0., 0., 1.], [400, 200]).is_ok());
    assert!(camera.project_pixel([0., 0., -2.], [400, 200]).is_ok());
    assert!(camera.project_pixel([0., 0., 1.0001], [400, 200]).is_err());
    assert!(camera.project_pixel([0., 0., -2.0001], [400, 200]).is_err());
    assert!(camera.project_pixel([4.01, 0., 0.], [400, 200]).is_err());
}
#[test]
fn camera_plane_keeps_world_rows_independent_of_anchor_depth() {
    let (project, mut stroke) = fixture();
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.alignment = BrushAlignment::CameraPlane;
        path.view = Some(CapturedBrushView {
            camera: Camera {
                eye: [0., 0., 2.],
                target: [0., 0., 0.],
                up: [0., 1., 0.],
                vertical_fov_degrees: 90.,
                near: 0.1,
                far: 10.,
            },
            viewport: [400, 200],
        });
    }
    let first = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.view.as_mut().unwrap().camera.eye = [0., 0., 4.];
    }
    let second = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    assert_eq!(first.stamps[0].plane_u, second.stamps[0].plane_u);
    assert_eq!(first.stamps[0].plane_v, second.stamps[0].plane_v);
}
#[test]
fn tangent_frame_is_right_handed_and_rejects_invalid_normals() {
    for n in [[0., 0., 1.], [1., 2., 3.], [-1., 0., 0.]] {
        let frame = tangent_frame(n).unwrap();
        frame.validate().unwrap();
        assert!((Vec3::from(frame.normal).dot(Vec3::from(n).normalize()) - 1.).abs() < 1e-6);
    }
    assert!(tangent_frame([0.; 3]).is_err());
    assert!(tangent_frame([f32::NAN, 0., 1.]).is_err());
    let mut reflected = tangent_frame([0., 0., 1.]).unwrap();
    reflected.bitangent = (-Vec3::from(reflected.bitangent)).to_array();
    assert!(reflected.validate().is_err());
}

#[test]
fn disconnected_components_restart_and_never_bridge() {
    let (mut project, mut stroke) = fixture();
    let mesh = std::sync::Arc::make_mut(&mut project.mesh);
    let mut vertices = mesh.vertices.clone();
    for v in &mut vertices {
        v.position[0] += 3.;
    }
    let offset = mesh.vertices.len() as u32;
    mesh.vertices.extend(vertices);
    let mut triangle = mesh.triangles[0].clone();
    triangle.vertices = triangle.vertices.map(|i| i + offset);
    mesh.triangles.push(triangle);
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.alignment = BrushAlignment::TangentPlane;
        path.points.push(SurfaceSample {
            triangle: 1,
            barycentric: [0.5, 0.25, 0.25],
            pressure: 1.,
        });
    }
    let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    assert_eq!(plan.stamps.len(), 2);
    assert_ne!(plan.stamps[0].uv[2], plan.stamps[1].uv[2]);
    assert_eq!(plan.stamps[0].plane_u, plan.stamps[1].plane_u);
    assert_eq!(plan.stamps[1].point[0], 3.5);
}
#[test]
fn zero_size_pressure_is_finite_and_bounds_are_empty() {
    let (project, mut stroke) = fixture();
    stroke.brush.dynamics.size_pressure.enabled = true;
    stroke.brush.dynamics.size_pressure.minimum = 0.;
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.points[0].pressure = 0.;
    }
    let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    assert_eq!(plan.stamps[0].plane_u, [0.; 4]);
    assert_eq!(plan.stamps[0].bounds.0, plan.stamps[0].bounds.1);
}
#[test]
fn effective_radius_underflow_rejects_during_preflight() {
    let (project, mut stroke) = fixture();
    stroke.brush.radius = 1e-30;
    stroke.brush.size_jitter = 1.;
    stroke.brush.dynamics.size_pressure.enabled = true;
    stroke.brush.dynamics.size_pressure.minimum = 0.;
    stroke.brush.dynamics.size_pressure.exponent = 8.;
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.points[0].pressure = 0.001;
    }
    assert!(validate_frame_stroke(&project, &stroke).is_err());
}

#[test]
fn zero_to_positive_pressure_interpolation_succeeds_or_rejects_unrepresentable_worker_metric() {
    let (mut project, mut stroke) = fixture();
    stroke.brush.dynamics.size_pressure.enabled = true;
    stroke.brush.dynamics.size_pressure.minimum = 0.;
    stroke.brush.dynamics.size_pressure.exponent = 8.;
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.points[0].barycentric = [1., 0., 0.];
        path.points[0].pressure = 0.;
        path.points.push(SurfaceSample {
            triangle: 0,
            barycentric: [0., 1., 0.],
            pressure: 1.,
        });
    }
    let ordinary = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    assert!(ordinary.stamps.len() > 1);
    assert!(
        ordinary
            .stamps
            .iter()
            .flat_map(|s| s.plane_u)
            .all(f32::is_finite)
    );
    let mesh = std::sync::Arc::make_mut(&mut project.mesh);
    mesh.vertices[0].position = [0., 0., 0.];
    mesh.vertices[1].position = [1e-28, 0., 0.];
    mesh.vertices[2].position = [0., 1e-28, 0.];
    stroke.brush.radius = 1e-30;
    stroke.brush.spacing = 1.;
    validate_frame_stroke(&project, &stroke).unwrap();
    assert!(plan_frame_stroke(&project, &stroke, &|| false).is_err());
}

#[test]
fn splitmix_seed_zero_has_independent_five_draw_order() {
    let (project, mut stroke) = fixture();
    stroke.brush.seed = 0;
    stroke.brush.size_jitter = 0.5;
    stroke.brush.angle_jitter = 0.5;
    stroke.brush.dynamics.flow_jitter = 0.5;
    stroke.brush.dynamics.position_jitter = 0.5;
    let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    let stamp = &plan.stamps[0];
    // Independent integer SplitMix64 oracle for seed zero, converted from its top 24 bits.
    let draws = [
        0.8833108_f32,
        0.43152797,
        0.026433766,
        0.97088194,
        0.10634667,
    ];
    let expected_radius = 0.2 * (1. - 0.5 * draws[0]);
    let expected_angle = (draws[1] * 2. - 1.) * std::f32::consts::PI * 0.5;
    let scatter_angle = draws[3] * std::f32::consts::TAU;
    let scatter_radius = draws[4].sqrt() * 0.5 * 0.2;
    assert!((stamp.normal[3] - expected_radius).abs() < 1e-7);
    assert!((stamp.uv[0] - expected_angle).abs() < 1e-7);
    assert!((stamp.dynamics[1] - (1. - 0.5 * draws[2])).abs() < 1e-7);
    assert!((stamp.point[0] - (0.5 + scatter_angle.cos() * scatter_radius)).abs() < 1e-7);
    assert!((stamp.point[1] - (0.5 + scatter_angle.sin() * scatter_radius)).abs() < 1e-7);
}

#[test]
fn tangent_transport_keeps_axis_across_a_quarter_turn() {
    let (mut project, mut stroke) = fixture();
    let mesh = std::sync::Arc::make_mut(&mut project.mesh);
    mesh.vertices[0].normal = [0., 0., 1.];
    mesh.vertices[1].normal = [1., 0., 0.];
    stroke.brush.radius = 1.;
    stroke.brush.spacing = 1.;
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.alignment = BrushAlignment::TangentPlane;
        path.points[0].barycentric = [1., 0., 0.];
        path.points.push(SurfaceSample {
            triangle: 0,
            barycentric: [0., 1., 0.],
            pressure: 1.,
        });
    }
    let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    assert_eq!(plan.stamps.len(), 3);
    // Minimal rotation from +Z to +X is around Y, preserving the initial +Y tangent.
    for stamp in &plan.stamps {
        assert!((Vec3::from_slice(&stamp.plane_u[..3]) - Vec3::Y).length() < 1e-5);
        let n = Vec3::from_slice(&stamp.plane_depth[..3]);
        for sign in [-1., 1.] {
            let point = Vec3::from_slice(&stamp.point[..3])
                + Vec3::Y * sign
                + n * stamp.plane_depth[3] * sign;
            for axis in 0..3 {
                assert!(
                    point[axis] >= stamp.bounds.0[axis] - 1e-6
                        && point[axis] <= stamp.bounds.1[axis] + 1e-6
                );
            }
        }
    }
}

#[test]
fn positive_pressure_response_underflow_is_not_an_intentional_zero_stamp() {
    let (project, mut stroke) = fixture();
    stroke.brush.dynamics.size_pressure.enabled = true;
    stroke.brush.dynamics.size_pressure.minimum = 0.;
    stroke.brush.dynamics.size_pressure.exponent = 8.;
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.points[0].pressure = 1e-10;
    }
    assert!(validate_frame_stroke(&project, &stroke).is_err());
}

#[test]
fn texture_shear_and_mirror_preserve_world_covariance() {
    let (mut project, mut stroke) = fixture();
    let mesh = std::sync::Arc::make_mut(&mut project.mesh);
    mesh.vertices[2].position = [1., 1., 0.];
    stroke.reference_resolution = [100, 100];
    stroke.brush.radius = 10.;
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.sizing = BrushSizing::Texture;
    }
    let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    let stamp = &plan.stamps[0];
    let u = Vec3::from_slice(&stamp.plane_u[..3]);
    let v = Vec3::from_slice(&stamp.plane_v[..3]);
    for q in [
        Vec3::new(0.1, 0., 0.),
        Vec3::new(0.1, 0.1, 0.),
        Vec3::new(0., 0.2, 0.),
    ] {
        let observed = u.dot(q).powi(2) + v.dot(q).powi(2);
        let expected = 25. * (q.x * q.x - 2. * q.x * q.y + 5. * q.y * q.y);
        assert!((observed - expected).abs() < 1e-4);
    }
    let before = (stamp.plane_u, stamp.plane_v);
    for vertex in &mut std::sync::Arc::make_mut(&mut project.mesh).vertices {
        vertex.uv[0] = -vertex.uv[0];
    }
    let mirrored = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    assert_eq!(
        before,
        (mirrored.stamps[0].plane_u, mirrored.stamps[0].plane_v)
    );
}

#[test]
fn shrinking_texture_spacing_carries_dimensionless_phase() {
    let mesh=mesh::from_obj(b"v 0 0 0\nv 3 0 0\nv 0 3 0\nv 6 0 0\nvt 0 0\nvt 0.1875 0\nvt 0 0.1875\nvt 0.375 0\nvt 0.75 0\nvt 0 0.375\nf 1/1 2/2 3/3\nf 2/4 4/5 3/6\n","phase").unwrap();
    let project = AssetProject::new(mesh, [100, 100]).unwrap();
    let (_, mut stroke) = fixture();
    stroke.reference_resolution = [8, 8];
    stroke.brush.radius = 1.;
    stroke.brush.spacing = 1.;
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.mesh_hash = project.mesh.sha256.clone();
        path.sizing = BrushSizing::Texture;
        path.points = vec![
            SurfaceSample {
                triangle: 0,
                barycentric: [1., 0., 0.],
                pressure: 1.,
            },
            SurfaceSample {
                triangle: 0,
                barycentric: [0., 1., 0.],
                pressure: 1.,
            },
            SurfaceSample {
                triangle: 1,
                barycentric: [0., 1., 0.],
                pressure: 1.,
            },
        ];
    }
    let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    let positions: Vec<_> = plan.stamps.iter().map(|s| s.point[0]).collect();
    assert_eq!(positions, vec![0., 2., 3.5, 4.5, 5.5]);
}

#[test]
fn degenerate_texture_uvs_and_edge_on_planes_reject_before_replay() {
    let (mut project, mut stroke) = fixture();
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.sizing = BrushSizing::Texture;
    }
    for vertex in &mut std::sync::Arc::make_mut(&mut project.mesh).vertices {
        vertex.uv = [0.; 2];
    }
    assert!(validate_frame_stroke(&project, &stroke).is_err());
    let (project, mut stroke) = fixture();
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.sizing = BrushSizing::Texture;
        path.alignment = BrushAlignment::FixedPlane {
            frame: ObjectPlaneFrame {
                tangent: [0., 0., 1.],
                bitangent: [0., 1., 0.],
                normal: [-1., 0., 0.],
            },
        };
    }
    assert!(validate_frame_stroke(&project, &stroke).is_err());
}

#[test]
fn viewport_radius_uses_forward_depth_and_captured_height() {
    for (depth, width, height, expected_radius) in [
        (1., 800, 400, 0.08),
        (2., 800, 400, 0.16),
        (1., 400, 800, 0.04),
    ] {
        let (project, mut stroke) = fixture();
        stroke.brush.radius = 16.;
        if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
            path.sizing = BrushSizing::Viewport;
            path.alignment = BrushAlignment::CameraPlane;
            path.view = Some(CapturedBrushView {
                camera: Camera {
                    eye: [0., 0., depth],
                    target: [0., 0., 0.],
                    up: [0., 1., 0.],
                    vertical_fov_degrees: 90.,
                    near: 0.1,
                    far: 10.,
                },
                viewport: [width, height],
            });
        }
        let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
        // Anchor (.5,.5,0) is off-axis. Eye distance exceeds forward depth.
        assert!((plan.stamps[0].plane_u[0] - 1. / expected_radius).abs() < 1e-4);
        assert!((plan.stamps[0].plane_v[1] - 1. / expected_radius).abs() < 1e-4);
    }
}

#[test]
fn growing_texture_spacing_carries_dimensionless_phase() {
    let mesh=mesh::from_obj(b"v 0 0 0\nv 1.5 0 0\nv 0 2 0\nv 5 0 0\nvt 0 0\nvt 0.1875 0\nvt 0 0.25\nvt 0.09375 0\nvt 0.3125 0\nvt 0 0.125\nf 1/1 2/2 3/3\nf 2/4 4/5 3/6\n","growing phase").unwrap();
    let project = AssetProject::new(mesh, [100, 100]).unwrap();
    let (_, mut stroke) = fixture();
    stroke.reference_resolution = [8, 8];
    stroke.brush.radius = 1.;
    stroke.brush.spacing = 1.;
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.mesh_hash = project.mesh.sha256.clone();
        path.sizing = BrushSizing::Texture;
        path.points = vec![
            SurfaceSample {
                triangle: 0,
                barycentric: [1., 0., 0.],
                pressure: 1.,
            },
            SurfaceSample {
                triangle: 1,
                barycentric: [1., 0., 0.],
                pressure: 1.,
            },
            SurfaceSample {
                triangle: 1,
                barycentric: [0., 1., 0.],
                pressure: 1.,
            },
        ];
    }
    let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    let positions: Vec<_> = plan.stamps.iter().map(|s| s.point[0]).collect();
    assert_eq!(positions, vec![0., 1., 2.5, 4.5]);
    // Across x=1.5 the interval [1,2.5] consumes .5/1 + 1/2 = 1 phase.
}

#[test]
fn noncoplanar_texture_transport_uses_emitted_frame_and_endpoint_world_metrics() {
    // Three faces share the origin, with physical derivatives (2X,Y),
    // (2Y,Z), (2Z,X) and independent authored normals Z, X, Y.
    let mesh=mesh::from_obj(b"v 0 0 0\nv 2 0 0\nv 0 1 0\nv 0 2 0\nv 0 0 1\nv 0 0 2\nv 1 0 0\nvt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\nvn 1 0 0\nvn 0 1 0\nf 1/1/1 2/2/1 3/3/1\nf 1/1/2 4/2/2 5/3/2\nf 1/1/3 6/2/3 7/3/3\n","three normal sequence").unwrap();
    let project = AssetProject::new(mesh, [128, 128]).unwrap();
    let (_, mut stroke) = fixture();
    stroke.reference_resolution = [1, 1];
    stroke.brush.radius = 1.;
    stroke.brush.spacing = 0.5;
    if let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path {
        path.mesh_hash = project.mesh.sha256.clone();
        path.sizing = BrushSizing::Texture;
        path.alignment = BrushAlignment::TangentPlane;
        path.points = vec![
            SurfaceSample {
                triangle: 0,
                barycentric: [1., 0., 0.],
                pressure: 1.,
            },
            SurfaceSample {
                triangle: 1,
                barycentric: [0.5, 0.5, 0.],
                pressure: 1.,
            },
            SurfaceSample {
                triangle: 2,
                barycentric: [1., 0., 0.],
                pressure: 1.,
            },
        ];
    }
    let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    assert_eq!(plan.stamps.len(), 5);
    // Independent quarter-turn geometry. Each midpoint covariance in its
    // emitted frame is diag(2.5,2.5), while endpoint covariances alternate.
    let expected = [
        (Vec3::Y, -Vec3::X * 0.5),
        (Vec3::Y / 2.5f32.sqrt(), (-Vec3::X + Vec3::Z) / 5f32.sqrt()),
        (Vec3::Y * 0.5, Vec3::Z),
        ((-Vec3::X + Vec3::Y) / 5f32.sqrt(), Vec3::Z / 2.5f32.sqrt()),
        (-Vec3::X, Vec3::Z * 0.5),
    ];
    for (stamp, (u, v)) in plan.stamps.iter().zip(expected) {
        assert!((Vec3::from_slice(&stamp.plane_u[..3]) - u).length() < 2e-5);
        assert!((Vec3::from_slice(&stamp.plane_v[..3]) - v).length() < 2e-5);
    }
    // Coarser emission follows the same two great-circle arcs. Its endpoint
    // rows must agree with the fine sequence, including the final -X tangent.
    stroke.brush.spacing = 1.;
    let coarse = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    assert_eq!(coarse.stamps.len(), 3);
    for (coarse, fine) in coarse.stamps.iter().zip(plan.stamps.iter().step_by(2)) {
        assert!(
            (Vec3::from_slice(&coarse.plane_u[..3]) - Vec3::from_slice(&fine.plane_u[..3]))
                .length()
                < 2e-5
        );
        assert!(
            (Vec3::from_slice(&coarse.plane_v[..3]) - Vec3::from_slice(&fine.plane_v[..3]))
                .length()
                < 2e-5
        );
    }
}

fn phase_fixture(sizing: BrushSizing) -> (AssetProject, Stroke) {
    let (project, mut stroke) = fixture();
    stroke.reference_resolution = [128, 128];
    stroke.brush.radius = 8.;
    stroke.brush.spacing = 1.;
    let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path else {
        unreachable!()
    };
    path.sizing = sizing;
    if sizing == BrushSizing::Viewport {
        path.view = Some(CapturedBrushView {
            camera: Camera {
                eye: [2., 0., 2.],
                target: [2., 0., 0.],
                up: [0., 1., 0.],
                vertical_fov_degrees: 90.,
                near: 0.1,
                far: 10.,
            },
            viewport: [1024, 256],
        });
    }
    (project, stroke)
}
fn phase_point(triangle: u32, x: f32, pressure: f32) -> SurfaceSample {
    SurfaceSample {
        triangle,
        barycentric: [1. - x / 2., x / 2., 0.],
        pressure,
    }
}
fn assert_phase_positions(plan: &FrameStrokePlan, expected: &[f32]) {
    assert_eq!(plan.stamps.len(), expected.len());
    for (stamp, &x) in plan.stamps.iter().zip(expected) {
        assert!(
            (stamp.point[0] - x).abs() <= 2e-6,
            "{} != {x}",
            stamp.point[0]
        );
        assert_eq!(stamp.point[1], 0.);
    }
}

#[test]
fn new_unit_phase_stationary_pressure_consumes_no_interval() {
    for sizing in [BrushSizing::Viewport, BrushSizing::Texture] {
        let (project, mut stroke) = phase_fixture(sizing);
        stroke.brush.dynamics.size_pressure.enabled = true;
        stroke.brush.dynamics.size_pressure.minimum = 0.;
        stroke.brush.dynamics.size_pressure.exponent = 1.;
        let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path else {
            unreachable!()
        };
        path.points = vec![
            phase_point(0, 0., 1.),
            phase_point(0, 0., 0.5),
            phase_point(0, 0., 0.25),
            phase_point(0, 0.5, 1.),
        ];
        let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
        // Both metrics give an unpressured radius and interval of 1/8 metre.
        assert_phase_positions(&plan, &[0., 0.125, 0.25, 0.375, 0.5]);
        for (stamp, pressure) in plan.stamps.iter().zip([1., 0.4375, 0.625, 0.8125, 1.]) {
            assert!((stamp.point[3] - pressure).abs() < 1e-6);
            assert!((stamp.dynamics[0] - pressure).abs() < 1e-6);
        }
    }
}

#[test]
fn new_unit_phase_component_restart_discards_partial_interval() {
    for sizing in [BrushSizing::Viewport, BrushSizing::Texture] {
        let (mut project, mut stroke) = phase_fixture(sizing);
        let mesh = std::sync::Arc::make_mut(&mut project.mesh);
        let mut vertices = mesh.vertices.clone();
        for vertex in &mut vertices {
            vertex.position[0] += 3.;
        }
        let offset = mesh.vertices.len() as u32;
        mesh.vertices.extend(vertices);
        let mut triangle = mesh.triangles[0].clone();
        triangle.vertices = triangle.vertices.map(|index| index + offset);
        mesh.triangles.push(triangle);
        let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path else {
            unreachable!()
        };
        path.points = vec![
            phase_point(0, 0., 1.),
            phase_point(0, 0.0625, 1.),
            phase_point(1, 0., 1.),
            phase_point(1, 0.375, 1.),
        ];
        let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
        assert_phase_positions(&plan, &[0., 3., 3.125, 3.25, 3.375]);
        assert_ne!(plan.stamps[0].uv[2], plan.stamps[1].uv[2]);
        assert!(
            plan.stamps[1..]
                .iter()
                .all(|stamp| stamp.uv[2] == plan.stamps[1].uv[2])
        );
    }
}

#[test]
fn new_unit_phase_many_short_segments_match_coarse_exact_boundaries() {
    for sizing in [BrushSizing::Viewport, BrushSizing::Texture] {
        let (project, mut stroke) = phase_fixture(sizing);
        let expected: Vec<_> = (0..=8).map(|index| index as f32 / 8.).collect();
        for subdivisions in [1, 256] {
            let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path else {
                unreachable!()
            };
            path.points = (0..=subdivisions)
                .map(|index| phase_point(0, index as f32 / subdivisions as f32, 1.))
                .collect();
            let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
            assert_phase_positions(&plan, &expected);
            assert!(
                plan.stamps
                    .windows(2)
                    .all(|pair| pair[1].point[0] > pair[0].point[0])
            );
        }
    }
}

#[test]
fn new_unit_phase_tiny_residual_at_large_distance_and_bounded_scale_recovery() {
    // The first interval is A=2^20+1/8 metres, but its segment travels L=2^20.
    // The residual phase is exactly 1/(2^23+1). The next metric has interval
    // B=2^30, so its first stamp is L+B/(2^23+1), which rounds to L+128 in f32.
    let large = 1_048_576f32;
    let next_scale = 1_073_741_824f32;
    let mesh = mesh::from_obj(
        format!("v 0 0 0\nv {} 0 0\nv 0 {} 0\nv {next_scale} 0 0\nv 0 {next_scale} 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 4/2 5/3\n", large + 0.125, large + 0.125).as_bytes(),
        "large distance phase",
    ).unwrap();
    let project = AssetProject::new(mesh, [128, 128]).unwrap();
    let (_, mut stroke) = phase_fixture(BrushSizing::Texture);
    stroke.brush.radius = 1.;
    stroke.reference_resolution = [1, 1];
    let StrokePath::SurfaceBrushFrame(path) = &mut stroke.path else {
        unreachable!()
    };
    path.mesh_hash = project.mesh.sha256.clone();
    path.points = vec![
        SurfaceSample {
            triangle: 0,
            barycentric: [1., 0., 0.],
            pressure: 1.,
        },
        SurfaceSample {
            triangle: 1,
            barycentric: [1. - 1. / 1024., 1. / 1024., 0.],
            pressure: 1.,
        },
        SurfaceSample {
            triangle: 1,
            barycentric: [0., 1., 0.],
            pressure: 1.,
        },
    ];
    let plan = plan_frame_stroke(&project, &stroke, &|| false).unwrap();
    let expected = f64::from(large) + f64::from(next_scale) / 8_388_609.;
    assert_eq!(plan.stamps.len(), 2);
    assert_eq!(plan.stamps[0].point[0], 0.);
    assert_eq!(plan.stamps[1].point[0], expected as f32);
    assert!((f64::from(plan.stamps[1].point[0]) - expected).abs() < 0.0625);
    assert!(plan.stamps[1].point[0] > large);

    // At an interval too small to advance f64 accumulated distance, the public
    // owner count guard rejects before replay. Reaching d+step<=d inside the
    // loop would require >2^52 intervals, already beyond its one-million cap.
    let (mut tiny_project, mut tiny_stroke) = phase_fixture(BrushSizing::Texture);
    for vertex in &mut std::sync::Arc::make_mut(&mut tiny_project.mesh).vertices {
        vertex.uv[0] *= 1e20;
        vertex.uv[1] *= 1e20;
    }
    tiny_stroke.brush.radius = 0.01;
    let StrokePath::SurfaceBrushFrame(path) = &mut tiny_stroke.path else {
        unreachable!()
    };
    path.points = vec![phase_point(0, 0., 1.), phase_point(0, 1., 1.)];
    let interval = 0.01f64 * 2. / (128. * f64::from(1e20f32));
    assert!(interval > 0.);
    assert_eq!(1. + interval, 1.);
    let calls = std::cell::Cell::new(0usize);
    let result = plan_frame_stroke(&tiny_project, &tiny_stroke, &|| {
        calls.set(calls.get() + 1);
        assert!(
            calls.get() <= 32,
            "precision rejection must precede unbounded replay"
        );
        false
    });
    let error = result.err().expect("unrepresentable interval must reject");
    assert!(error.contains("one million compiled stamps"), "{error}");
    assert!(error.contains("increase spacing or shorten the stroke"));
    assert!(calls.get() <= 32);
}
