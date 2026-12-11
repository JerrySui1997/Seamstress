//! Bounded CPU screen selection. Resolved face IDs use the existing saved selections.
use super::{geometry::Camera, mesh::MeshAsset};
use glam::{DMat4, DVec2, DVec3, DVec4};
use serde::{Deserialize, Serialize};

const MAX_RASTER_VISITS: u64 = 268_435_456;
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case", deny_unknown_fields)]
pub enum ScreenRegion {
    /// Top-left pixel-edge coordinates, exclusive right/bottom.
    Rectangle { bounds: [f32; 4] },
    /// Even-odd fill with half-open scanline boundaries; no repeated closing point needed.
    Lasso { points: Vec<[f32; 2]> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenSelection {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_parts: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_faces: Vec<u32>,
    pub camera: Camera,
    pub viewport: [u32; 2],
    pub region: ScreenRegion,
    #[serde(default = "yes")]
    pub visible_only: bool,
    #[serde(default = "yes")]
    pub respect_opacity: bool,
    #[serde(default = "yes")]
    pub include_backfaces: bool,
    /// Restrict the selected faces; other materials still occlude in visible-only mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub materials: Option<Vec<u32>>,
}

#[derive(Debug)]
pub struct ScreenSelectionResult {
    pub triangles: Vec<u32>,
    pub sampled_pixels: u64,
    pub raster_visits: u64,
}

impl ScreenSelection {
    fn bounds(&self) -> Result<[usize; 4], String> {
        self.camera.validate()?;
        super::geometry::validate_size(self.viewport)?;
        let [w, h] = self.viewport.map(|v| v as f32);
        let valid = |p: [f32; 2]| {
            p.iter().all(|v| v.is_finite()) && p[0] >= 0. && p[1] >= 0. && p[0] <= w && p[1] <= h
        };
        let [l, t, r, b] = match &self.region {
            ScreenRegion::Rectangle {
                bounds: [l, t, r, b],
            } => {
                if !valid([*l, *t]) || !valid([*r, *b]) || l >= r || t >= b {
                    return Err("Selection rectangle needs left < right, top < bottom inside the captured viewport".into());
                }
                [*l, *t, *r, *b]
            }
            ScreenRegion::Lasso { points } => {
                if !(3..=256).contains(&points.len()) || points.iter().any(|p| !valid(*p)) {
                    return Err(
                        "Selection lasso needs 3–256 finite points inside the captured viewport"
                            .into(),
                    );
                }
                let mut bounds = [w, h, 0f32, 0f32];
                for [x, y] in points {
                    bounds[0] = bounds[0].min(*x);
                    bounds[1] = bounds[1].min(*y);
                    bounds[2] = bounds[2].max(*x);
                    bounds[3] = bounds[3].max(*y);
                }
                if bounds[0] >= bounds[2] || bounds[1] >= bounds[3] {
                    return Err("Draw a selection with nonzero width and height".into());
                }
                bounds
            }
        };
        Ok([
            l.floor() as usize,
            t.floor() as usize,
            r.ceil() as usize,
            b.ceil() as usize,
        ])
    }
    pub fn validate(&self, mesh: &MeshAsset) -> Result<(), String> {
        self.bounds()?;
        super::picking::validate_hidden_geometry(mesh, &self.hidden_parts, &self.hidden_faces)?;
        if let Some(materials) = &self.materials {
            let unique = materials
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>();
            if materials.is_empty()
                || materials.len() > 128
                || unique.len() != materials.len()
                || materials
                    .iter()
                    .any(|m| *m as usize >= mesh.materials.len())
            {
                return Err("Selection materials need 1–128 unique mesh material indices".into());
            }
        }
        if mesh.triangles.len() > 4_000_000 {
            return Err("Selection mesh exceeds the face limit".into());
        }
        Ok(())
    }
    /// Conservative workspace/result bound for the existing preparation ledger.
    pub fn storage_bytes(&self, mesh: &MeshAsset) -> Result<usize, String> {
        self.validate(mesh)?;
        let [l, t, r, b] = self.bounds()?;
        (r - l)
            .checked_mul(b - t)
            .and_then(|n| n.checked_mul(if self.visible_only { 13 } else { 1 }))
            .and_then(|n| n.checked_add(mesh.triangles.len().checked_mul(5)?))
            .and_then(|n| n.checked_add(16 * 1024))
            .and_then(|n| {
                n.checked_add(
                    self.hidden_parts
                        .capacity()
                        .saturating_add(self.hidden_faces.capacity())
                        .saturating_mul(4),
                )
            })
            .ok_or_else(|| "Screen selection storage overflow".into())
    }
    fn includes(&self, material: u32) -> bool {
        self.materials
            .as_ref()
            .is_none_or(|ids| ids.contains(&material))
    }
}

fn filled<T: Clone>(count: usize, value: T) -> Result<Vec<T>, String> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| "Screen selection allocation failed")?;
    values.resize(count, value);
    Ok(values)
}

fn region_mask(
    settings: &ScreenSelection,
    bounds: [usize; 4],
    cancel: &dyn Fn() -> bool,
) -> Result<(Vec<bool>, u64), String> {
    let [left, top, right, bottom] = bounds;
    let width = right - left;
    let mut mask = filled(width * (bottom - top), false)?;
    let mut samples = 0;
    let mut intersections = Vec::with_capacity(256);
    for y in top..bottom {
        if cancel() {
            return Err("Screen selection cancelled".into());
        }
        let scan = y as f64 + 0.5;
        intersections.clear();
        match &settings.region {
            ScreenRegion::Rectangle {
                bounds: [l, t, r, b],
            } => {
                if scan >= f64::from(*t) && scan < f64::from(*b) {
                    intersections.extend([f64::from(*l), f64::from(*r)]);
                }
            }
            ScreenRegion::Lasso { points } => {
                for (a, b) in points
                    .iter()
                    .zip(points.iter().cycle().skip(1))
                    .take(points.len())
                {
                    let a = DVec2::from_array(a.map(f64::from));
                    let b = DVec2::from_array(b.map(f64::from));
                    if (a.y > scan) != (b.y > scan) {
                        intersections.push(a.x + (scan - a.y) * (b.x - a.x) / (b.y - a.y));
                    }
                }
            }
        }
        intersections.sort_by(f64::total_cmp);
        for span in intersections.as_chunks::<2>().0 {
            let start = ((span[0] - 0.5).ceil() as usize).max(left).min(right);
            let end = ((span[1] - 0.5).ceil() as usize).max(left).min(right);
            for x in start..end {
                mask[(y - top) * width + x - left] = true;
                samples += 1;
            }
        }
    }
    Ok((mask, samples))
}

#[derive(Clone, Copy)]
struct ClipVertex {
    point: DVec4,
    uv: DVec2,
}
fn plane(point: DVec4, index: usize) -> f64 {
    match index {
        0 => point.w + point.x,
        1 => point.w - point.x,
        2 => point.w + point.y,
        3 => point.w - point.y,
        4 => point.z,
        _ => point.w - point.z,
    }
}
fn clip_polygon(vertices: &mut Vec<ClipVertex>, scratch: &mut Vec<ClipVertex>) {
    for index in 0..6 {
        scratch.clear();
        if vertices.is_empty() {
            break;
        }
        let mut previous = vertices[vertices.len() - 1];
        let mut before = plane(previous.point, index);
        for vertex in vertices.iter().copied() {
            let after = plane(vertex.point, index);
            if (before >= 0.) != (after >= 0.) {
                let amount = before / (before - after);
                scratch.push(ClipVertex {
                    point: previous.point.lerp(vertex.point, amount),
                    uv: previous.uv.lerp(vertex.uv, amount),
                });
            }
            if after >= 0. {
                scratch.push(vertex);
            }
            previous = vertex;
            before = after;
        }
        std::mem::swap(vertices, scratch);
    }
}

/// Pixel-centre visibility matches the captured camera and opacity picking threshold.
/// All geometry can occlude selected materials. A cancelled/invalid computation
/// returns no partial result and never edits the mesh or document.
pub fn select_screen(
    mesh: &MeshAsset,
    settings: &ScreenSelection,
    opacity: &dyn Fn(u32, [f32; 2]) -> Result<f32, String>,
    cancel: &dyn Fn() -> bool,
) -> Result<ScreenSelectionResult, String> {
    settings.validate(mesh)?;
    if cancel() {
        return Err("Screen selection cancelled".into());
    }
    let bounds = settings.bounds()?;
    let [left, top, right, bottom] = bounds;
    let width = right - left;
    let (mask, sampled_pixels) = region_mask(settings, bounds, cancel)?;
    let mut ids = if settings.visible_only {
        filled(mask.len(), u32::MAX)?
    } else {
        Vec::new()
    };
    let mut depths = if settings.visible_only {
        filled(mask.len(), f64::INFINITY)?
    } else {
        Vec::new()
    };
    let mut selected = filled(mesh.triangles.len(), false)?;
    let matrix = DMat4::from_cols_array(
        &settings
            .camera
            .matrix(settings.viewport)
            .to_cols_array()
            .map(f64::from),
    );
    let mut polygon = Vec::with_capacity(12);
    let mut scratch = Vec::with_capacity(12);
    let mut raster_visits = 0u64;
    for (id, triangle) in mesh.triangles.iter().enumerate() {
        if cancel() {
            return Err("Screen selection cancelled".into());
        }
        if settings.hidden_parts.binary_search(&triangle.part).is_ok()
            || settings.hidden_faces.binary_search(&(id as u32)).is_ok()
        {
            continue;
        }
        if !settings.visible_only && !settings.includes(triangle.material) {
            continue;
        }
        polygon.clear();
        let mut positions = [DVec3::ZERO; 3];
        for (corner, index) in triangle.vertices.iter().enumerate() {
            let vertex = mesh
                .vertices
                .get(*index as usize)
                .ok_or("Selection mesh contains an invalid vertex index")?;
            let position = DVec3::from_array(vertex.position.map(f64::from));
            let uv = DVec2::from_array(vertex.uv.map(f64::from));
            if !position.is_finite() || !uv.is_finite() {
                return Err("Selection mesh contains non-finite geometry".into());
            }
            positions[corner] = position;
            polygon.push(ClipVertex {
                point: matrix * position.extend(1.),
                uv,
            });
        }
        if !settings.include_backfaces
            && (positions[1] - positions[0])
                .cross(positions[2] - positions[0])
                .dot(DVec3::from_array(settings.camera.eye.map(f64::from)) - positions[0])
                <= 0.
        {
            continue;
        }
        clip_polygon(&mut polygon, &mut scratch);
        if polygon.len() < 3 {
            continue;
        }
        for fan in 1..polygon.len() - 1 {
            let vertices = [polygon[0], polygon[fan], polygon[fan + 1]];
            if vertices
                .iter()
                .any(|v| v.point.w <= 0. || !v.point.is_finite())
            {
                continue;
            }
            let points = vertices.map(|v| {
                DVec2::new(
                    (v.point.x / v.point.w + 1.) * 0.5 * f64::from(settings.viewport[0]),
                    (1. - v.point.y / v.point.w) * 0.5 * f64::from(settings.viewport[1]),
                )
            });
            let area = (points[1] - points[0]).perp_dot(points[2] - points[0]);
            if area.abs() < 1e-12 {
                continue;
            }
            let min = points[0].min(points[1]).min(points[2]);
            let max = points[0].max(points[1]).max(points[2]);
            let l = (min.x.floor() as usize).max(left).min(right);
            let r = (max.x.ceil() as usize).max(left).min(right);
            let t = (min.y.floor() as usize).max(top).min(bottom);
            let b = (max.y.ceil() as usize).max(top).min(bottom);
            raster_visits = raster_visits.saturating_add((r - l) as u64 * (b - t) as u64);
            if raster_visits > MAX_RASTER_VISITS {
                return Err(
                    "Screen selection raster budget exceeded; use a smaller region or simpler mesh"
                        .into(),
                );
            }
            for y in t..b {
                if cancel() {
                    return Err("Screen selection cancelled".into());
                }
                for x in l..r {
                    let index = (y - top) * width + x - left;
                    if !mask[index] {
                        continue;
                    }
                    let pixel = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
                    let bary = [
                        (points[1] - pixel).perp_dot(points[2] - pixel) / area,
                        (points[2] - pixel).perp_dot(points[0] - pixel) / area,
                        (points[0] - pixel).perp_dot(points[1] - pixel) / area,
                    ];
                    if bary.iter().any(|v| *v < -1e-10) {
                        continue;
                    }
                    let depth = (0..3)
                        .map(|i| bary[i] * vertices[i].point.z / vertices[i].point.w)
                        .sum::<f64>();
                    if settings.visible_only && depth >= depths[index] {
                        continue;
                    }
                    if settings.respect_opacity {
                        let reciprocal = (0..3).map(|i| bary[i] / vertices[i].point.w).sum::<f64>();
                        let uv = (0..3)
                            .map(|i| vertices[i].uv * (bary[i] / vertices[i].point.w))
                            .sum::<DVec2>()
                            / reciprocal;
                        let alpha = opacity(triangle.material, [uv.x as f32, uv.y as f32])?;
                        if !alpha.is_finite() {
                            return Err("Selection opacity contains non-finite samples".into());
                        }
                        if alpha <= 0.005 {
                            continue;
                        }
                    }
                    if settings.visible_only {
                        ids[index] = id as u32;
                        depths[index] = depth;
                    } else {
                        selected[id] = true;
                    }
                }
            }
        }
    }
    if settings.visible_only {
        for (pixel, id) in ids.into_iter().enumerate() {
            if pixel % 16_384 == 0 && cancel() {
                return Err("Screen selection cancelled".into());
            }
            if id != u32::MAX && settings.includes(mesh.triangles[id as usize].material) {
                selected[id as usize] = true;
            }
        }
    }
    let mut triangles = Vec::new();
    triangles
        .try_reserve_exact(selected.iter().filter(|v| **v).count())
        .map_err(|_| "Screen selection result allocation failed")?;
    for (id, value) in selected.into_iter().enumerate() {
        if id % 16_384 == 0 && cancel() {
            return Err("Screen selection cancelled".into());
        }
        if value {
            triangles.push(id as u32);
        }
    }
    if cancel() {
        return Err("Screen selection cancelled".into());
    }
    Ok(ScreenSelectionResult {
        triangles,
        sampled_pixels,
        raster_visits,
    })
}
