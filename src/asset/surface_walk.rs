//! Manifold surface walking shared by particle motion and authored path planning.
//!
//! This is a geometric primitive, not an authoring transaction. Callers validate
//! source SurfaceSamples against the mesh before traversal and discard partial
//! motion after an error. Position welding, admission, arithmetic and historical
//! error text retain the established particle implementation's behavior.
use super::{
    SurfaceSample,
    mesh::MeshAsset,
    stabilization::control::{ScratchPermit, WorkControl},
};
use glam::{DQuat, DVec3};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SurfaceBoundary {
    Stop,
    /// Callers validate restitution in 0–1 before using this primitive.
    Bounce {
        restitution: f32,
    },
}

/// The two barycentric representations of the same crossed mesh edge.
/// `rotation` transports vectors from the source face into the destination face;
/// callers can apply it independently to both axes of their local curve chart.
#[derive(Clone, Debug)]
pub(crate) struct SurfaceCrossing {
    pub from: SurfaceSample,
    pub to: SurfaceSample,
    pub rotation: DQuat,
}

type CrossingVisitor<'a> = dyn FnMut(SurfaceCrossing) -> Result<(), String> + 'a;

pub(crate) struct SurfaceWalk<'a> {
    pub mesh: &'a MeshAsset,
    neighbors: Vec<[Option<u32>; 3]>,
    _permit: ScratchPermit,
}
impl<'a> SurfaceWalk<'a> {
    pub fn new(
        mesh: &'a MeshAsset,
        cancel: &dyn Fn() -> bool,
        control: &WorkControl,
    ) -> Result<Self, String> {
        mesh.validate_cancellable(cancel)?;
        let size = mesh
            .triangles
            .len()
            .checked_mul(1024)
            .ok_or("Particle topology capacity overflow")?;
        let permit = control.scratch.reserve(size)?;
        let mut neighbors = Vec::new();
        neighbors
            .try_reserve_exact(mesh.triangles.len())
            .map_err(|_| "Particle topology allocation failed")?;
        neighbors.resize(mesh.triangles.len(), [None; 3]);
        type Key = (u32, u32, [[u32; 3]; 2]);
        type Owner = (usize, usize, Option<(usize, usize)>, usize);
        let mut edges = HashMap::<Key, Owner>::new();
        edges
            .try_reserve(
                mesh.triangles
                    .len()
                    .checked_mul(3)
                    .ok_or("Particle edge capacity overflow")?,
            )
            .map_err(|_| "Particle edge allocation failed")?;
        for (index, face) in mesh.triangles.iter().enumerate() {
            control.counters.work()?;
            if index % 256 == 0 && cancel() {
                return Err("Particle topology cancelled".into());
            }
            for opposite in 0..3 {
                let mut ends = [(opposite + 1) % 3, (opposite + 2) % 3].map(|i| {
                    mesh.vertices[face.vertices[i] as usize]
                        .position
                        .map(|v| if v == 0. { 0 } else { v.to_bits() })
                });
                ends.sort();
                let key = (face.part, face.material, ends);
                if let Some((first, edge, second, count)) = edges.get_mut(&key) {
                    *count += 1;
                    if *count == 2 {
                        neighbors[*first][*edge] = Some(index as u32);
                        neighbors[index][opposite] = Some(*first as u32);
                        *second = Some((index, opposite));
                    } else {
                        neighbors[*first][*edge] = None;
                        if let Some((i, e)) = second {
                            neighbors[*i][*e] = None;
                        }
                    }
                } else {
                    edges.insert(key, (index, opposite, None, 1));
                }
            }
        }
        Ok(Self {
            mesh,
            neighbors,
            _permit: permit,
        })
    }

    /// Neighbors opposite each triangle corner. Outer/nonmanifold edges and
    /// part/material boundaries remain None; this never searches nearby faces.
    pub fn neighbors(&self, triangle: u32) -> Option<&[Option<u32>; 3]> {
        self.neighbors.get(triangle as usize)
    }

    /// Destination, edge pivot and source-to-destination vector rotation for a
    /// validated manifold portal. Used to develop a bounded curve corridor.
    pub fn edge_transform(&self, from: u32, edge: usize) -> Option<(u32, DVec3, DQuat)> {
        let next = (*self.neighbors.get(from as usize)?.get(edge)?)?;
        Some((
            next,
            self.face(from)[(edge + 1) % 3],
            self.edge_rotation(from, edge, next),
        ))
    }

    fn face(&self, id: u32) -> [DVec3; 3] {
        self.mesh.triangles[id as usize]
            .vertices
            .map(|i| DVec3::from(self.mesh.vertices[i as usize].position.map(f64::from)))
    }
    pub fn normal(&self, id: u32) -> DVec3 {
        let [a, b, c] = self.face(id);
        (b - a).cross(c - a).normalize()
    }
    pub fn position(&self, point: &SurfaceSample) -> DVec3 {
        let p = self.face(point.triangle);
        p[0] * f64::from(point.barycentric[0])
            + p[1] * f64::from(point.barycentric[1])
            + p[2] * f64::from(point.barycentric[2])
    }
    fn edge_rotation(&self, from: u32, edge: usize, to: u32) -> DQuat {
        let face = self.face(from);
        let axis = (face[(edge + 2) % 3] - face[(edge + 1) % 3]).normalize();
        let a = self.normal(from);
        let b = self.normal(to);
        DQuat::from_axis_angle(axis, axis.dot(a.cross(b)).atan2(a.dot(b)))
    }
    /// Unfold adjacent faces about their shared edge. Longer jumps have no
    /// implicit route; callers must find a connected corridor explicitly.
    pub fn segment(&self, from: &SurfaceSample, to: &SurfaceSample) -> Option<DVec3> {
        if from.triangle == to.triangle {
            return Some(self.position(to) - self.position(from));
        }
        let edge = self.neighbors[from.triangle as usize]
            .iter()
            .position(|v| *v == Some(to.triangle))?;
        let pivot = self.face(from.triangle)[(edge + 1) % 3];
        let endpoint = pivot
            + self
                .edge_rotation(from.triangle, edge, to.triangle)
                .inverse()
                * (self.position(to) - pivot);
        Some(endpoint - self.position(from))
    }
    fn bary(&self, id: u32, point: DVec3) -> Result<[f64; 3], String> {
        let [a, b, c] = self.face(id);
        let v0 = b - a;
        let v1 = c - a;
        let v2 = point - a;
        let (d00, d01, d11, d20, d21) =
            (v0.dot(v0), v0.dot(v1), v1.dot(v1), v2.dot(v0), v2.dot(v1));
        let det = d00 * d11 - d01 * d01;
        if !det.is_finite() || det <= 1e-30 {
            return Err("Particle face metric is degenerate".into());
        }
        let v = (d11 * d20 - d01 * d21) / det;
        let w = (d00 * d21 - d01 * d20) / det;
        Ok([1. - v - w, v, w])
    }
    fn set(point: &mut SurfaceSample, values: [f64; 3]) -> Result<(), String> {
        let values = values.map(|v| v.max(0.));
        let sum = values.iter().sum::<f64>();
        if !sum.is_finite() || sum <= 0. {
            return Err("Particle position is not representable".into());
        }
        point.barycentric = values.map(|v| (v / sum) as f32);
        Ok(())
    }

    /// Advance one validated tangent displacement, preserving the historical
    /// 32-edge limit and Stop/Bounce semantics. Returns true at a stopped boundary.
    pub fn walk(
        &self,
        point: &mut SurfaceSample,
        delta: DVec3,
        velocity: &mut DVec3,
        boundary: SurfaceBoundary,
        cancel: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        self.walk_inner(point, delta, velocity, boundary, cancel, None)
    }

    /// As `walk`, with seam-side anchors and the already computed edge rotation.
    /// The caller admits/retains its own trace storage and may fail the visitor
    /// for work/capacity/cancellation. Ordinary walking creates no trace data.
    pub fn walk_traced(
        &self,
        point: &mut SurfaceSample,
        delta: DVec3,
        velocity: &mut DVec3,
        boundary: SurfaceBoundary,
        cancel: &dyn Fn() -> bool,
        visitor: &mut CrossingVisitor<'_>,
    ) -> Result<bool, String> {
        self.walk_inner(point, delta, velocity, boundary, cancel, Some(visitor))
    }

    fn walk_inner(
        &self,
        point: &mut SurfaceSample,
        mut delta: DVec3,
        velocity: &mut DVec3,
        boundary: SurfaceBoundary,
        cancel: &dyn Fn() -> bool,
        mut visitor: Option<&mut CrossingVisitor<'_>>,
    ) -> Result<bool, String> {
        for _ in 0..32 {
            if cancel() {
                return Err("Particle traversal cancelled".into());
            }
            if !delta.is_finite() || !velocity.is_finite() {
                return Err("Particle motion is not finite; reduce forces".into());
            }
            let start = self.position(point);
            let target = self.bary(point.triangle, start + delta)?;
            if target.iter().all(|v| *v >= -1e-10) {
                Self::set(point, target)?;
                return Ok(false);
            }
            let mut fraction = 1.;
            let mut edge = 0;
            for (i, target) in target.iter().enumerate() {
                if *target < -1e-10 {
                    let at = f64::from(point.barycentric[i])
                        / (f64::from(point.barycentric[i]) - target);
                    if at < fraction {
                        fraction = at;
                        edge = i;
                    }
                }
            }
            let crossing = start + delta * fraction;
            Self::set(point, self.bary(point.triangle, crossing)?)?;
            if let Some(next) = self.neighbors[point.triangle as usize][edge] {
                let rotation = self.edge_rotation(point.triangle, edge, next);
                delta = rotation * (delta * (1. - fraction));
                *velocity = rotation * *velocity;
                let from = visitor.as_ref().map(|_| point.clone());
                point.triangle = next;
                Self::set(point, self.bary(next, crossing)?)?;
                if let (Some(visitor), Some(from)) = (visitor.as_mut(), from) {
                    visitor(SurfaceCrossing {
                        from,
                        to: point.clone(),
                        rotation,
                    })?;
                }
            } else {
                match boundary {
                    SurfaceBoundary::Stop => return Ok(true),
                    SurfaceBoundary::Bounce { restitution } => {
                        let p = self.face(point.triangle);
                        let along = (p[(edge + 2) % 3] - p[(edge + 1) % 3]).normalize();
                        let across = along.cross(self.normal(point.triangle)).normalize();
                        delta = (delta - 2. * delta.dot(across) * across)
                            * (1. - fraction)
                            * f64::from(restitution);
                        *velocity = (*velocity - 2. * velocity.dot(across) * across)
                            * f64::from(restitution);
                    }
                }
            }
            if delta.length_squared() < 1e-24 {
                return Ok(false);
            }
        }
        Err("Particle crossed over 32 edges in one step; increase steps or reduce forces".into())
    }
}

#[cfg(test)]
#[path = "surface_walk_tests.rs"]
mod tests;
