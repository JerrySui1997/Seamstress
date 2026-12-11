//! Captured planar brush geometry shared by validation and worker replay.
use super::{
    AssetProject, BrushAlignment, ObjectPlaneFrame, Stroke, StrokePath, SurfaceBrushFramePath,
    SurfaceSample,
};
use glam::{Quat, Vec3};
mod metric;
use metric::{MetricAnchor, MetricSample};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
};
pub const COMPILED_FRAME_STAMP_BYTES: usize = 7 * std::mem::size_of::<[f32; 4]>();
const FRAME_PLAN_BYTES: u64 = 512 * 1024 * 1024;
static FRAME_PLAN_USED: AtomicU64 = AtomicU64::new(0);
#[derive(Debug)]
pub(crate) struct PlanReservation {
    ledger: &'static AtomicU64,
    bytes: u64,
}
impl PlanReservation {
    fn acquire(bytes: u64) -> Result<Self, String> {
        Self::acquire_from(&FRAME_PLAN_USED, bytes, FRAME_PLAN_BYTES)
    }
    fn acquire_from(ledger: &'static AtomicU64, bytes: u64, limit: u64) -> Result<Self, String> {
        #[allow(deprecated)]
        ledger
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes).filter(|total| *total <= limit)
            })
            .map_err(
                |_| "Brush planning memory budget exceeded; shorten the stroke or increase spacing",
            )?;
        Ok(Self { ledger, bytes })
    }
}
impl Drop for PlanReservation {
    fn drop(&mut self) {
        self.ledger.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

const MAX_STAMPS: usize = 1_000_000;

#[derive(Clone, Debug)]
pub struct FrameStamp {
    pub point: [f32; 4],
    pub normal: [f32; 4],
    pub uv: [f32; 4],
    pub dynamics: [f32; 4],
    pub plane_u: [f32; 4],
    pub plane_v: [f32; 4],
    pub plane_depth: [f32; 4],
    pub bounds: ([f32; 3], [f32; 3]),
}
#[derive(Debug)]
pub struct FrameStrokePlan {
    pub stamps: Vec<FrameStamp>,
    pub(crate) reservation: PlanReservation,
}

pub fn legacy_reference_radius_world(
    radius_texels: f32,
    resolution: [u32; 2],
    bounds: ([f32; 3], [f32; 3]),
) -> Result<f32, String> {
    if !radius_texels.is_finite()
        || !(0.01..=8192.).contains(&radius_texels)
        || resolution.contains(&0)
    {
        return Err(
            "Enter a valid reference-texel radius and resolution before selecting Object units"
                .into(),
        );
    }
    let low = Vec3::from(bounds.0);
    let high = Vec3::from(bounds.1);
    if !low.is_finite() || !high.is_finite() || (high - low).min_element() < 0. {
        return Err("Mesh bounds cannot initialize an object radius".into());
    }
    // Preserve the legacy native f32 evaluation order.
    let radius =
        radius_texels / resolution[0].max(resolution[1]) as f32 * (high - low).max_element();
    if !radius.is_finite() || radius <= 0. || !radius.recip().is_finite() {
        return Err(
            "Mesh scale cannot initialize Object units; enter a finite positive object radius"
                .into(),
        );
    }
    Ok(radius)
}
fn normal(value: Vec3) -> Result<Vec3, String> {
    if !value.is_finite() || value.length_squared() < 1e-12 || !value.length_squared().is_finite() {
        return Err(
            "Brush source normal is degenerate; lift and restart on a valid surface".into(),
        );
    }
    Ok(value.normalize())
}
pub fn tangent_frame(source: [f32; 3]) -> Result<ObjectPlaneFrame, String> {
    let n = normal(source.into())?;
    let t = n
        .cross(if n.x.abs() < 0.8 { Vec3::X } else { Vec3::Y })
        .normalize();
    Ok(frame(t, n))
}
fn frame(tangent: Vec3, n: Vec3) -> ObjectPlaneFrame {
    let t = (tangent - n * tangent.dot(n)).normalize();
    ObjectPlaneFrame {
        tangent: t.to_array(),
        bitangent: n.cross(t).to_array(),
        normal: n.to_array(),
    }
}
fn path(stroke: &Stroke) -> Result<&SurfaceBrushFramePath, String> {
    match &stroke.path {
        StrokePath::SurfaceBrushFrame(path) => Ok(path),
        _ => Err("Captured frame planner needs a surface_brush_frame stroke".into()),
    }
}
#[derive(Clone, Copy)]
struct Anchor {
    position: Vec3,
    normal: Vec3,
    pressure: f32,
    triangle: u32,
}
fn anchor(
    project: &AssetProject,
    path: &SurfaceBrushFramePath,
    sample: &SurfaceSample,
) -> Result<Anchor, String> {
    let hit = project
        .mesh
        .surface_point(&path.mesh_hash, sample.triangle, sample.barycentric)?;
    let triangle = &project.mesh.triangles[sample.triangle as usize];
    let raw = triangle.vertices.iter().zip(sample.barycentric).fold(
        Vec3::ZERO,
        |sum, (&index, weight)| {
            sum + Vec3::from(project.mesh.vertices[index as usize].normal) * weight
        },
    );
    if !sample.pressure.is_finite() || !(0.0..=1.).contains(&sample.pressure) {
        return Err("Brush pressure must be between zero and one".into());
    }
    Ok(Anchor {
        position: hit.position.into(),
        normal: normal(raw)?,
        pressure: sample.pressure,
        triangle: sample.triangle,
    })
}

pub fn validate_frame_stroke(project: &AssetProject, stroke: &Stroke) -> Result<(), String> {
    validate(project, stroke, &|| false).map(|_| ())
}

/// Conservative owner-safe count bound for preallocation and GPU binding checks.
pub fn frame_stamp_count_bound(
    project: &AssetProject,
    stroke: &Stroke,
    cancel: &dyn Fn() -> bool,
) -> Result<usize, String> {
    validate(project, stroke, cancel)
}
fn validate(
    project: &AssetProject,
    stroke: &Stroke,
    cancel: &dyn Fn() -> bool,
) -> Result<usize, String> {
    let path = path(stroke)?;
    path.sizing.validate_brush(&stroke.brush)?;
    path.reach.validate()?;
    if stroke.evaluator_version != 2 || path.points.is_empty() || path.points.len() > 100_000 {
        return Err("Captured brush frames require evaluator 2 and 1–100000 source samples".into());
    }
    if (matches!(path.alignment, BrushAlignment::CameraPlane)
        || path.sizing == super::BrushSizing::Viewport)
        != path.view.is_some()
    {
        return Err(
            "Captured view is required for camera-plane alignment or viewport sizing".into(),
        );
    }
    if let BrushAlignment::FixedPlane { frame } = &path.alignment {
        frame.validate()?;
    }
    let spacing = stroke.brush.radius * stroke.brush.spacing;
    if !spacing.is_finite() || spacing <= 0. || !spacing.recip().is_finite() {
        return Err("Brush spacing is not representable at this object radius".into());
    }
    // A conservative bound over source segments needs no topology scan.
    let mut count = path.points.len() as f64;
    let mut previous: Option<Anchor> = None;
    let mut previous_metric: Option<MetricAnchor> = None;
    for sample in &path.points {
        check(cancel)?;
        let current = anchor(project, path, sample)?;
        let current_metric = if path.sizing == super::BrushSizing::Object {
            None
        } else {
            Some(metric::source(project, stroke, current)?)
        };
        if let Some(view) = &path.view {
            view.camera
                .project_pixel(current.position.to_array(), view.viewport)?;
        }
        if let Some(old) = previous {
            if old.normal.dot(current.normal) <= -1. + 1e-6 {
                return Err(
                    "Consecutive brush source normals are antipodal; lift and restart the stroke"
                        .into(),
                );
            }
            let distance = (current.position.as_dvec3() - old.position.as_dvec3()).length();
            let step = match (previous_metric, current_metric) {
                (Some(a), Some(b)) => {
                    stroke.brush.radius as f64
                        * stroke.brush.spacing as f64
                        * a.minimum.min(b.minimum)
                }
                _ => spacing as f64,
            };
            if !step.is_finite() || step <= 0. {
                return Err("Brush spacing is not representable".into());
            }
            count += (distance / step).ceil();
        }
        let pressure = stroke
            .brush
            .dynamics
            .size_pressure
            .response(current.pressure);
        if current.pressure > 0. && pressure == 0. {
            return Err("Size pressure underflowed; increase radius or minimum size".into());
        }
        // SplitMix's largest draw is 1 - 2^-24, even with maximum size jitter.
        let minimum_size = 1. - stroke.brush.size_jitter * (1. - 1. / 16777216.);
        if let Some(metric) = current_metric {
            metric.validate_compiled(stroke, minimum_size)?;
        }
        let effective = stroke.brush.radius * minimum_size * pressure;
        if pressure > 0. && (effective <= 0. || !effective.recip().is_finite()) {
            return Err("Size pressure and jitter produce an unrepresentable footprint; increase radius or minimum size".into());
        }
        let expansion = stroke.brush.radius as f64
            * current_metric.map_or(1., |m| m.maximum)
            * (1. + path.reach.depth_radius as f64 + stroke.brush.dynamics.position_jitter as f64);
        if !count.is_finite()
            || count > MAX_STAMPS as f64
            || current
                .position
                .to_array()
                .iter()
                .any(|x| (*x as f64).abs() + expansion > f32::MAX as f64)
        {
            return Err("Brush footprint exceeds finite bounds or one million compiled stamps; increase spacing or shorten the stroke".into());
        }
        previous = Some(current);
        previous_metric = current_metric;
    }
    Ok(count.ceil() as usize)
}
fn check(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("Brush frame planning cancelled".into())
    } else {
        Ok(())
    }
}
/// Match legacy geometric-position welding, including UV seams and signed zero.
pub fn component_ids(
    project: &AssetProject,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u32>, String> {
    let mut parent = (0..project.mesh.triangles.len()).collect::<Vec<_>>();
    let mut owners = HashMap::new();
    fn root(
        parent: &mut [usize],
        mut i: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<usize, String> {
        let start = i;
        while parent[i] != i {
            check(cancel)?;
            i = parent[i];
        }
        let representative = i;
        i = start;
        while parent[i] != i {
            let next = parent[i];
            parent[i] = representative;
            i = next;
        }
        Ok(representative)
    }
    for (i, triangle) in project.mesh.triangles.iter().enumerate() {
        check(cancel)?;
        for index in triangle.vertices {
            let pos = project.mesh.vertices[index as usize]
                .position
                .map(|v| if v == 0. { 0 } else { v.to_bits() });
            let key = (triangle.part, pos);
            if let Some(&other) = owners.get(&key) {
                let a = root(&mut parent, i, cancel)?;
                let b = root(&mut parent, other, cancel)?;
                parent[a] = b;
            } else {
                owners.insert(key, i);
            }
        }
    }
    let mut result = Vec::with_capacity(parent.len());
    for i in 0..parent.len() {
        check(cancel)?;
        result.push(root(&mut parent, i, cancel)? as u32);
    }
    Ok(result)
}
fn random(state: &mut u64) -> f32 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((z ^ (z >> 31)) >> 40) as f32 / 16777216.
}
struct Planner<'a> {
    stroke: &'a Stroke,
    path: &'a SurfaceBrushFramePath,
    stamps: Vec<FrameStamp>,
    rng: u64,
    previous: Option<ObjectPlaneFrame>,
    metric: Option<MetricSample>,
    cancel: &'a dyn Fn() -> bool,
}
impl Planner<'_> {
    fn emit(
        &mut self,
        anchor: Anchor,
        direction: Vec3,
        component: u32,
        restart: bool,
    ) -> Result<(), String> {
        check(self.cancel)?;
        if self.stamps.len() >= MAX_STAMPS {
            return Err("Brush replay exceeds one million stamps".into());
        }
        let basis = match &self.path.alignment {
            BrushAlignment::FixedPlane { frame: basis } => frame(
                Vec3::from(basis.tangent),
                Vec3::from(basis.normal).normalize(),
            ),
            BrushAlignment::CameraPlane => {
                let camera = &self
                    .path
                    .view
                    .as_ref()
                    .ok_or("Camera frame is missing")?
                    .camera;
                let n = (Vec3::from(camera.eye) - Vec3::from(camera.target)).normalize();
                frame(Vec3::from(camera.up).cross(n).normalize(), n)
            }
            BrushAlignment::TangentPlane => match self.previous.filter(|_| !restart) {
                Some(previous) => {
                    let old = Vec3::from(previous.normal);
                    if old.dot(anchor.normal) <= -1. + 1e-6 {
                        return Err(
                            "Transported brush normals are antipodal; lift and restart".into()
                        );
                    }
                    let rotation = Quat::from_rotation_arc(old, anchor.normal);
                    frame(rotation * Vec3::from(previous.tangent), anchor.normal)
                }
                None => tangent_frame(anchor.normal.to_array())?,
            },
        };
        self.previous = Some(basis);
        let brush = &self.stroke.brush;
        let size = 1. - brush.size_jitter * random(&mut self.rng);
        let mut angle = brush.angle
            + (random(&mut self.rng) * 2. - 1.) * std::f32::consts::PI * brush.angle_jitter;
        let size_pressure = brush.dynamics.size_pressure.response(anchor.pressure);
        if anchor.pressure > 0. && size_pressure == 0. {
            return Err("Interpolated size pressure underflowed; increase minimum size or restart the stroke".into());
        }
        let flow = brush.dynamics.flow_pressure.response(anchor.pressure)
            * (1. - brush.dynamics.flow_jitter * random(&mut self.rng));
        let scatter_angle = random(&mut self.rng) * std::f32::consts::TAU;
        let scatter_radius = random(&mut self.rng).sqrt() * brush.dynamics.position_jitter;
        if let Some(metric) = self.metric {
            self.stamps.push(metric.compile(
                self.stroke,
                anchor,
                basis,
                direction,
                component,
                metric::StampDynamics {
                    size,
                    angle,
                    size_pressure,
                    flow,
                    scatter_angle,
                    scatter_radius,
                },
            )?);
            return Ok(());
        }
        let t = Vec3::from(basis.tangent);
        let b = Vec3::from(basis.bitangent);
        let n = Vec3::from(basis.normal);
        let projected = glam::Vec2::new(direction.dot(t), direction.dot(b));
        if brush.dynamics.follow_direction && projected.length_squared() > 1e-12 {
            angle += projected.y.atan2(projected.x);
        }
        let centre = anchor.position
            + (t * scatter_angle.cos() + b * scatter_angle.sin()) * (scatter_radius * brush.radius);
        let radius = brush.radius * size * size_pressure;
        if size_pressure > 0. && size > 0. && radius == 0. {
            return Err(
                "Compiled brush radius underflowed; increase radius or minimum size".into(),
            );
        }
        let inverse = if radius == 0. { 0. } else { radius.recip() };
        let depth = self.path.reach.depth_radius * radius;
        let extent =
            Vec3::from((t * t + b * b).to_array().map(f32::sqrt)) * radius + n.abs() * depth;
        let u = t * inverse;
        let v = b * inverse;
        if !centre.is_finite()
            || !u.is_finite()
            || !v.is_finite()
            || !extent.is_finite()
            || !depth.is_finite()
            || !(centre - extent).is_finite()
            || !(centre + extent).is_finite()
        {
            return Err("Compiled brush footprint is not representable".into());
        }
        self.stamps.push(FrameStamp {
            point: centre.extend(anchor.pressure).to_array(),
            normal: anchor.normal.extend(brush.radius * size).to_array(),
            uv: [angle, 0., component as f32, 1.],
            dynamics: [size_pressure, flow, 0., 0.],
            plane_u: u.extend(0.).to_array(),
            plane_v: v.extend(0.).to_array(),
            plane_depth: n.extend(depth).to_array(),
            bounds: ((centre - extent).to_array(), (centre + extent).to_array()),
        });
        Ok(())
    }
}
pub fn plan_frame_stroke(
    project: &AssetProject,
    stroke: &Stroke,
    cancel: &dyn Fn() -> bool,
) -> Result<FrameStrokePlan, String> {
    let count = validate(project, stroke, cancel)?;
    let path = path(stroke)?;
    // Account the stamp allocation and transient anchor/topology workspace together.
    // The topology allowance includes union parents, output IDs and hash-table entries.
    let bytes = count
        .checked_mul(std::mem::size_of::<FrameStamp>() + COMPILED_FRAME_STAMP_BYTES)
        .and_then(|n| n.checked_add(path.points.len() * std::mem::size_of::<Anchor>()))
        .and_then(|n| {
            n.checked_add(if path.sizing == super::BrushSizing::Object {
                0
            } else {
                path.points.len() * std::mem::size_of::<MetricAnchor>()
            })
        })
        .and_then(|n| n.checked_add(project.mesh.triangles.len().checked_mul(256)?))
        .ok_or("Brush planning allocation size overflow")?;
    let reservation = PlanReservation::acquire(bytes as u64)?;
    let mut stamps = Vec::new();
    stamps
        .try_reserve_exact(count)
        .map_err(|_| "Brush planning allocation failed; shorten the stroke")?;
    let components = component_ids(project, cancel)?;
    let anchors = path
        .points
        .iter()
        .map(|sample| {
            check(cancel)?;
            anchor(project, path, sample)
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut planner = Planner {
        stroke,
        path,
        stamps,
        rng: stroke.brush.seed,
        previous: None,
        metric: None,
        cancel,
    };
    let component = |anchor: Anchor| components[anchor.triangle as usize];
    if path.sizing != super::BrushSizing::Object {
        let metrics = anchors
            .iter()
            .map(|a| {
                check(cancel)?;
                metric::source(project, stroke, *a)
            })
            .collect::<Result<Vec<_>, String>>()?;
        let first = metrics[0];
        let direction = metrics
            .get(1)
            .filter(|b| component(b.anchor) == component(first.anchor))
            .map_or(Vec3::ZERO, |b| b.anchor.position - first.anchor.position);
        planner.metric = Some(MetricSample {
            a: first,
            b: first,
            fraction: 0.,
        });
        planner.emit(first.anchor, direction, component(first.anchor), true)?;
        let mut phase = 1f64;
        for pair in metrics.windows(2) {
            check(cancel)?;
            let a = pair[0];
            let b = pair[1];
            if component(a.anchor) != component(b.anchor) {
                planner.metric = Some(MetricSample {
                    a: b,
                    b,
                    fraction: 0.,
                });
                planner.emit(b.anchor, Vec3::ZERO, component(b.anchor), true)?;
                phase = 1.;
                continue;
            }
            let distance = (b.anchor.position.as_dvec3() - a.anchor.position.as_dvec3()).length();
            if distance == 0. {
                continue;
            }
            let step =
                stroke.brush.radius as f64 * stroke.brush.spacing as f64 * a.minimum.min(b.minimum);
            let mut d = phase * step;
            let mut last_emission = None;
            if !d.is_finite() || d <= 0. {
                return Err("Brush phase cannot advance at this scale".into());
            }
            while d <= distance {
                let fraction = d / distance;
                let f = fraction as f32;
                planner.metric = Some(MetricSample { a, b, fraction });
                planner.emit(
                    Anchor {
                        position: a.anchor.position.lerp(b.anchor.position, f),
                        normal: normal(a.anchor.normal.lerp(b.anchor.normal, f))?,
                        pressure: a.anchor.pressure + (b.anchor.pressure - a.anchor.pressure) * f,
                        triangle: a.anchor.triangle,
                    },
                    b.anchor.position - a.anchor.position,
                    component(a.anchor),
                    false,
                )?;
                last_emission = Some(d);
                let next = d + step;
                if !next.is_finite() || next <= d {
                    return Err("Brush spacing cannot advance at this scale".into());
                }
                d = next;
            }
            phase = match last_emission {
                Some(last) => 1. - (distance - last) / step,
                None => phase - distance / step,
            };
            if !phase.is_finite() || phase <= 0. || phase > 1. {
                return Err("Brush phase lost precision; shorten the stroke".into());
            }
        }
        return Ok(FrameStrokePlan {
            stamps: planner.stamps,
            reservation,
        });
    }
    let first = anchors[0];
    let direction = anchors
        .get(1)
        .filter(|next| component(**next) == component(first))
        .map_or(Vec3::ZERO, |next| next.position - first.position);
    planner.emit(first, direction, component(first), true)?;
    let spacing = (stroke.brush.radius * stroke.brush.spacing) as f64;
    let mut until = spacing;
    for pair in anchors.windows(2) {
        check(cancel)?;
        let a = pair[0];
        let b = pair[1];
        if component(a) != component(b) {
            planner.emit(b, Vec3::ZERO, component(b), true)?;
            until = spacing;
            continue;
        }
        let delta = b.position - a.position;
        let distance = (b.position.as_dvec3() - a.position.as_dvec3()).length();
        let mut d = until;
        while d <= distance {
            let fraction = (d / distance) as f32;
            planner.emit(
                Anchor {
                    position: a.position.lerp(b.position, fraction),
                    normal: normal(a.normal.lerp(b.normal, fraction))?,
                    pressure: a.pressure + (b.pressure - a.pressure) * fraction,
                    triangle: a.triangle,
                },
                delta,
                component(a),
                false,
            )?;
            let next = d + spacing;
            if next <= d {
                return Err("Brush spacing cannot advance at this scale".into());
            }
            d = next;
        }
        until = d - distance;
    }
    Ok(FrameStrokePlan {
        stamps: planner.stamps,
        reservation,
    })
}

/// Compile each authoritative resolved surface dab exactly once.
pub fn plan_stabilized_stroke(
    project: &AssetProject,
    stroke: &Stroke,
    cancel: &dyn Fn() -> bool,
) -> Result<FrameStrokePlan, String> {
    plan_stabilized_stroke_controlled(
        project,
        stroke,
        cancel,
        &super::stabilization::control::Counters::default(),
    )
}
pub(crate) fn plan_stabilized_stroke_controlled(
    project: &AssetProject,
    stroke: &Stroke,
    cancel: &dyn Fn() -> bool,
    counters: &super::stabilization::control::Counters,
) -> Result<FrameStrokePlan, String> {
    use super::stabilization::StabilizedFootprint;
    let StrokePath::SurfaceStabilized(resolved) = &stroke.path else {
        return Err("Resolved surface dabs required".into());
    };
    let (alignment, sizing, reach, radius) = match &resolved.footprint {
        StabilizedFootprint::Legacy {
            radius_world,
            reach,
        } => (
            BrushAlignment::TangentPlane,
            super::BrushSizing::Object,
            *reach,
            *radius_world,
        ),
        StabilizedFootprint::Explicit {
            alignment,
            sizing,
            reach,
        } => (alignment.clone(), *sizing, *reach, stroke.brush.radius),
    };
    let mut brush = stroke.brush.clone();
    brush.radius = radius;
    let frame_stroke = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: stroke.reference_resolution,
        mode: stroke.mode,
        brush,
        clone_offset: stroke.clone_offset,
        path: StrokePath::SurfaceBrushFrame(SurfaceBrushFramePath {
            mesh_hash: resolved.mesh_hash.clone(),
            points: Vec::new(),
            reach,
            alignment,
            sizing,
            view: Some(resolved.view.clone()),
        }),
    };
    let path = path(&frame_stroke)?;
    sizing.validate_brush(&frame_stroke.brush)?;
    reach.validate()?;
    if let BrushAlignment::FixedPlane { frame } = &path.alignment {
        frame.validate()?;
    }
    let count = resolved.dabs.len();
    if count == 0 || count > super::stabilization::MAX_DABS {
        return Err("Resolved surface path needs 1–100000 dabs".into());
    }
    let bytes = count
        .checked_mul(std::mem::size_of::<FrameStamp>() + COMPILED_FRAME_STAMP_BYTES)
        .and_then(|bytes| bytes.checked_add(project.mesh.triangles.len().checked_mul(256)?))
        .ok_or("Resolved brush allocation size overflow")?;
    let reservation = PlanReservation::acquire(bytes as u64)?;
    let components = component_ids(project, cancel)?;
    let mut stamps = Vec::new();
    stamps
        .try_reserve_exact(count)
        .map_err(|_| "Resolved brush allocation failed")?;
    let mut planner = Planner {
        stroke: &frame_stroke,
        path,
        stamps,
        rng: stroke.brush.seed,
        previous: None,
        metric: None,
        cancel,
    };
    let mut previous_component = None;
    for dab in &resolved.dabs {
        check(cancel)?;
        counters.work()?;
        let anchor = anchor(project, path, &dab.point)?;
        resolved
            .view
            .camera
            .project_pixel(anchor.position.to_array(), resolved.view.viewport)?;
        let component = components[anchor.triangle as usize];
        let restart = previous_component != Some(component);
        if dab.component_restart != restart {
            return Err("Resolved dab component restart does not match mesh topology".into());
        }
        if !Vec3::from(dab.direction).is_finite() {
            return Err("Resolved dab direction must be finite".into());
        }
        if sizing != super::BrushSizing::Object {
            let source = metric::source(project, &frame_stroke, anchor)?;
            planner.metric = Some(MetricSample {
                a: source,
                b: source,
                fraction: 0.,
            });
        }
        planner.emit(anchor, Vec3::from(dab.direction), component, restart)?;
        previous_component = Some(component);
    }
    Ok(FrameStrokePlan {
        stamps: planner.stamps,
        reservation,
    })
}

/// Compile individually resolved particle dabs; never bridge separate particles.
pub(crate) fn plan_particles(
    project: &AssetProject,
    stroke: &Stroke,
    cancel: &dyn Fn() -> bool,
) -> Result<FrameStrokePlan, String> {
    let particles = stroke
        .particles
        .as_ref()
        .ok_or("Missing particle capture")?;
    particles.validate(project, stroke, cancel)?;
    let capture = particles.capture.as_ref().ok_or("Missing particle dabs")?;
    let reach = super::SurfaceBrushReach::default();
    let mut brush = stroke.brush.clone();
    brush.radius = particles.settings.radius_world;
    let frame_stroke = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: stroke.reference_resolution,
        mode: stroke.mode,
        brush,
        clone_offset: [0.; 2],
        path: StrokePath::SurfaceBrushFrame(SurfaceBrushFramePath {
            mesh_hash: capture.mesh_hash.clone(),
            points: Vec::new(),
            reach,
            alignment: BrushAlignment::TangentPlane,
            sizing: super::BrushSizing::Object,
            view: None,
        }),
    };
    let path = path(&frame_stroke)?;
    let bytes = capture
        .dabs
        .len()
        .checked_mul(std::mem::size_of::<FrameStamp>() + COMPILED_FRAME_STAMP_BYTES)
        .and_then(|n| n.checked_add(project.mesh.triangles.len().checked_mul(256)?))
        .ok_or("Particle planning allocation overflow")?;
    let reservation = PlanReservation::acquire(bytes as u64)?;
    let components = component_ids(project, cancel)?;
    let mut stamps = Vec::new();
    stamps
        .try_reserve_exact(capture.dabs.len())
        .map_err(|_| "Particle stamp allocation failed")?;
    let mut planner = Planner {
        stroke: &frame_stroke,
        path,
        stamps,
        rng: stroke.brush.seed,
        previous: None,
        metric: None,
        cancel,
    };
    let mut previous = None;
    for dab in &capture.dabs {
        check(cancel)?;
        let anchor = anchor(project, path, &dab.point)?;
        let component = components[anchor.triangle as usize];
        let key = (dab.particle, component);
        let restart = previous != Some(key);
        planner.emit(anchor, Vec3::from(dab.direction), component, restart)?;
        previous = Some(key);
    }
    Ok(FrameStrokePlan {
        stamps: planner.stamps,
        reservation,
    })
}

/// First-hit unpressured ellipse projected through the captured pinhole camera.
pub fn stabilized_spacing_pixels(project: &AssetProject, stroke: &Stroke) -> Result<f32, String> {
    use super::stabilization::StabilizedFootprint;
    let StrokePath::SurfaceStabilized(resolved) = &stroke.path else {
        return Err("Resolved surface context required".into());
    };
    let first = resolved
        .dabs
        .first()
        .ok_or("First valid surface hit required")?;
    let (alignment, sizing, reach, radius) = match &resolved.footprint {
        StabilizedFootprint::Legacy {
            radius_world,
            reach,
        } => (
            BrushAlignment::TangentPlane,
            super::BrushSizing::Object,
            *reach,
            *radius_world,
        ),
        StabilizedFootprint::Explicit {
            alignment,
            sizing,
            reach,
        } => (alignment.clone(), *sizing, *reach, stroke.brush.radius),
    };
    let mut brush = stroke.brush.clone();
    brush.radius = radius;
    let frame_stroke = Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: stroke.reference_resolution,
        mode: stroke.mode,
        brush,
        clone_offset: stroke.clone_offset,
        path: StrokePath::SurfaceBrushFrame(SurfaceBrushFramePath {
            mesh_hash: resolved.mesh_hash.clone(),
            points: Vec::new(),
            reach,
            alignment,
            sizing,
            view: Some(resolved.view.clone()),
        }),
    };
    let first = anchor(project, path(&frame_stroke)?, &first.point)?;
    let ellipse = metric::source(project, &frame_stroke, first)?.world_ellipse()?;
    let camera = &resolved.view.camera;
    camera.project_pixel(first.position.to_array(), resolved.view.viewport)?;
    let eye = glam::DVec3::from(camera.eye.map(f64::from));
    let forward = (glam::DVec3::from(camera.target.map(f64::from)) - eye).normalize();
    let right = forward
        .cross(glam::DVec3::from(camera.up.map(f64::from)))
        .normalize();
    let up = right.cross(forward);
    let offset = first.position.as_dvec3() - eye;
    let depth = offset.dot(forward);
    let focal = resolved.view.viewport[1] as f64
        / (2. * (f64::from(camera.vertical_fov_degrees).to_radians() * 0.5).tan());
    let project_axis = |axis: glam::DVec3| {
        glam::DVec2::new(
            focal * (axis.dot(right) * depth - offset.dot(right) * axis.dot(forward))
                / (depth * depth),
            -focal * (axis.dot(up) * depth - offset.dot(up) * axis.dot(forward)) / (depth * depth),
        )
    };
    let matrix = glam::DMat2::from_cols(
        project_axis(ellipse[0] * f64::from(radius)),
        project_axis(ellipse[1] * f64::from(radius)),
    );
    let gram = matrix.transpose() * matrix;
    let largest =
        (gram.x_axis.x + gram.y_axis.y + (gram.x_axis.x - gram.y_axis.y).hypot(2. * gram.x_axis.y))
            * 0.5;
    let determinant = matrix.determinant();
    let smallest = determinant.abs() / largest.sqrt();
    let requested = f64::from(stroke.brush.spacing) * smallest;
    if !requested.is_finite() || !(0.25..=32768.).contains(&requested) {
        return Err("Projected brush spacing must be in 0.25–32768 logical pixels; adjust brush spacing, radius or captured view".into());
    }
    let stored = requested as f32;
    if !stored.is_finite() || stored <= 0. {
        return Err("Projected brush spacing is not representable".into());
    }
    Ok(stored)
}

#[cfg(test)]
mod budget_tests {
    use super::*;
    #[test]
    fn frame_staging_budget_rejection_and_cancellation_release_permits() {
        static LEDGER: AtomicU64 = AtomicU64::new(0);
        let first = PlanReservation::acquire_from(&LEDGER, 12, 20).unwrap();
        assert!(PlanReservation::acquire_from(&LEDGER, 9, 20).is_err());
        assert_eq!(LEDGER.load(Ordering::Acquire), 12);
        drop(first);
        let canceled = (|| -> Result<(), String> {
            let _permit = PlanReservation::acquire_from(&LEDGER, 20, 20)?;
            check(&|| true)?;
            Ok(())
        })();
        assert!(canceled.is_err());
        assert_eq!(LEDGER.load(Ordering::Acquire), 0);
        drop(PlanReservation::acquire_from(&LEDGER, 20, 20).unwrap());
        assert_eq!(LEDGER.load(Ordering::Acquire), 0);
    }
}
