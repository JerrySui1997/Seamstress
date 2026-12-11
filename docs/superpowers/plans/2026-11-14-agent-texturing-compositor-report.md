# Asset GPU evaluator — 2026-11-14

## Interface and files

Implemented `src/asset/evaluator.rs`, `src/asset/evaluate.wgsl`,
`tests/asset_evaluation.rs`, and the evaluator module declaration.

```rust
GpuEvaluator::new(GpuContext) -> Result<GpuEvaluator, String>
GpuEvaluator::evaluate_set(&mut self, &AssetProject, u64, [u32; 2],
    &dyn Fn() -> bool) -> Result<EvaluatedSet, String>
```

`EvaluatedSet` exposes `texture_set_id`, `resolution`, and
`BTreeMap<Channel, Arc<Pixels>>` maps. Maps have four float components, alpha 1;
opacity has its own scalar map. Base color/emission encode sRGB; data maps remain
linear, height remains signed metres, normals encode canonical +Y in 0–1.
Asset output supports 1px axes independently of legacy source-image authoring's
8px minimum. All eight channels can be consumed independently.

## Applied behavior

- Hardware GPU compute evaluates clipped 256x256 tiles. Output/readback each
  reserve at most 1 MiB; intermediates do not scale with output dimensions.
  Immutable geometry, replay instructions and decoded resources are separately
  bounded inputs. CPU stores final maps, builds geometry metadata/interpolated
  brush stamps, copies rows and validates samples; pixel arithmetic is WGSL.
- Bottom-to-top layer composition; isolated nested groups; enabled, opacity,
  channel selection and Normal/Multiply/Add/Screen/Overlay modes. Color blending
  and bilinear image sampling occur in linear light. Normal composition uses RNM.
- Fills, UV projection with offset/scale/rotation/repeat, exposure/saturation,
  UV paint, erase, alpha resources and seeded size/angle jitter. Brush pressure
  modulates size and deposition. Flow accumulates stamp coverage; opacity applies
  once per stroke. Spacing/path replay uses recorded reference resolution.
- Clone uses an explicit shader call stack to sample the layer's immutable prefix
  before that stroke at `destination_uv + clone_offset`. It cannot sample partial
  destination writes. Earlier clone strokes are replayed correctly.
- Selection, image and painted masks multiply before inversion. Group masks apply
  to isolated child output. Mask erase removes painted contribution.
- Surface stamps bind mesh hash/triangle/barycentrics, interpolate world samples,
  weld geometric seam positions within a part, and gate by connected component,
  normal agreement and depth. UV coordinates use lower-left origin; final image
  rows use top-left origin.
- A 32x32 UV triangle-AABB index avoids scanning every mesh triangle per sample.
  Exact barycentric/position/normal/metric evaluation remains on GPU. Fill-only
  programs avoid surface lookup. Height gradients use final composite height and
  the mesh's local UV-to-world metric once, then combine with authored normals.
  Empty atlas space preserves authored normals instead of inventing a metric.
- Direct evaluation validates authored input, sizes and source dimensions before
  dispatch. Images are decoded read-only. Cancellation/errors return no accepted
  partial set. Checks occur during metadata/stamp construction, between tiles,
  and before returning the complete set.

## Bounds and explicit limitations

- Existing resolution limit: 1–8192 per axis and at most 40 million pixels. Final
  CPU storage is eight RGBA float maps (128 bytes/output pixel), independent of
  bounded GPU tile buffers. This is not a peak RAM/VRAM measurement.
- Encoded image limit 128 MiB each; combined decoded resource/selection/UV index
  buffer 128 MiB, checked before float-image allocation and GPU upload. GPU device
  storage limits also constrain each geometry/program/replay buffer. UV index
  permits four million triangle references; replay permits one million stamps.
- Clone permits sixteen nested snapshots and at most one million expanded stroke
  visits per replay prefix; excessive programs fail rather than truncate.
- Surface footprint is a tangent-plane world-radius disc with a depth gate of
  one-quarter radius and positive-normal agreement, **not a geodesic brush**.
  Tight folds, corners and long connected surfaces that nearly touch require
  further fixtures/algorithm work. Separate mesh parts are isolated even if their
  positions touch. Geometric welding uses exact authored positions.
- Overlapping UV triangles of the same material use the first triangle in mesh
  order. Height derivatives use atlas finite differences; seam-aware derivative
  transport across arbitrary UV splits remains follow-up work. Physical height
  assumes imported world coordinates are metres; no unit-conversion metadata is
  inferred by this evaluator.
- Alpha images use their red component as scalar coverage. Native interaction,
  100k-triangle/2k timing, broad material-family quality and artist approval are
  not established by these evaluator tests. Parent owns integration and the full
  project suite.

## Verification actually run

Before implementation, the evaluator test target failed with unresolved
`asset::evaluator`, demonstrating the missing implementation. Subsequent runs
caught shader validation, empty-buffer layout, and the legacy 8px `Pixels::new`
constraint. These were corrected.

Using `tools/validate.ps1` with the supplied local toolchain:

```text
-CargoArguments @('test','--offline','--test','asset_evaluation','--','--test-threads=1')
9 passed; 0 failed; 53.00s
```

Covers linear known-value fill blending, non-square/tile-edge output, selected
channels, normal encoding, pressure/erase, deterministic replay, isolated groups,
inverted masks, cancellation, immutable clone snapshot, projection orientation,
triangle selection, cross-seam surface painting/backface protection, geometry-
scaled height normals, signed height, alpha/painted masks, linear image filtering,
per-stroke opacity, reference resolution scaling and delayed cancellation.

```text
-CargoArguments @('clippy','--offline','--test','asset_evaluation','--','-D','warnings')
Failed: 49 existing project diagnostics, none in evaluator.rs/asset_evaluation.rs.
```

Logs: `outputs/asset-compositor-20261114-01/clippy-final.txt`. Targeted rustfmt
was applied to the two owned Rust files. Full-suite and native verification are
separate parent work, not claimed here.

Visual follow-up: reran
`cross_seam_surface_stroke_protects_opposite_normal` with the opt-in
`TEXTURE_WORKSHOP_GPU_EVIDENCE` directory. Passed 1/1 in 13.02s on latest source.
Viewed `outputs/asset-compositor-20261114-01/surface-seam.png`: the red footprint
appears on both separated front UV-island edges; the middle opposite-facing
island stays grey. This is a simple controlled fixture, not broad artist approval.
`rustfmt --edition 2024 --check` on evaluator.rs and asset_evaluation.rs passed.

## Review fix round 1 — 2026-11-14

Addressed all three findings in `2026-11-14-agent-texturing-compositor-review.md`.
Before-fix evaluator, shader, test and report copies are preserved in the fresh
`outputs/asset-compositor-fix-round1-20261114-01/` directory for scoped comparison.
Only the original owned evaluator/shader/test files and this report were changed.

1. Transparent normal contributions return the unchanged destination before any
   normalization/RNM arithmetic; transparent accumulators return the source
   without normalizing an undefined destination. Transparent projected normals
   are skipped before decoding their direction. Fully erased contribution RGB
   is cleared. Replay now keeps its active accumulator in a scalar variable and
   stores only suspended clone snapshots in its frame array. This also resolved
   an observed hardware result where dynamic-array in-place erase retained alpha
   1 despite independently confirmed coverage 1; the regression checks the
   resulting map, rather than assuming the shader expression was effective.
2. Color image samples decode to linear light and premultiply RGB by alpha
   before bilinear filtering. The filtered sample is safely unpremultiplied for
   straight-alpha composition. Zero coverage returns transparent zero. Scalar
   masks/data sampling retains its previous semantics.
3. Clone prefix replay preflight counts actual stamp visits plus stroke-loop
   visits, including repeated clone prefixes, selected channels, painted masks
   and the four final-height neighbor evaluations required by normal output.
   More than **65,536 expanded stamp/loop visits per pixel** is rejected before
   GPU buffers/submissions. Submissions shrink from the 256px maximum tile size
   by powers of two so their conservative visit count is at most **16,777,216**.
   This supersedes the earlier stroke-count-only bound for dispatch workload;
   previous allocation/nesting limits remain. Zero-coverage strokes, including
   clones, skip source-prefix replay. These bounds are computational limits,
   not measured latency guarantees on arbitrary geometry/hardware.

Three new regressions cover default empty Paint, uncovered/fully erased normal
paint and transparent groups; independent transparent-texel RGB with a known
half-covered-white expectation; and a 1,000-stamp/16-clone adversarial history
rejected during preflight. Original clone snapshot, masks, scalar, projection
and geometry tests remain in the owned suite.

An initial before-fix adversarial probe mistakenly allowed a 1px old clone
submission; it failed mapping and lost that test's GPU device, contaminating its
following probes. That run is not counted as correctness evidence. The fixed
preflight rejects the history without submitting it; a fresh test process/device
was used for subsequent verification. Earlier review probes independently
recorded the two image-correctness failures before these fixes.

`clippy --offline --test asset_evaluation -- -D warnings` still fails on 62
project diagnostics outside owned evaluator/test files; the log is
`outputs/asset-compositor-fix-round1-20261114-01/clippy.log`. Targeted rustfmt
check passes. A focused erased-normal run passed 1/1 in 14.93s before the final
whole-owned-suite run. No temporary GPU/debug instrumentation remains.

Final round-1 verification command (using the configured toolchain wrapper):

```text
-CargoArguments @('test','--offline','--test','asset_evaluation','--','--test-threads=1')
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 61.79s
```

Complete final output: `outputs/asset-compositor-fix-round1-20261114-01/tests-final.log`.
This includes all original nine GPU tests plus the three new regression tests.
Full-project/native verification remains parent-owned and is not claimed here.
