# Shared asset mesh viewport

Implement mesh rendering and offscreen inspection on the shared wgpu backend.
Read `AGENTS.md`, current architecture/coding guidance, `src/gpu.rs`, asset model,
mesh, evaluator and runtime types. Parent owns session, commands, native layout,
painting gestures, archives and exports. This task owns the rendering engine and
native callback adapter. Do not spawn agents.

## Files and interface

Own `src/asset/render.rs`, its WGSL shader, `src/app/asset_view.rs`, and
`tests/asset_render.rs`. Add module declarations with small patches. Parent will
integrate these into `asset_ui.rs` and the command dispatcher. Report to
`docs/superpowers/plans/2026-11-14-agent-texturing-mesh-view-report.md`.

- `Camera` is public, Clone, Debug, PartialEq, Serialize/Deserialize with fields
  `eye`, `target`, `up` as `[f32;3]`, `vertical_fov_degrees`, `near`, `far` as f32.
  `Camera::framed(&MeshAsset) -> Camera` frames bounds in a Y-up convention.
  `validate()` and `ray(pixel:[f32;2],size:[u32;2])` return validated results.
  Pixel coordinates use the top-left image origin. Ray returns origin/direction.
- `ViewSettings` is public, Clone, Debug, PartialEq, Serialize/Deserialize, with
  `camera: Camera`, `mode: ViewMode`, `light_direction:[f32;3]`,
  `light_color:[f32;3]`, `light_intensity:f32`, `ambient:f32`, `exposure:f32`.
  `ViewMode` includes Lit, Unlit, Channel(Channel), PartId, Normal, Depth, Uv.
  Use standard serde tagged/renamed forms and document their exact serialization.
  `ViewSettings::framed(mesh)` and `validate()`.
- `MeshRenderer::new(GpuContext,target_format:wgpu::TextureFormat)` returns Result.
  `set_scene(&mut self, project:Arc<AssetProject>, maps:Arc<MaterialMaps>)` returns
  Result. Keep GPU resources reusable until scene changes.
  `capture(&mut self,size:[u32;2],settings:&ViewSettings)` returns DisplayImage.
  Expose the needed native draw/preparation method for the callback adapter.
- The callback adapter in `app/asset_view.rs` can be modeled on material_view.rs.
  Let parent call a function that paints into an egui Rect using
  `Arc<Mutex<MeshRenderer>>` and a ViewSettings snapshot. Handle validation errors
  visibly through a stored renderer error or returned error. Avoid swallowing
  failures or rendering a stale scene as current.

## Rendering behavior

- Render arbitrary mesh geometry with correct part/material bindings and each
  texture set's GPU evaluated maps. Base color/emission are sRGB encoded Pixels,
  data channels linear, normal encoded canonical +Y, height already incorporated
  into final normals. UV origin lower-left. Final images top-left.
- Lit mode uses plausible metallic/roughness shading, directional light and
  neutral ambient. Apply tangent normal map using imported tangent handedness.
  Respect AO, opacity and emission. Unlit mode displays authored base color.
  Individual channels display their data with explicit visual encoding.
- Provide matching inspection views for deterministic part IDs, normals, depth
  and UV. Record encoding in a public helper or constants for parent metadata.
  Depth needs a documented camera near/far encoding. Picking uses same camera,
  geometry and viewport dimensions as captures. Handle front/back surfaces and
  non-square viewport aspect correctly.
- Shared shader/draw path for native and captures. Native output target format
  comes from eframe. Offscreen captures must have correct display transfer and
  no double gamma conversion. Use mipmaps with correct color/data filtering.
- Bound capture dimensions to 4096 and pixel count to 16 million. Bound geometry,
  texture uploads and total GPU storage. Reject invalid camera/resource settings
  before replacing current scene. No mesh/document edits, no image generation,
  no new processing engines outside Rust.
- GPU execution remains hardware-required. Preserve recoverable authored state
  on failures, use bounded waits/readback and clear diagnostics.

## Verification

Write focused regression tests first, then implement. Test camera ray agreement,
material assignments, canonical UV orientation, color transfer, normal basis,
matching part/UV/depth passes, invalid inputs and non-square captures. Compare
native callback construction/draw semantics with offscreen path. Capture and
visually inspect a multi-part material fixture in a fresh outputs directory.
Parent owns actual integrated native interaction and full-suite verification.

Toolchain uses `tools/validate.ps1 -ToolchainRoot
'C:/path/to/rust-toolchain'` with
CargoArguments. Existing direct wgpu is27.0.1, eframe0.33.3. No Git metadata.
