# Asset interaction performance implementation plan

> For agentic workers: use `superpowers:executing-plans` task by task. The
> workspace is a source copy without Git metadata; do not initialize a repository.

**Goal:** Meet the native interaction gates in [AssetPerformance.md](../../AssetPerformance.md)
without changing authored results, resolution, history or revision semantics.

**Architecture:** Keep `EditorSession` as the writable owner. Replace synchronous
per-tile CPU material roundtrips in the interactive path with revision-bound GPU
material handles, dirty layer tiles and atomic frame acceptance. Preserve an
independent full evaluator for verification and delivery during migration.

**Tech stack:** Rust, eframe 0.33 / compatible wgpu, WGSL, existing Python native
test adapter. No dependency or project schema change is required by this plan.

**Spec:** [AssetPerformance.md](../../AssetPerformance.md).

## Global constraints

- Copy the exact numeric gates and measurement protocol from the spec into the
  harness; a failed gate remains failed when functionality passes.
- Preserve deterministic seeded replay, colour/data/normal semantics, physical
  height units and Height -> Normal invalidation.
- Only current generation/revision/bindings can become accepted; old completed
  or cancelled GPU work cannot change displayed readiness.
- Keep the last accepted native frame drawable during staging and rejection.
- Existing tile/reconstruction, asset archive, CLI, SDK and MCP remain compatible.
- Caches are derived, bounded and rebuildable; authored state remains portable.

## Review focus

Remote clone prefixes, height derivative halos, deep groups and masks, resource
budget exhaustion, and rapid edits during device/resource failure need explicit
tests. Every implementation task includes applicable cases from this list.

## Task 1: Pin the current bug and establish the performance gate

Files: `tests/native_asset_layer_toggles.py`, `tests/asset_evaluation.rs`,
`tests/asset_render.rs`, `src/asset/evaluator.rs` private regressions.

- [x] Reproduce the real carpet through native checkbox input; preserve baseline
  evidence of about 23 seconds and 8192 submissions.
- [x] Reproduce deferred native preparation drawing an empty frame, then pin
  retention of the accepted image.
- [x] Compare indexed UV replay against original replay with jitter, pressure,
  alpha, erase, clone and height on a non-square fixture.
- [x] Add 100-edit percentile runs and split process-local observed readiness from
  external input/poll overhead. Include first-open and rapid-toggle evidence.
- [x] Add height visibility dependency and spatial-index-budget fallback cases.
- [ ] Record a native interaction video and report any unmeasured stages.

Gate: independent correctness checks pass; performance results are retained even
when the latency threshold fails. No broader performance completion claim yet.

## Task 2: Remove redundant work in the compatible path

Files: `src/asset/evaluator.rs`, `evaluate.wgsl`, `evaluator/incremental.rs`,
`src/asset/render.rs`; tests from Task 1.

Interfaces: keep `GpuEvaluator::evaluate_set`, `PreviewCache::evaluate` and
`MeshRenderer::set_scene` behavior. Share immutable `Arc<Pixels>` identities and
GPU views only after validation and only within their existing channel/set.

- [x] Index UV stamp candidates without changing stamp order, seed or evaluator.
  Bound optional metadata to 16 MiB; fall back to bounded full replay.
- [x] Derive dispatch work per channel; invalidate selected output channels for
  visibility edits and Normal whenever Height changes.
- [x] Retain accepted native target while scene preparation is deferred.
- [x] Regression: one changed channel on a 2K set must fit the replacement budget
  by sharing seven accepted maps; rendered colour must actually change.
- [x] Reuse unchanged GPU map/mip views and mesh vertex buffers. Count only new
  allocations alongside the accepted scene; failed replacement remains atomic.
- [ ] Profile bounded tile batches; if implemented, cap both aggregate work and
  staging bytes, keep cancellation points and compare against serial replay.
- [x] Run focused/full Rust, SDK, formatting/lint and native compatibility checks.
  400 Rust and 11 SDK tests plus native/headless equality passed. Formatting
  passed; strict Clippy retains its existing 44 library / 47 library-test findings.

Gate: correctness and budgets pass; rerun all latency gates. If any interactive
gate fails, Tasks 3–5 remain required. Do not tune away watchdog work limits.
The scoped 100-toggle run failed at 396 ms p95 / 407 ms maximum observed native
readiness. Its source/build hashes and stage samples are in
`outputs/layer-toggle-percentiles-20261114-02/`. Other workload/memory gates remain
unmeasured; no performance completion is claimed for this task.

## Task 3: Publish revision-bound resident material results

Files: create `src/asset/evaluator/resident.rs`; modify `src/asset/runtime.rs`,
`src/session.rs`, `src/asset/render.rs`, `src/asset/inspection.rs` and command
dispatch readiness handling, `src/app/agent.rs` and `src/bridge.rs`; add
`tests/asset_resident.rs` and deferred-read transport regressions.

Interfaces to implement: `ResidentMaterial { generation, revision, sets }`,
`ResidentSet { resolution, channels }` with immutable shared GPU texture handles;
`ResidentReadback::request(snapshot, channels, region)` returns a job bound to
that exact snapshot. Keep CPU `MaterialMaps` available for legacy clients until
their requests can obtain equivalent explicit readbacks.

- [ ] First pin tests: viewport acceptance needs no CPU map readback; a late
  readback cannot mark another revision ready; sample/export get matching values.
- [ ] Evaluate into staged GPU channel textures and publish only after successful
  GPU completion and current-generation validation. Renderer binds accepted
  textures directly. Move conversion/resource preparation off the UI owner.
- [ ] Retain immutable image, geometry and compiled-program buffers by validated
  dependency identity. Use canonical RGBA32Float channel textures to preserve f32
  results, with separate GPU-produced linear RGBA16Float display/mip textures.
  Do not require optional float32 filtering; use explicit sampling where needed.
- [ ] Add bounded asynchronous readback for sampling/captures; coalesce requests
  only when snapshot, region and encoding match. Keep export jobs separate.
- [ ] Preserve legacy `asset.sample`/diagnostic response shapes with deferred
  bridge replies: queue readback on the worker, keep the owner processing frames
  and commands, and complete the original RPC after readback. The client may
  wait; the UI owner must not. Return the captured revision even if later edits
  advance the document. Test this through native and unattended adapters, timeout,
  disconnect, concurrent mutation and resource-limit rejection. Do not fake a
  ready CPU map or turn an existing synchronous SDK return into a job receipt.
- [ ] Cap staging at two outstanding 8 MiB batches. Account pinned snapshots and
  resources until their last queue fence completes, including cancelled work and
  rejected candidates; enforce peak budgets before submitting new allocations.
- [ ] Test cancellation, missing resources, allocation rejection, competing
  revisions and accepted-frame retention, including two texture sets.
- [ ] Update API readiness guidance, architecture and texturing usage guidance.

Gate: same pixels/exports as reference, zero material GPU->CPU->GPU transfer for
ordinary viewport edits, and owner-thread input budget satisfied.

## Task 4: Cache layer tiles and incremental stroke work

Files: create `src/asset/evaluator/layer_tiles.rs` and WGSL entry points under
`src/asset/`; modify incremental dependency tracking and resident evaluation;
add `tests/asset_layer_tiles.rs`.

Interfaces: tile keys include mesh/resource/evaluator identity, resolution,
layer, channel and authored dependency version. `LayerTileCache` owns a measured
LRU budget and pins only the current/staged snapshots needed for acceptance.
Start with a 1 GiB GPU layer-tile cache, counting halo/mip storage. Keep canonical
current/staged material, display textures, source resources, geometry, viewport
and staging in separate ledgers under the spec's 4 GiB total VRAM gate. Evict
derived tiles before accepting a new pin that would exceed a ledger. This is an
initial cache budget, not a claim about driver allocations.

- [ ] First pin visibility recomposition without replaying unchanged strokes;
  one small stroke touches only its footprint plus required halos.
- [ ] Cache paint-layer/group output separately from final composite. Keep a
  transient live-stroke target; finish one gesture as one history entry.
- [ ] Invalidate clone prefixes and anchor/group dependencies conservatively;
  test remote source edits, erase, non-square maps, UV seams, masks, reorder,
  duplicate, undo/redo and Height -> Normal derivatives against full replay.
- [ ] Evict derived tiles under pressure; never evict authored strokes/resources.
  Test budget exhaustion and cold/warm replay producing identical material data.

Gate: 100-edit visibility and active-stroke percentiles pass for both profiles.

## Task 5: Startup, scheduling and measured release acceptance

Files: `src/asset/runtime.rs`, GPU pipeline/cache initialization, native callback
coordination, performance harnesses and the owning feature/API/architecture guides.

- [ ] Measure shader initialization independently. Specialize/cache pipeline
  variants by required features, avoiding the entire clone/surface interpreter
  for a simple fill/UV project; preserve reference comparisons for each variant.
- [ ] Bound submission batches by measured work and staging memory. Prioritize
  active strokes and camera frames over full-resolution exports; cancel
  superseded batches within the specified time limit.
- [ ] Run cold/warm 1K and two-set 2K profiles, 100 toggles and strokes, camera
  interaction and 4K export on both development and named 16 GB / 8 GB machines.
  Record RAM/VRAM plateau, frame intervals and continuous visual evidence.
- [ ] Run full compatibility verification. Report each gate as pass, fail or
  unmeasured, preserving raw evidence and human visual review separately.

Gate: all spec gates pass on the named reference machine. Otherwise keep release
performance acceptance open and identify the remaining measured bottleneck.
