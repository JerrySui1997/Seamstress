use texture_workshop::asset::{particles::*, *};
fn fixture() -> AssetProject {
    let mesh=mesh::from_obj(b"v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n","particle plane").unwrap();
    AssetProject::new(mesh, [64, 64]).unwrap()
}
fn emitter(p: &AssetProject) -> Stroke {
    Stroke {
        protection: None,
        particles: None,
        projector: None,
        sampling: None,
        evaluator_version: 2,
        reference_resolution: [64, 64],
        mode: PaintMode::Paint,
        brush: Brush::default(),
        clone_offset: [0.; 2],
        path: StrokePath::Surface {
            mesh_hash: p.mesh.sha256.clone(),
            radius_world: 0.1,
            points: vec![SurfaceSample {
                triangle: 0,
                barycentric: [0.5, 0.25, 0.25],
                pressure: 0.8,
            }],
        },
    }
}
#[test]
fn constant_acceleration_matches_semi_implicit_euler_and_preserves_pressure() {
    let p = fixture();
    let s = emitter(&p);
    let settings = ParticleSettings {
        count: 1,
        steps: 10,
        duration: 1.,
        acceleration: [0., 0.2, 0.],
        drag: 0.,
        initial_speed: 0.,
        spread_world: 0.,
        fade: 0.,
        ..Default::default()
    };
    let capture = simulate(&p, 1, &s, &settings, &|| false).unwrap();
    assert_eq!(capture.dabs.len(), 11);
    let position = |dab: &ParticleDab| {
        p.mesh
            .surface_point(&p.mesh.sha256, dab.point.triangle, dab.point.barycentric)
            .unwrap()
            .position
    };
    let start = position(&capture.dabs[0]);
    let last = position(capture.dabs.last().unwrap());
    // dt=.1, sum velocities .02+.04+...+.2 gives displacement .11.
    assert!((last[1] - start[1] - 0.11).abs() < 1e-6);
    assert!((last[0] - start[0]).abs() < 1e-6 && last[2].abs() < 1e-6);
    assert!(capture.dabs.iter().all(|d| d.point.pressure == 0.8));
    assert_eq!(capture, simulate(&p, 1, &s, &settings, &|| false).unwrap());
}
#[test]
fn force_normal_to_surface_does_not_move_particles_and_fade_reaches_authored_end() {
    let p = fixture();
    let s = emitter(&p);
    let settings = ParticleSettings {
        count: 1,
        steps: 8,
        acceleration: [0., 0., 9.],
        drag: 0.,
        initial_speed: 0.,
        spread_world: 0.,
        fade: 0.5,
        ..Default::default()
    };
    let c = simulate(&p, 1, &s, &settings, &|| false).unwrap();
    assert!(
        c.dabs
            .iter()
            .all(|d| d.point.barycentric == c.dabs[0].point.barycentric)
    );
    assert_eq!(c.dabs.last().unwrap().point.pressure, 0.4);
}
#[test]
fn trajectories_cross_triangle_edges_and_stop_or_bounce_at_outer_boundary() {
    let p = fixture();
    let mut s = emitter(&p);
    let StrokePath::Surface { points, .. } = &mut s.path else {
        panic!()
    };
    points[0].barycentric = [0.5, 0.4, 0.1];
    let mut settings = ParticleSettings {
        count: 1,
        steps: 40,
        duration: 2.,
        acceleration: [0., 2., 0.],
        drag: 0.,
        initial_speed: 0.,
        spread_world: 0.,
        fade: 0.,
        ..Default::default()
    };
    let stopped = simulate(&p, 1, &s, &settings, &|| false).unwrap();
    assert!(stopped.dabs.iter().any(|d| d.point.triangle == 1));
    let end = stopped.dabs.last().unwrap();
    let hit = p
        .mesh
        .surface_point(&p.mesh.sha256, end.point.triangle, end.point.barycentric)
        .unwrap();
    assert!((hit.position[1] - 2.).abs() < 1e-5);
    assert!(stopped.dabs.len() < 41);
    settings.boundary = Boundary::Bounce;
    settings.restitution = 0.5;
    let bounced = simulate(&p, 1, &s, &settings, &|| false).unwrap();
    assert_eq!(bounced.dabs.len(), 41);
    assert!(bounced.dabs.iter().any(|d| d.direction[1] < 0.));
}
#[test]
fn cancelled_and_invalid_simulations_leave_the_source_unchanged() {
    let p = fixture();
    let s = emitter(&p);
    let before = s.clone();
    assert!(simulate(&p, 1, &s, &ParticleSettings::default(), &|| true).is_err());
    let mut settings = ParticleSettings::default();
    settings.count = 129;
    assert!(simulate(&p, 1, &s, &settings, &|| false).is_err());
    assert_eq!(s, before);
}

#[test]
fn emission_uses_arc_length_and_implicit_drag_stays_stable() {
    let p = fixture();
    let mut sparse = emitter(&p);
    let StrokePath::Surface { points, .. } = &mut sparse.path else {
        panic!()
    };
    points.clear();
    for t in [0., 1.] {
        points.push(SurfaceSample {
            triangle: 0,
            barycentric: [0.5 - 0.2 * t, 0.25 + 0.2 * t, 0.25],
            pressure: 0.3 + 0.4 * t,
        });
    }
    let mut dense = sparse.clone();
    let StrokePath::Surface { points, .. } = &mut dense.path else {
        panic!()
    };
    points.clear();
    for t in [0., 0.03, 0.12, 0.7, 0.9, 1.] {
        points.push(SurfaceSample {
            triangle: 0,
            barycentric: [0.5 - 0.2 * t, 0.25 + 0.2 * t, 0.25],
            pressure: 0.3 + 0.4 * t,
        });
    }
    let settings = ParticleSettings {
        count: 7,
        steps: 2,
        duration: 10.,
        acceleration: [0.; 3],
        initial_speed: 0.,
        spread_world: 0.,
        fade: 0.,
        drag: 100.,
        ..Default::default()
    };
    let a = simulate(&p, 1, &sparse, &settings, &|| false).unwrap();
    let b = simulate(&p, 1, &dense, &settings, &|| false).unwrap();
    for (a, b) in a.dabs.iter().zip(&b.dabs) {
        for (a, b) in a.point.barycentric.iter().zip(b.point.barycentric) {
            assert!((a - b).abs() < 1e-6);
        }
        assert!((a.point.pressure - b.point.pressure).abs() < 1e-6);
    }
    let damped = ParticleSettings {
        count: 1,
        steps: 1,
        duration: 10.,
        initial_speed: 1.,
        acceleration: [0.; 3],
        spread_world: 0.,
        drag: 100.,
        ..settings
    };
    let capture = simulate(&p, 1, &emitter(&p), &damped, &|| false).unwrap();
    let speed = |d: &ParticleDab| d.direction.iter().map(|v| v * v).sum::<f32>().sqrt();
    assert!((speed(&capture.dabs[1]) - speed(&capture.dabs[0]) / 1001.).abs() < 1e-6);
}

#[test]
fn flow_transports_across_folded_uv_seam_and_stops_at_part_boundary() {
    fn folded(part_break: bool) -> AssetProject {
        let source = format!(
            "v 0 0 0\nv 2 0 0\nv 0 2 0\nv 0 0 -2\nvt 0 0\nvt 0.4 0\nvt 0 1\nvt 0.6 0\nvt 1 0\nvt 0.6 1\nf 1/1 2/2 3/3\n{}f 1/4 4/6 2/5\n",
            if part_break { "g separated\n" } else { "" }
        );
        AssetProject::new(
            mesh::from_obj(source.as_bytes(), "folded seam").unwrap(),
            [64, 64],
        )
        .unwrap()
    }
    let settings = ParticleSettings {
        count: 1,
        steps: 20,
        duration: 1.,
        acceleration: [0., -2., 0.],
        drag: 0.,
        initial_speed: 0.,
        spread_world: 0.,
        fade: 0.,
        ..Default::default()
    };
    let p = folded(false);
    let s = emitter(&p);
    let c = simulate(&p, 1, &s, &settings, &|| false).unwrap();
    assert!(c.dabs.iter().any(|d| d.point.triangle == 1));
    let end = c.dabs.last().unwrap();
    let hit = p
        .mesh
        .surface_point(&p.mesh.sha256, end.point.triangle, end.point.barycentric)
        .unwrap();
    assert!(hit.position[1].abs() < 1e-5 && hit.position[2] < -0.1);
    assert!(end.direction[2] < -0.1);
    let p = folded(true);
    let c = simulate(&p, 1, &emitter(&p), &settings, &|| false).unwrap();
    assert!(c.dabs.iter().all(|d| d.point.triangle == 0));
    assert!(c.dabs.len() < 21);
}

#[test]
fn saved_capture_rejects_reordered_missing_and_stale_trails() {
    let p = fixture();
    let mut s = emitter(&p);
    let settings = ParticleSettings {
        count: 2,
        steps: 3,
        initial_speed: 0.,
        spread_world: 0.,
        ..Default::default()
    };
    let capture = simulate(&p, 1, &s, &settings, &|| false).unwrap();
    s.particles = Some(ParticleStroke {
        settings,
        capture: Some(capture),
    });
    p.validate_strokes(std::slice::from_ref(&s)).unwrap();
    let bytes = serde_json::to_vec(&s).unwrap();
    assert_eq!(s, serde_json::from_slice::<Stroke>(&bytes).unwrap());
    for mode in 0..4 {
        let mut invalid = s.clone();
        let c = invalid
            .particles
            .as_mut()
            .unwrap()
            .capture
            .as_mut()
            .unwrap();
        match mode {
            0 => c.dabs.swap(0, 1),
            1 => c.dabs.retain(|d| d.particle == 0),
            2 => c.mesh_hash = "0".repeat(64),
            _ => c.dabs[1].age = 0.,
        }
        assert!(p.validate_strokes(&[invalid]).is_err());
    }
}

#[test]
fn births_follow_arc_length_and_drag_remains_stable_at_large_time_steps() {
    let p = fixture();
    let mut a = emitter(&p);
    let mut b = a.clone();
    let samples = |weights: &[f32]| {
        weights
            .iter()
            .map(|w| SurfaceSample {
                triangle: 0,
                barycentric: [0.7 - 0.4 * w, 0.2 + 0.4 * w, 0.1],
                pressure: 0.4 + 0.4 * w,
            })
            .collect()
    };
    let StrokePath::Surface { points, .. } = &mut a.path else {
        panic!()
    };
    *points = samples(&[0., 1.]);
    let StrokePath::Surface { points, .. } = &mut b.path else {
        panic!()
    };
    *points = samples(&[0., 0.01, 0.02, 0.4, 0.9, 1.]);
    let settings = ParticleSettings {
        count: 9,
        steps: 1,
        duration: 10.,
        acceleration: [0.; 3],
        drag: 100.,
        initial_speed: 1.,
        spread_world: 0.,
        fade: 0.,
        ..Default::default()
    };
    let ca = simulate(&p, 1, &a, &settings, &|| false).unwrap();
    let cb = simulate(&p, 1, &b, &settings, &|| false).unwrap();
    assert_eq!(ca.dabs.len(), cb.dabs.len());
    for (a, b) in ca.dabs.iter().zip(&cb.dabs) {
        for (a, b) in a.point.barycentric.iter().zip(b.point.barycentric) {
            assert!((a - b).abs() < 1e-5);
        }
        assert!((a.point.pressure - b.point.pressure).abs() < 1e-5);
        assert!(a.direction.iter().all(|v| v.abs() < 1.1));
    }
}

#[test]
fn nonmanifold_edges_are_boundaries_and_stale_emitters_are_rejected() {
    let mesh=mesh::from_obj(b"v 0 0 0\nv 2 0 0\nv 0 2 0\nv 0 0 -2\nv 0 -2 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 4/3 2/2\nf 1/1 2/2 5/3\n","nonmanifold particles").unwrap();
    let p = AssetProject::new(mesh, [64, 64]).unwrap();
    let mut s = emitter(&p);
    let settings = ParticleSettings {
        count: 1,
        steps: 32,
        duration: 1.,
        acceleration: [0., -4., 0.],
        initial_speed: 0.,
        spread_world: 0.,
        drag: 0.,
        ..Default::default()
    };
    let c = simulate(&p, 1, &s, &settings, &|| false).unwrap();
    assert!(c.dabs.len() < 33);
    assert!(c.dabs.iter().all(|d| d.point.triangle == 0));
    let StrokePath::Surface { mesh_hash, .. } = &mut s.path else {
        panic!()
    };
    *mesh_hash = "0".repeat(64);
    assert!(
        simulate(&p, 1, &s, &settings, &|| false)
            .unwrap_err()
            .contains("mesh changed")
    );
}

#[test]
fn disconnected_emitter_runs_receive_births_without_joining_empty_space() {
    let p = fixture();
    let mut s = emitter(&p);
    let points = vec![
        SurfaceSample {
            triangle: 0,
            barycentric: [0.7, 0.2, 0.1],
            pressure: 1.,
        },
        SurfaceSample {
            triangle: 0,
            barycentric: [0.5, 0.4, 0.1],
            pressure: 1.,
        },
        SurfaceSample {
            triangle: 1,
            barycentric: [0.2, 0.1, 0.7],
            pressure: 1.,
        },
    ];
    // Treat a nonmanifold edge as a discontinuity, even within the same mesh part.
    let mut obj = String::from(
        "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nv 1 0 1\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
    );
    obj.push_str("f 1/1 3/3 5/2\n");
    let p = AssetProject::new(
        mesh::from_obj(obj.as_bytes(), "discontinuous emitter").unwrap(),
        [64, 64],
    )
    .unwrap();
    let StrokePath::Surface {
        mesh_hash,
        points: target,
        ..
    } = &mut s.path
    else {
        panic!()
    };
    *mesh_hash = p.mesh.sha256.clone();
    *target = points;
    let mut settings = ParticleSettings {
        count: 4,
        steps: 1,
        acceleration: [0.; 3],
        initial_speed: 0.,
        spread_world: 0.,
        fade: 0.,
        ..Default::default()
    };
    let c = simulate(&p, 1, &s, &settings, &|| false).unwrap();
    assert!(c.dabs.iter().any(|d| d.age == 0. && d.point.triangle == 1));
    assert_eq!(c.dabs.len(), 8);
    settings.count = 1;
    assert!(
        simulate(&p, 1, &s, &settings, &|| false)
            .unwrap_err()
            .contains("disconnected emitter")
    );
}
