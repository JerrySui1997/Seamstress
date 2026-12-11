# Shared GPU backend task

Implement the GPU foundation of the approved agent texturing plan.

## Contract

- Use eframe 0.33.3's re-exported wgpu 27.0.1 and WGSL.
- Add `src/gpu.rs` with cloneable `GpuContext` holding public `device`, `queue`
  and `adapter_info`, `GpuContext::headless() -> Result<Self, String>` and
  `GpuContext::from_render_state(&eframe::egui_wgpu::RenderState) -> Self`.
- Headless uses a real hardware GPU, Windows DX12 first, and meaningful errors.
- Port the current native material primitive and relief renderer to wgpu,
  preserving its `colour`, `map`, public display/state fields and settings.
- Native creation takes the wgpu render state. Retain the externally used
  legacy `initialize_graphics` signature if tests depend on it, adding a new
  initializer for native wgpu and updating main's one initialization call.
- Share the renderer's pipeline between its egui callback and a public
  offscreen capture method producing an RGBA display image. Exact method
  signature can be chosen to match existing renderer ownership, and must be
  documented in your report.
- GPU upload/readback and resource lifetime must be bounded. No UI mutation of
  authored state. Preserve physical relief and +Y normal conventions.

## Ownership

Own `src/gpu.rs`, `src/app/material_view.rs`, its new WGSL shader, graphics
initialization in `src/app/workspace.rs`, the initialization line in `main.rs`,
and renderer destruction in `src/app.rs`. Parent owns other code. Coordinate
small edits to shared files. Parent has already added dependency declarations.
Add module export in lib.rs. Do not spawn subagents.

## Verification

Read architecture/coding guides and current material preview tests first.
Add a headless GPU test that captures a real nonempty sphere and plane,
checks dimensions and changes from lighting/material changes. Run it before
and after implementation. Keep existing preview/workspace tests passing.
Use `tools/validate.ps1` with portable toolchain root
`C:/path/to/rust-toolchain`.
Dependencies are currently fetching with approved network access.

Write report to `docs/superpowers/plans/2026-11-14-agent-texturing-gpu-report.md`
with exact commands/results and any pending work. This is a source copy without
Git metadata. Preserve original files in dated evidence if useful.
