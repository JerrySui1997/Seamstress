# GPU implementation review — 2026-11-14

## Verdict

Spec compliance is substantially met, with one native interaction regression requiring correction. The shared context, hardware headless selection, wgpu initialization, common native/capture pipeline, capture format conversion, bounded dimensions and handle-based resource release are present. The report records focused GPU and native verification. Those runs were reviewed without repeating them.

Code quality requires the correction below before approval. No further actionable defects were established in the reviewed colour, +Y normal, physical relief or resource-lifetime paths.

## Finding

### P2 — Keep native drag state within the renderer's accepted range

`src/app/material_view.rs` lines 556–561 update light angle, pan and yaw without bounds. The new `prepare` call at line 210 validates all preview settings, which limits pan to ±10 and angles to ±100. Repeated ordinary right-button dragging beyond 2500 cumulative pixels therefore causes preparation to fail on every subsequent frame. Repeated orbit or Shift-drag can produce the same failure through angles. At line 530 the native callback discards the error, and `paint` draws the previous uniform/bind group. Camera, lighting and pending map updates then silently stop appearing, while native state continues changing. Reset camera does not reset an out-of-range light angle.

Clamp native pan and wrap angular drag values into a supported periodic interval. Propagate preparation failures to visible preview diagnostics so a rejected upload or setting cannot silently appear successful. Add a regression that drives native input across these boundaries, then verifies valid settings and subsequent visible preview updates. Existing native tests exercise a small orbit and zoom, leaving this boundary uncovered.

## Review scope and evidence

- Read live `AGENTS.md`, architecture and coding guidance, the GPU task and implementation report, complete `gpu.rs`, `material_view.rs`, both WGSL shaders and the old GLSL shader for semantic comparison.
- Inspected graphics initialization in `workspace.rs` and `main.rs`, renderer shutdown in `app.rs`, upload callers, preview settings validation and relevant workspace/native test coverage.
- Confirmed this is a source-only workspace with no `.git`. Reviewed actual source without a Git diff. Session/domain files under concurrent development were outside scope.
- Source tracing establishes the finding. No GPU tests, main-app interaction or benchmarks were rerun during this review, and no implementation files were edited.

The implementation report's hardware and native passes remain its recorded evidence. Alternate hardware, graceful close and artist acceptance remain unverified as disclosed there.

## Scoped follow-up verdict — freeze correction

Approved for the reviewed GPU scope. The P2 finding above is resolved in the inspected source. Native pan now clamps to ±10, and orbit/light drags wrap into [-π, π). Callback preparation retains its error, requests repaint on transitions, suppresses stale drawing and displays an actionable canvas message. A successful subsequent preparation clears the error and resumes rendering.

Reviewed both new regression tests covering long native-input drags, continued light/map updates, diagnostic text and error recovery. The implementer reports three GPU tests passing. No tests were rerun during this follow-up.

Reviewed `outputs/gpu-review-fix-native-20261114-03/evidence.json`, its driver and the continued-light screenshot. The main-app run records pan [10, 10], wrapped yaw about 1.01947 and subsequent visible lighting change with mean pixel delta 3.64642. The screenshot shows the rendered material sphere. The driver's lighting change uses `view.set`; Shift-drag wrapping is covered by the Rust native-input regression. Its `light_after_long_drag` evidence label overstates that specific native check.

No further actionable code defects were found in this scoped correction. The implementation report inspected during follow-up still contained its original verification section, so the implementer should append the new correction/test evidence before final handoff.
