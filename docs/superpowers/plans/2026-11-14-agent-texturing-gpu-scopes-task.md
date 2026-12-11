# Shared GPU error scope ownership

The root inspected wgpu27's installed `backend/wgpu_core.rs` lines1788–1800.
Push/pop use one shared `error_sink.scopes` stack on a cloned Device. Asset
evaluation, capture/export and native rendering share this device across threads.
Their current independent push/pop sequences can interleave. Evaluation also
allocates buffers without recoverable OOM scopes.

## Owned files

`src/gpu.rs`, GPU scope sites in `src/asset/evaluator.rs`, `src/asset/render.rs`
and `src/app/material_view.rs`, plus focused tests and task report. Coordinate
public interface changes with root. Root owns session, native UI, documents and
all other production modules.

## Required result

Provide a shared scope-ownership primitive carried by clones of GpuContext.
Serialize application-owned GPU allocation/encoding scope regions so an error
returns to its originating operation. Drain OOM and validation scopes on every
Result path. Keep worker cancellation responsive and avoid holding the guard
through complete multi-minute exports or CPU map processing. Tile submissions
may own a bounded region. Retain existing renderer/capture recovery and material
evaluation semantics.

Guard compositor pipeline/resource creation and bounded dispatch/submission so
resource failures return a structured message through the existing Result path.
Respect public device/queue usage by egui. Document that external renderer calls
are outside the application-owned scope protocol. Avoid a separate GPU engine.

## Tests

Use deterministic safe validation errors, without deliberately exhausting VRAM.
Exercise two threads sharing one context, a failing scoped operation and a
successful scoped operation with controlled overlap. Assert error attribution,
no leaked scopes, subsequent successful work and no whole-export serialization.
Rerun compositor12, renderer8, material GPU3 and inspection1 covering tests.
Address the three new render.rs Clippy constant-chunk warnings while touching
the code, using compatible Rust1.88 APIs. No unrelated lint churn.

Use the known `tools/validate.ps1` portable toolchain wrapper. Preserve evidence
under fresh outputs. Report commands/results in
`docs/superpowers/plans/2026-11-14-agent-texturing-gpu-scopes-report.md`.
