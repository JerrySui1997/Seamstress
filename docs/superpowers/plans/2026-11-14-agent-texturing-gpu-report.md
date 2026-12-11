# Shared GPU backend report — 2026-11-14

## Implemented

- `gpu::GpuContext` is cloneable and publicly owns wgpu device, queue and adapter info. `headless() -> Result<Self,String>` requests DX12 hardware first on Windows, then Vulkan, rejects CPU adapters and reports initialization failures. `from_render_state(&eframe::egui_wgpu::RenderState)` shares native ownership.
- Material inspection now uses eframe 0.33.3's wgpu 27.0.1 re-export and WGSL. Sphere, plane, cube, bounded relief intersection, all six map slots, +Y tangent normals, lighting/camera controls, clay and physical relief gain retain their existing semantics. Colour upload is sRGB; data remains linear. Reusable GPU mip pipelines preserve repeat/trilinear minification without CPU image processing.
- `MaterialRenderer::new(GpuContext, wgpu::TextureFormat) -> Result<Self,String>` constructs the renderer. Public `capture(&mut self, [u32;2], &PreviewSettings) -> Result<DisplayImage,String>` uses the same pipeline as the egui callback. Output is top-to-bottom RGBA display bytes, including BGRA target conversion. Capture supports RGBA8/BGRA8 (linear or sRGB formats).
- `Workbench::initialize_wgpu(Option<&RenderState>)` replaces native GL initialization. The legacy `initialize_graphics(Option<&glow::Context>)` signature remains for source compatibility but does not create a material renderer. Main explicitly selects wgpu. Resource release follows wgpu handle ownership.
- Upload validation caps maps at 2048 per side. Capture rejects zero/over-4096 dimensions before allocation. Readback uses aligned rows, a bounded buffer and a 30-second GPU wait. Call capture on a worker for automation; it is synchronous. Replaced textures and completed readbacks are released rather than retained as an unbounded history.

Parent owns manifest feature unification (`wgpu` dx12/vulkan features), public module visibility, and architecture documentation. Architecture presentation ownership should reference `gpu.rs`, `material.wgsl` and `material_mips.wgsl`; the old unused `material.frag` is no longer the native renderer. No authored schema or effect workflow changes were made here.

## Verification actually run

Portable toolchain root for every wrapper command:
`C:/path/to/rust-toolchain`.

1. Before implementation, added the hardware capture regression and ran:
   `./tools/validate.ps1 -ToolchainRoot '<root above>' -CargoArguments @('test','--offline','--lib','hardware_capture_shapes_and_material_lighting')`.
   It could not download the not-yet-cached egui-wgpu package in offline mode. Thus no old-renderer runtime baseline pass is claimed. The next compile exposed the expected old constructor/destruction incompatibility before native call sites were ported.
2. Initial runtime revealed eframe with default features disabled had no backend enabled. Parent added explicit native backend feature unification. One non-escalated run could not unpack the external Cargo cache; rerunning with authorized toolchain access resolved that environment issue.
3. `./tools/validate.ps1 -ToolchainRoot '<root above>' -CargoArguments @('test','--offline','--lib','hardware_capture_shapes_and_material_lighting','--','--nocapture')` — **pass**, RTX 5080 DX12. Checks nonempty sphere and plane, dimensions, different shape/light/material images, known sRGB unlit colour within one byte, physical relief with no duplicated bump gain, and capture bounds. Repeated after readback lint fix.
4. `./tools/validate.ps1 -ToolchainRoot '<root above>' -CargoArguments @('test','--offline','--test','workspace')` — **9 passed**.
5. `./tools/validate.ps1 -ToolchainRoot '<root above>' -CargoArguments @('build','--offline')` — **pass**; current debug main executable built.
6. With `PYTHONUTF8=1`, `PYTHONPATH=<repo>/.tools/python`, and APPDATA/LOCALAPPDATA redirected under `outputs/agent-texturing-gpu-native-profile-20261114-01`, ran:
   `.tools/venv/Scripts/python.exe tests/native_workspace.py target/debug/texture-workshop.exe outputs/agent-texturing-gpu-native-20261114-01` — **pass**. Native adapter RTX 5080 Vulkan. Header duplicate, layer reorder, orbit, zoom, crop drag, map/project roundtrip, unchanged 2D and export, sphere orientation and gamma-correct minification all passed. Material map mean pixel change 4.88579; checker filtered median 188; `gpu_error` null. The harness terminates its owned process; graceful close is not established by this run.
7. Portable `rustfmt.exe --edition 2024 --config skip_children=true --check src/gpu.rs src/app/material_view.rs src/app/workspace.rs src/main.rs` — **pass**.
8. `./tools/validate.ps1 -ToolchainRoot '<root above>' -CargoArguments @('clippy','--offline','--lib','--','-D','warnings')` — **fails with 48 existing issues outside the new GPU files**, including compressed existing UI macros, reconstruction argument counts and loops, and preferences clone-on-copy. Fixed the one new GPU readback iterator finding, then reran; no `material_view.rs`/`gpu.rs` findings remain. Full diagnostics: `outputs/agent-texturing-gpu-20261114-01/clippy.log`.

## Evidence and limits

- Offscreen PNGs: `outputs/agent-texturing-gpu-20261114-01/{sphere,plane,light,red,unlit,relief}.png`.
- Main editor screenshots and numeric evidence: `outputs/agent-texturing-gpu-native-20261114-01/`; inspected the mapped roof sphere screenshot as well as the offscreen sphere/relief. Actual material content and shading are visible.
- These checks establish the GPU foundation and main-app integration on this machine. They do not establish artist approval, alternate-vendor compatibility, headless rendering on machines without a hardware GPU, or arbitrary mesh rendering. Full-suite coordination belongs to parent alongside concurrent session/domain work.
- Relief remains the existing fixed-cost 128-sample/eight-refinement heightfield inspection model. It is separate from arbitrary mesh capture and does not claim physically exact occlusion or shadows.

## Review correction — native navigation freeze

The reviewer identified a real regression: callback preparation now validates settings, but accumulated native drag values could exceed those limits. A failing preparation was discarded and the prior uniforms continued drawing.

Corrected `canvas` to clamp pan to ±10 and wrap yaw/light angle to the periodic interval [-π,π). Callback preparation now records `MaterialRenderer.last_error`, requests a repaint when the error changes, and suppresses the stale draw. The canvas displays a plain error/recovery message without adding an input-intercepting widget; `workspace.gpu_error` also reflects callback failures. Successful preparation clears the diagnostic automatically. These are presentation changes only.

Regression sequence:

- Added `native_navigation_stays_renderable_after_long_drags`, driving the real canvas through egui pointer events. The first driver attempt needed an initial hit-test/layout frame; after correcting that test setup, the RED run failed with `long pan stays valid: Preview parameter is outside its supported range`.
- Exact RED/GREEN command: `./tools/validate.ps1 -ToolchainRoot '<root above>' -CargoArguments @('test','--offline','--lib','native_navigation_stays_renderable_after_long_drags','--','--nocapture')`. Before correction: **failed**; after correction: **passed**. It crosses pan, yaw and Shift/light boundaries, validates the resulting settings and confirms subsequent real GPU light/material captures differ.
- Added `native_callback_errors_are_visible_and_recover`, invoking the actual callback with invalid settings, checking its visible error text in egui's produced shapes, then correcting settings and verifying the diagnostic clears and capture works.
- `./tools/validate.ps1 -ToolchainRoot '<root above>' -CargoArguments @('test','--offline','--lib','app::material_view::gpu_tests','--','--nocapture')` — **3 passed** on RTX 5080 DX12. One intervening attempt was temporarily blocked by the concurrently created asset evaluator shader being absent; rerun after its creation passed.
- `./tools/validate.ps1 -ToolchainRoot '<root above>' -CargoArguments @('test','--offline','--test','workspace')` — **9 passed**.
- `./tools/validate.ps1 -ToolchainRoot '<root above>' -CargoArguments @('build','--offline')` — **passed**.
- Focused main-app run: with `PYTHONUTF8=1` and `PYTHONPATH=<repo>/.tools/python`, `.tools/venv/Scripts/python.exe outputs/gpu-review-fix-driver-20261114-01/run.py` — **passed**, isolated settings profile and RTX 5080 Vulkan. A 5000-pixel pan saturated at [10,10]; reverse drag recentered; two -6000-pixel orbit drags produced valid yaw 1.01947; subsequent light changes produced visible mean canvas delta 3.64642 with `gpu_error` null. Evidence: `outputs/gpu-review-fix-native-20261114-03/evidence.json` and before/after PNGs. The owned process was terminated in `finally` and is closed.
- Earlier native driver attempts in `...-01` and `...-02` are preserved: one hit the adapter's 8192 coordinate bound; another used an unsupported `view.set` pan field and left the object offscreen. Correcting the driver to recenter through actual reverse dragging resolved those harness issues. Shift/light boundary wrapping is covered by real egui input in the GPU regression; the native adapter does not set frame-level modifier state through pointer-move events, so the focused main-app follow-up uses the light setting API for its post-boundary visible-change check.
- Targeted portable rustfmt `--check` passes for both changed files after the formatting-only adjustment.
