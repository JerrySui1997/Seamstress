//! Mesh-bound, multi-channel texturing domain.
pub mod archive;
pub mod brush_geometry;
pub mod brush_presets;
pub mod curves;
pub mod effects;
pub mod export;
pub mod geometry;
pub mod inspection;
pub mod mesh;
pub mod mesh_generators;
pub mod mesh_maps;
#[cfg(test)]
mod mixing_tests;
mod model;
pub mod runtime;
#[cfg(test)]
mod stack_preset_tests;
pub use model::*;
pub mod evaluator;
pub mod object_projection;
pub mod particles;
pub mod picking;
pub mod polygon_loop;
pub mod polygroups;
pub mod polygroup_split;
pub mod procedural_alpha;
pub mod projector;
pub mod protection;
pub mod render;
pub mod resources;
pub mod sampling;
pub mod selection;
pub mod stabilization;
pub mod stack_presets;
pub(crate) mod surface_walk;
