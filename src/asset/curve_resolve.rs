use super::*;
use crate::asset::{
    stabilization::MAX_DABS,
    surface_walk::{SurfaceBoundary, SurfaceWalk},
};
use glam::DVec3;

pub(super) fn validate(
    mesh: &MeshAsset,
    curve: &SurfaceCurve,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    if curve.algorithm_version != ALGORITHM_VERSION
        || curve.id == 0
        || curve.name.trim().is_empty()
        || curve.name.len() > 256
        || curve.vertices.len() < if curve.closed { 3 } else { 2 }
        || curve.vertices.len() > MAX_VERTICES
    {
        return Err(
            "A surface curve needs version 1, an identity/name and 2–4096 vertices (3 when closed)"
                .into(),
        );
    }
    curve.reach.validate()?;
    for vertex in &curve.vertices {
        if cancel() {
            return Err("Curve preparation cancelled".into());
        }
        if vertex.id == 0
            || !vertex.point.pressure.is_finite()
            || !(0.0..=1.0).contains(&vertex.point.pressure)
        {
            return Err("Curve vertices need identities and pressure between zero and one".into());
        }
        mesh.surface_point(
            &curve.mesh_hash,
            vertex.point.triangle,
            vertex.point.barycentric,
        )?;
        let face = &mesh.triangles[vertex.point.triangle as usize];
        let [a, b, c] = face
            .vertices
            .map(|i| DVec3::from(mesh.vertices[i as usize].position.map(f64::from)));
        let normal = (b - a).cross(c - a).normalize();
        let incoming = DVec3::from(vertex.tangent_in.map(f64::from));
        let outgoing = DVec3::from(vertex.tangent_out.map(f64::from));
        for tangent in [incoming, outgoing] {
            if !tangent.is_finite()
                || tangent.dot(normal).abs() > tangent.length().max(1e-12) * 1e-5
            {
                return Err(
                    "Curve tangent handles must be finite offsets in their anchor face plane"
                        .into(),
                );
            }
        }
        match vertex.tangent_mode {
            TangentMode::Corner if incoming != DVec3::ZERO || outgoing != DVec3::ZERO => return Err("Corner vertices use zero tangent handles; choose Free, Aligned or Mirrored to edit handles".into()),
            TangentMode::Aligned if incoming.dot(outgoing)>0. || incoming.cross(outgoing).length()>1e-5*incoming.length()*outgoing.length() => return Err("Aligned tangent handles must point in opposite directions".into()),
            TangentMode::Mirrored if (incoming+outgoing).length()>1e-5*incoming.length().max(outgoing.length()).max(1e-12) => return Err("Mirrored tangent handles must be equal and opposite".into()),
            _=>{}
        }
    }
    Ok(())
}

fn push<T>(
    values: &mut Vec<T>,
    value: T,
    permit: &mut ScratchPermit,
    control: &WorkControl,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    if cancel() {
        return Err("Curve preparation cancelled".into());
    }
    control.counters.work()?;
    permit.reserve_vec(values, MAX_DABS)?;
    values.push(value);
    Ok(())
}

/// The route selects a local developed chart; it does not claim an exact global
/// shortest geodesic. A route-dependent endpoint mismatch is rejected below.
fn developed_end(
    topology: &SurfaceWalk<'_>,
    a: &CurveVertex,
    b: &CurveVertex,
    control: &WorkControl,
    cancel: &dyn Fn() -> bool,
) -> Result<(DVec3, DVec3), String> {
    let mut endpoint = topology.position(&b.point);
    let mut tangent = DVec3::from(b.tangent_in.map(f64::from));
    if a.point.triangle == b.point.triangle {
        return Ok((endpoint, tangent));
    }
    let count = topology.mesh.triangles.len();
    let bytes = count
        .checked_mul(std::mem::size_of::<(u32, u8)>() + 2 * std::mem::size_of::<u32>())
        .ok_or("Curve corridor capacity overflow")?;
    let _permit = control.scratch.reserve(bytes)?;
    let mut previous = Vec::new();
    let mut queue = Vec::new();
    let mut route = Vec::new();
    previous
        .try_reserve_exact(count)
        .map_err(|_| "Curve corridor allocation failed")?;
    queue
        .try_reserve_exact(count)
        .map_err(|_| "Curve corridor allocation failed")?;
    route
        .try_reserve_exact(count)
        .map_err(|_| "Curve corridor allocation failed")?;
    previous.resize(count, (u32::MAX, 0_u8));
    previous[a.point.triangle as usize] = (a.point.triangle, 0);
    queue.push(a.point.triangle);
    let mut head = 0;
    while head < queue.len() && previous[b.point.triangle as usize].0 == u32::MAX {
        if cancel() {
            return Err("Curve corridor cancelled".into());
        }
        control.counters.work()?;
        let face = queue[head];
        head += 1;
        for (edge, next) in topology
            .neighbors(face)
            .ok_or("Curve corridor face is invalid")?
            .iter()
            .enumerate()
        {
            if let Some(next) = next
                && previous[*next as usize].0 == u32::MAX
            {
                previous[*next as usize] = (face, edge as u8);
                queue.push(*next);
            }
        }
    }
    if previous[b.point.triangle as usize].0 == u32::MAX {
        return Err("Curve vertices must share a manifold surface, part and material".into());
    }
    let mut face = b.point.triangle;
    while face != a.point.triangle {
        if cancel() {
            return Err("Curve corridor cancelled".into());
        }
        control.counters.work()?;
        route.push(face);
        face = previous[face as usize].0;
    }
    // Walk backwards through the route and unfold the endpoint/handle into A.
    for face in route {
        let (from, edge) = previous[face as usize];
        let (to, pivot, rotation) = topology
            .edge_transform(from, edge as usize)
            .ok_or("Curve corridor lost an edge")?;
        if to != face {
            return Err("Curve corridor binding changed".into());
        }
        endpoint = pivot + rotation.inverse() * (endpoint - pivot);
        tangent = rotation.inverse() * tangent;
    }
    Ok((endpoint, tangent))
}

struct Cubic {
    p: [DVec3; 4],
    depth: u8,
}

/// Equal positions alone do not identify a surface: coincident sheets can have
/// different authored bindings. Only the same face or its proven shared edge
/// may represent the authored endpoint after numerical boundary contact.
pub(super) fn same_endpoint(
    topology: &SurfaceWalk<'_>,
    actual: &SurfaceSample,
    authored: &SurfaceSample,
    tolerance: f64,
) -> bool {
    let bary_tolerance = f32::EPSILON * 32.;
    if (topology.position(actual) - topology.position(authored)).length() > tolerance {
        return false;
    }
    if actual.triangle == authored.triangle {
        return actual
            .barycentric
            .iter()
            .zip(authored.barycentric)
            .all(|(a, b)| (*a - b).abs() <= bary_tolerance);
    }
    // Position-welded duplicate faces may appear adjacent on several edges.
    // Such a pair does not prove a unique shared surface portal.
    for (from, to) in [
        (actual.triangle, authored.triangle),
        (authored.triangle, actual.triangle),
    ] {
        if topology
            .neighbors(from)
            .is_none_or(|neighbors| neighbors.iter().filter(|next| **next == Some(to)).count() != 1)
        {
            return false;
        }
    }
    let Some(edge) = topology.neighbors(actual.triangle).and_then(|neighbors| {
        neighbors
            .iter()
            .position(|next| *next == Some(authored.triangle))
    }) else {
        return false;
    };
    let Some(other_edge) = topology.neighbors(authored.triangle).and_then(|neighbors| {
        neighbors
            .iter()
            .position(|next| *next == Some(actual.triangle))
    }) else {
        return false;
    };
    actual.barycentric[edge].abs() <= bary_tolerance
        && authored.barycentric[other_edge].abs() <= bary_tolerance
}
fn developed_polyline(
    p: [DVec3; 4],
    step: f64,
    control: &WorkControl,
    cancel: &dyn Fn() -> bool,
) -> Result<(Vec<DVec3>, ScratchPermit), String> {
    let mut stack = Vec::new();
    let mut points = Vec::new();
    let mut stack_permit = control.scratch.reserve(0)?;
    let mut point_permit = control.scratch.reserve(0)?;
    push(
        &mut stack,
        Cubic { p, depth: 0 },
        &mut stack_permit,
        control,
        cancel,
    )?;
    while let Some(Cubic { p, depth }) = stack.pop() {
        if cancel() {
            return Err("Curve subdivision cancelled".into());
        }
        control.counters.work()?;
        let chord = p[3] - p[0];
        let length = chord.length();
        let distance = |point: DVec3| {
            let t = if length == 0. {
                0.
            } else {
                ((point - p[0]).dot(chord) / chord.length_squared()).clamp(0., 1.)
            };
            (point - p[0] - chord * t).length()
        };
        if length <= step && distance(p[1]).max(distance(p[2])) <= step / 64. {
            push(&mut points, p[3], &mut point_permit, control, cancel)?;
            continue;
        }
        if depth >= 32 {
            return Err("Curve subdivision cannot resolve this scale; shorten handles or increase radius/spacing".into());
        }
        let a = (p[0] + p[1]) * 0.5;
        let b = (p[1] + p[2]) * 0.5;
        let c = (p[2] + p[3]) * 0.5;
        let d = (a + b) * 0.5;
        let e = (b + c) * 0.5;
        let middle = (d + e) * 0.5;
        push(
            &mut stack,
            Cubic {
                p: [middle, e, c, p[3]],
                depth: depth + 1,
            },
            &mut stack_permit,
            control,
            cancel,
        )?;
        push(
            &mut stack,
            Cubic {
                p: [p[0], a, d, middle],
                depth: depth + 1,
            },
            &mut stack_permit,
            control,
            cancel,
        )?;
    }
    Ok((points, point_permit))
}

pub(super) fn resolve(
    mesh: &MeshAsset,
    curve: &SurfaceCurve,
    step_world: f64,
    control: &WorkControl,
    cancel: &dyn Fn() -> bool,
) -> Result<CurveSamples, String> {
    validate(mesh, curve, cancel)?;
    if !step_world.is_finite() || step_world <= 0. {
        return Err("Curve sample spacing must be finite and positive".into());
    }
    let topology = SurfaceWalk::new(mesh, cancel, control)?;
    let mut points = Vec::new();
    let mut permit = control.scratch.reserve(0)?;
    let extent = mesh.vertices.iter().fold(1_f64, |maximum, v| {
        maximum.max(DVec3::from(v.position.map(f64::from)).abs().max_element())
    });
    let endpoint_tolerance = extent * f64::from(f32::EPSILON) * 32.;
    let segments = curve.vertices.len() - usize::from(!curve.closed);
    for index in 0..segments {
        let a = &curve.vertices[index];
        let b = &curve.vertices[(index + 1) % curve.vertices.len()];
        let start = topology.position(&a.point);
        let (end, incoming) = developed_end(&topology, a, b, control, cancel)?;
        let controls = [
            start,
            start + DVec3::from(a.tangent_out.map(f64::from)),
            end + incoming,
            end,
        ];
        let (developed, _developed_permit) =
            developed_polyline(controls, step_world, control, cancel)?;
        let first = points.len();
        let mut current = a.point.clone();
        push(&mut points, current.clone(), &mut permit, control, cancel)?;
        let mut previous = start;
        let mut chart = glam::DQuat::IDENTITY;
        let developed_count = developed.len();
        for (sample_index, target) in developed.into_iter().enumerate() {
            let delta = chart * (target - previous);
            let mut direction = delta;
            let stopped = topology.walk_traced(
                &mut current,
                delta,
                &mut direction,
                SurfaceBoundary::Stop,
                cancel,
                &mut |crossing| {
                    push(&mut points, crossing.from, &mut permit, control, cancel)?;
                    push(&mut points, crossing.to, &mut permit, control, cancel)?;
                    chart = crossing.rotation * chart;
                    Ok(())
                },
            )?;
            if stopped
                && !(sample_index + 1 == developed_count
                    && same_endpoint(&topology, &current, &b.point, endpoint_tolerance))
            {
                return Err(
                    "Curve leaves the surface at a boundary; move a handle or add a control vertex"
                        .into(),
                );
            }
            push(&mut points, current.clone(), &mut permit, control, cancel)?;
            previous = target;
        }
        if !same_endpoint(&topology, &current, &b.point, endpoint_tolerance) {
            return Err(
                "Curve leaves its unfolded surface corridor; add a control vertex near the bend"
                    .into(),
            );
        }
        // Preserve the exact authored endpoint only after verifying continuity.
        push(&mut points, b.point.clone(), &mut permit, control, cancel)?;
        let mut length = 0.;
        for pair in points[first..].windows(2) {
            length += (topology.position(&pair[1]) - topology.position(&pair[0])).length();
        }
        if !length.is_finite() || length <= 0. {
            return Err("Curve segment needs separated anchors or nonzero tangent handles".into());
        }
        let mut travelled = 0.;
        let mut old: Option<DVec3> = None;
        for point in &mut points[first..] {
            let position = topology.position(point);
            if let Some(previous) = old {
                travelled += (position - previous).length();
            }
            point.pressure = (f64::from(a.point.pressure)
                + (f64::from(b.point.pressure) - f64::from(a.point.pressure))
                    * (travelled / length).clamp(0., 1.)) as f32;
            old = Some(position);
        }
    }
    Ok(CurveSamples {
        points,
        _permit: permit,
    })
}
