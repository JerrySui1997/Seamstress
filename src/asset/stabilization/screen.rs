//! Screen-space generation against one immutable opacity/mesh observation.
use super::*;
use crate::asset::{
    self, AssetProject, BrushAlignment, Stroke, StrokePath, brush_presets::BrushAlignmentMode,
    picking::PickSnapshot,
};
use glam::{DVec2, DVec3};

fn direction_at(
    view: &CapturedBrushView,
    hit: &asset::mesh::SurfacePoint,
    footprint: &StabilizedFootprint,
    tangent: DVec2,
) -> Result<[f32; 3], String> {
    if tangent == DVec2::ZERO {
        return Ok([0.; 3]);
    }
    let camera = &view.camera;
    let eye = DVec3::from(camera.eye.map(f64::from));
    let forward = (DVec3::from(camera.target.map(f64::from)) - eye).normalize();
    let right = forward
        .cross(DVec3::from(camera.up.map(f64::from)))
        .normalize();
    let up = right.cross(forward);
    let position = DVec3::from(hit.position.map(f64::from));
    let depth = (position - eye).dot(forward);
    let ray = (position - eye) / depth;
    let focal = view.viewport[1] as f64
        / (2. * (f64::from(camera.vertical_fov_degrees).to_radians() * 0.5).tan());
    let differential = (right * tangent.x - up * tangent.y) / focal;
    let normal = match footprint {
        StabilizedFootprint::Explicit {
            alignment: BrushAlignment::FixedPlane { frame },
            ..
        } => DVec3::from(frame.normal.map(f64::from)),
        StabilizedFootprint::Explicit {
            alignment: BrushAlignment::CameraPlane,
            ..
        } => -forward,
        _ => DVec3::from(hit.normal.map(f64::from)),
    };
    let denominator = normal.dot(ray);
    if denominator == 0. || !denominator.is_finite() {
        return Err("Filtered direction has no selected-plane ray differential; choose another plane or view".into());
    }
    let direction = depth * (differential - ray * (normal.dot(differential) / denominator));
    let stored = direction.to_array().map(|v| v as f32);
    if !direction.is_finite()
        || direction.length_squared() == 0.
        || stored.iter().any(|v| !v.is_finite())
        || stored == [0.; 3]
    {
        return Err("Filtered selected-plane direction is not representable".into());
    }
    Ok(stored)
}
fn capture_footprint(
    intent: &StabilizedFootprintIntent,
    hit: &asset::mesh::SurfacePoint,
) -> Result<StabilizedFootprint, String> {
    Ok(match intent {
        StabilizedFootprintIntent::Legacy {
            radius_world,
            reach,
        } => StabilizedFootprint::Legacy {
            radius_world: *radius_world,
            reach: *reach,
        },
        StabilizedFootprintIntent::Explicit {
            alignment,
            sizing,
            reach,
        } => StabilizedFootprint::Explicit {
            alignment: match alignment {
                BrushAlignmentMode::TangentPlane => BrushAlignment::TangentPlane,
                BrushAlignmentMode::FixedPlane => BrushAlignment::FixedPlane {
                    frame: asset::brush_geometry::tangent_frame(hit.normal)?,
                },
                BrushAlignmentMode::CameraPlane => BrushAlignment::CameraPlane,
            },
            sizing: *sizing,
            reach: *reach,
        },
    })
}

pub fn prepare_screen(
    project: &AssetProject,
    target: u64,
    request: StabilizedStrokeRequest,
    snapshot: &PickSnapshot,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<Stroke>, String> {
    let mut control = WorkControl::new(ScratchBudget::default(), Arc::new(Counters::default()));
    prepare_screen_controlled(project, target, request, snapshot, cancel, &mut control)
}
pub(crate) fn prepare_screen_controlled(
    project: &AssetProject,
    target: u64,
    request: StabilizedStrokeRequest,
    snapshot: &PickSnapshot,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
) -> Result<Option<Stroke>, String> {
    if let Some(protection) = &request.protection {
        protection.validate_cancellable(project, cancel)?;
        control.charge(protection.heap_bytes().saturating_mul(2))?;
    }
    if let Some(projector) = &request.projector {
        projector.validate(project)?;
        control.charge(
            projector
                .mesh_hash
                .capacity()
                .saturating_add(projector.settings.heap_bytes()),
        )?;
    }
    let StabilizedStrokeRequest {
        protection,
        particles,
        sampling,
        projector,
        reference_resolution,
        mode,
        brush,
        clone_offset,
        settings,
        input,
    } = request;
    let RawStrokeInput::Screen {
        points,
        mesh_hash,
        view,
        footprint,
    } = input
    else {
        return Err("Screen stabilization input required".into());
    };
    if mesh_hash != project.mesh.sha256 || mesh_hash != snapshot.mesh().sha256 {
        return Err("Stabilized input has a stale mesh binding".into());
    }
    let material = project.texture_set(target)?.material;
    settings.validate()?;
    asset::validate_resolution(reference_resolution)?;
    if points.is_empty() || points.len() > MAX_INPUTS {
        return Err("Screen stabilization needs 1–100000 inputs".into());
    }
    match footprint {
        StabilizedFootprintIntent::Explicit { sizing, .. } => sizing.validate_brush(&brush)?,
        _ => asset::validate_brush(&brush)?,
    }
    control.charge_input(
        points
            .capacity()
            .checked_mul(std::mem::size_of::<InputPoint>())
            .ok_or("Preparation size overflow")?,
    )?;
    control
        .counters
        .input_records
        .store(points.len(), Ordering::Relaxed);
    let mut trajectory = Vec::new();
    let mut trajectory_permit = control.scratch.reserve(0)?;
    let mut filter = LazyMouseState::new(settings)?;
    filter.counters = control.counters.clone();
    let mut append = |point| {
        trajectory_permit.reserve_vec(&mut trajectory, MAX_OPERATIONS)?;
        trajectory.push(point);
        Ok(())
    };
    for &point in &points {
        filter.push(point, cancel, &mut append)?;
    }
    filter.end(cancel, &mut append)?;
    let mut arcs_permit = control
        .scratch
        .reserve(points.len() * std::mem::size_of::<f64>())?;
    let mut arcs = Vec::with_capacity(points.len());
    arcs_permit.resize(arcs.capacity() * std::mem::size_of::<f64>())?;
    arcs.push(0.);
    for pair in points.windows(2) {
        control.counters.work()?;
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        arcs.push(
            arcs.last().copied().unwrap_or(0.)
                + (DVec2::from(pair[1].position.map(f64::from))
                    - DVec2::from(pair[0].position.map(f64::from)))
                .length(),
        );
    }
    let provenance = DabResampler {
        spacing: 1.,
        remaining: 1.,
        last: None,
        dabs: Vec::new(),
        dab_permit: control.scratch.reserve(0)?,
        scale: DVec2::ONE,
        source_arcs: &arcs,
        counters: control.counters.clone(),
    };
    let components = asset::brush_geometry::component_ids(project, cancel)?;
    let mut dab_permit = control.scratch.reserve(0)?;
    let mut stroke: Option<Stroke> = None;
    let mut rays = 0usize;
    let mut previous_component = None;
    let mut last_checked = None;
    let mut check_hit = |point: FilterPoint,
                         tangent: DVec2,
                         emit: bool,
                         stroke: &mut Option<Stroke>|
     -> Result<bool, String> {
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        rays += 1;
        control.counters.rays.store(rays, Ordering::Relaxed);
        control.counters.work()?;
        let pixel = point.position.map(|v| v as f32);
        let hit = snapshot.pick_captured(pixel, view.viewport, &view.camera, cancel)?;
        let valid = hit.filter(|hit| hit.material == material);
        let Some(hit) = valid else {
            if stroke.is_some() {
                return Err("Stabilized trajectory missed the selected material; shorten the gesture or change view".into());
            }
            return Ok(false);
        };
        let initial = stroke.is_none();
        if initial {
            let captured = capture_footprint(&footprint, &hit)?;
            *stroke = Some(Stroke {
                protection: protection.clone(),
                particles: particles.clone(),
                sampling: sampling.clone(),
                projector: projector.clone(),
                evaluator_version: 2,
                reference_resolution,
                mode,
                brush: brush.clone(),
                clone_offset,
                path: StrokePath::SurfaceStabilized(SurfaceStabilizedPath {
                    settings,
                    mesh_hash: mesh_hash.clone(),
                    view: view.clone(),
                    footprint: captured,
                    spacing_pixels: 0.,
                    input: Vec::new(),
                    dabs: Vec::new(),
                }),
            });
        }
        let current = stroke
            .as_mut()
            .ok_or("Resolved stroke initialization failed")?;
        let StrokePath::SurfaceStabilized(path) = &mut current.path else {
            unreachable!()
        };
        if path.dabs.len() == 1 && path.dabs[0].direction == [0.; 3] && tangent != DVec2::ZERO {
            let first = &path.dabs[0].point;
            let first_hit =
                project
                    .mesh
                    .surface_point(&mesh_hash, first.triangle, first.barycentric)?;
            path.dabs[0].direction = direction_at(&view, &first_hit, &path.footprint, tangent)?;
        }
        if initial || emit {
            control.counters.work()?;
            if path.dabs.len() >= MAX_DABS {
                return Err(
                    "Stabilized dab limit reached; shorten input or increase spacing".into(),
                );
            }
            let component = components[hit.triangle as usize];
            let direction = direction_at(&view, &hit, &path.footprint, tangent)?;
            dab_permit.reserve_vec(&mut path.dabs, MAX_DABS)?;
            path.dabs.push(SurfaceDab {
                point: SurfaceSample {
                    triangle: hit.triangle,
                    barycentric: hit.barycentric,
                    pressure: point.pressure,
                },
                pixel,
                direction,
                source: point.source,
                component_restart: previous_component != Some(component),
            });
            previous_component = Some(component);
        }
        if initial {
            let spacing = asset::brush_geometry::stabilized_spacing_pixels(project, current)?;
            if let StrokePath::SurfaceStabilized(path) = &mut current.path {
                path.spacing_pixels = spacing;
            }
        }
        Ok(initial)
    };
    let first = *trajectory
        .first()
        .ok_or("Stabilization produced no trajectory")?;
    check_hit(first, DVec2::ZERO, false, &mut stroke)?;
    let spacing = |stroke: &Option<Stroke>| match stroke.as_ref().map(|s| &s.path) {
        Some(StrokePath::SurfaceStabilized(path)) => f64::from(path.spacing_pixels),
        _ => f64::INFINITY,
    };
    let mut dab_remaining = spacing(&stroke);
    let mut visibility_remaining = 0.25f64;
    for pair in trajectory.windows(2) {
        control.counters.work()?;
        let a = pair[0];
        let b = pair[1];
        let delta = DVec2::from(b.position) - DVec2::from(a.position);
        let length = delta.length();
        if length == 0. {
            continue;
        }
        let tangent = delta / length;
        let mut distance = 0.;
        while distance < length {
            let step = (length - distance)
                .min(visibility_remaining)
                .min(dab_remaining);
            let next = distance + step;
            if !next.is_finite() || next <= distance {
                return Err("Stabilized screen spacing cannot advance".into());
            }
            distance = next;
            visibility_remaining -= step;
            dab_remaining -= step;
            let fraction = distance / length;
            let point = FilterPoint {
                position: (DVec2::from(a.position) + delta * fraction).to_array(),
                pressure: interpolate_pressure(a.pressure, b.pressure, fraction),
                source: provenance.interpolate_source(a.source, b.source, fraction),
            };
            let emit = dab_remaining <= 0.;
            let initialized = check_hit(point, tangent, emit, &mut stroke)?;
            last_checked = Some((point, tangent));
            if initialized || emit {
                dab_remaining = spacing(&stroke);
            }
            if visibility_remaining <= 0. {
                visibility_remaining = 0.25;
            }
        }
    }
    if settings.finish == FinishPolicy::Cursor
        && let Some((point, tangent)) = last_checked
    {
        let needs = stroke.as_ref().is_some_and(|s| match &s.path {
            StrokePath::SurfaceStabilized(path) => path
                .dabs
                .last()
                .is_some_and(|dab| dab.pixel != point.position.map(|v| v as f32)),
            _ => false,
        });
        if needs {
            check_hit(point, tangent, true, &mut stroke)?;
        }
    }
    drop(check_hit);
    control
        .counters
        .input_records
        .store(points.len(), Ordering::Relaxed);
    control.retain(dab_permit);
    if let Some(current) = &mut stroke {
        if let StrokePath::SurfaceStabilized(path) = &mut current.path {
            path.input = points;
        }
        validate_resolved_controlled(project, current, cancel, &control.counters)?;
    }
    Ok(stroke)
}
