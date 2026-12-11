use super::*;
use crate::asset::{PaintMode, Stroke, StrokePath};
use glam::{DVec2, DVec3};

#[derive(Clone, Copy)]
struct Vertex {
    p: DVec3,
    uv: DVec2,
}
fn clipped_uv(vertices: [Vertex; 3], low: DVec3, high: DVec3) -> Vec<DVec2> {
    let mut polygon = vertices.to_vec();
    for axis in 0..3 {
        for (edge, direction) in [(low[axis], 1.), (high[axis], -1.)] {
            if polygon.is_empty() {
                return Vec::new();
            }
            let mut clipped = Vec::with_capacity(12);
            let mut previous = *polygon.last().unwrap();
            let mut a = (previous.p[axis] - edge) * direction;
            for current in polygon {
                let b = (current.p[axis] - edge) * direction;
                if (a >= 0.) != (b >= 0.) {
                    let t = a / (a - b);
                    clipped.push(Vertex {
                        p: previous.p.lerp(current.p, t),
                        uv: previous.uv.lerp(current.uv, t),
                    });
                }
                if b >= 0. {
                    clipped.push(current);
                }
                previous = current;
                a = b;
            }
            polygon = clipped;
        }
    }
    polygon.into_iter().map(|v| v.uv).collect()
}
/// Conservative tile-local source bounds. Geometry clipping keeps a small brush
/// on a large triangle local instead of capturing the triangle's entire atlas.
pub(super) fn source_rect(
    project: &AssetProject,
    set_id: u64,
    stroke: &Stroke,
    settings: &SamplingSettings,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<[u32; 4]>, String> {
    let set = project.texture_set(set_id)?;
    let mut low = DVec2::splat(f64::INFINITY);
    let mut high = DVec2::splat(f64::NEG_INFINITY);
    let mut world = None;
    let mut add = |uv: [f32; 2]| {
        let uv = DVec2::from(uv.map(f64::from));
        low = low.min(uv);
        high = high.max(uv);
    };
    let radius = stroke.brush.radius as f64 * (1. + stroke.brush.dynamics.position_jitter as f64);
    let reference = DVec2::from(stroke.reference_resolution.map(f64::from));
    match &stroke.path {
        StrokePath::Uv { points } => {
            for p in points {
                if cancel() {
                    return Err("Sampling bounds cancelled".into());
                }
                add([p[0], p[1]]);
            }
            low -= DVec2::splat(radius) / reference;
            high += DVec2::splat(radius) / reference;
        }
        StrokePath::UvPolygon { points } => {
            if stroke.mode == PaintMode::Smudge {
                return Err("Smudge needs a brush path, not a filled polygon".into());
            }
            for &p in points {
                add(p);
            }
        }
        StrokePath::UvStabilized(path) => {
            for (index, p) in path.dabs.iter().enumerate() {
                if index % 1024 == 0 && cancel() {
                    return Err("Sampling bounds cancelled".into());
                }
                add([p.point[0], p.point[1]]);
            }
            low -= DVec2::splat(radius) / reference;
            high += DVec2::splat(radius) / reference;
        }
        StrokePath::SurfaceBrushFrame(_) | StrokePath::SurfaceStabilized(_) => {
            let plan = if matches!(stroke.path, StrokePath::SurfaceStabilized(_)) {
                crate::asset::brush_geometry::plan_stabilized_stroke(project, stroke, cancel)?
            } else {
                crate::asset::brush_geometry::plan_frame_stroke(project, stroke, cancel)?
            };
            let mut a = DVec3::splat(f64::INFINITY);
            let mut b = DVec3::splat(f64::NEG_INFINITY);
            for (index, s) in plan.stamps.iter().enumerate() {
                if index % 1024 == 0 && cancel() {
                    return Err("Sampling bounds cancelled".into());
                }
                a = a.min(DVec3::from(s.bounds.0.map(f64::from)));
                b = b.max(DVec3::from(s.bounds.1.map(f64::from)));
            }
            world = Some((a, b));
        }
        path => {
            let points = path.surface_points().ok_or("Unsupported sampling path")?;
            let (mesh_hash, radius, reach) = match path {
                StrokePath::Surface {
                    mesh_hash,
                    radius_world,
                    ..
                } => (mesh_hash, *radius_world as f64, 1.25),
                StrokePath::SurfaceBrush(path) => (
                    &path.mesh_hash,
                    path.radius_world as f64,
                    1. + path.reach.depth_radius as f64,
                ),
                _ => return Err("Unsupported sampling path".into()),
            };
            let padding = radius * (reach + stroke.brush.dynamics.position_jitter as f64);
            let mut a = DVec3::splat(f64::INFINITY);
            let mut b = DVec3::splat(f64::NEG_INFINITY);
            for p in points {
                if cancel() {
                    return Err("Sampling bounds cancelled".into());
                }
                let point = project
                    .mesh
                    .surface_point(mesh_hash, p.triangle, p.barycentric)?;
                let position = DVec3::from(point.position.map(f64::from));
                a = a.min(position - DVec3::splat(padding));
                b = b.max(position + DVec3::splat(padding));
            }
            world = Some((a, b));
        }
    }
    if let Some((a, b)) = world {
        // Clip triangles to the conservative brush volume before taking UV bounds;
        // a tiny mark on one large triangle must not capture the whole atlas.
        let epsilon = DVec3::splat(1e-6) * (b - a).abs().max(DVec3::ONE);
        for (index, triangle) in project.mesh.triangles.iter().enumerate() {
            if index % 256 == 0 && cancel() {
                return Err("Sampling bounds cancelled".into());
            }
            if triangle.material != set.material {
                continue;
            }
            let vertices = triangle.vertices.map(|i| {
                let v = &project.mesh.vertices[i as usize];
                Vertex {
                    p: DVec3::from(v.position.map(f64::from)),
                    uv: DVec2::from(v.uv.map(f64::from)),
                }
            });
            if !(0..3).all(|axis| {
                vertices
                    .iter()
                    .map(|v| v.p[axis])
                    .fold(f64::INFINITY, f64::min)
                    <= b[axis] + epsilon[axis]
                    && vertices
                        .iter()
                        .map(|v| v.p[axis])
                        .fold(f64::NEG_INFINITY, f64::max)
                        >= a[axis] - epsilon[axis]
            }) {
                continue;
            }
            for uv in clipped_uv(vertices, a - epsilon, b + epsilon) {
                low = low.min(uv);
                high = high.max(uv);
            }
        }
    }
    if !low.is_finite() || !high.is_finite() {
        return Ok(None);
    }
    let halo = match stroke.mode {
        PaintMode::Blur => DVec2::splat(settings.blur_radius_texels as f64) / reference,
        // Replay adds output-to-path displacement to an earlier path point.
        // The whole UV span bounds it even on distorted mesh parameterizations.
        PaintMode::Smudge => high - low,
        _ => DVec2::ZERO,
    };
    let offset = if stroke.mode == PaintMode::CloneBelow {
        DVec2::from(stroke.clone_offset.map(f64::from))
    } else {
        DVec2::ZERO
    };
    low += offset - halo;
    high += offset + halo;
    let size = set.resolution.map(f64::from);
    let rect = [
        (low.x * size[0] - 2.).floor().clamp(0., size[0]) as u32,
        ((1. - high.y) * size[1] - 2.).floor().clamp(0., size[1]) as u32,
        (high.x * size[0] + 2.).ceil().clamp(0., size[0]) as u32,
        ((1. - low.y) * size[1] + 2.).ceil().clamp(0., size[1]) as u32,
    ];
    Ok((rect[0] < rect[2] && rect[1] < rect[3]).then_some(rect))
}
