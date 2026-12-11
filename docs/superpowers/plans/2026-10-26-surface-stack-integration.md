# Representative surfaces in the main stack

User instruction: integrate the reviewed automatic-guess plus representative-piece editor into the main app as a stack effect. Earlier choice: independent Reconstruction layers. This is explicit authorization to implement the integration; no further prototype/design approval gate is required.

## Design and approach

Extend the existing Reconstruction operation with an optional representative-surface mode. The main Add Effect flow exposes **Surface reconstruction**, which creates an independent Reconstruction node in that mode. A legacy Reconstruction layer can opt into it in the inspector. Existing operations, IDs, jobs, history, companion maps, exports and portable projects remain the shared infrastructure. A second operation schema would duplicate that infrastructure; replacing the default legacy mode would alter older projects. Optional settings preserve compatibility and saved settings hashes.

Each layer owns `ReconstructionSettings.surface: Option<surface::SurfaceSettings>`. None means existing relief. Surface settings store a representative ID and optional artist patch; no patch means automatic proposal. Native generation proposes charts from the repaired graph every time, uses the override patch when present and carries an automatic summary in material metrics for the native UI. No expensive proposal runs on the UI thread. The inspector exposes mode selection, representative selection, automatic/reset, draggable profile, 4×4 patch, depth gain, edge width, thickness and front rise. Explicit Apply generates through existing undo/revision/cancellation jobs; unsaved drafts remain separate from accepted maps.

Canonical prototype heights are source texels. Convert to the production common height unit by dividing by `width * relief_scale` before a global affine PNG encoding. Existing encoding metadata, normal generation, export/reload and preview scaling must therefore retain correct physical slope. Surface gain is the artist scale; production relief_scale encodes physical units and must not apply the surface a second time. Imported geometry and representative mode are mutually exclusive. Legacy profile controls are labelled/disabled in representative mode; per-ID/group line weights remain available. Existing profile relief is not silently mixed into the representative surface.

## Global constraints

- Native Rust CPU; no models, network/model downloads, CUDA or Python processing dependency.
- Independent Reconstruction nodes; immutable original artwork and ID stability across patch edits.
- Old JSON lacking surface settings and metrics remains valid; absent option fields are omitted on serialization to preserve hashes.
- Use existing revision-guarded SDK/MCP settings calls; no separate effect runtime.
- Preserve physical height/normal agreement across non-square inputs, persistence and downstream transforms.
- Keep bounded/coalescing previews and explicit confidence/shape assumptions. Integration does not establish improved artistic quality, 8 GB hardware compatibility or a measured 4K budget.
- No Git metadata in this checkout: in-place work, snapshot touched baseline files for review. Do not change unrelated settings code.

## Frozen interfaces

In `reconstruction::surface`:

```rust
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SurfaceSettings {
    pub representative_id: Option<u32>,
    pub prototype: Option<SurfacePrototype>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceSummary {
    pub representative_id: u32,
    pub confidence: f32,
    pub automatic: SurfacePrototype,
    pub evidence: Vec<String>,
}
```

Add PartialEq to SurfacePrototype. Add serde-default/skip-none `surface: Option<SurfaceSettings>` to ReconstructionSettings and `surface: Option<SurfaceSummary>` to BundleMetrics. Automatic summary always describes the automatic patch even when a manual override generates the maps. Metadata is small; charts are refitted on the CPU worker and not persisted in settings.

## Task 1 — native generation and persistence

Owner files: `src/reconstruction/{mod,surface,relief,runtime,stack,export}.rs`; new `tests/surface_stack.rs`. Prefer no changes in document/engine because optional settings already travel through their contracts.

- [x] Observe failing integration tests for surface mode producing curved interior normals, shared edits, invalid settings and old-settings omission/hash compatibility.
- [x] Add frozen settings/summary types and validated bounded controls. Reject imported_geometry + surface.
- [x] Generate from repaired graph with auto/override, canonical texel conversion, existing affine encoding, metadata and accurate normals/geometry lines. Handle draft rescaling without invalid representative IDs or physical-unit changes.
- [x] Test portable store/load and export metadata, independent settings, stale graph IDs, cancellation and non-square normals. Verify CPU output agrees with the standalone core in physical units.
- [x] Preserve old relief tests and format only owned files. Report changes/commands in task-1-report.md.

## Task 2 — main app effect and native editor

Owner files: `src/app/{workspace,reconstruction_ui}.rs`, new `src/app/surface_ui.rs`, declaration in `src/app.rs` only, new `tests/surface_stack_ui.rs`. Coordinate narrow edits if settings work resumes in these files.

- [x] Add Surface reconstruction to Add Effect flow and an opt-in mode selector on an existing Reconstruction layer, preserving independent per-layer drafts.
- [x] Build representative/automatic/reset, draggable profile and 4×4 controls plus gain/edge/thickness/front controls using the frozen settings and metrics summary. No analysis/proposal on the UI thread.
- [x] Apply through `update_reconstruction_settings`, existing history and worker generation. Keep automatic versus manual state honest, no stale summary/edit applied to another layer. Existing clay/movable-light preview uses correctly encoded physical material maps.
- [x] Mark legacy profile controls as legacy-only in surface mode; prevent imported geometry conflicts. Add UI region IDs and observable view-state fields for native acceptance.
- [x] Meaningful tests for add effect, patch edits, apply/reset, layer isolation and undo. Format only owned files. Report in task-2-report.md.

## Task 3 — SDK/MCP and real native acceptance

Root owner: `python/texture_workshop/client.py`, `src/mcp.rs` descriptions only, API.md/docs, new `tests/surface_stack_sdk.py`, `tests/surface_stack_live.py`.

- [x] Add SDK convenience `add_surface_reconstruction(settings=None, name="Surface reconstruction")` delegating to the existing operation with surface mode; settings stay ordinary revision-guarded JSON.
- [x] Check SDK request semantics; document automatic/override/reset JSON and native workflow.
- [x] Build optimized main app in isolated target directory; exercise actual native UI controls and SDK/MCP, two independent nodes, undo, source staleness, project reload and export. Inspect captured Roof geometry under neutral lighting. Preserve honest known quality limits.

## Task 4 — review and final checks

- [x] Independent spec/quality review of core and UI integration; resolve important findings.
- [x] Full offline Rust suite, relevant Python/SDK/native regression, owned formatting, optimized main-app build.
- [x] Deliver the main app executable, workflow instructions and verified captures/record. Clearly record any remaining failures or hardware/artistic limitations.

## Review focus

Hash compatibility with missing fields; no double height scale; normalized height versus physical normals through export/reload; repaired/changed graphs refit charts without replacing IDs; automatic summaries and per-layer drafts never cross layers; stale/cancelled results cannot overwrite newer edits.
