//! Independent pinhole/planar geometry fixtures. No GPU or production picker is
//! used as an oracle: ray-plane intersections below have closed-form answers.
use std::{collections::BTreeMap, sync::Arc};
use texture_workshop::{
    asset::{picking::PickSnapshot, stabilization::*, *},
    pixels::Pixels,
};

#[derive(Clone, Copy)]
struct Panel {
    left: f32,
    right: f32,
    depth_left: f32,
    depth_right: f32,
    material: &'static str,
    mirrored: bool,
}
fn panel(left: f32, right: f32, d0: f32, d1: f32) -> Panel {
    Panel {
        left,
        right,
        depth_left: d0,
        depth_right: d1,
        material: "paint",
        mirrored: false,
    }
}
fn view() -> CapturedBrushView {
    CapturedBrushView {
        camera: geometry::Camera {
            eye: [0., 0., 4.],
            target: [0., 0., 0.],
            up: [0., 1., 0.],
            vertical_fov_degrees: 90.,
            near: 0.01,
            far: 100.,
        },
        viewport: [400, 400],
    }
}
fn project(panels: &[Panel]) -> AssetProject {
    let mut obj = String::new();
    for (i, p) in panels.iter().enumerate() {
        for (pixel, depth, sy) in [
            (p.left, p.depth_left, -0.5),
            (p.right, p.depth_right, -0.5),
            (p.right, p.depth_right, 0.5),
            (p.left, p.depth_left, 0.5),
        ] {
            obj.push_str(&format!(
                "v {} {} {}\n",
                (pixel - 200.) / 200. * depth,
                sy * depth,
                4. - depth
            ));
        }
        let (l, r) = if p.mirrored { (1, 0) } else { (0, 1) };
        obj.push_str(&format!(
            "vt {l} 0\nvt {r} 0\nvt {r} 1\nvt {l} 1\nusemtl {}\n",
            p.material
        ));
        let a = 4 * i + 1;
        let b = a + 1;
        let c = a + 2;
        let d = a + 3;
        obj.push_str(&format!(
            "f {a}/{a} {b}/{b} {c}/{c}\nf {a}/{a} {c}/{c} {d}/{d}\n"
        ));
    }
    AssetProject::new(
        mesh::from_obj(obj.as_bytes(), "analytic mesh").unwrap(),
        [128, 128],
    )
    .unwrap()
}
fn target(project: &AssetProject) -> u64 {
    let material = project
        .mesh
        .materials
        .iter()
        .position(|name| name == "paint")
        .unwrap() as u32;
    project
        .texture_sets
        .iter()
        .find(|set| set.material == material)
        .unwrap()
        .id
}
fn request(project: &AssetProject, start: f32, end: f32) -> StabilizedStrokeRequest {
    StabilizedStrokeRequest {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        reference_resolution: [128, 128],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 4.,
            spacing: 1.,
            ..Default::default()
        },
        clone_offset: [0.; 2],
        settings: LazyMouseSettings {
            distance: 0.25,
            finish: FinishPolicy::Cursor,
            ..Default::default()
        },
        input: RawStrokeInput::Screen {
            points: vec![
                InputPoint {
                    position: [start, 200.],
                    pressure: 1.,
                },
                InputPoint {
                    position: [end, 200.],
                    pressure: 1.,
                },
            ],
            mesh_hash: project.mesh.sha256.clone(),
            view: view(),
            footprint: StabilizedFootprintIntent::Explicit {
                alignment: brush_presets::BrushAlignmentMode::CameraPlane,
                sizing: BrushSizing::Viewport,
                reach: Default::default(),
            },
        },
    }
}
fn prepare(
    project: &AssetProject,
    request: StabilizedStrokeRequest,
) -> Result<Option<Stroke>, String> {
    let snapshot = PickSnapshot::from_scene(project, &BTreeMap::new(), true, 19).unwrap();
    screen::prepare_screen(project, target(project), request, &snapshot, &|| false)
}
fn path(stroke: &Stroke) -> &SurfaceStabilizedPath {
    let StrokePath::SurfaceStabilized(path) = &stroke.path else {
        panic!("expected resolved path")
    };
    path
}
fn close(actual: f32, expected: f64, tolerance: f64) {
    assert!(
        (f64::from(actual) - expected).abs() < tolerance,
        "actual={actual}, expected={expected}"
    );
}
// For projected segment fraction t, reciprocal depth is affine. Endpoint-1
// world weight w=t*d/d1 is the independent rational barycentric answer.
fn expected(p: Panel, pixel: f32) -> ([f64; 3], f64) {
    let t = f64::from((pixel - p.left) / (p.right - p.left));
    let d = 1. / ((1. - t) / f64::from(p.depth_left) + t / f64::from(p.depth_right));
    (
        [(f64::from(pixel) - 200.) / 200. * d, 0., 4. - d],
        t * d / f64::from(p.depth_right),
    )
}
// Straight Cursor gestures must include the initial dab, every four-pixel
// multiple, and the final endpoint when there is a spacing remainder. This
// closed-form sequence does not use the filter, resampler, picker, or planner.
fn expected_cursor_pixels(start: f32, end: f32) -> Vec<[f64; 2]> {
    let start = f64::from(start);
    let end = f64::from(end);
    let full_steps = ((end - start) / 4.).floor() as usize;
    let mut pixels: Vec<_> = (0..=full_steps)
        .map(|index| [start + 4. * index as f64, 200.])
        .collect();
    if pixels.last().unwrap()[0] != end {
        pixels.push([end, 200.]);
    }
    pixels
}
fn check_complete_pixels(saved: &SurfaceStabilizedPath, expected: &[[f64; 2]]) {
    assert_eq!(
        saved.dabs.len(),
        expected.len(),
        "complete independent dab count"
    );
    for (dab, pixel) in saved.dabs.iter().zip(expected) {
        for axis in 0..2 {
            close(dab.pixel[axis], pixel[axis], 2e-4);
        }
    }
}
fn check_geometry(panels: &[Panel], start: f32, end: f32) {
    let project = project(panels);
    let before = serde_json::to_vec(&project).unwrap();
    let request = request(&project, start, end);
    let stroke = prepare(&project, request.clone()).unwrap().unwrap();
    let saved = path(&stroke);
    assert_eq!(
        saved.input,
        match request.input {
            RawStrokeInput::Screen { points, .. } => points,
            _ => unreachable!(),
        }
    );
    assert_eq!(saved.spacing_pixels, 4.);
    let expected_pixels = expected_cursor_pixels(start, end);
    if start == 112. && end == 288. {
        assert_eq!(expected_pixels.len(), 45);
    }
    check_complete_pixels(saved, &expected_pixels);
    // Establish traversal of every intended face before comparing the generated
    // path with its compilation. Endpoint-only or truncated paths cannot pass.
    for face in panels {
        assert!(
            expected_pixels
                .iter()
                .any(|pixel| pixel[0] > f64::from(face.left) + 1e-4
                    && pixel[0] < f64::from(face.right) - 1e-4),
            "fixture must sample every panel interior"
        );
        assert!(
            saved
                .dabs
                .iter()
                .any(|dab| dab.pixel[0] > face.left + 1e-4 && dab.pixel[0] < face.right - 1e-4),
            "generated path must reach every panel interior"
        );
    }
    let plan = brush_geometry::plan_stabilized_stroke(&project, &stroke, &|| false).unwrap();
    assert_eq!(
        plan.stamps.len(),
        saved.dabs.len(),
        "one stamp per saved anchor, never a world chord"
    );
    for (dab, stamp) in saved.dabs.iter().zip(&plan.stamps) {
        let pixel = dab.pixel[0];
        let p = panels
            .iter()
            .find(|p| pixel >= p.left - 1e-4 && pixel <= p.right + 1e-4)
            .unwrap();
        let (position, w) = expected(*p, pixel);
        for axis in 0..3 {
            close(stamp.point[axis], position[axis], 3e-5);
        }
        // Reconstruct directly from authored vertex positions, not surface_point.
        let triangle = &project.mesh.triangles[dab.point.triangle as usize];
        for axis in 0..3 {
            let reconstructed = (0..3)
                .map(|j| {
                    f64::from(project.mesh.vertices[triangle.vertices[j] as usize].position[axis])
                        * f64::from(dab.point.barycentric[j])
                })
                .sum::<f64>();
            assert!((reconstructed - position[axis]).abs() < 3e-5);
        }
        let u = (0..3)
            .map(|j| {
                f64::from(project.mesh.vertices[triangle.vertices[j] as usize].uv[0])
                    * f64::from(dab.point.barycentric[j])
            })
            .sum::<f64>();
        // At a shared projected seam, either incident island is a legitimate
        // picker tie. Check against both analytic incident-face UV answers.
        let uv_error = panels
            .iter()
            .filter(|face| pixel >= face.left - 1e-4 && pixel <= face.right + 1e-4)
            .map(|face| {
                let (_, weight) = expected(*face, pixel);
                (u - if face.mirrored { 1. - weight } else { weight }).abs()
            })
            .fold(f64::INFINITY, f64::min);
        assert!(
            uv_error < 3e-5,
            "saved source UV {u} has no analytic incident-face answer (first weight {w})"
        );
    }
    // Serialization/replay carries anchors as authority and consumes each once.
    let restored: Stroke = serde_json::from_slice(&serde_json::to_vec(&stroke).unwrap()).unwrap();
    let replay = brush_geometry::plan_stabilized_stroke(&project, &restored, &|| false).unwrap();
    assert_eq!(
        plan.stamps.iter().map(|s| s.point).collect::<Vec<_>>(),
        replay.stamps.iter().map(|s| s.point).collect::<Vec<_>>()
    );
    assert_eq!(
        serde_json::to_vec(&project).unwrap(),
        before,
        "pure preparation must not author into input"
    );
}

#[test]
fn oblique_plane_saved_anchors_match_rational_pinhole_intersections() {
    check_geometry(&[panel(100., 300., 2., 5.)], 112., 288.);
}
#[test]
fn folded_and_u_fold_sheets_emit_direct_surface_dabs_without_world_chords() {
    check_geometry(
        &[panel(100., 200., 2., 4.), panel(200., 300., 4., 2.)],
        112.,
        288.,
    );
    check_geometry(
        &[
            panel(100., 160., 2., 4.),
            panel(160., 240., 4., 4.),
            panel(240., 300., 4., 2.),
        ],
        112.,
        288.,
    );
}
#[test]
fn faceted_cylinder_anchors_use_each_face_and_seam_mirrored_uvs() {
    // Cylinder around y: x=sin(theta), z=cos(theta), eye z=4.
    let angles = [-60f32, -30., 0., 30., 60.];
    let endpoints = angles.map(|degrees| {
        let a = degrees.to_radians();
        let depth = 4. - a.cos();
        (200. + 200. * a.sin() / depth, depth)
    });
    let panels: Vec<_> = endpoints
        .windows(2)
        .enumerate()
        .map(|(i, p)| {
            let mut face = panel(p[0].0, p[1].0, p[0].1, p[1].1);
            face.mirrored = i % 2 == 1;
            face
        })
        .collect();
    let start = endpoints[0].0 + 2.;
    let end = endpoints[4].0 - 2.;
    let expected_pixels = expected_cursor_pixels(start, end);
    assert_eq!(expected_pixels.len(), 25);
    // Twenty-three full four-pixel intervals followed by the independent
    // remainder endpoint, rather than an inferred count from generated dabs.
    assert_eq!(expected_pixels[23][0], f64::from(start) + 92.);
    assert_eq!(expected_pixels[24][0], f64::from(end));
    let remainder = f64::from(end) - f64::from(start) - 92.;
    assert!(remainder > 0. && remainder < 4.);
    check_geometry(&panels, start, end);
}
#[test]
fn leading_wrong_material_is_skipped_but_later_wrong_material_rejects_atomically() {
    let mut wrong = panel(100., 180., 1., 3.);
    wrong.material = "other";
    let project = project(&[wrong, panel(180., 300., 2., 2.)]);
    let before = serde_json::to_vec(&project).unwrap();
    let mut req = request(&project, 120., 280.);
    if let RawStrokeInput::Screen { footprint, .. } = &mut req.input {
        *footprint = StabilizedFootprintIntent::Explicit {
            alignment: brush_presets::BrushAlignmentMode::FixedPlane,
            sizing: BrushSizing::Viewport,
            reach: Default::default(),
        };
    }
    let stroke = prepare(&project, req).unwrap().unwrap();
    close(path(&stroke).dabs[0].pixel[0], 180., 0.251);
    let StabilizedFootprint::Explicit {
        alignment: BrushAlignment::FixedPlane { frame },
        ..
    } = &path(&stroke).footprint
    else {
        panic!("first accepted hit must capture Fixed frame")
    };
    assert_eq!(
        frame.normal,
        [0., 0., 1.],
        "leading oblique wrong-target hits must not capture the frame"
    );
    let rejected = prepare(&project, request(&project, 280., 120.)).unwrap_err();
    assert!(rejected.contains("selected material"), "{rejected}");
    assert!(
        prepare(&project, request(&project, 120., 150.))
            .unwrap()
            .is_none()
    );
    assert_eq!(serde_json::to_vec(&project).unwrap(), before);
}
#[test]
fn quarter_pixel_visibility_checks_reject_thin_occluder_but_document_sub_lattice_gap() {
    let expected_pixels = expected_cursor_pixels(120., 280.);
    assert_eq!(expected_pixels.len(), 41);
    // First prove the full unobstructed sequence independently. The nearer
    // half-pixel blocker below sits strictly between marks at x=200 and 204.
    let clear_project = project(&[panel(100., 300., 2., 2.)]);
    let clear_stroke = prepare(&clear_project, request(&clear_project, 120., 280.))
        .unwrap()
        .unwrap();
    check_complete_pixels(path(&clear_stroke), &expected_pixels);
    for (left, right, detected) in [(201., 201.5, true), (200.10, 200.15, false)] {
        assert!(
            expected_pixels
                .iter()
                .all(|pixel| pixel[0] < f64::from(left) || pixel[0] > f64::from(right)),
            "no emitted dab may touch the blocker"
        );
        let mut blocker = panel(left, right, 1., 1.);
        blocker.material = "other";
        let project = project(&[panel(100., 300., 2., 2.), blocker]);
        let result = prepare(&project, request(&project, 120., 280.));
        if detected {
            let error = result.unwrap_err();
            assert!(error.contains("selected material"), "{error}");
        } else {
            let stroke = result
                .unwrap()
                .expect("sub-.25 gap is a specified approximation");
            check_complete_pixels(path(&stroke), &expected_pixels);
        }
    }
}
#[test]
fn opacity_hole_reveals_back_sheet_instead_of_interpolating_through_air() {
    let mut front = panel(100., 300., 1., 1.);
    front.material = "transparent";
    let project = project(&[front, panel(100., 300., 3., 3.)]);
    let maps = project
        .texture_sets
        .iter()
        .map(|set| {
            // Eight texel columns: a fully transparent two-column hole in the
            // foreground, including the complete bilinear support of u=.45..55.
            let data = (0..8)
                .flat_map(|_| {
                    (0..8).flat_map(|x| {
                        let alpha = if set.id == target(&project) || !(3..=4).contains(&x) {
                            1.
                        } else {
                            0.
                        };
                        [alpha; 4]
                    })
                })
                .collect();
            (
                set.id,
                Arc::new(evaluator::EvaluatedSet {
                    texture_set_id: set.id,
                    resolution: [8, 8],
                    maps: BTreeMap::from([(
                        Channel::Opacity,
                        Arc::new(Pixels::new(8, 8, 4, data).unwrap()),
                    )]),
                }),
            )
        })
        .collect();
    let snapshot = PickSnapshot::from_scene(&project, &maps, false, 23).unwrap();
    let stroke = screen::prepare_screen(
        &project,
        target(&project),
        request(&project, 190., 210.),
        &snapshot,
        &|| false,
    )
    .unwrap()
    .unwrap();
    let plan = brush_geometry::plan_stabilized_stroke(&project, &stroke, &|| false).unwrap();
    assert!(plan.stamps.iter().all(|s| (s.point[2] - 1.).abs() < 1e-6));
    assert!(
        screen::prepare_screen(
            &project,
            target(&project),
            request(&project, 140., 150.),
            &snapshot,
            &|| false
        )
        .unwrap()
        .is_none()
    );
    assert!(
        screen::prepare_screen(
            &project,
            target(&project),
            request(&project, 200., 150.),
            &snapshot,
            &|| false
        )
        .is_err()
    );
    let opaque = PickSnapshot::from_scene(&project, &BTreeMap::new(), true, 24).unwrap();
    assert!(
        screen::prepare_screen(
            &project,
            target(&project),
            request(&project, 120., 280.),
            &opaque,
            &|| false
        )
        .unwrap()
        .is_none()
    );
}
#[test]
fn exact_projected_spacing_limits_are_inclusive_and_never_clamped() {
    let project = project(&[panel(100., 300., 3.125, 3.125)]);
    for (radius, spacing, expected) in [
        (1., 0.25, Some(0.25)),
        (8192., 4., Some(32768.)),
        (1., 0.249, None),
    ] {
        let mut req = request(&project, 200., 200.);
        req.brush.radius = radius;
        req.brush.spacing = spacing;
        let result = prepare(&project, req);
        if let Some(expected) = expected {
            assert_eq!(path(&result.unwrap().unwrap()).spacing_pixels, expected);
        } else {
            assert!(result.is_err(), "out of range spacing must reject");
        }
    }
    // Object radius 513 is valid; at depth 3.125 the independent projection
    // scale is 200/3.125=64, so the requested step is 32832 (>32768).
    let mut req = request(&project, 200., 200.);
    req.brush.radius = 513.;
    if let RawStrokeInput::Screen { footprint, .. } = &mut req.input {
        *footprint = StabilizedFootprintIntent::Explicit {
            alignment: brush_presets::BrushAlignmentMode::CameraPlane,
            sizing: BrushSizing::Object,
            reach: Default::default(),
        };
    }
    let error = prepare(&project, req).unwrap_err();
    assert!(error.contains("Projected brush spacing"), "{error}");
}
#[test]
fn cancellation_of_screen_preparation_and_replay_leaves_inputs_unchanged() {
    let project = project(&[panel(100., 300., 2., 4.)]);
    let before = serde_json::to_vec(&project).unwrap();
    let req = request(&project, 120., 280.);
    let request_before = req.clone();
    let snapshot = PickSnapshot::from_scene(&project, &BTreeMap::new(), true, 31).unwrap();
    assert!(
        screen::prepare_screen(&project, target(&project), req, &snapshot, &|| true)
            .unwrap_err()
            .contains("cancel")
    );
    let stroke = prepare(&project, request_before.clone()).unwrap().unwrap();
    assert!(
        brush_geometry::plan_stabilized_stroke(&project, &stroke, &|| true)
            .unwrap_err()
            .contains("cancel")
    );
    assert_eq!(serde_json::to_vec(&project).unwrap(), before);
    assert_eq!(
        path(&stroke).input,
        match request_before.input {
            RawStrokeInput::Screen { points, .. } => points,
            _ => unreachable!(),
        }
    );
}

#[test]
fn oblique_tangent_object_spacing_uses_unpressured_first_hit_projected_minor_axis() {
    let project = project(&[panel(100., 300., 2., 5.)]);
    let mut req = request(&project, 280., 280.);
    req.brush.radius = 0.125;
    req.brush.spacing = 2.;
    req.brush.size_jitter = 0.75;
    if let RawStrokeInput::Screen {
        points, footprint, ..
    } = &mut req.input
    {
        for point in points {
            point.pressure = 0.25;
        }
        *footprint = StabilizedFootprintIntent::Explicit {
            alignment: brush_presets::BrushAlignmentMode::TangentPlane,
            sizing: BrushSizing::Object,
            reach: Default::default(),
        };
    }
    let stroke = prepare(&project, req).unwrap().unwrap();
    // The world plane spans xz by (3.5,-3), so its unit xz tangent
    // is (7,-6)/sqrt(85). At q=.4 the projected horizontal differential
    // is focal/depth*(7-6q)/sqrt(85), the smaller of the two axes.
    // Orthogonal y has focal/depth. Neither pressure nor jitter enters.
    let depth = 1. / (0.1 / 2. + 0.9 / 5.);
    let expected = 0.125 * 2. * 200. / depth * (7. - 6. * 0.4) / 85f64.sqrt();
    close(path(&stroke).spacing_pixels, expected, 2e-4);
}

#[test]
fn exact_edge_on_tangent_minor_axis_rejects_with_projected_spacing_recovery() {
    // A saved source on x=0 is valid geometry but the tangent disc in yz
    // projects to one screen line from an eye on x=0: sigma_min=0 exactly.
    let project = AssetProject::new(
        mesh::from_obj(
            b"v 0 -1 0\nv 0 1 0\nv 0 0 2\nvt 0 0\nvt 1 0\nvt 0.5 1\nf 1/1 2/2 3/3\n",
            "edge-on",
        )
        .unwrap(),
        [128, 128],
    )
    .unwrap();
    let stroke = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [128, 128],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 0.125,
            spacing: 1.,
            ..Default::default()
        },
        clone_offset: [0.; 2],
        path: StrokePath::SurfaceStabilized(SurfaceStabilizedPath {
            settings: Default::default(),
            mesh_hash: project.mesh.sha256.clone(),
            view: view(),
            footprint: StabilizedFootprint::Explicit {
                alignment: BrushAlignment::TangentPlane,
                sizing: BrushSizing::Object,
                reach: Default::default(),
            },
            spacing_pixels: 1.,
            input: vec![InputPoint {
                position: [200., 200.],
                pressure: 1.,
            }],
            dabs: vec![SurfaceDab {
                point: SurfaceSample {
                    triangle: 0,
                    barycentric: [0.25, 0.25, 0.5],
                    pressure: 1.,
                },
                pixel: [200., 200.],
                direction: [0.; 3],
                source: SourceLocation::Initial { index: 0 },
                component_restart: true,
            }],
        }),
    };
    let error = brush_geometry::stabilized_spacing_pixels(&project, &stroke).unwrap_err();
    assert!(error.contains("Projected brush spacing"), "{error}");
}
