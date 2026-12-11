use super::{MeshMapSettings, cancelled};
use crate::asset::{AssetProject, mesh::MeshAsset};
use glam::{DVec2, Vec3};

pub(super) fn uv(mesh: &MeshAsset, id: u32) -> [DVec2; 3] {
    mesh.triangles[id as usize]
        .vertices
        .map(|v| DVec2::from_array(mesh.vertices[v as usize].uv.map(f64::from)))
}
pub(super) fn barycentric(points: [DVec2; 3], p: DVec2) -> Option<[f32; 3]> {
    let a = points[1] - points[0];
    let b = points[2] - points[0];
    let q = p - points[0];
    let area = a.perp_dot(b);
    if area.abs() < 1e-16 {
        return None;
    }
    let v = q.perp_dot(b) / area;
    let w = a.perp_dot(q) / area;
    Some([(1. - v - w) as f32, v as f32, w as f32])
}
fn grid_bounds(points: [DVec2; 3]) -> [u32; 4] {
    let low = points.into_iter().fold(DVec2::ONE, |a, b| a.min(b));
    let high = points.into_iter().fold(DVec2::ZERO, |a, b| a.max(b));
    [low.x, low.y, high.x, high.y].map(|v| (v * 127.).floor().clamp(0., 127.) as u32)
}
fn overlap_area(a: [DVec2; 3], b: [DVec2; 3]) -> f64 {
    let sign = (b[1] - b[0]).perp_dot(b[2] - b[0]).signum();
    let mut polygon = [DVec2::ZERO; 8];
    polygon[..3].copy_from_slice(&a);
    let mut count = 3;
    for edge in 0..3 {
        let mut next = [DVec2::ZERO; 8];
        let mut n = 0;
        let origin = b[edge];
        let direction = b[(edge + 1) % 3] - origin;
        for i in 0..count {
            let p = polygon[i];
            let q = polygon[(i + 1) % count];
            let dp = sign * direction.perp_dot(p - origin);
            let dq = sign * direction.perp_dot(q - origin);
            if dp >= 0. {
                next[n] = p;
                n += 1;
            }
            if (dp >= 0.) != (dq >= 0.) {
                next[n] = p + (q - p) * (dp / (dp - dq));
                n += 1;
            }
        }
        count = n;
        polygon = next;
        if count < 3 {
            return 0.;
        }
    }
    (0..count)
        .map(|i| polygon[i].perp_dot(polygon[(i + 1) % count]))
        .sum::<f64>()
        .abs()
        * 0.5
}

/// Exact positive-area UV overlap checks use a bounded grid only as a broad phase.
pub(super) fn target_triangles(
    project: &AssetProject,
    material: u32,
    settings: &MeshMapSettings,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u32>, String> {
    let selected = settings
        .selection
        .map(|id| {
            project
                .selections
                .iter()
                .find(|s| s.id == id)
                .ok_or("Mesh-map region selection is missing")
        })
        .transpose()?;
    if selected.is_some_and(|s| s.mesh_hash != project.mesh.sha256) {
        return Err("Mesh-map region selection is stale".into());
    }
    let mut selection = selected.map(|s| s.triangles.clone()).unwrap_or_default();
    selection.sort_unstable();
    let mut targets = Vec::new();
    let mut entries = Vec::<(u32, u32)>::new();
    for (id, triangle) in project.mesh.triangles.iter().enumerate() {
        if id % 256 == 0 {
            cancelled(cancel)?;
        }
        if triangle.material != material
            || (selected.is_some() && selection.binary_search(&(id as u32)).is_err())
        {
            continue;
        }
        let points = uv(&project.mesh, id as u32);
        if points
            .iter()
            .any(|p| p.min_element() < -1e-6 || p.max_element() > 1. + 1e-6)
        {
            return Err(format!(
                "Mesh-map UV0 triangle {id} is outside [0,1]; choose a usable set or region"
            ));
        }
        if (points[1] - points[0])
            .perp_dot(points[2] - points[0])
            .abs()
            < 1e-16
        {
            continue;
        }
        let [x0, y0, x1, y1] = grid_bounds(points);
        let growth = ((x1 - x0 + 1) * (y1 - y0 + 1)) as usize;
        if entries.len().saturating_add(growth) > 2_000_000 {
            return Err(
                "Mesh-map UV overlap diagnostic exceeds its grid budget; choose a smaller region"
                    .into(),
            );
        }
        entries
            .try_reserve(growth)
            .map_err(|_| "Mesh-map UV allocation failed")?;
        for y in y0..=y1 {
            for x in x0..=x1 {
                entries.push((y * 128 + x, id as u32));
            }
        }
        targets.push(id as u32);
    }
    if targets.is_empty() {
        return Err("Mesh-map target has no usable UV0 triangles".into());
    }
    entries.sort_unstable();
    let mut begin = 0;
    let mut comparisons = 0usize;
    while begin < entries.len() {
        cancelled(cancel)?;
        let mut end = begin + 1;
        while end < entries.len() && entries[end].0 == entries[begin].0 {
            end += 1;
        }
        for i in begin..end {
            for j in i + 1..end {
                comparisons += 1;
                if comparisons % 4096 == 0 {
                    cancelled(cancel)?;
                }
                if comparisons > 16_000_000 {
                    return Err("Mesh-map UV overlap diagnostic exceeds its pair budget; choose a smaller region".into());
                }
                let a = uv(&project.mesh, entries[i].1);
                let b = uv(&project.mesh, entries[j].1);
                let ga = grid_bounds(a);
                let gb = grid_bounds(b);
                if entries[i].0 != ga[0].max(gb[0]) + 128 * ga[1].max(gb[1]) {
                    continue;
                }
                if overlap_area(a, b) > 1e-13 {
                    return Err(format!(
                        "Ambiguous UV overlap between triangles {} and {}; choose a usable set or explicit region before generating mesh maps",
                        entries[i].1, entries[j].1
                    ));
                }
            }
        }
        begin = end;
    }
    Ok(targets)
}

#[derive(Clone, Copy)]
struct Edge {
    key: [u32; 2],
    ends: [u32; 2],
}
fn root(parents: &mut [u32], mut id: u32) -> u32 {
    while parents[id as usize] != id {
        parents[id as usize] = parents[parents[id as usize] as usize];
        id = parents[id as usize];
    }
    id
}
/// Weld duplicate UV/material vertices only across shared geometric edges.
pub(super) fn curvature(
    mesh: &MeshAsset,
    diagonal: f32,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<f32>, String> {
    let mut order: Vec<u32> = (0..mesh.vertices.len() as u32).collect();
    // Compare geometric positions consistently with equality, which treats
    // both signs of zero as the same coordinate. Keep authored values intact.
    let coordinate_key = |value: f32| if value == 0. { 0. } else { value };
    order.sort_unstable_by(|a, b| {
        let a = mesh.vertices[*a as usize].position.map(coordinate_key);
        let b = mesh.vertices[*b as usize].position.map(coordinate_key);
        a[0].total_cmp(&b[0])
            .then(a[1].total_cmp(&b[1]))
            .then(a[2].total_cmp(&b[2]))
    });
    let mut position_id = vec![0u32; order.len()];
    let mut group = 0u32;
    for (i, &id) in order.iter().enumerate() {
        if i % 1024 == 0 {
            cancelled(cancel)?;
        }
        if i > 0
            && mesh.vertices[id as usize].position != mesh.vertices[order[i - 1] as usize].position
        {
            group += 1;
        }
        position_id[id as usize] = group;
    }
    let mut edges = Vec::new();
    edges
        .try_reserve_exact(mesh.triangles.len() * 3)
        .map_err(|_| "Curvature edge allocation failed")?;
    for (i, triangle) in mesh.triangles.iter().enumerate() {
        if i % 1024 == 0 {
            cancelled(cancel)?;
        }
        for e in 0..3 {
            let mut ends = [triangle.vertices[e], triangle.vertices[(e + 1) % 3]];
            if position_id[ends[0] as usize] > position_id[ends[1] as usize] {
                ends.swap(0, 1);
            }
            edges.push(Edge {
                key: ends.map(|v| position_id[v as usize]),
                ends,
            });
        }
    }
    edges.sort_unstable_by_key(|edge| edge.key);
    let mut parents: Vec<u32> = (0..mesh.vertices.len() as u32).collect();
    for i in 1..edges.len() {
        if i % 1024 == 0 {
            cancelled(cancel)?;
        }
        if edges[i].key == edges[i - 1].key {
            for e in 0..2 {
                let a = root(&mut parents, edges[i].ends[e]);
                let b = root(&mut parents, edges[i - 1].ends[e]);
                parents[a as usize] = b;
            }
        }
    }
    drop(edges);
    drop(order);
    drop(position_id);
    let mut normals = vec![Vec3::ZERO; parents.len()];
    let mut laplacian = vec![Vec3::ZERO; parents.len()];
    let mut areas = vec![0f32; parents.len()];
    for (i, triangle) in mesh.triangles.iter().enumerate() {
        if i % 256 == 0 {
            cancelled(cancel)?;
        }
        let ids = triangle.vertices.map(|v| root(&mut parents, v) as usize);
        let p = triangle
            .vertices
            .map(|v| Vec3::from(mesh.vertices[v as usize].position));
        let normal = (p[1] - p[0]).cross(p[2] - p[0]);
        let twice_area = normal.length();
        if twice_area <= 1e-20 {
            continue;
        }
        for corner in 0..3 {
            normals[ids[corner]] += normal;
            areas[ids[corner]] += twice_area / 6.;
            let a = (corner + 1) % 3;
            let b = (corner + 2) % 3;
            let weight = (p[a] - p[corner]).dot(p[b] - p[corner]) / twice_area;
            laplacian[ids[a]] += (p[b] - p[a]) * weight;
            laplacian[ids[b]] += (p[a] - p[b]) * weight;
        }
    }
    let mut values = Vec::new();
    values
        .try_reserve_exact(parents.len())
        .map_err(|_| "Curvature allocation failed")?;
    for i in 0..parents.len() {
        if i % 1024 == 0 {
            cancelled(cancel)?;
        }
        let id = root(&mut parents, i as u32) as usize;
        let value = if areas[id] > 1e-20 {
            -laplacian[id].dot(normals[id].normalize_or_zero()) * diagonal / (4. * areas[id])
        } else {
            0.
        };
        if !value.is_finite() {
            return Err("Mesh curvature is nonfinite; repair degenerate geometry".into());
        }
        values.push(value);
    }
    Ok(values)
}

struct Node {
    min: Vec3,
    max: Vec3,
    first: u32,
    count: u32,
    left: u32,
    right: u32,
}
pub(super) struct Bvh<'a> {
    mesh: &'a MeshAsset,
    nodes: Vec<Node>,
    triangles: Vec<u32>,
}
impl<'a> Bvh<'a> {
    pub fn new(mesh: &'a MeshAsset, cancel: &dyn Fn() -> bool) -> Result<Self, String> {
        let mut this = Self {
            mesh,
            nodes: Vec::new(),
            triangles: (0..mesh.triangles.len() as u32).collect(),
        };
        this.nodes
            .try_reserve_exact(mesh.triangles.len().div_ceil(4) * 2)
            .map_err(|_| "AO tree allocation failed")?;
        this.build(0, this.triangles.len(), cancel)?;
        Ok(this)
    }
    fn build(
        &mut self,
        first: usize,
        count: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u32, String> {
        cancelled(cancel)?;
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for (i, id) in self.triangles[first..first + count].iter().enumerate() {
            if i % 1024 == 0 {
                cancelled(cancel)?;
            }
            for v in self.mesh.triangles[*id as usize].vertices {
                let p = Vec3::from(self.mesh.vertices[v as usize].position);
                min = min.min(p);
                max = max.max(p);
            }
        }
        let index = self.nodes.len() as u32;
        self.nodes.push(Node {
            min,
            max,
            first: first as u32,
            count: count as u32,
            left: 0,
            right: 0,
        });
        if count > 8 {
            let extent = max - min;
            let axis = if extent.x >= extent.y && extent.x >= extent.z {
                0
            } else if extent.y >= extent.z {
                1
            } else {
                2
            };
            let middle = count / 2;
            let mesh = self.mesh;
            self.triangles[first..first + count].select_nth_unstable_by(middle, |a, b| {
                let center = |id: u32| {
                    mesh.triangles[id as usize]
                        .vertices
                        .iter()
                        .map(|v| mesh.vertices[*v as usize].position[axis])
                        .sum::<f32>()
                };
                center(*a).total_cmp(&center(*b))
            });
            let left = self.build(first, middle, cancel)?;
            let right = self.build(first + middle, count - middle, cancel)?;
            self.nodes[index as usize].left = left;
            self.nodes[index as usize].right = right;
            self.nodes[index as usize].count = 0;
        }
        Ok(index)
    }
    pub fn occluded(
        &self,
        origin: Vec3,
        direction: Vec3,
        distance: f32,
        cancel: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        let inverse = direction.recip();
        let mut stack = [0u32; 64];
        let mut len = 1;
        let mut visits = 0;
        while len > 0 {
            visits += 1;
            if visits % 256 == 0 {
                cancelled(cancel)?;
            }
            len -= 1;
            let node = &self.nodes[stack[len] as usize];
            let a = (node.min - origin) * inverse;
            let b = (node.max - origin) * inverse;
            let near = a.min(b).max_element().max(0.);
            let far = a.max(b).min_element().min(distance);
            if near > far {
                continue;
            }
            if node.count == 0 {
                if len + 2 > stack.len() {
                    return Err("AO tree depth budget exceeded".into());
                }
                stack[len] = node.left;
                stack[len + 1] = node.right;
                len += 2;
                continue;
            }
            for id in &self.triangles[node.first as usize..(node.first + node.count) as usize] {
                let p = self.mesh.triangles[*id as usize]
                    .vertices
                    .map(|v| Vec3::from(self.mesh.vertices[v as usize].position));
                let e1 = p[1] - p[0];
                let e2 = p[2] - p[0];
                let h = direction.cross(e2);
                let determinant = e1.dot(h);
                if determinant.abs() < 1e-10 {
                    continue;
                }
                let inverse = determinant.recip();
                let s = origin - p[0];
                let u = s.dot(h) * inverse;
                if !(0. ..=1.).contains(&u) {
                    continue;
                }
                let q = s.cross(e1);
                let v = direction.dot(q) * inverse;
                if v < 0. || u + v > 1. {
                    continue;
                }
                let t = e2.dot(q) * inverse;
                if t > 0. && t <= distance {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coplanar_retriangulation_and_uv_material_splits_stay_neutral() {
        for faces in [
            "f 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
            "f 1/1 2/2 4/4\nf 2/2 3/3 4/4\n",
            "f 1/1 2/2 3/3\nusemtl second\nf 5/1 6/3 7/4\n",
        ] {
            let source = format!(
                "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n{faces}"
            );
            let mesh = crate::asset::mesh::from_obj(source.as_bytes(), "flat").unwrap();
            assert!(
                curvature(&mesh, 2f32.sqrt(), &|| false)
                    .unwrap()
                    .iter()
                    .all(|v| v.abs() < 1e-6)
            );
        }
    }
    #[test]
    fn closed_convex_curvature_is_positive_and_uv_seam_vertices_agree() {
        let vertices: [[f32; 3]; 6] = [
            [0., 0., 1.],
            [0., 0., -1.],
            [1., 0., 0.],
            [0., 1., 0.],
            [-1., 0., 0.],
            [0., -1., 0.],
        ];
        let faces = [
            [0, 2, 3],
            [0, 3, 4],
            [0, 4, 5],
            [0, 5, 2],
            [1, 3, 2],
            [1, 4, 3],
            [1, 5, 4],
            [1, 2, 5],
        ];
        let mut source = String::from("vt 0 0\nvt 1 0\nvt 0 1\n");
        for (i, face) in faces.iter().enumerate() {
            for id in face {
                let p = vertices[*id];
                // OBJ exporters can spell the same seam coordinate with either
                // signed zero. Geometric identity must not split that surface.
                let component = |v: f32| {
                    if v == 0. && i % 2 == 0 {
                        "-0".to_owned()
                    } else {
                        v.to_string()
                    }
                };
                source += &format!(
                    "v {} {} {}\n",
                    component(p[0]),
                    component(p[1]),
                    component(p[2])
                );
            }
            source += &format!(
                "usemtl part{i}\nf {}/1 {}/2 {}/3\n",
                i * 3 + 1,
                i * 3 + 2,
                i * 3 + 3
            );
        }
        let mesh = crate::asset::mesh::from_obj(source.as_bytes(), "split octahedron").unwrap();
        let values = curvature(&mesh, 12f32.sqrt(), &|| false).unwrap();
        assert!(values.iter().all(|v| *v > 0.1));
        let minimum = values.iter().copied().fold(f32::INFINITY, f32::min);
        let maximum = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            maximum - minimum < 1e-5,
            "smooth edge welding differs across split vertices: {minimum}..{maximum}"
        );
    }
}
