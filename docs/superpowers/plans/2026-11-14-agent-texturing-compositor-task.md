# GPU material evaluation task

Implement the asset material evaluator using the existing `asset::model` types
and `GpuContext`. Read these types and `pixels.rs` before coding. Parent owns
session/API/UI/archive work. Do not edit model/session/app files or spawn agents.

## Interface

Own `src/asset/evaluator.rs`, its WGSL shader files, tests/asset_evaluation.rs.
Add `pub mod evaluator` to asset/mod.rs using a small patch.

Expose `GpuEvaluator::new(GpuContext) -> Result<Self, String>` and
`evaluate_set(&mut self, project: &AssetProject, texture_set_id: u64,
resolution: [u32; 2], cancel: &dyn Fn() -> bool) -> Result<EvaluatedSet, String>`.
Expose `EvaluatedSet { pub texture_set_id: u64, pub resolution: [u32; 2],
pub maps: BTreeMap<Channel, Arc<Pixels>> }`.
Final Pixels encode color channels as sRGB, scalar channels as linear values,
normal RGB as canonical +Y encoded 0..1, and height as signed physical metres.
RGBA alpha for final maps is 1, opacity is its own scalar map.

## Behavior

- GPU compute evaluates 256x256 tiles, checking cancellation between work units.
  Keep GPU intermediate allocations bounded by tile size. CPU final outputs may
  use existing Pixels. Avoid CPU pixel-processing loops duplicating shaders.
- Layer order bottom-to-top. Honor enabled, opacity, channel selection and blend.
  Group layers isolate child composition and apply group mask/opacity/blend.
- Fill, paint, UV image projection (transform/repeat), color adjustments.
- Color blends in linear space. Scalar blends preserve data semantics. Normal
  blend uses RNM. Height derives a normal once after compositing, with geometry
  scale; combine with authored normals. If geometry-aware height needs a small
  follow-up, explicitly report it rather than silently approximating metres.
- Paint honors recorded reference resolution, pressure, spacing, hardness,
  flow, opacity, seeded jitter and alpha resources. Interpolate stroke paths,
  preserve one stroke's opacity semantics. Erase removes layer contribution.
- Clone samples an immutable pre-stroke layer snapshot with clone_offset in UV.
- Surface strokes bind mesh hash/triangle/barycentric, use world-space footprint,
  connected surfaces and normal orientation to avoid opposite-side paint. UV
  seam continuity must be demonstrated. Canonical UV origin is lower left.
- Masks combine selection, image and painted masks, with invert. Selection
  triangle coverage and surface-coordinate maps can be GPU rasterized from mesh.
- Validate and bound image decoded dimensions and GPU resources. Failed or
  cancelled evaluation returns no accepted partial result.
- Every authored map may be generated independently. Never overwrite image
  source assets. No graphics/UI state edits.

## Verification

Write tests and run before implementation, then pass. Test known fill values,
linear color blending, non-square resolutions, selected-channel isolation,
stroke pressure/erase, deterministic replay, masks/groups, projection orientation,
cross-seam surface stroke and back-surface protection. Include cancellation.
Use the cached toolchain via tools/validate.ps1. Report commands and actual results
in docs/superpowers/plans/2026-11-14-agent-texturing-compositor-report.md.

This is a substantial engine task. Implement thoroughly with readable code.
Keep unsupported semantics explicit if discovered so the parent can complete
them before claiming release completion.
