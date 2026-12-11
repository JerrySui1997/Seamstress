# Incremental asset material evaluation

The approved first release requires dirty 256-pixel texture tiles, sparse paint
data and explicit cache budgets. Current GPU evaluation replays every channel
and tile after every authored edit. The reference washer has 88,632 triangles,
two texture sets and localized surface wear. Its debug-build 4K export took
about 409 seconds. Optimized-build measurements are being collected separately.

Implement correctness-preserving incremental preview evaluation in the existing
Rust GPU engine and AssetWorker. Keep the full evaluation path as the independent
reference and the full-resolution export path. Preserve the current public
EvaluatedSet map representation used by rendering and delivery.

## Owned modules

`src/asset/evaluator.rs`, `src/asset/runtime.rs`, cohesive new asset cache/domain
module if needed, and focused tests. Coordinate shared session/diagnostic output
changes with the parent. Do not change material math, rendering, archives or
export formats. Existing GpuContext scope ownership and nonblocking native
preparation are required contracts.

## Required behavior

- Reuse completed results for unchanged texture sets and presentation-only or
  layer-name changes. Treat authored state and source resources as immutable.
- For localized UV paint edits, invalidate conservative affected tiles and
  channels. Support appending, changing and removing strokes without stale
  pixels. Include old and new footprints when an edit moves or removes paint.
- Support conservative surface-stroke invalidation across UV seams. A fallback
  to complete evaluation is valid for geometry/dependency cases that cannot be
  bounded correctly. Document such fallbacks explicitly.
- Account for mask contributions, groups, layer enable/order/opacity/blend,
  selections and image resources. Clone dependencies must invalidate every
  potentially affected output region. A safe complete-channel or full-set
  fallback is preferable when dependencies are not localized.
- Height edits invalidate derived normal output with the required neighbor halo.
  Resolution, mesh identity, evaluator-version and relevant resource changes
  invalidate incompatible cached results.
- Retain sparse authored strokes. Derived caches never enter project archives or
  history and never become a second authoritative paint state.
- Keep cache memory explicitly bounded, account shared map ownership and
  temporary replacement allocations, and evict cleanly. Existing preview
  retention is 512 MiB across sets. Avoid retaining a second unnecessary full
  copy of every map in the worker and session.
- Cancellation and failures preserve the previous complete cache entry. Stale
  generations/revisions remain rejected by the worker/session boundary.
- Avoid repeating mesh preprocessing and image decoding when their immutable
  dependencies are unchanged, within explicit cache budgets. Keep processing in
  Rust/WGSL and heavy work off the UI thread.
- Compile a sorted copy of each selection and use binary-search GPU membership.
  The existing shader linearly scans every selected triangle for each texel,
  layer and channel. Preserve authored selection ordering and exact membership
  semantics, including unsorted valid inputs, empty selections and missing hits.

## Verification

Compare incremental results against a fresh full evaluator for every channel,
including non-square maps, edge/seam footprints, overlapping UVs, mask paint,
clone dependencies, groups, height-to-normal propagation, resource/resolution
changes and undo-style stroke removal. Compare actual maps, with explicit tiny
float tolerance only if GPU arithmetic requires it. Include a warm unchanged
evaluation proving zero tile submissions and a localized edit proving fewer
submissions than a full evaluation. Exercise cancellation/failure and reuse after
recovery. Keep the full path independent enough to catch invalidation mistakes.

Expose compact evaluation counts/timing through existing inspection/status
contracts if that is the simplest way to verify real runtime reuse. Coordinate
the shape with the parent before touching session files. Do not claim the
30 FPS/50 ms targets from tile-count tests.

Rerun existing compositor, asset runtime, renderer and inspection covering tests.
Use a fresh outputs directory, retain baseline snapshots, and provide a focused
diff, exact commands, measured results and fallback limitations in a task report.
Read AGENTS.md and live architecture/coding guidance. Do not add dependencies,
initialize Git, alter unrelated formatting or spawn subagents.
