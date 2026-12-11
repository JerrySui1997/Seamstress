//! Authored, mesh-bound editable surface curves. Resolved samples are transient.
use super::{
    SurfaceBrushReach, SurfaceSample,
    mesh::MeshAsset,
    stabilization::control::{ScratchPermit, WorkControl},
};
use serde::{Deserialize, Serialize};

pub const ALGORITHM_VERSION: u32 = 1;
pub const MAX_VERTICES: usize = 4096;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TangentMode {
    #[default]
    Corner,
    Free,
    Aligned,
    Mirrored,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveVertex {
    pub id: u64,
    pub point: SurfaceSample,
    #[serde(default)]
    pub tangent_in: [f32; 3],
    #[serde(default)]
    pub tangent_out: [f32; 3],
    #[serde(default)]
    pub tangent_mode: TangentMode,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceCurve {
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    pub algorithm_version: u32,
    pub mesh_hash: String,
    pub vertices: Vec<CurveVertex>,
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub reach: SurfaceBrushReach,
}

pub(crate) struct CurveSamples {
    pub points: Vec<SurfaceSample>,
    _permit: ScratchPermit,
}

pub(crate) fn validate(
    mesh: &MeshAsset,
    curve: &SurfaceCurve,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    resolve_geometry::validate(mesh, curve, cancel)
}

pub(crate) fn resolve(
    mesh: &MeshAsset,
    curve: &SurfaceCurve,
    step_world: f64,
    control: &WorkControl,
    cancel: &dyn Fn() -> bool,
) -> Result<CurveSamples, String> {
    resolve_geometry::resolve(mesh, curve, step_world, control, cancel)
}

#[path = "curve_resolve.rs"]
mod resolve_geometry;

#[cfg(test)]
#[path = "curve_tests.rs"]
mod tests;
