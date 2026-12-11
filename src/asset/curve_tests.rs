use super::*;
use crate::asset::{
    mesh,
    stabilization::control::{Counters, ScratchBudget},
};
use glam::DVec3;
use std::sync::Arc;

fn fixture() -> (MeshAsset, SurfaceCurve, WorkControl) {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 2 0 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "curve plane",
    )
    .unwrap();
    let vertex = |id, barycentric, pressure| CurveVertex {
        id,
        point: SurfaceSample {
            triangle: 0,
            barycentric,
            pressure,
        },
        tangent_in: [0.; 3],
        tangent_out: [0.; 3],
        tangent_mode: TangentMode::Free,
    };
    let mut a = vertex(2, [0.8, 0.1, 0.1], 0.2);
    let mut b = vertex(3, [0.3, 0.6, 0.1], 0.8);
    a.tangent_out = [1. / 3., 0.4, 0.];
    b.tangent_in = [-1. / 3., 0.4, 0.];
    let curve = SurfaceCurve {
        id: 1,
        name: "Editable arc".into(),
        enabled: true,
        algorithm_version: ALGORITHM_VERSION,
        mesh_hash: mesh.sha256.clone(),
        vertices: vec![a, b],
        closed: false,
        reach: SurfaceBrushReach::default(),
    };
    (
        mesh,
        curve,
        WorkControl::new(ScratchBudget::default(), Arc::new(Counters::default())),
    )
}

#[test]
fn planar_cubic_matches_analytic_shape_and_arc_length_pressure() {
    let (mesh, curve, control) = fixture();
    validate(&mesh, &curve, &|| false).unwrap();
    let plan = resolve(&mesh, &curve, 0.025, &control, &|| false).unwrap();
    assert!(plan.points.len() > 20);
    let mut cumulative = Vec::new();
    let mut length = 0.;
    let mut previous: Option<DVec3> = None;
    for point in &plan.points {
        let p = DVec3::from(
            mesh.surface_point(&mesh.sha256, point.triangle, point.barycentric)
                .unwrap()
                .position
                .map(f64::from),
        );
        let t = (p.x - 0.2).clamp(0., 1.);
        let expected_y = 0.2 + 1.2 * t * (1. - t);
        assert!(
            (p.y - expected_y).abs() < 0.0002,
            "{p:?}, expected y={expected_y}"
        );
        if let Some(old) = previous {
            length += (p - old).length();
        }
        cumulative.push(length);
        previous = Some(p);
    }
    for (point, at) in plan.points.iter().zip(cumulative) {
        assert!((f64::from(point.pressure) - (0.2 + 0.6 * at / length)).abs() < 1e-6);
    }
    drop(plan);
    assert_eq!(control.scratch.retained_bytes(), 0);
}

#[test]
fn invalid_handles_stale_binding_and_cancel_reject_without_mutation() {
    let (mesh, curve, control) = fixture();
    let before = curve.clone();
    assert!(resolve(&mesh, &curve, 0.01, &control, &|| true).is_err());
    assert_eq!(curve, before);
    assert_eq!(control.scratch.retained_bytes(), 0);
    let mut invalid = curve.clone();
    invalid.vertices[0].tangent_out[2] = 0.2;
    assert!(validate(&mesh, &invalid, &|| false).is_err());
    invalid = curve.clone();
    invalid.mesh_hash = "0".repeat(64);
    assert!(validate(&mesh, &invalid, &|| false).is_err());
    invalid = curve;
    invalid.vertices[0].point.pressure = 1.1;
    assert!(validate(&mesh, &invalid, &|| false).is_err());
}

#[test]
fn cylinder_patch_with_multiple_controls_is_continuous_and_has_analytic_arc_length() {
    let mut source = String::new();
    for column in 0..=16 {
        let angle = column as f64 * std::f64::consts::FRAC_PI_2 / 16.;
        source.push_str(&format!(
            "v {} -0.5 {}\nv {} 0.5 {}\n",
            angle.sin(),
            angle.cos(),
            angle.sin(),
            angle.cos()
        ));
    }
    for column in 0..=16 {
        let u = column as f64 / 16.;
        source.push_str(&format!("vt {u} 0\nvt {u} 1\n"));
    }
    for column in 0..16 {
        let a = 2 * column + 1;
        let b = a + 1;
        let c = a + 2;
        let d = a + 3;
        source.push_str(&format!(
            "f {a}/{a} {c}/{c} {d}/{d}\nf {a}/{a} {d}/{d} {b}/{b}\n"
        ));
    }
    let mesh = mesh::from_obj(source.as_bytes(), "curved cylinder patch").unwrap();
    let (_, mut curve, control) = fixture();
    curve.mesh_hash = mesh.sha256.clone();
    curve.vertices = (0..=4)
        .map(|index| CurveVertex {
            id: 2 + index,
            point: SurfaceSample {
                triangle: if index == 4 {
                    30
                } else {
                    (8 * index + 1) as u32
                },
                barycentric: if index == 4 {
                    [0., 0.5, 0.5]
                } else {
                    [0.5, 0., 0.5]
                },
                pressure: 0.2 + 0.15 * index as f32,
            },
            tangent_in: [0.; 3],
            tangent_out: [0.; 3],
            tangent_mode: TangentMode::Corner,
        })
        .collect();
    let plan = resolve(&mesh, &curve, 0.01, &control, &|| false).unwrap();
    let mut length = 0.;
    let mut previous: Option<DVec3> = None;
    let minimum_radius = (std::f64::consts::FRAC_PI_2 / 32.).cos();
    for point in &plan.points {
        let p = DVec3::from(
            mesh.surface_point(&mesh.sha256, point.triangle, point.barycentric)
                .unwrap()
                .position
                .map(f64::from),
        );
        assert!(p.y.abs() < 1e-5, "{p:?}");
        let radius = (p.x * p.x + p.z * p.z).sqrt();
        assert!((minimum_radius - 1e-5..=1.00001).contains(&radius));
        if let Some(old) = previous {
            let segment = (p - old).length();
            assert!(segment < 0.011, "Curve jumped {segment}m");
            length += segment;
        }
        previous = Some(p);
    }
    let expected = 32. * (std::f64::consts::FRAC_PI_2 / 32.).sin();
    assert!((length - expected).abs() < 1e-4, "{length} != {expected}");
    assert!(plan.points.iter().any(|point| point.triangle > 25));
}

#[test]
fn curve_tangent_modes_and_budget_rejections_are_explicit() {
    let (mesh, mut curve, control) = fixture();
    curve.vertices[0].tangent_mode = TangentMode::Mirrored;
    assert!(
        validate(&mesh, &curve, &|| false)
            .unwrap_err()
            .contains("equal and opposite")
    );
    curve.vertices[0].tangent_in = curve.vertices[0].tangent_out.map(|v| -v);
    validate(&mesh, &curve, &|| false).unwrap();
    let held = control
        .scratch
        .reserve(crate::asset::stabilization::PREPARATION_BYTES)
        .unwrap();
    assert!(
        resolve(&mesh, &curve, 0.01, &control, &|| false)
            .err()
            .unwrap()
            .contains("scratch budget")
    );
    drop(held);
    assert_eq!(control.scratch.retained_bytes(), 0);
}

#[test]
fn boundary_exit_before_the_authored_endpoint_is_rejected() {
    let (mesh, mut curve, control) = fixture();
    curve.vertices[0].tangent_out = [-3., 0., 0.];
    assert!(
        resolve(&mesh, &curve, 0.01, &control, &|| false)
            .err()
            .unwrap()
            .contains("boundary")
    );
    assert_eq!(control.scratch.retained_bytes(), 0);
}

#[test]
fn coincident_positions_do_not_identify_an_endpoint_on_another_sheet() {
    let source = "v 0 0 0\nv 2 0 0\nv 0 2 0\nv 0 0 0\nv 2 0 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n";
    for part_break in [false, true] {
        let mesh = mesh::from_obj(
            format!(
                "{source}{}f 4/1 5/2 6/3\n",
                if part_break { "g separate\n" } else { "" }
            )
            .as_bytes(),
            "coincident sheets",
        )
        .unwrap();
        let (_, mut curve, control) = fixture();
        curve.mesh_hash = mesh.sha256.clone();
        curve.vertices[1].point.triangle = 1;
        assert!(resolve(&mesh, &curve, 0.02, &control, &|| false).is_err());
        assert_eq!(control.scratch.retained_bytes(), 0);
        let topology =
            crate::asset::surface_walk::SurfaceWalk::new(&mesh, &|| false, &control).unwrap();
        let a = SurfaceSample {
            triangle: 0,
            barycentric: [0.5, 0.5, 0.],
            pressure: 1.,
        };
        let b = SurfaceSample {
            triangle: 1,
            ..a.clone()
        };
        assert_eq!(topology.position(&a), topology.position(&b));
        assert!(!resolve_geometry::same_endpoint(&topology, &a, &b, 1e-5));
    }
}
