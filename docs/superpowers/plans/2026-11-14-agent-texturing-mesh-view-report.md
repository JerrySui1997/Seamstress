# Shared asset mesh viewport handoff — 2026-11-14

Implemented in `src/asset/render.rs`, `render.wgsl`, `composite.wgsl`, `src/app/asset_view.rs` and `tests/asset_render.rs`. Small module declarations connect them. Existing `MaterialRenderer::MipGenerator` now has crate visibility and an additional RGBA16Float linear pipeline; its two existing pipelines retain their formats and behavior.

## Public integration contract

- `Camera` fields and `ViewSettings` fields match the task brief; both derive Clone, Debug, PartialEq, Serialize, Deserialize. `Camera::framed(mesh)` uses Y-up bounds. `validate()` rejects invalid/clipping/degenerate bases; camera near is at least 1e-6, far at most 1e12, ratio at most 1e7.
- `Camera::ray(pixel,size)` uses top-left pixel-edge coordinates; use `[x+0.5,y+0.5]` to match a raster pixel center. Non-square aspect is shared with rendering.
- Modes serialize as `{"type":"lit"}`, `{"type":"unlit"}`, `{"type":"part_id"}`, `{"type":"normal"}`, `{"type":"depth"}`, `{"type":"uv"}`, or `{"type":"channel","channel":"roughness"}`. Channel names retain the existing snake_case Channel serialization.
- `MeshRenderer::new(gpu, target_format)`, `set_scene(Arc<AssetProject>,Arc<MaterialMaps>)`, and `capture(size,&settings)` return Result. Target formats are RGBA8/BGRA8, either linear or sRGB. Invalid replacement leaves the old immutable scene retained but blocks drawing/capture as current until a valid scene is installed.
- `app::asset_view::canvas(ui,rect,Arc<Mutex<MeshRenderer>>,ViewSettings)` adds the native callback and returns validation/stored-render errors. The renderer exposes `last_error`. Callback preparation renders a private color/depth target; callback paint composites into egui's pass without requiring an egui depth attachment.
- `MeshRenderer::prepare_native(size,&settings,encoder)` and `draw_native(pass)` expose the same native flow. Capture and native preparation call the same scene draw encoder.
- `MeshRenderer::pick(pixel,size,&settings)` delegates to public `pick_surface(&AssetProject,&MaterialMaps,pixel,size,&ViewSettings)`. Picking clips near/far, accepts front/back faces and skips opacity <=1/255. It uses full-resolution bilinear opacity, while raster views use mip filtering; minified coverage edges may differ.

## Rendering and observation encoding

Maps upload as linear RGBA16Float after decoding base color/emission from their sRGB storage. All mipmaps are GPU-generated in linear light; data and normal channels remain linear. Imported tangent handedness and canonical +Y normal maps determine the world shading normal. Height is already incorporated into evaluated normals and is not applied again.

Lit uses GGX-style metallic/roughness direct shading, neutral ambient, AO, emission, exposure and Reinhard mapping. Unlit shows authored base color. The scene target is always sRGB, ensuring linear-light transparent blending. Native compositing performs the proper final display transfer; capture returns straight-alpha top-left RGBA display bytes.

Continuous opacity uses an opaque depth-writing pass followed by transparent triangles sorted back-to-front by camera-space centroid, with depth testing and no transparent depth writes. The sort/index buffer is cached by camera. Intersecting transparent triangles can exhibit the usual centroid-sorting errors; this is not refraction, physically traced glass or order-independent transparency. Inspection modes resolve the foremost surface whose filtered opacity exceeds 1/255, independent of the visible mix behind glass.

`inspection_encoding()` exposes metadata:

- Part ID: little-endian 24-bit RGB of zero-based part index +1; zero means background.
- UV: R=u, G=v, B=0, with canonical lower-left UV.
- Normal: world shading normal *0.5+0.5, flipped on back faces. Channel(normal) instead shows tangent-space encoded normal.
- Depth: linear camera-forward `(distance-near)/(far-near)` grayscale, clamped, quantized to eight bits.
- Scalar channels: direct grayscale; signed height maps -1..1 to 0..1. Base color/emission channels show their display transfer.
- Background: RGBA zero. Inspection RGB is direct display data without lighting or tone mapping.

## Bounds and recovery

Captures/viewports are 1–4096 per axis, <=16 million pixels. Expanded geometry and two sort-index buffers are capped at256 MiB. Scene replacement estimates current+candidate storage <=320 MiB, reserving192 MiB for the maximum viewport and readback. These are conservative allocation estimates, not measured peak VRAM. Geometry, dimensions, map layout, finite values, basis validity and material bindings are validated before scene replacement. Texture uploads and viewport allocations have validation/OOM error scopes. Readback waits are bounded to30 seconds plus a1-second callback deadline. Authored documents are never edited.

## Verification and evidence

Using the task's `tools/validate.ps1` toolchain wrapper:

- Final `test --offline --test asset_render`: **8 passed**, with `ASSET_RENDER_FIXTURE=outputs/laundromat-20261114-01/washer.obj` and `ASSET_RENDER_EVIDENCE=outputs/asset-mesh-render-20261114-02`. This includes the real reference-mesh capture; it does not skip the optional fixture path.
- Earlier `test --offline --test asset_render --test mips --test asset_evaluation`:5 renderer +2 mip +12 evaluation tests passed before the additional native/picking/fixture tests were added.
- `test --offline --lib material_view`:3 existing material GPU/native tests passed after shared mip changes.
- Targeted rustfmt and rustfmt --check run on all new owned Rust files.

Focused checks cover known-answer base colors/material assignments, transfer parity between RGBA linear and BGRA sRGB constructors, non-square captures, canonical UV orientation, linear-light checker mips (~sRGB188), normal handedness/back faces, camera rays and near/far picking, part/UV/depth agreement, graded alpha0.25 blending (~RGB137,0,225), invalid scene suppression/recovery, actual native composite drawing in a depthless egui-compatible GPU pass and callback construction. Native composite pixels match offscreen capture within one byte for the opaque test.

Hardware in `outputs/asset-mesh-render-20261114-02/adapter.txt`: NVIDIA GeForce RTX5080, discrete GPU, DX12, driver32.0.16.1742. Captures are640×640: `washer-lit.png`, `washer-unlit.png`, `washer-ids.png`, `washer-uv.png`, `washer-depth.png`. Lit and UV captures were visually inspected: cabinet perspective, panel controls, rim, door and drum remain spatially aligned; continuous transparent hardware permits interior visibility. The fixture uses two constant material sets (neutral painted metal and dark partially transparent hardware), not final authored washer textures or artist-approved appearance. There is no claim of shadow, refraction or environment-light fidelity.

The first original-source capture uncovered the OBJ importer's duplicate-mtllib material-binding failure. Parent corrected normalization and added its own failing-then-passing regression. The final reference run imports the untouched original OBJ directly. Earlier `outputs/asset-mesh-render-20261114-01/` retains a copied-input rendering experiment and two-panel fixture evidence; directory02 supersedes it for handoff.

Actual integrated main-app mouse/keyboard interaction, integrated painting, full-suite validation and artist acceptance remain parent-owned. Renderer/native-composite regression tests establish shared GPU path behavior, not main-app usability approval.
## Review fix1 — capture readback allocation and submission errors

Changed only the owned renderer implementation plus this report. Capture now begins validation/OOM scopes after preparation and before command-encoder/readback allocation, covers scene encoding, copy and queue submission, and drains both scopes before mapping or any fallible wait. Missing-target validation occurs before scopes are opened. GPU failures return the contextual `Mesh capture allocation/encoding/submission` error without replacing scene bindings.

Added a private allocation seam and an in-module focused regression. The injected buffer size is four bytes above the device limit, so validation rejects it before allocating; the test does not deliberately exhaust VRAM. Before adding the scopes, that regression reproduced the default uncaptured wgpu panic in `Device::create_buffer`. After the fix, it returns the contextual error, preserves project/map Arc identities, and the next valid capture matches its pre-failure bytes. A final controlled uncaptured-error-handler probe confirms that the failed capture did not leave a validation scope open. Actual hardware OOM was not forced; OOM and validation scopes cover the same allocation/submission region.

Commands run with the task's toolchain wrapper:

- `test --offline --lib capture_allocation_failure_returns_error_and_preserves_scene`: observed the original wgpu panic before the scope fix; passed after the fix.
- `test --offline --lib asset::render::capture_allocation_tests`:1 passed, including the scope-drainage probe.
- `test --offline --test asset_render`:8 passed, with original washer OBJ evidence enabled and a fresh `outputs/asset-mesh-render-fix1-20261114-01/` directory.
- Targeted `rustfmt --edition 2024` and `rustfmt --edition 2024 --check src/asset/render.rs`.

The existing renderer serialization, appearance, picking and capture bounds are unchanged. Full integrated main-app acceptance remains parent-owned; this fix addresses error propagation and scene recovery.
