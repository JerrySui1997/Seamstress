use serde_json::json;
use texture_workshop::asset::StrokePath;

#[test]
fn resolved_uv_tag_has_strict_authoritative_dabs() {
    let wire = json!({"space":"uv_stabilized","settings":{"algorithm":"lazy_mouse_v1","distance":2,"finish":"stop"},"input":[{"position":[0,0],"pressure":1}],"dabs":[{"point":[0,0,1],"direction":[0,0],"source":{"type":"initial","index":0}}]});
    assert!(
        serde_json::from_value::<StrokePath>(wire.clone()).is_ok(),
        "resolved UV dabs must be an authored path"
    );
    let mut invalid = wire;
    invalid["dabs"][0]["unexpected"] = json!(true);
    assert!(serde_json::from_value::<StrokePath>(invalid).is_err());
}

use texture_workshop::asset::stabilization::{
    FinishPolicy, InputPoint, LazyMouseSettings, LazyMouseState,
};
fn input(x: f32, y: f32, pressure: f32) -> InputPoint {
    InputPoint {
        position: [x, y],
        pressure,
    }
}
fn filtered(
    points: &[InputPoint],
    finish: FinishPolicy,
    preview_every: usize,
) -> Vec<texture_workshop::asset::stabilization::FilterPoint> {
    let mut state = LazyMouseState::new(LazyMouseSettings {
        distance: 2.,
        finish,
        ..Default::default()
    })
    .unwrap();
    let mut output = Vec::new();
    for (index, &point) in points.iter().enumerate() {
        state
            .push(point, &|| false, &mut |point| {
                output.push(point);
                Ok(())
            })
            .unwrap();
        if index % preview_every == 0 {
            state.preview();
        }
    }
    state
        .end(&|| false, &mut |point| {
            output.push(point);
            Ok(())
        })
        .unwrap();
    output
}
#[test]
fn canonical_filter_straight_reversal_corner_and_cursor_have_independent_endpoints() {
    let straight = [input(0., 0., 1.), input(10., 0., 1.)];
    assert_eq!(
        filtered(&straight, FinishPolicy::Stop, 1)
            .last()
            .unwrap()
            .position,
        [8., 0.]
    );
    assert_eq!(
        filtered(&straight, FinishPolicy::Cursor, 1)
            .last()
            .unwrap()
            .position,
        [10., 0.]
    );
    let reverse = [input(0., 0., 1.), input(10., 0., 1.), input(0., 0., 1.)];
    assert_eq!(
        filtered(&reverse, FinishPolicy::Stop, 1)
            .last()
            .unwrap()
            .position,
        [2., 0.]
    );
    let corner = [input(0., 0., 1.), input(4., 0., 1.), input(4., 0.25, 1.)];
    let actual = filtered(&corner, FinishPolicy::Stop, 1)
        .last()
        .unwrap()
        .position;
    let expected = [4. - 16. / 65f64.sqrt(), 0.25 - 2. / 65f64.sqrt()];
    for axis in 0..2 {
        assert!((actual[axis] - expected[axis]).abs() < 1e-14);
    }
}
#[test]
fn canonical_filter_preview_batch_partitions_preserve_committed_output() {
    let points = [
        input(0., 0., 1.),
        input(0.1, 0., 0.5),
        input(1.7, 0.5, 0.25),
        input(4., 2., 1.),
        input(4., 2., 0.75),
        input(5.1, 3., 0.5),
    ];
    let expected = filtered(&points, FinishPolicy::Cursor, usize::MAX);
    for boundary in 1..=points.len() {
        assert_eq!(filtered(&points, FinishPolicy::Cursor, boundary), expected);
    }
}
#[test]
fn canonical_filter_stationary_pressure_updates_without_extra_motion() {
    let points = [input(0., 0., 1.), input(0., 0., 0.25), input(4., 0., 1.)];
    let actual = filtered(&points, FinishPolicy::Stop, 1);
    assert_eq!(actual.len(), 17);
    assert_eq!(actual[1].pressure, 0.296875);
    assert_eq!(actual.last().unwrap().position, [2., 0.]);
}

#[test]
fn ordinary_uv_corners_finish_at_cursor_despite_roundoff_at_the_trailing_boundary() {
    use texture_workshop::asset::{Brush, stabilization::prepare_uv};
    // Native pointer coordinates can round either way on conversion to UVs.
    // An endpoint on the trailing circle must not turn this ordinary gesture
    // into an unrepresentable-motion error.
    for offset in [-1i32, 0, 1] {
        let uv =
            |value: f32| f32::from_bits((i64::from(value.to_bits()) + i64::from(offset)) as u32);
        let points = vec![
            input(uv(0.2), uv(0.45), 0.4),
            input(uv(0.45), uv(0.6), 0.7),
            input(uv(0.7), uv(0.45), 0.8),
            input(uv(0.7), uv(0.45), 0.8),
        ];
        for finish in [FinishPolicy::Stop, FinishPolicy::Cursor] {
            let path = prepare_uv(
                LazyMouseSettings {
                    distance: 2.,
                    finish,
                    ..Default::default()
                },
                points.clone(),
                [128, 128],
                &Brush::default(),
                &|| false,
            )
            .expect("A finite ordinary corner must prepare successfully");
            assert!(!path.dabs.is_empty());
            assert!(
                path.dabs
                    .iter()
                    .all(|dab| dab.point.iter().all(|v| v.is_finite()))
            );
            if finish == FinishPolicy::Cursor {
                let last = points.last().unwrap();
                assert_eq!(
                    path.dabs.last().unwrap().point,
                    [last.position[0], last.position[1], last.pressure]
                );
            }
        }
    }
}

#[test]
fn enabled_stabilization_has_a_strict_version_three_portable_envelope() {
    use texture_workshop::asset::brush_presets::BrushToolSettings;
    let mut wire = serde_json::to_value(BrushToolSettings::default()).unwrap();
    wire["stabilization"] = json!({"algorithm":"lazy_mouse_v1","uv_distance":23.0,"screen_distance":47.0,"finish":"cursor"});
    let settings: BrushToolSettings =
        serde_json::from_value(wire.clone()).expect("enabled portable intent must decode");
    assert_eq!(settings.envelope_version(), 3);
    assert_eq!(serde_json::to_value(settings).unwrap(), wire);
}

#[test]
fn off_stabilization_preserves_old_wire_and_all_footprint_versions() {
    use texture_workshop::asset::{
        BrushSizing,
        brush_presets::{BrushAlignmentMode, BrushFootprint, BrushToolSettings},
    };
    for footprint in [
        BrushFootprint::Legacy,
        BrushFootprint::Mesh {
            alignment: BrushAlignmentMode::TangentPlane,
            sizing: BrushSizing::Object,
        },
        BrushFootprint::Mesh {
            alignment: BrushAlignmentMode::FixedPlane,
            sizing: BrushSizing::Viewport,
        },
        BrushFootprint::Mesh {
            alignment: BrushAlignmentMode::CameraPlane,
            sizing: BrushSizing::Texture,
        },
    ] {
        let mut settings = BrushToolSettings {
            footprint,
            ..Default::default()
        };
        let before = serde_json::to_vec(&settings).unwrap();
        let version = settings.envelope_version();
        settings.stabilization.uv_distance = 23.;
        settings.stabilization.screen_distance = 47.;
        settings.stabilization.finish = FinishPolicy::Cursor;
        assert_eq!(serde_json::to_vec(&settings).unwrap(), before);
        assert_eq!(settings.envelope_version(), version);
        settings.stabilization.enabled = true;
        assert_eq!(settings.envelope_version(), 3);
        let wire = serde_json::to_value(&settings).unwrap();
        assert_eq!(
            serde_json::from_value::<BrushToolSettings>(wire.clone()).unwrap(),
            settings
        );
        for invalid in [
            json!(null),
            json!({"algorithm":"lazy_mouse_v2","uv_distance":23,"screen_distance":47,"finish":"cursor"}),
            json!({"algorithm":"lazy_mouse_v1","uv_distance":0.24,"screen_distance":47,"finish":"cursor"}),
            json!({"algorithm":"lazy_mouse_v1","uv_distance":23,"screen_distance":513,"finish":"cursor"}),
            json!({"algorithm":"lazy_mouse_v1","uv_distance":23,"screen_distance":47,"finish":"cursor","enabled":true}),
        ] {
            let mut rejected = wire.clone();
            rejected["stabilization"] = invalid;
            assert!(serde_json::from_value::<BrushToolSettings>(rejected).is_err());
        }
    }
}

#[test]
fn canonical_filter_non_square_uv_scaling_retains_raw_f32_precision() {
    let mut filter = LazyMouseState::new_scaled(
        LazyMouseSettings {
            distance: 2.,
            ..Default::default()
        },
        [10., 20.],
    )
    .unwrap();
    let mut points = Vec::new();
    for point in [input(0., 0., 1.), input(0., 1., 1.)] {
        filter
            .push(point, &|| false, &mut |p| {
                points.push(p);
                Ok(())
            })
            .unwrap();
    }
    filter
        .end(&|| false, &mut |p| {
            points.push(p);
            Ok(())
        })
        .unwrap();
    assert_eq!(points.last().unwrap().position, [0., 18.]);
    let mut precise =
        LazyMouseState::new_scaled(LazyMouseSettings::default(), [8191., 4093.]).unwrap();
    let first = input(0.1234567, 0.2345678, 1.);
    precise
        .push(first, &|| false, &mut |p| {
            assert_eq!(
                p.position,
                [
                    f64::from(first.position[0]) * 8191.,
                    f64::from(first.position[1]) * 4093.
                ]
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn uv_preparation_spacing_and_finish_match_straight_line_goldens() {
    use texture_workshop::asset::{Brush, stabilization::prepare_uv};
    let brush = Brush {
        radius: 3.,
        spacing: 1.,
        ..Default::default()
    };
    for (finish, expected) in [
        (FinishPolicy::Stop, vec![0., 0.3, 0.6]),
        (FinishPolicy::Cursor, vec![0., 0.3, 0.6, 0.9, 1.]),
    ] {
        let path = prepare_uv(
            LazyMouseSettings {
                distance: 2.,
                finish,
                ..Default::default()
            },
            vec![input(0., 0., 1.), input(1., 0., 1.)],
            [10, 20],
            &brush,
            &|| false,
        )
        .unwrap();
        assert_eq!(
            path.dabs.iter().map(|dab| dab.point[0]).collect::<Vec<_>>(),
            expected
        );
        assert!(path.dabs.iter().all(|dab| dab.point[1] == 0.));
    }
}
#[test]
fn uv_preparation_preserves_sub_lattice_density_and_rejects_overflow() {
    use texture_workshop::asset::{Brush, stabilization::prepare_uv};
    let settings = LazyMouseSettings {
        distance: 0.25,
        ..Default::default()
    };
    let brush = Brush {
        radius: 0.01,
        spacing: 0.01,
        ..Default::default()
    };
    let path = prepare_uv(
        settings,
        vec![input(0., 0., 1.), input(0.5, 0., 1.)],
        [1, 1],
        &brush,
        &|| false,
    )
    .unwrap();
    assert_eq!(path.dabs.len(), 2501);
    let step = f64::from(0.01f32) * f64::from(0.01f32);
    for (index, dab) in path.dabs.iter().enumerate() {
        assert!((f64::from(dab.point[0]) - index as f64 * step).abs() < 2e-8);
    }
    let error = prepare_uv(
        settings,
        vec![input(0., 0., 1.), input(1., 0., 1.)],
        [100, 100],
        &brush,
        &|| false,
    )
    .unwrap_err();
    assert!(error.contains("dab limit"), "{error}");
    assert!(
        prepare_uv(settings, vec![input(0., 0., 1.)], [1, 1], &brush, &|| true)
            .unwrap_err()
            .contains("cancelled")
    );
}

#[test]
fn uv_cursor_tail_uses_final_stationary_pressure_update() {
    use texture_workshop::asset::{Brush, stabilization::prepare_uv};
    let brush = Brush {
        radius: 3.,
        spacing: 1.,
        ..Default::default()
    };
    let path = prepare_uv(
        LazyMouseSettings {
            distance: 2.,
            finish: FinishPolicy::Cursor,
            ..Default::default()
        },
        vec![input(0., 0., 1.), input(1., 0., 1.), input(1., 0., 0.25)],
        [10, 10],
        &brush,
        &|| false,
    )
    .unwrap();
    assert_eq!(path.dabs.len(), 5);
    assert_eq!(path.dabs[3].point, [0.9, 0., 0.25]);
    assert_eq!(path.dabs[4].point, [1., 0., 0.25]);
}

#[test]
fn preview_worker_matches_filter_without_owner_traversal_and_rejects_reused_ids() {
    use texture_workshop::asset::stabilization::preview::PreviewWorker;
    let worker = PreviewWorker::new();
    let settings = LazyMouseSettings {
        distance: 2.,
        ..Default::default()
    };
    worker.begin(1, settings, [1., 1.]).unwrap();
    worker
        .push(1, vec![input(0., 0., 1.), input(3.1, 0., 0.5)])
        .unwrap();
    worker.push(1, vec![input(10., 0., 1.)]).unwrap();
    worker.end(1).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some(update) = worker.poll() {
            assert_eq!(update.gesture_id, 1);
            if update.finished {
                assert_eq!(update.result.unwrap().unwrap().position, [8., 0.]);
                break;
            }
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(worker.begin(1, settings, [1., 1.]).is_err());
    worker.begin(2, settings, [1., 1.]).unwrap();
    assert!(worker.push(2, vec![input(0., 0., 1.); 100_001]).is_err());
    worker.cancel(2);
}

fn resolved_surface_fixture(
    alignment: texture_workshop::asset::BrushAlignment,
    sizing: Option<texture_workshop::asset::BrushSizing>,
) -> (
    texture_workshop::asset::AssetProject,
    texture_workshop::asset::Stroke,
) {
    use texture_workshop::asset::stabilization::*;
    use texture_workshop::asset::*;
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 2 0 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "resolved plane",
    )
    .unwrap();
    let project = AssetProject::new(mesh, [128, 128]).unwrap();
    let view = CapturedBrushView {
        camera: geometry::Camera {
            eye: [0., 0., 1.],
            target: [0., 0., 0.],
            up: [0., 1., 0.],
            vertical_fov_degrees: 90.,
            near: 0.1,
            far: 10.,
        },
        viewport: [800, 400],
    };
    let footprint = match sizing {
        Some(sizing) => StabilizedFootprint::Explicit {
            alignment,
            sizing,
            reach: Default::default(),
        },
        None => StabilizedFootprint::Legacy {
            radius_world: 0.2,
            reach: Default::default(),
        },
    };
    let radius = if sizing == Some(BrushSizing::Object) {
        0.2
    } else {
        16.
    };
    let mut stroke = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [160, 320],
        mode: PaintMode::Paint,
        brush: Brush {
            radius,
            spacing: 0.25,
            ..Default::default()
        },
        clone_offset: [0.; 2],
        path: StrokePath::SurfaceStabilized(SurfaceStabilizedPath {
            settings: Default::default(),
            mesh_hash: project.mesh.sha256.clone(),
            view,
            footprint,
            spacing_pixels: 1.,
            input: vec![input(400., 200., 1.), input(450., 200., 1.)],
            dabs: vec![
                SurfaceDab {
                    point: SurfaceSample {
                        triangle: 0,
                        barycentric: [0.5, 0.25, 0.25],
                        pressure: 1.,
                    },
                    pixel: [500., 100.],
                    direction: [1., 0., 0.],
                    source: SourceLocation::Initial { index: 0 },
                    component_restart: true,
                },
                SurfaceDab {
                    point: SurfaceSample {
                        triangle: 0,
                        barycentric: [0.5, 0.25, 0.25],
                        pressure: 1.,
                    },
                    pixel: [500., 100.],
                    direction: [1., 0., 0.],
                    source: SourceLocation::Input {
                        segment: 0,
                        fraction: 0.5,
                    },
                    component_restart: false,
                },
                SurfaceDab {
                    point: SurfaceSample {
                        triangle: 0,
                        barycentric: [0.25, 0.5, 0.25],
                        pressure: 1.,
                    },
                    pixel: [600., 100.],
                    direction: [1., 0., 0.],
                    source: SourceLocation::Input {
                        segment: 0,
                        fraction: 1.,
                    },
                    component_restart: false,
                },
            ],
        }),
    };
    let spacing = brush_geometry::stabilized_spacing_pixels(&project, &stroke).unwrap();
    if let StrokePath::SurfaceStabilized(path) = &mut stroke.path {
        path.spacing_pixels = spacing;
    }
    (project, stroke)
}
#[test]
fn direct_surface_dabs_cover_legacy_and_nine_cells_without_chord_resampling() {
    use texture_workshop::asset::*;
    for alignment in [
        BrushAlignment::TangentPlane,
        BrushAlignment::FixedPlane {
            frame: ObjectPlaneFrame {
                tangent: [1., 0., 0.],
                bitangent: [0., 1., 0.],
                normal: [0., 0., 1.],
            },
        },
        BrushAlignment::CameraPlane,
    ] {
        for sizing in [
            None,
            Some(BrushSizing::Object),
            Some(BrushSizing::Viewport),
            Some(BrushSizing::Texture),
        ] {
            let (project, stroke) = resolved_surface_fixture(alignment.clone(), sizing);
            project
                .validate_strokes(std::slice::from_ref(&stroke))
                .unwrap();
            let plan =
                brush_geometry::plan_stabilized_stroke(&project, &stroke, &|| false).unwrap();
            assert_eq!(plan.stamps.len(), 3);
            assert_eq!(plan.stamps[0].point, plan.stamps[1].point);
            assert_eq!(&plan.stamps[2].point[..3], &[1., 0.5, 0.]);
            let StrokePath::SurfaceStabilized(path) = &stroke.path else {
                unreachable!()
            };
            let expected = match sizing {
                Some(BrushSizing::Viewport) => 4.,
                Some(BrushSizing::Texture) => 5.,
                _ => 10.,
            };
            assert!(
                (path.spacing_pixels - expected).abs() < 2e-6,
                "{:?} {:?}: {}",
                alignment,
                sizing,
                path.spacing_pixels
            );
            let mut tampered = stroke.clone();
            if let StrokePath::SurfaceStabilized(path) = &mut tampered.path {
                path.spacing_pixels += 0.01;
            }
            assert!(project.validate_strokes(&[tampered]).is_err());
        }
    }
}

#[test]
fn numeric_filter_rejects_scaled_overflow_before_emitting() {
    let mut state = LazyMouseState::new_scaled(Default::default(), [f64::MAX, 1.]).unwrap();
    let mut count = 0;
    let result = state.push(input(2., 0., 1.), &|| false, &mut |_| {
        count += 1;
        Ok(())
    });
    assert!(
        result.is_err(),
        "A finite input can overflow its selected metric"
    );
    assert_eq!(count, 0);
}

#[test]
fn numeric_filter_rejects_unrepresentable_lattice_positions_without_partial_density() {
    let start = 1e20f32;
    let end = f32::from_bits(start.to_bits() + 1);
    let mut state = LazyMouseState::new(LazyMouseSettings {
        distance: 0.25,
        ..Default::default()
    })
    .unwrap();
    state
        .push(input(start, 0., 1.), &|| false, &mut |_| Ok(()))
        .unwrap();
    let mut count = 0;
    let result = state.push(input(end, 0., 1.), &|| false, &mut |_| {
        count += 1;
        Ok(())
    });
    assert!(result.is_err());
    assert_eq!(
        count, 0,
        "The first quarter-unit coordinate cannot advance at this origin"
    );
}

#[test]
fn resolved_uv_source_bounds_remain_strict_when_dabs_are_authoritative() {
    use texture_workshop::asset::{BrushAlignment, StrokePath, stabilization::*};
    let (project, mut stroke) = resolved_surface_fixture(BrushAlignment::TangentPlane, None);
    let path = prepare_uv(
        Default::default(),
        vec![input(0.5, 0.5, 1.)],
        [128, 128],
        &stroke.brush,
        &|| false,
    )
    .unwrap();
    stroke.path = StrokePath::UvStabilized(path);
    project
        .validate_strokes(std::slice::from_ref(&stroke))
        .unwrap();
    let StrokePath::UvStabilized(path) = &mut stroke.path else {
        unreachable!()
    };
    path.input[0].position[0] = -0.25;
    assert!(
        project.validate_strokes(&[stroke]).is_err(),
        "Saved UV provenance must use valid reference UV input"
    );
}

#[test]
fn tiny_positive_pressure_survives_filter_and_saved_uv_screen_endpoints() {
    use asset::stabilization::*;
    use texture_workshop::asset::{self, Brush, BrushAlignment, BrushSizing};
    for pressure in [1e-8f32, 1e-30, 1e-40] {
        let settings = LazyMouseSettings {
            distance: 0.25,
            ..Default::default()
        };
        let mut state = LazyMouseState::new(settings).unwrap();
        let mut output = Vec::new();
        for point in [input(0., 0., 1.), input(1., 0., pressure)] {
            state
                .push(point, &|| false, &mut |p| {
                    output.push(p);
                    Ok(())
                })
                .unwrap();
        }
        state
            .end(&|| false, &mut |p| {
                output.push(p);
                Ok(())
            })
            .unwrap();
        assert_eq!(output.last().unwrap().position, [0.75, 0.]);
        assert_eq!(
            output.last().unwrap().pressure.to_bits(),
            pressure.to_bits(),
            "filter {pressure}"
        );
        let mut brush = Brush {
            radius: 1.,
            spacing: 0.25,
            ..Default::default()
        };
        // Keep the spatial metric representable independently of tiny source pressure.
        brush.dynamics.size_pressure.enabled = false;
        let uv = prepare_uv(
            settings,
            vec![input(0., 0., 1.), input(1., 0., pressure)],
            [1, 1],
            &brush,
            &|| false,
        )
        .unwrap();
        assert_eq!(uv.dabs.last().unwrap().point, [0.75, 0., pressure]);
        let (project, saved) =
            resolved_surface_fixture(BrushAlignment::CameraPlane, Some(BrushSizing::Viewport));
        let StrokePath::SurfaceStabilized(path) = saved.path else {
            unreachable!()
        };
        let snapshot =
            asset::picking::PickSnapshot::from_scene(&project, &Default::default(), true, 0)
                .unwrap();
        let request = StabilizedStrokeRequest {
            protection: None,
            particles: None,
            sampling: None,
            projector: None,
            reference_resolution: [128, 128],
            mode: asset::PaintMode::Paint,
            brush,
            clone_offset: [0.; 2],
            settings,
            input: RawStrokeInput::Screen {
                points: vec![input(500., 100., 1.), input(501., 100., pressure)],
                mesh_hash: project.mesh.sha256.clone(),
                view: path.view,
                footprint: StabilizedFootprintIntent::Explicit {
                    alignment: asset::brush_presets::BrushAlignmentMode::CameraPlane,
                    sizing: BrushSizing::Viewport,
                    reach: Default::default(),
                },
            },
        };
        let stroke = screen::prepare_screen(
            &project,
            project.texture_sets[0].id,
            request,
            &snapshot,
            &|| false,
        )
        .unwrap()
        .unwrap();
        let StrokePath::SurfaceStabilized(path) = stroke.path else {
            unreachable!()
        };
        assert_eq!(path.dabs.last().unwrap().pixel, [500.75, 100.]);
        assert_eq!(
            path.dabs.last().unwrap().point.pressure.to_bits(),
            pressure.to_bits(),
            "screen {pressure}"
        );
    }
}

#[test]
fn combined_filter_and_dab_work_rejects_before_individual_record_limits() {
    use texture_workshop::asset::{Brush, stabilization::prepare_uv};
    // 30 segments *8192*4 =983040 lattice samples, below one million.
    // Radius4/spacing1 yields fewer than61441 dabs, below100000.
    // Source scans, resampling and validation must share the traversal bound.
    let points = (0..=30).map(|i| input((i % 2) as f32, 0., 1.)).collect();
    let result = prepare_uv(
        LazyMouseSettings {
            distance: 0.25,
            ..Default::default()
        },
        points,
        [8192, 1],
        &Brush {
            radius: 4.,
            spacing: 1.,
            ..Default::default()
        },
        &|| false,
    );
    assert!(
        result.is_err(),
        "individually bounded phases exceed aggregate work"
    );
    let error = result.unwrap_err();
    assert!(error.contains("traversal"), "{error}");
}
