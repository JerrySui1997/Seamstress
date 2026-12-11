use super::*;
use crate::asset::surface_walk::{SurfaceBoundary, SurfaceWalk};
use glam::DVec3;

/// Particle adapter to the shared manifold walker. Its simulation settings,
/// arithmetic, boundary behavior and admission limits remain unchanged.
pub(super) struct Topology<'a> {
    walker: SurfaceWalk<'a>,
}
impl<'a> Topology<'a> {
    pub fn new(
        mesh: &'a super::super::mesh::MeshAsset,
        cancel: &dyn Fn() -> bool,
        control: &crate::asset::stabilization::control::WorkControl,
    ) -> Result<Self, String> {
        Ok(Self {
            walker: SurfaceWalk::new(mesh, cancel, control)?,
        })
    }
    pub fn normal(&self, id: u32) -> DVec3 {
        self.walker.normal(id)
    }
    pub fn segment(&self, from: &SurfaceSample, to: &SurfaceSample) -> Option<DVec3> {
        self.walker.segment(from, to)
    }
    pub fn walk(
        &self,
        point: &mut SurfaceSample,
        delta: DVec3,
        velocity: &mut DVec3,
        settings: &ParticleSettings,
        cancel: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        let boundary = match settings.boundary {
            Boundary::Stop => SurfaceBoundary::Stop,
            Boundary::Bounce => SurfaceBoundary::Bounce {
                restitution: settings.restitution,
            },
        };
        self.walker.walk(point, delta, velocity, boundary, cancel)
    }
}
