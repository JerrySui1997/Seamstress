# Representative surfaces in the main app

This record describes the initial integration. The [current simplified UX](ReconstructionUX.md) consolidates it into one Reconstruction effect in Layer properties; the legacy choice and separate Reconstruction tab described below have since been removed.

This integration carries the native representative surface prototype into independent Reconstruction stack layers. It adds an automatic surface proposal and shared editable shape controls, with existing piece IDs, geometry-aware ink, accepted maps, undo, cancellation and portable projects.

Run the [optimized main app](../target/surface-stack/release/texture-workshop.exe) from the repository root. [Screenshots and verification](../outputs/surface-stack-2026-10-26/index.html) show the integrated main application.

## Native workflow

1. Import a texture and add **Surface reconstruction** from the effect browser. Place it after the colour operations whose output should be analyzed. Each instance is independent.
2. For roof tiles, select the Roof analysis family when the automatic layout is unsuitable, then **Analyse pieces**. Existing analyzed IDs can be corrected with the established piece tools.
3. In the representative surface controls, choose a structural piece. Use its automatic guess or reshape the profile and 4×4 controls. Rows run along a piece and columns across it; changes fit the same patch to all structural pieces in this layer.
4. Adjust depth gain, edge width, thickness and front rise. Apply the surface settings, then inspect height, +Y normals, geometry lines and the clay/relief material preview under different camera/light angles.
5. Reset the surface to automatic when needed. Save the project to preserve independent IDs, settings, patches, repairs and accepted outputs; export the final material bundle for aligned downstream maps.

Existing Reconstruction layers can select representative surface mode. Older projects retain their existing relief mode unless changed explicitly. Upstream input changes mark authored results stale; reanalysis remains an explicit action and does not silently overwrite corrected IDs. A shared patch controls only the current layer.

## Shape interpretation and units

The automatic proposal uses piece contours and repeated rim evidence. It does not convert painted brightness directly into elevation. Absolute depth, convexity, front direction and hidden overlap can remain ambiguous. The evidence display names these assumptions, and confidence is heuristic rather than a calibrated probability. Compact closed shapes can use a low-confidence inflation prior.

Manual controls override the automatic patch. Reset removes that override. Legacy named profiles and their geometry modifiers are separate from this mode; per-piece/group line weights continue to control ink. Imported geometry is a separate mode and cannot simultaneously drive representative surfaces.

Prototype heights are physical source texels. The material pipeline converts them to its common height units and stores a global affine encoding when needed. Height16, canonical normals, project restoration and preview scaling must retain that relationship. The patch's depth gain is the artist relief control. Applying an additional height scale to both a displaced surface and its derived normals would double the geometry response.

Roof waviness and rough rims observed in the prototype remain known quality limitations. Integration does not itself validate automatic semantic segmentation, all eleven materials, 4K working-memory targets or actual 8 GB hardware.

## CLI and SDK

Use `Client.add_surface_reconstruction(...)` or an existing `reconstruction` operation with `settings.surface={}`. Read the automatic patch from `reconstruction.get` under `metrics.surface`. To inspect the manual patch fields, run `agent explain reconstruction.settings --field settings.surface.prototype`. Submit `reconstruction.settings` with the observed revision. See [API examples](../API.md#representative-surface-effect).

## Verification record

Final optimized build: `target/surface-stack/release/texture-workshop.exe`, SHA-256 `1d2124c759c3b2dd3dd44c3e556b085c42bcfbffa6b47a69a3d50ccbbc08a675`. Build log: [build-final.log](../outputs/surface-stack-2026-10-26/build-final.log). No new processing dependencies were introduced.

- **282 Rust tests passed, zero failed**, across 44 reported test targets/doc-test groups, using `cargo test --offline` through the existing toolchain wrapper. [Summary](../outputs/surface-stack-2026-10-26/rust-tests-final.json) and [full output](../outputs/surface-stack-2026-10-26/rust-tests-final.log). This includes existing project/stack/settings regressions and the new physical-unit, persistence, repaired-graph, extreme-control, draft and native pointer tests.
- **Eight SDK transport tests passed**: two new surface tests plus six existing independent-stack tests. They verify the existing revision-guarded operation, independent surface settings and caller-data preservation.
- **Final native desktop acceptance passed all ten groups**: actual Add Effect creation; representative/profile/grid/scalar editing; unapplied draft isolation; Apply, undo/redo and automatic reset; two independent layers/IDs; separate SDK and stdio MCP revision rejection; broad valid patch preservation on no-input inspector frames; stale-source preservation; downstream crop and offline project reload/export. [Native verification](../outputs/surface-stack-2026-10-26/live-main-final/verification.json), [harness](../tests/surface_stack_live.py), [execution report](../outputs/surface-stack-2026-10-26/task-3-live-report.md).
- Independently decoded height16 and RGB8 normals agree within quantization tolerance on a non-square 112×78 cropped output and the real 619×619 Roof. Maximum encoded normal-channel errors were approximately 0.001961; respective bounds were 0.004077 and 0.004677. Reloaded normal PNGs had zero RGB8-code difference in this run. Originals retain their hashes.
- Scoped formatting passed for the ten owned Rust files checked. Narrow module/name edits preserve the surrounding existing formatting; unrelated settings files were not reformatted.
- Independent review identified passive widget clamping, then a derived front-rise operation that destroyed valid higher baselines. Failed-first native pointer/no-input regressions cover both. Shared feasible tilt now preserves the base patch within the complete schema bounds. The reviewer closed the finding with no remaining important defect in scope. [Review record](../outputs/surface-stack-2026-10-26/review.md).

The test process and its child apps used fresh APPDATA/LOCALAPPDATA folders under the evidence directory, avoiding writes to the user's real preferences/cache. These environment values were scoped to the test processes; no global configuration was changed. Early compilation failures in concurrently changing preferences tests resolved before the successful final full suite. Intermediate native runs and their failed assertions are preserved; the final evidence directory above is the acceptance run.

Five final main-app captures were inspected. Roof capture 03 shows actual neutral clay; captures 04/05 show IDs and normals. Capture 02 documents the two independent layers with colour shading and is not neutral-clay evidence. The technical HTML page's asset links are checked; native screenshots, rather than a browser rendering, establish the app's visual state.

Real Roof analysis produced 75 proposed IDs and automatic representative #21. Broad curved bodies are visible; sharp, locally jagged/rippled joints remain. Those observations establish the integration and available controls, not a new artistic-quality approval. Actual 8 GB hardware and 4K peak-memory acceptance remain untested. The earlier separate lab remains in [the prototype study](RepresentativeSurface-acceptance.md).
