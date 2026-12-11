use super::*;
use crate::asset::{
    mesh,
    stabilization::control::{Counters, ScratchBudget},
};
use std::{cell::Cell, sync::Arc};

fn mesh(source: &str) -> MeshAsset {
    mesh::from_obj(source.as_bytes(), "surface walk fixture").unwrap()
}
fn plane() -> MeshAsset {
    mesh("v 0 0 0\nv 2 0 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n")
}
fn folded_seam() -> MeshAsset {
    mesh(
        "v 0 0 0\nv 2 0 0\nv 0 2 0\nv 0 0 -2\nvt 0 0\nvt 0.4 0\nvt 0 1\nvt 0.6 0\nvt 1 0\nvt 0.6 1\nf 1/1 2/2 3/3\nf 1/4 4/6 2/5\n",
    )
}
fn control() -> WorkControl {
    WorkControl::new(ScratchBudget::default(), Arc::new(Counters::default()))
}
fn point(triangle: u32, barycentric: [f32; 3]) -> SurfaceSample {
    SurfaceSample {
        triangle,
        barycentric,
        pressure: 0.625,
    }
}
fn near(actual: DVec3, expected: DVec3) {
    assert!(
        (actual - expected).length() < 1e-6,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn planar_motion_has_analytic_position_and_retains_its_capacity_charge() {
    let mesh = plane();
    let control = control();
    let topology = SurfaceWalk::new(&mesh, &|| false, &control).unwrap();
    assert_eq!(control.counters.snapshot()[1], 1);
    assert_eq!(control.scratch.retained_bytes(), 1024);
    let mut point = point(0, [0.6, 0.2, 0.2]);
    let mut velocity = DVec3::new(2., 3., 0.);
    assert!(
        !topology
            .walk(
                &mut point,
                DVec3::new(0.3, 0.2, 0.),
                &mut velocity,
                SurfaceBoundary::Stop,
                &|| false
            )
            .unwrap()
    );
    near(topology.position(&point), DVec3::new(0.7, 0.6, 0.));
    assert_eq!(point.pressure, 0.625);
    assert_eq!(velocity, DVec3::new(2., 3., 0.));
    // Traversal keeps the constructor's established work accounting.
    assert_eq!(control.counters.snapshot()[1], 1);
    drop(topology);
    assert_eq!(control.scratch.retained_bytes(), 0);
}

#[test]
fn planar_shared_edge_has_continuous_position_and_preserves_velocity() {
    let mesh = mesh(
        "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
    );
    let control = control();
    let topology = SurfaceWalk::new(&mesh, &|| false, &control).unwrap();
    let mut point = point(0, [0.25, 0.5, 0.25]);
    let mut velocity = DVec3::new(-1., 1., 0.);
    assert!(
        !topology
            .walk(
                &mut point,
                velocity,
                &mut velocity,
                SurfaceBoundary::Stop,
                &|| false
            )
            .unwrap()
    );
    assert_eq!(point.triangle, 1);
    near(topology.position(&point), DVec3::new(0.5, 1.5, 0.));
    near(velocity, DVec3::new(-1., 1., 0.));
}

#[test]
fn folded_uv_seam_exposes_both_surface_anchors_and_chart_axis_transport() {
    let mesh = folded_seam();
    let control = control();
    let topology = SurfaceWalk::new(&mesh, &|| false, &control).unwrap();
    assert_eq!(topology.neighbors(0).unwrap()[2], Some(1));
    assert!(topology.neighbors(2).is_none());
    let start = point(0, [0.625, 0.25, 0.125]);
    let mut traced = start.clone();
    let mut traced_velocity = DVec3::new(0., -3., 0.);
    let mut crossings = Vec::new();
    assert!(
        !topology
            .walk_traced(
                &mut traced,
                DVec3::new(0., -0.75, 0.),
                &mut traced_velocity,
                SurfaceBoundary::Stop,
                &|| false,
                &mut |crossing| {
                    crossings.push(crossing);
                    Ok(())
                }
            )
            .unwrap()
    );
    assert_eq!(crossings.len(), 1);
    let crossing = &crossings[0];
    assert_eq!((crossing.from.triangle, crossing.to.triangle), (0, 1));
    near(topology.position(&crossing.from), DVec3::new(0.5, 0., 0.));
    near(topology.position(&crossing.to), DVec3::new(0.5, 0., 0.));
    let before = mesh
        .surface_point(&mesh.sha256, 0, crossing.from.barycentric)
        .unwrap();
    let after = mesh
        .surface_point(&mesh.sha256, 1, crossing.to.barycentric)
        .unwrap();
    assert!((before.uv[0] - 0.1).abs() < 1e-6);
    assert!((after.uv[0] - 0.7).abs() < 1e-6);
    near(crossing.rotation * DVec3::X, DVec3::X);
    near(crossing.rotation * DVec3::Y, DVec3::Z);
    near(topology.position(&traced), DVec3::new(0.5, 0., -0.5));
    near(traced_velocity, DVec3::new(0., 0., -3.));
    near(
        topology.segment(&start, &traced).unwrap(),
        DVec3::new(0., -0.75, 0.),
    );
    let mut ordinary = start;
    let mut ordinary_velocity = DVec3::new(0., -3., 0.);
    assert!(
        !topology
            .walk(
                &mut ordinary,
                DVec3::new(0., -0.75, 0.),
                &mut ordinary_velocity,
                SurfaceBoundary::Stop,
                &|| false
            )
            .unwrap()
    );
    assert_eq!(ordinary.triangle, traced.triangle);
    assert_eq!(ordinary.barycentric, traced.barycentric);
    assert_eq!(ordinary.pressure, traced.pressure);
    assert_eq!(ordinary_velocity, traced_velocity);
}

#[test]
fn nearby_disconnected_sheets_are_not_surface_routes() {
    for extra in [
        "v 0 0 0.0001\nv 0 -2 0.0001\nv 2 0 0.0001\n",
        "v 0 -0.0001 0\nv 0 -2 0\nv 2 -0.0001 0\n",
    ] {
        let mesh = mesh(&format!(
            "v 0 0 0\nv 2 0 0\nv 0 2 0\n{extra}vt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\nf 4/1 5/3 6/2\n"
        ));
        let control = control();
        let topology = SurfaceWalk::new(&mesh, &|| false, &control).unwrap();
        let other = point(1, [0.5, 0.25, 0.25]);
        let mut point = point(0, [0.625, 0.25, 0.125]);
        let mut velocity = DVec3::NEG_Y;
        assert!(
            topology
                .walk(
                    &mut point,
                    DVec3::new(0., -0.75, 0.),
                    &mut velocity,
                    SurfaceBoundary::Stop,
                    &|| false
                )
                .unwrap()
        );
        assert_eq!(point.triangle, 0);
        near(topology.position(&point), DVec3::new(0.5, 0., 0.));
        assert!(topology.segment(&point, &other).is_none());
    }
}

#[test]
fn matching_edge_positions_do_not_cross_part_or_material_boundaries() {
    for material_boundary in [false, true] {
        let mut mesh = folded_seam();
        if material_boundary {
            mesh.materials.push("Other material".into());
            mesh.triangles[1].material = (mesh.materials.len() - 1) as u32;
        } else {
            mesh.parts.push("Other part".into());
            mesh.triangles[1].part = (mesh.parts.len() - 1) as u32;
        }
        let control = control();
        let topology = SurfaceWalk::new(&mesh, &|| false, &control).unwrap();
        assert!(topology.neighbors(0).unwrap().iter().all(Option::is_none));
        let mut point = point(0, [0.625, 0.25, 0.125]);
        let mut velocity = DVec3::NEG_Y;
        assert!(
            topology
                .walk(
                    &mut point,
                    DVec3::new(0., -0.75, 0.),
                    &mut velocity,
                    SurfaceBoundary::Stop,
                    &|| false
                )
                .unwrap()
        );
        assert_eq!(point.triangle, 0);
    }
}

#[test]
fn nonmanifold_edge_is_a_boundary_for_every_owner() {
    let mesh = mesh(
        "v 0 0 0\nv 2 0 0\nv 0 2 0\nv 0 0 -2\nv 0 -2 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 4/3 2/2\nf 1/1 2/2 5/3\n",
    );
    let control = control();
    let topology = SurfaceWalk::new(&mesh, &|| false, &control).unwrap();
    for triangle in 0..3 {
        assert!(
            topology
                .neighbors(triangle)
                .unwrap()
                .iter()
                .all(Option::is_none)
        );
    }
    let mut point = point(0, [0.625, 0.25, 0.125]);
    let mut velocity = DVec3::NEG_Y;
    assert!(
        topology
            .walk(
                &mut point,
                DVec3::new(0., -0.75, 0.),
                &mut velocity,
                SurfaceBoundary::Stop,
                &|| false
            )
            .unwrap()
    );
    near(topology.position(&point), DVec3::new(0.5, 0., 0.));
}

#[test]
fn stop_and_bounce_match_independent_boundary_positions_and_velocities() {
    let mesh = plane();
    let control = control();
    let topology = SurfaceWalk::new(&mesh, &|| false, &control).unwrap();
    for (boundary, stopped, expected_y, expected_velocity) in [
        (SurfaceBoundary::Stop, true, 0., -2.),
        (
            SurfaceBoundary::Bounce { restitution: 0.5 },
            false,
            0.25,
            1.,
        ),
    ] {
        let mut point = point(0, [0.625, 0.25, 0.125]);
        let mut velocity = DVec3::new(0., -2., 0.);
        let mut traced_edges = 0;
        assert_eq!(
            topology
                .walk_traced(
                    &mut point,
                    DVec3::new(0., -0.75, 0.),
                    &mut velocity,
                    boundary,
                    &|| false,
                    &mut |_| {
                        traced_edges += 1;
                        Ok(())
                    }
                )
                .unwrap(),
            stopped
        );
        near(topology.position(&point), DVec3::new(0.5, expected_y, 0.));
        near(velocity, DVec3::new(0., expected_velocity, 0.));
        assert_eq!(traced_edges, 0);
        assert_eq!(point.pressure, 0.625);
    }
}

#[test]
fn cancellation_releases_constructor_scratch_and_prevents_next_face_motion() {
    let mesh = folded_seam();
    let control = control();
    let cancelled = || control.counters.snapshot()[1] > 0;
    let error = SurfaceWalk::new(&mesh, &cancelled, &control).err().unwrap();
    assert_eq!(error, "Particle topology cancelled");
    assert_eq!(control.scratch.retained_bytes(), 0);
    let topology = SurfaceWalk::new(&mesh, &|| false, &control).unwrap();
    let start = point(0, [0.625, 0.25, 0.125]);
    let mut point = start.clone();
    let mut velocity = DVec3::NEG_Y;
    assert!(
        topology
            .walk(
                &mut point,
                DVec3::NEG_Y,
                &mut velocity,
                SurfaceBoundary::Stop,
                &|| true
            )
            .unwrap_err()
            .contains("cancelled")
    );
    assert_eq!(point.barycentric, start.barycentric);
    assert_eq!(point.triangle, start.triangle);
    assert_eq!(velocity, DVec3::NEG_Y);
    let cancel = Cell::new(false);
    let error = topology
        .walk_traced(
            &mut point,
            DVec3::new(0., -0.75, 0.),
            &mut velocity,
            SurfaceBoundary::Stop,
            &|| cancel.get(),
            &mut |_| {
                cancel.set(true);
                Ok(())
            },
        )
        .unwrap_err();
    assert_eq!(error, "Particle traversal cancelled");
    assert_eq!(point.triangle, 1);
    near(topology.position(&point), DVec3::new(0.5, 0., 0.));
    assert!(control.scratch.retained_bytes() > 0);
    drop(topology);
    assert_eq!(control.scratch.retained_bytes(), 0);
}

#[test]
fn exhausted_scratch_or_work_rejects_without_retaining_topology() {
    let mesh = plane();
    let control = control();
    let held = control
        .scratch
        .reserve(crate::asset::stabilization::PREPARATION_BYTES)
        .unwrap();
    assert!(
        SurfaceWalk::new(&mesh, &|| false, &control)
            .err()
            .unwrap()
            .contains("scratch budget")
    );
    assert_eq!(
        control.scratch.retained_bytes(),
        crate::asset::stabilization::PREPARATION_BYTES
    );
    drop(held);
    control.counters.canonical_operations.store(
        crate::asset::stabilization::MAX_OPERATIONS,
        std::sync::atomic::Ordering::Relaxed,
    );
    assert!(
        SurfaceWalk::new(&mesh, &|| false, &control)
            .err()
            .unwrap()
            .contains("traversal limit")
    );
    assert_eq!(control.scratch.retained_bytes(), 0);
}

#[test]
fn one_walk_keeps_the_established_thirty_two_edge_limit() {
    let mut source = String::new();
    for x in 0..=40 {
        source.push_str(&format!("v {x} 0 0\nv {x} 1 0\n"));
    }
    for x in 0..=40 {
        let u = x as f32 / 40.;
        source.push_str(&format!("vt {u} 0\nvt {u} 1\n"));
    }
    for x in 0..40 {
        let a = 2 * x + 1;
        let b = a + 2;
        let c = a + 1;
        let d = a + 3;
        source.push_str(&format!(
            "f {a}/{a} {b}/{b} {d}/{d}\nf {a}/{a} {d}/{d} {c}/{c}\n"
        ));
    }
    let mesh = mesh(&source);
    let control = control();
    let topology = SurfaceWalk::new(&mesh, &|| false, &control).unwrap();
    let mut point = point(0, [0.75, 0., 0.25]);
    let mut velocity = DVec3::X;
    let mut crossings = 0;
    let error = topology
        .walk_traced(
            &mut point,
            DVec3::new(39.5, 0., 0.),
            &mut velocity,
            SurfaceBoundary::Stop,
            &|| false,
            &mut |_| {
                crossings += 1;
                Ok(())
            },
        )
        .unwrap_err();
    assert!(error.contains("over 32 edges"));
    assert_eq!(crossings, 32);
    assert!(topology.position(&point).x < 39.75);
    assert_eq!(velocity, DVec3::X);
}
