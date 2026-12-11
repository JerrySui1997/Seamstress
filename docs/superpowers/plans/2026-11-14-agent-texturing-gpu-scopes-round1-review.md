# GPU scope review correction — round 1

This package is an **actual snapshot-based unified diff** for the round 1 correction, unlike the earlier original-task package. Production snapshots and the test snapshot were copied before their respective edits.

- Diff: `outputs/gpu-scopes-review-round1-20261114-01/round1.patch`.
- Baselines: `gpu.rs.before`, `render.rs.before`, `material_view.rs.before`, `runtime.rs.before`, `asset_render.rs.before` in that directory.
- Detailed rationale, API, RED/GREEN evidence and exact commands: the round 1 section of [the scope report](2026-11-14-agent-texturing-gpu-scopes-report.md).

Review the diff in this order:

1. `set_scene`, removal of rejected-scene gates in prepare/pick, and replacement_error versus operational last_error. The regression now captures immediately after rejection without resubmitting accepted maps and verifies native readiness survives rejection.
2. `GpuContext::try_error_scope` and label-only opt-in timing instrumentation.
3. Material callback nonblocking preparation and held-owner callback test. Deferral preserves pending images and accepted resources; it requests repaint and does not become an error.
4. Mesh `prepare_unscoped` and native single-guard preparation. `Result<bool,String>` means ready/deferred/error. Busy returns before changing accepted frame state. GPU resource failures invalidate caches, not the accepted scene.
5. Lazy AssetWorker initialization and before/after cancellation checks.
6. Renderer integration test and source checks for parent-owned adapters.

The parent-owned adapter changes are not represented as my baseline diff. Current source was inspected and checked: `src/app/asset_view.rs` schedules a repaint whenever prepare_native is not Ok(true), and `src/app/asset_ui.rs` calls native_is_ready for display readiness. These checks passed. No other implementation was changed while creating this review file.

Verification: allocation 2/2, renderer 9/9, material GPU 5/5, runtime 1/1; formatting pass. Parent's native09 ten-assertion workflow passed and the inspected trace showed a 17,489.339 ms shader scope while bridge import/status calls remained responsive. Timing evidence and limitations are recorded in the report.
