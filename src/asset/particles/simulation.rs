use super::*;
use crate::asset::stabilization::control::WorkControl;
use glam::DVec3;

fn random(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut v = *state;
    v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
    v ^= v >> 31;
    (v >> 11) as f64 / (1u64 << 53) as f64
}
fn emitters(stroke: &Stroke) -> Result<&[SurfaceSample], String> {
    stroke
        .path
        .surface_points()
        .ok_or("Particle painting needs a 3D brush path; switch to 3D or disable particles".into())
}
fn input_len(stroke: &Stroke) -> Result<usize, String> {
    match &stroke.path {
        StrokePath::SurfaceStabilized(path) => Ok(path.dabs.len()),
        _ => Ok(emitters(stroke)?.len()),
    }
}
pub fn simulate(
    project: &AssetProject,
    set: u64,
    stroke: &Stroke,
    settings: &ParticleSettings,
    cancel: &dyn Fn() -> bool,
) -> Result<ParticleCapture, String> {
    simulate_controlled(
        project,
        set,
        stroke,
        settings,
        cancel,
        &mut WorkControl::new(Default::default(), Default::default()),
    )
}
fn simulate_controlled(
    project: &AssetProject,
    set: u64,
    stroke: &Stroke,
    settings: &ParticleSettings,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
) -> Result<ParticleCapture, String> {
    settings.validate()?;
    if !matches!(stroke.mode, PaintMode::Paint | PaintMode::Erase) {
        return Err(
            "Particles support Paint and Erase; disable particles to clone, blur or smudge".into(),
        );
    }
    let mesh_hash = match &stroke.path {
        StrokePath::Surface { mesh_hash, .. } => mesh_hash,
        StrokePath::SurfaceBrush(path) => &path.mesh_hash,
        StrokePath::SurfaceBrushFrame(path) => &path.mesh_hash,
        StrokePath::SurfaceStabilized(path) => &path.mesh_hash,
        _ => return Err("Particle emission needs a 3D brush path".into()),
    };
    if mesh_hash != &project.mesh.sha256 {
        return Err("Particle emitter mesh changed; pick the current mesh again".into());
    }
    let material = project.texture_set(set)?.material;
    let len = input_len(stroke)?;
    if len == 0 || len > 100000 {
        return Err("Particles need 1–100000 surface emitter points".into());
    }
    let _inputs_permit = control.scratch.reserve(
        len.checked_mul(std::mem::size_of::<SurfaceSample>() + std::mem::size_of::<DVec3>() + 40)
            .ok_or("Particle input capacity overflow")?,
    )?;
    let mut owned = Vec::new();
    let inputs = if let StrokePath::SurfaceStabilized(path) = &stroke.path {
        owned
            .try_reserve_exact(len)
            .map_err(|_| "Particle input allocation failed")?;
        for dab in &path.dabs {
            if cancel() {
                return Err("Particle emission cancelled".into());
            }
            owned.push(dab.point.clone());
        }
        owned.as_slice()
    } else {
        emitters(stroke)?
    };
    for point in inputs {
        if cancel() {
            return Err("Particle emission cancelled".into());
        }
        control.counters.work()?;
        let hit =
            project
                .mesh
                .surface_point(&project.mesh.sha256, point.triangle, point.barycentric)?;
        if hit.material != material
            || !point.pressure.is_finite()
            || !(0. ..=1.).contains(&point.pressure)
        {
            return Err(
                "Particle emitter must belong to the selected texture set with valid pressure"
                    .into(),
            );
        }
    }
    let topology = topology::Topology::new(&project.mesh, cancel, control)?;
    let mut lengths = Vec::new();
    lengths
        .try_reserve_exact(len)
        .map_err(|_| "Particle arc allocation failed")?;
    lengths.push(0.);
    // Every discontinuous run gets a birth; distribute remaining births by arc.
    let mut runs = Vec::new();
    runs.try_reserve_exact(len)
        .map_err(|_| "Particle run allocation failed")?;
    let mut start = 0;
    let mut total = 0.;
    for (index, points) in inputs.windows(2).enumerate() {
        if cancel() {
            return Err("Particle emission cancelled".into());
        }
        control.counters.work()?;
        if let Some(delta) = topology.segment(&points[0], &points[1]) {
            total += delta.length();
        } else {
            runs.push((start, index + 1, 1usize));
            start = index + 1;
        }
        lengths.push(total);
    }
    runs.push((start, len, 1usize));
    if runs.len() > settings.count as usize {
        return Err("More disconnected emitter runs than particles; increase count, add intermediate surface points or split the gesture".into());
    }
    let remaining = settings.count as usize - runs.len();
    for extra in 0..remaining {
        let distance = total * (extra as f64 + 0.5) / remaining as f64;
        let index = if total > 0. {
            runs.iter()
                .position(|(_, end, _)| lengths[*end - 1] >= distance)
                .unwrap_or(runs.len() - 1)
        } else {
            extra % runs.len()
        };
        runs[index].2 += 1;
    }
    let count = settings.count as usize * (settings.steps as usize + 1);
    control.charge(
        count
            .checked_mul(std::mem::size_of::<ParticleDab>())
            .ok_or("Particle output capacity overflow")?,
    )?;
    let mut rng = settings.seed;
    let mut dabs = Vec::new();
    dabs.try_reserve_exact(count)
        .map_err(|_| "Particle output allocation failed")?;
    let dt = f64::from(settings.duration) / f64::from(settings.steps);
    let mut run_index = 0;
    let mut run_particle = 0;
    for particle in 0..settings.count {
        if cancel() {
            return Err("Particle simulation cancelled".into());
        }
        let (start, end, births) = runs[run_index];
        let distance = lengths[start]
            + if births == 1 {
                0.
            } else {
                (lengths[end - 1] - lengths[start]) * run_particle as f64 / (births - 1) as f64
            };
        let index = start
            + lengths[start..end]
                .partition_point(|at| *at < distance)
                .min(end - start - 1);
        let mut point = inputs[index].clone();
        if index > start && lengths[index] > lengths[index - 1] {
            let fraction = (distance - lengths[index - 1]) / (lengths[index] - lengths[index - 1]);
            let delta = topology
                .segment(&inputs[index - 1], &inputs[index])
                .ok_or("Particle emitter run changed")?;
            point = inputs[index - 1].clone();
            let mut velocity = DVec3::ZERO;
            if topology.walk(
                &mut point,
                delta * fraction,
                &mut velocity,
                settings,
                cancel,
            )? {
                return Err(
                    "Particle emitter segment leaves the surface; add intermediate surface points"
                        .into(),
                );
            }
            point.pressure = inputs[index - 1].pressure
                + (inputs[index].pressure - inputs[index - 1].pressure) * fraction as f32;
        }
        run_particle += 1;
        if run_particle == births {
            run_index += 1;
            run_particle = 0;
        }
        let source_pressure = point.pressure;
        let n = topology.normal(point.triangle);
        let tangent = n.any_orthonormal_vector();
        let bitangent = n.cross(tangent);
        let angle = random(&mut rng) * std::f64::consts::TAU;
        let direction = tangent * angle.cos() + bitangent * angle.sin();
        let mut velocity = direction * f64::from(settings.initial_speed);
        let offset = direction * (random(&mut rng).sqrt() * f64::from(settings.spread_world));
        topology.walk(&mut point, offset, &mut velocity, settings, cancel)?;
        dabs.push(ParticleDab {
            point: point.clone(),
            direction: velocity.as_vec3().to_array(),
            particle,
            age: 0.,
        });
        for step in 1..=settings.steps {
            control.counters.work()?;
            if cancel() {
                return Err("Particle simulation cancelled".into());
            }
            let normal = topology.normal(point.triangle);
            let acceleration = DVec3::from(settings.acceleration.map(f64::from));
            let wind = DVec3::from(settings.wind.map(f64::from));
            velocity =
                (velocity + (acceleration + wind) * dt) / (1. + f64::from(settings.drag) * dt);
            velocity -= normal * velocity.dot(normal);
            let delta = velocity * dt;
            let stopped = topology.walk(&mut point, delta, &mut velocity, settings, cancel)?;
            let age = if step == settings.steps {
                settings.duration
            } else {
                (f64::from(step) * dt) as f32
            };
            point.pressure = source_pressure * (1. - settings.fade * (age / settings.duration));
            dabs.push(ParticleDab {
                point: point.clone(),
                direction: velocity.as_vec3().to_array(),
                particle,
                age,
            });
            if stopped {
                break;
            }
        }
    }
    Ok(ParticleCapture {
        mesh_hash: project.mesh.sha256.clone(),
        texture_set_id: set,
        dabs,
    })
}
pub(crate) fn prepare(
    project: &AssetProject,
    set: u64,
    stroke: &mut Stroke,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
) -> Result<(), String> {
    let Some(particles) = &stroke.particles else {
        return Ok(());
    };
    if let Some(capture) = &particles.capture {
        if capture.texture_set_id != set {
            return Err("Particle capture belongs to a different texture set".into());
        }
        return particles.validate(project, stroke, cancel);
    }
    particles.settings.validate()?;
    let records = match &stroke.path {
        StrokePath::SurfaceStabilized(path) => path.input.len().saturating_add(path.dabs.len()),
        _ => input_len(stroke)?,
    };
    let _copy = control.scratch.reserve(
        records
            .checked_mul(256)
            .and_then(|n| n.checked_add(8192))
            .ok_or("Particle validation capacity overflow")?,
    )?;
    let mut geometry = stroke.clone();
    geometry.particles = None;
    project.validate_strokes_cancellable(std::slice::from_ref(&geometry), cancel)?;
    let capture = simulate_controlled(project, set, stroke, &particles.settings, cancel, control)?;
    stroke.particles.as_mut().unwrap().capture = Some(capture);
    Ok(())
}
