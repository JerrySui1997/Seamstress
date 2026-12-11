//! Split mesh-bound selections along edges of the existing surface.
use super::{Selection, geometry::Camera, mesh::MeshAsset};
use glam::{Vec2, Vec3};
use serde::Deserialize;
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
    ops::Range,
};

pub const MAX_FACES: usize = 32_768;
pub const MAX_POINTS: usize = 256;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SplitPath {
    Edges { edges: Vec<[u32; 2]> },
    Curve { view: ScreenPath },
    PickEdges { view: ScreenPath },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenPath {
    camera: Camera,
    viewport: [u32; 2],
    points: Vec<[f32; 2]>,
    #[serde(default)]
    hidden_parts: Vec<u32>,
    #[serde(default)]
    hidden_faces: Vec<u32>,
}

type Edge = [usize; 2];

struct Face {
    triangles: Range<u32>,
    corners: Vec<usize>,
}

impl Face {
    fn edges(&self) -> impl Iterator<Item = Edge> + '_ {
        self.corners
            .iter()
            .enumerate()
            .map(|(i, &a)| edge(a, self.corners[(i + 1) % self.corners.len()]))
    }
}

struct Graph {
    faces: Vec<Face>,
    positions: Vec<[f32; 3]>,
    incident: BTreeMap<Edge, Vec<usize>>,
}

fn edge(a: usize, b: usize) -> Edge {
    [a.min(b), a.max(b)]
}

fn check(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("Polygroup split cancelled".into())
    } else {
        Ok(())
    }
}

impl Graph {
    fn new(mesh: &MeshAsset, triangles: &[u32], cancel: &dyn Fn() -> bool) -> Result<Self, String> {
        let mut graph = Self {
            faces: Vec::new(),
            positions: Vec::new(),
            incident: BTreeMap::new(),
        };
        let mut vertices = BTreeMap::new();
        let mut add_vertex = |part, key, position| {
            *vertices.entry((part, key)).or_insert_with(|| {
                let id = graph.positions.len();
                graph.positions.push(position);
                id
            })
        };
        // Prefer authored polygon sides. If the input selects a partial polygon,
        // preserve its triangle membership and use triangle sides for the whole group.
        let mut source_faces = Vec::new();
        if let Some(topology) = &mesh.source_topology {
            let mut index = 0;
            while index < triangles.len() {
                check(cancel)?;
                let triangle = triangles[index];
                let Some(face) = topology.faces.get(
                    topology
                        .faces
                        .partition_point(|f| f.triangles[1] <= triangle),
                ) else {
                    return Err("Polygroup contains a face outside the mesh".into());
                };
                let [start, end] = face.triangles;
                let count = (end - start) as usize;
                if triangles
                    .get(index..index + count)
                    .is_none_or(|ids| ids.iter().copied().ne(start..end))
                {
                    source_faces.clear();
                    break;
                }
                source_faces.push(face);
                index += count;
            }
        }
        if !source_faces.is_empty() {
            for face in source_faces {
                check(cancel)?;
                let corners = face
                    .vertices
                    .iter()
                    .enumerate()
                    .map(|(i, &id)| {
                        let position = super::polygon_loop::corner_position(mesh, face, i)?;
                        Ok(add_vertex(face.part, [id, 0, 0], position))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                graph.faces.push(Face {
                    triangles: face.triangles[0]..face.triangles[1],
                    corners,
                });
            }
        } else {
            for &index in triangles {
                check(cancel)?;
                let triangle = mesh
                    .triangles
                    .get(index as usize)
                    .ok_or("Polygroup contains a face outside the mesh")?;
                let corners = triangle
                    .vertices
                    .map(|id| {
                        let position = mesh.vertices[id as usize].position;
                        let key = position.map(|v| if v == 0. { 0 } else { v.to_bits() });
                        add_vertex(triangle.part, key, position)
                    })
                    .to_vec();
                graph.faces.push(Face {
                    triangles: index..index + 1,
                    corners,
                });
            }
        }
        for (id, face) in graph.faces.iter().enumerate() {
            check(cancel)?;
            for side in face.edges().filter(|[a, b]| a != b) {
                graph.incident.entry(side).or_default().push(id);
            }
        }
        Ok(graph)
    }

    fn face(&self, triangle: u32) -> Result<&Face, String> {
        self.faces
            .get(
                self.faces
                    .partition_point(|face| face.triangles.end <= triangle),
            )
            .filter(|face| face.triangles.contains(&triangle))
            .ok_or_else(|| "Keep the split on the selected polygroup".into())
    }

    fn exact_edges(&self, addresses: Vec<[u32; 2]>) -> Result<Vec<Edge>, String> {
        if addresses.is_empty() || addresses.len() > MAX_POINTS {
            return Err("Choose 1–256 mesh edges".into());
        }
        addresses
            .into_iter()
            .map(|[triangle, side]| {
                self.face(triangle)?
                    .edges()
                    .nth(side as usize)
                    .ok_or_else(|| "Mesh edge index is outside the face".into())
            })
            .collect()
    }

    fn screen_edges(
        &self,
        mesh: &MeshAsset,
        view: ScreenPath,
        curve: bool,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<Edge>, String> {
        let minimum = if curve { 2 } else { 1 };
        if !(minimum..=MAX_POINTS).contains(&view.points.len())
            || view.points.len().saturating_mul(mesh.triangles.len()) > 32_000_000
        {
            return Err("Use a shorter split path or fewer samples for this mesh".into());
        }
        view.camera.validate()?;
        super::geometry::validate_size(view.viewport)?;
        super::picking::validate_hidden_geometry(mesh, &view.hidden_parts, &view.hidden_faces)?;
        let positions: Vec<_> = self
            .positions
            .iter()
            .map(|&position| {
                view.camera
                    .project_pixel(position, view.viewport)
                    .ok()
                    .map(|(p, depth)| (Vec2::from(p), depth))
            })
            .collect();
        let mut edges = Vec::new();
        let mut anchors = Vec::new();
        let pick = |point| {
            super::picking::pick_geometry_with_opacity_cancellable(
                mesh,
                &|material| Some(u64::from(material)),
                point,
                view.viewport,
                &view.camera,
                &view.hidden_parts,
                &view.hidden_faces,
                &|_, _| Ok(1.),
                cancel,
            )
        };
        for &point in &view.points {
            check(cancel)?;
            let hit = pick(point)?
                .ok_or("A split point missed the mesh. Keep the path on the surface.")?;
            let face = self.face(hit.triangle)?;
            let point = Vec2::from(point);
            if curve {
                let anchor = face
                    .corners
                    .iter()
                    .filter_map(|&id| positions[id].map(|(p, _)| (id, p.distance_squared(point))))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .ok_or("Zoom out to include the split path")?
                    .0;
                if anchors.last() != Some(&anchor) {
                    anchors.push(anchor);
                }
            } else {
                let (side, distance) = face
                    .edges()
                    .filter_map(|side @ [a, b]| {
                        Some((
                            side,
                            distance_to_segment(point, positions[a]?.0, positions[b]?.0),
                        ))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .ok_or("Zoom out to include the mesh edge")?;
                if distance > 12. {
                    return Err("Click nearer to a mesh edge and try again".into());
                }
                edges.push(side);
            }
        }
        if curve {
            if anchors.len() < 2 {
                return Err("Draw across several mesh edges to split the group".into());
            }
            let mut neighbours = vec![Vec::new(); self.positions.len()];
            for (&[a, b], faces) in &self.incident {
                check(cancel)?;
                if faces.len() == 2 && positions[a].is_some() && positions[b].is_some() {
                    neighbours[a].push(b);
                    neighbours[b].push(a);
                }
            }
            let mut route = vec![anchors[0]];
            for pair in anchors.windows(2) {
                let path = shortest(
                    pair[0],
                    pair[1],
                    &positions,
                    &self.positions,
                    &neighbours,
                    cancel,
                )?;
                for vertex in path {
                    if route.len() >= 2 && route[route.len() - 2] == vertex {
                        route.pop();
                    } else {
                        route.push(vertex);
                    }
                }
            }
            edges.extend(route.windows(2).map(|pair| edge(pair[0], pair[1])));
        }
        if (view.points.len() + edges.len()).saturating_mul(mesh.triangles.len()) > 64_000_000 {
            return Err("Use a shorter split path on this mesh".into());
        }
        for &[a, b] in &edges {
            check(cancel)?;
            let midpoint = (positions[a].unwrap().0 + positions[b].unwrap().0) * 0.5;
            let faces = self
                .incident
                .get(&edge(a, b))
                .ok_or("Degenerate mesh edge")?;
            if !pick(midpoint.to_array())?.is_some_and(|hit| {
                faces
                    .iter()
                    .any(|&face| self.faces[face].triangles.contains(&hit.triangle))
            }) {
                return Err(
                    "Part of the cut is hidden. Orbit to reveal the edge and try again.".into(),
                );
            }
        }
        Ok(edges)
    }

    fn split(
        &self,
        edges: Vec<Edge>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(Vec<u32>, Vec<u32>), String> {
        let cut: BTreeSet<_> = edges.into_iter().collect();
        let seed = *cut
            .first()
            .ok_or("The path did not reach a separating edge")?;
        let mut endpoints = BTreeMap::<usize, Vec<usize>>::new();
        for &side @ [a, b] in &cut {
            check(cancel)?;
            if self
                .incident
                .get(&side)
                .is_none_or(|faces| faces.len() != 2 || faces[0] == faces[1])
            {
                return Err("Choose an edge between two faces of the same polygroup".into());
            }
            endpoints.entry(a).or_default().push(b);
            endpoints.entry(b).or_default().push(a);
        }
        let open = endpoints.values().filter(|n| n.len() == 1).count();
        if !matches!(open, 0 | 2) || endpoints.values().any(|n| n.len() > 2) {
            return Err("Use a single continuous cut with no branches".into());
        }
        let visited = flood(
            self.positions.len(),
            seed[0],
            |vertex, push| {
                for &next in &endpoints[&vertex] {
                    push(next);
                }
            },
            cancel,
        )?;
        if visited.iter().filter(|&&v| v).count() != endpoints.len() {
            return Err("Connect the selected edges into one cut".into());
        }
        let [left_seed, right_seed] = self.incident[&seed][..] else {
            unreachable!()
        };
        let walk = |start, cut: &BTreeSet<Edge>| {
            let mut visited_edges = BTreeSet::new();
            flood(
                self.faces.len(),
                start,
                |index, push| {
                    for side in self.faces[index].edges() {
                        if !cut.contains(&side) && visited_edges.insert(side) {
                            if let Some(neighbours) = self.incident.get(&side) {
                                for &next in neighbours {
                                    push(next);
                                }
                            }
                        }
                    }
                },
                cancel,
            )
        };
        let left = walk(left_seed, &cut)?;
        if left[right_seed] {
            return Err(
                "The cut does not separate the group. Reach both boundaries or close the loop."
                    .into(),
            );
        }
        let right = walk(right_seed, &cut)?;
        for side in &cut {
            let adjacent = &self.incident[side];
            if !((left[adjacent[0]] && right[adjacent[1]])
                || (right[adjacent[0]] && left[adjacent[1]]))
            {
                return Err("Every cut edge must separate the same two regions".into());
            }
        }
        let size = |side: &[bool]| {
            self.faces
                .iter()
                .zip(side)
                .filter(|(_, included)| **included)
                .map(|(face, _)| face.triangles.len())
                .sum::<usize>()
        };
        let detached = if size(&left) <= size(&right) {
            left
        } else {
            right
        };
        let mut kept = Vec::new();
        let mut created = Vec::new();
        for (face, detach) in self.faces.iter().zip(detached) {
            if detach {
                created.extend(face.triangles.clone());
            } else {
                kept.extend(face.triangles.clone());
            }
        }
        Ok((kept, created))
    }
}

fn flood(
    count: usize,
    start: usize,
    mut neighbours: impl FnMut(usize, &mut dyn FnMut(usize)),
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<bool>, String> {
    let mut seen = vec![false; count];
    let mut queue = vec![start];
    seen[start] = true;
    while let Some(current) = queue.pop() {
        check(cancel)?;
        neighbours(current, &mut |next| {
            if !seen[next] {
                seen[next] = true;
                queue.push(next);
            }
        });
    }
    Ok(seen)
}

fn distance_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let delta = b - a;
    let t = ((p - a).dot(delta) / delta.length_squared().max(f32::EPSILON)).clamp(0., 1.);
    p.distance(a + delta * t)
}

#[derive(Clone, Copy, PartialEq)]
struct Step(f32, usize);

impl Eq for Step {}
impl PartialOrd for Step {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Step {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .0
            .total_cmp(&self.0)
            .then_with(|| other.1.cmp(&self.1))
    }
}

fn shortest(
    start: usize,
    goal: usize,
    screen: &[Option<(Vec2, f32)>],
    positions: &[[f32; 3]],
    neighbours: &[Vec<usize>],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<usize>, String> {
    let (a, da) = screen[start].unwrap();
    let (b, db) = screen[goal].unwrap();
    let length = a.distance(b).max(1.);
    let mut queue = BinaryHeap::from([Step(0., start)]);
    let mut distances = BTreeMap::from([(start, (0., start))]);
    while let Some(Step(cost, current)) = queue.pop() {
        check(cancel)?;
        if current == goal {
            let mut path = Vec::new();
            let mut node = goal;
            while node != start {
                path.push(node);
                node = distances[&node].1;
            }
            path.reverse();
            return Ok(path);
        }
        if cost > distances[&current].0 {
            continue;
        }
        for &next in &neighbours[current] {
            let (pixel, depth) = screen[next].unwrap();
            let offset = distance_to_segment(pixel, a, b);
            if offset > length.max(20.) {
                continue;
            }
            let world = Vec3::from(positions[current]).distance(Vec3::from(positions[next]));
            let depth_offset = (depth - depth.clamp(da.min(db), da.max(db))).abs();
            let score = cost + world.max(f32::EPSILON) * (1. + offset / length) + depth_offset;
            if distances.get(&next).is_none_or(|&(prior, _)| score < prior) {
                distances.insert(next, (score, current));
                queue.push(Step(score, next));
            }
        }
    }
    Err("Could not follow mesh edges between the curve samples. Try a closer view.".into())
}

pub fn split(
    mesh: &MeshAsset,
    selection: &Selection,
    path: SplitPath,
    cancel: &dyn Fn() -> bool,
) -> Result<(Vec<u32>, Vec<u32>), String> {
    if selection.triangles.len() > MAX_FACES {
        return Err(
            "Split supports polygroups of up to 32,768 triangles. Start with a smaller selection."
                .into(),
        );
    }
    let mut triangles = selection.triangles.clone();
    triangles.sort_unstable();
    triangles.dedup();
    let graph = Graph::new(mesh, &triangles, cancel)?;
    let edges = match path {
        SplitPath::Edges { edges } => graph.exact_edges(edges)?,
        SplitPath::PickEdges { view } => graph.screen_edges(mesh, view, false, cancel)?,
        SplitPath::Curve { view } => graph.screen_edges(mesh, view, true, cancel)?,
    };
    graph.split(edges, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> MeshAsset {
        super::super::mesh::from_obj(
            b"v -1 -1 0\nv 0 -1 0\nv 1 -1 0\nv -1 0 0\nv 0 0 0\nv 1 0 0\nv -1 1 0\nv 0 1 0\nv 1 1 0\n\
            vt 0 0\nvt .5 0\nvt 1 0\nvt 0 .5\nvt .5 .5\nvt 1 .5\nvt 0 1\nvt .5 1\nvt 1 1\n\
            f 1/1 2/2 5/5 4/4\nf 2/2 3/3 6/6 5/5\nf 4/4 5/5 8/8 7/7\nf 5/5 6/6 9/9 8/8\n",
            "four quads",
        ).unwrap()
    }

    #[test]
    fn split_polygroup_uses_source_edges_for_exact_and_screen_paths() {
        let mesh = grid();
        let selection = Selection {
            id: 9,
            name: "Plate".into(),
            mesh_hash: mesh.sha256.clone(),
            triangles: (0..8).collect(),
        };
        let camera = Camera {
            eye: [0., 0., 3.],
            target: [0., 0., 0.],
            up: [0., 1., 0.],
            vertical_fov_degrees: 90.,
            near: 0.1,
            far: 20.,
        };
        let view = |points: Vec<[f32; 2]>| ScreenPath {
            camera: camera.clone(),
            viewport: [400, 400],
            points,
            hidden_parts: vec![],
            hidden_faces: vec![],
        };
        let paths = [
            SplitPath::Edges {
                edges: vec![[0, 1], [4, 1]],
            },
            SplitPath::PickEdges {
                view: view(vec![[198., 233.], [198., 166.]]),
            },
            SplitPath::Curve {
                view: view(vec![
                    [198., 264.],
                    [198., 240.],
                    [197., 201.],
                    [198., 166.],
                    [198., 136.],
                ]),
            },
        ];
        for path in paths {
            let (a, b) = split(&mesh, &selection, path, &|| false).unwrap();
            assert_eq!(a, [2, 3, 6, 7]);
            assert_eq!(b, [0, 1, 4, 5]);
        }
        let bad = SplitPath::Edges {
            edges: vec![[0, 1]],
        };
        assert!(
            split(&mesh, &selection, bad, &|| false)
                .unwrap_err()
                .contains("does not separate")
        );
    }
}
