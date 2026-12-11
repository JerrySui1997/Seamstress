//! Retained source polygon identity; mesh triangles remain the evaluation geometry.
use super::mesh::MeshAsset;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const MAX_TOPOLOGY_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_SOURCE_FACES: usize = 1_000_000;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LoopRequest {
    pub triangle: Option<u32>,
    pub direction: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceFace {
    /// Source position identities, local to this part; UV splits do not split edges.
    pub vertices: Vec<u32>,
    /// Existing triangle range, exclusive end.
    pub triangles: [u32; 2],
    pub part: u32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceTopology {
    pub faces: Vec<SourceFace>,
}

#[derive(Clone, Copy, Default)]
struct Edge {
    a: u32,
    b: u32,
    face: u32,
    side: u32,
}

fn seed_face(mesh: &MeshAsset, triangle: u32) -> Result<(&SourceTopology, usize), String> {
    let topology=mesh.source_topology.as_deref().ok_or("Polygon loops need retained source polygons. Import a polygon OBJ, or use face/part/island/screen selection on this mesh")?;
    let index = topology
        .faces
        .partition_point(|face| face.triangles[1] <= triangle);
    let face = topology
        .faces
        .get(index)
        .filter(|face| face.triangles[0] <= triangle)
        .ok_or("Polygon-loop seed triangle is outside the current mesh")?;
    if face.vertices.len() != 4 {
        return Err(
            "Start the polygon loop inside a source quad; loops stop at non-quad polygons".into(),
        );
    }
    Ok((topology, index))
}

pub fn storage_bytes(mesh: &MeshAsset, triangle: u32) -> Result<usize, String> {
    let (topology, seed) = seed_face(mesh, triangle)?;
    let part = topology.faces[seed].part;
    let edges = topology
        .faces
        .iter()
        .filter(|face| face.part == part)
        .map(|face| face.vertices.len())
        .sum::<usize>();
    let bytes = edges.saturating_mul(std::mem::size_of::<Edge>());
    Ok(bytes
        .saturating_mul(2)
        .max(
            bytes
                .saturating_add(topology.faces.len())
                .saturating_add(mesh.triangles.len().saturating_mul(4)),
        )
        .saturating_add(16 * 1024))
}

/// Stable, cancellable radix sorting avoids a long uninterruptible topology sort.
fn sort_edges(records: &mut Vec<Edge>, cancel: &dyn Fn() -> bool) -> Result<(), String> {
    let mut scratch = Vec::new();
    scratch
        .try_reserve_exact(records.len())
        .map_err(|_| "Polygon-loop index allocation failed")?;
    scratch.resize(records.len(), Edge::default());
    for pass in 0..8 {
        let byte = |edge: Edge| {
            if pass < 4 {
                ((edge.b >> (pass * 8)) & 255) as usize
            } else {
                ((edge.a >> ((pass - 4) * 8)) & 255) as usize
            }
        };
        let mut counts = [0usize; 256];
        for chunk in records.chunks(4096) {
            if cancel() {
                return Err("Polygon-loop selection cancelled".into());
            }
            for &edge in chunk {
                counts[byte(edge)] += 1;
            }
        }
        let mut offsets = [0usize; 256];
        for index in 1..256 {
            offsets[index] = offsets[index - 1] + counts[index - 1];
        }
        for chunk in records.chunks(4096) {
            if cancel() {
                return Err("Polygon-loop selection cancelled".into());
            }
            for &edge in chunk {
                let key = byte(edge);
                scratch[offsets[key]] = edge;
                offsets[key] += 1;
            }
        }
        std::mem::swap(records, &mut scratch);
    }
    Ok(())
}

pub(super) fn corner_position(mesh: &MeshAsset, face: &SourceFace, corner: usize) -> Result<[f32; 3], String> {
    let (triangle, vertex) = if corner < 2 {
        (face.triangles[0] as usize, corner)
    } else {
        (face.triangles[0] as usize + corner - 2, 2)
    };
    let triangle = mesh
        .triangles
        .get(triangle)
        .ok_or("Polygon triangle range is unavailable")?;
    mesh.vertices
        .get(triangle.vertices[vertex] as usize)
        .map(|v| v.position)
        .ok_or("Polygon vertex is unavailable".into())
}
fn edge_positions(
    mesh: &MeshAsset,
    face: &SourceFace,
    side: usize,
) -> Result<[[f32; 3]; 2], String> {
    let next = (side + 1) % face.vertices.len();
    let positions = [
        corner_position(mesh, face, side)?,
        corner_position(mesh, face, next)?,
    ];
    Ok(if face.vertices[side] <= face.vertices[next] {
        positions
    } else {
        [positions[1], positions[0]]
    })
}

pub fn select_loop(
    mesh: &MeshAsset,
    triangle: u32,
    direction: u8,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u32>, String> {
    if direction > 1 {
        return Err("Polygon-loop direction must be 0 or 1".into());
    }
    let (topology, seed) = seed_face(mesh, triangle)?;
    topology.validate(mesh, cancel)?;
    if storage_bytes(mesh, triangle)? > super::stabilization::PREPARATION_BYTES {
        return Err("Polygon-loop index exceeds preparation capacity; use a smaller mesh part or explicit faces".into());
    }
    let part = topology.faces[seed].part;
    let count = topology
        .faces
        .iter()
        .filter(|face| face.part == part)
        .map(|face| face.vertices.len())
        .sum();
    let mut edges = Vec::new();
    edges
        .try_reserve_exact(count)
        .map_err(|_| "Polygon-loop index allocation failed")?;
    for (index, face) in topology
        .faces
        .iter()
        .enumerate()
        .filter(|(_, face)| face.part == part)
    {
        if cancel() {
            return Err("Polygon-loop selection cancelled".into());
        }
        for side in 0..face.vertices.len() {
            let a = face.vertices[side];
            let b = face.vertices[(side + 1) % face.vertices.len()];
            edges.push(Edge {
                a: a.min(b),
                b: a.max(b),
                face: index as u32,
                side: side as u32,
            });
        }
    }
    sort_edges(&mut edges, cancel)?;
    let mut selected = Vec::new();
    selected
        .try_reserve_exact(topology.faces.len())
        .map_err(|_| "Polygon-loop result allocation failed")?;
    selected.resize(topology.faces.len(), false);
    selected[seed] = true;
    let mut closed = false;
    for initial in [usize::from(direction), (usize::from(direction) + 2) % 4] {
        if closed {
            break;
        }
        let mut face = seed;
        let mut side = initial;
        loop {
            if cancel() {
                return Err("Polygon-loop selection cancelled".into());
            }
            let current = &topology.faces[face];
            let a = current.vertices[side];
            let b = current.vertices[(side + 1) % 4];
            let key = (a.min(b), a.max(b));
            let first = edges.partition_point(|edge| (edge.a, edge.b) < key);
            let end = edges.partition_point(|edge| (edge.a, edge.b) <= key);
            if end - first == 1 {
                break;
            }
            if end - first != 2 {
                return Err("Polygon loop meets a non-manifold or ambiguous edge; select faces manually or repair the mesh".into());
            }
            let neighbour = edges[first..end]
                .iter()
                .find(|edge| edge.face as usize != face)
                .ok_or("Polygon loop meets a repeated edge inside one face")?;
            let next = neighbour.face as usize;
            let next_face = &topology.faces[next];
            if edge_positions(mesh, current, side)?
                != edge_positions(mesh, next_face, neighbour.side as usize)?
            {
                return Err(
                    "Source polygon edge identity does not match the saved geometry".into(),
                );
            }
            if next == seed {
                closed = true;
                break;
            }
            if selected[next] {
                return Err("Polygon loop intersects itself ambiguously; choose another direction or explicit faces".into());
            }
            if next_face.vertices.len() != 4 {
                break;
            }
            selected[next] = true;
            face = next;
            side = (neighbour.side as usize + 2) % 4;
        }
    }
    let count = topology
        .faces
        .iter()
        .zip(&selected)
        .filter(|(_, selected)| **selected)
        .map(|(face, _)| (face.triangles[1] - face.triangles[0]) as usize)
        .sum();
    let mut result = Vec::new();
    result
        .try_reserve_exact(count)
        .map_err(|_| "Polygon-loop result allocation failed")?;
    for (face, selected) in topology.faces.iter().zip(selected) {
        if cancel() {
            return Err("Polygon-loop selection cancelled".into());
        }
        if selected {
            result.extend(face.triangles[0]..face.triangles[1]);
        }
    }
    Ok(result)
}

impl SourceTopology {
    pub fn heap_bytes(&self) -> usize {
        self.faces
            .capacity()
            .saturating_mul(std::mem::size_of::<SourceFace>())
            .saturating_add(
                self.faces
                    .iter()
                    .map(|face| face.vertices.capacity().saturating_mul(4))
                    .sum::<usize>(),
            )
    }
    pub fn validate(&self, mesh: &MeshAsset, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        if self.faces.is_empty()
            || self.faces.len() > MAX_SOURCE_FACES
            || self.heap_bytes() > MAX_TOPOLOGY_BYTES
        {
            return Err(
                "Source polygon topology exceeds its 64 MiB/one-million-face capacity".into(),
            );
        }
        let mut start = 0;
        for face in &self.faces {
            if cancel() {
                return Err("Polygon topology validation cancelled".into());
            }
            let [first, end] = face.triangles.map(|v| v as usize);
            if face.vertices.len() < 3
                || first != start
                || end > mesh.triangles.len()
                || end.checked_sub(first) != Some(face.vertices.len() - 2)
                || face.part as usize >= mesh.parts.len()
                || mesh.triangles[first..end]
                    .iter()
                    .any(|triangle| triangle.part != face.part)
            {
                return Err("Source polygons do not match the saved triangle ranges".into());
            }
            start = end;
        }
        if start != mesh.triangles.len() {
            return Err("Source polygon ranges do not cover the mesh".into());
        }
        Ok(())
    }
}

pub(super) fn from_obj_models(
    models: &[tobj::Model],
    mesh: &MeshAsset,
) -> Result<Option<Arc<SourceTopology>>, String> {
    if models.len() != mesh.parts.len() {
        return Err("OBJ polygon parts do not match triangulated geometry".into());
    }
    let count = models
        .iter()
        .map(|m| {
            if m.mesh.face_arities.is_empty() {
                m.mesh.indices.len() / 3
            } else {
                m.mesh.face_arities.len()
            }
        })
        .sum::<usize>();
    let corners = models.iter().map(|m| m.mesh.indices.len()).sum::<usize>();
    if count > MAX_SOURCE_FACES
        || count
            .saturating_mul(std::mem::size_of::<SourceFace>())
            .saturating_add(corners.saturating_mul(4))
            > MAX_TOPOLOGY_BYTES
    {
        // Preserve the established geometry import. Large topology remains unavailable.
        return Ok(None);
    }
    let mut faces = Vec::new();
    faces
        .try_reserve_exact(count)
        .map_err(|_| "Source polygon allocation failed")?;
    let mut triangle = 0usize;
    for (part, model) in models.iter().enumerate() {
        let source = &model.mesh;
        let arities = source.face_arities.as_slice();
        let count = if arities.is_empty() {
            source.indices.len() / 3
        } else {
            arities.len()
        };
        let mut corner = 0usize;
        for index in 0..count {
            let arity = if arities.is_empty() {
                3
            } else {
                arities[index] as usize
            };
            let end = corner
                .checked_add(arity)
                .ok_or("Source polygon size overflow")?;
            if arity < 3 || end > source.indices.len() {
                return Err("Invalid source polygon arity".into());
            }
            let stop = triangle
                .checked_add(arity - 2)
                .ok_or("Source polygon triangle overflow")?;
            if stop > mesh.triangles.len() {
                return Err("Source polygon triangulation changed".into());
            }
            faces.push(SourceFace {
                vertices: source.indices[corner..end].to_vec(),
                triangles: [triangle as u32, stop as u32],
                part: part as u32,
            });
            corner = end;
            triangle = stop;
        }
        if corner != source.indices.len() {
            return Err("Source polygon indices are incomplete".into());
        }
    }
    let topology = SourceTopology { faces };
    topology.validate(mesh, &|| false)?;
    Ok(Some(Arc::new(topology)))
}
