# Reconstruction UX: one effect, clear feedback, progressive controls

The user requests: remove the old reconstruction option; simplify the new reconstruction for regular users; show the effect of parameter changes; expose detailed configuration only on demand; place reconstruction parameters in **Layer properties**, consistent with other effects. This explicitly authorizes implementation and supersedes the prior separate-tab/legacy-choice design.

## Design

Expose one **Reconstruction** effect using representative surfaces. The old method is not a UI choice or an exposed creation workflow. Retain legacy project deserialization/accepted-map restoration to avoid damaging saved work; editing or creating through current app/SDK paths uses the new method. Do not delete old project data or change original artwork. Existing numeric effect index 9 and inspector index 3 may remain invisible compatibility aliases to the single new effect / Layer properties, but no duplicate browser entry or tab.

Aligned imported geometry remains an external-map compatibility path, separate from a choice of procedural reconstruction engine. Normalization applies when `imported_geometry` is false; this does not invalidate existing imported-map projects. No ordinary user method selector is added for that exception.

All authoring lives in Layer properties when a Reconstruction layer is selected. Ordinary controls: material family/preset with explicit Find pieces (reanalysis), **Relief amount**, **Roundness**, **Edge softness**, **Reset shape**, **Apply changes**, **Revert**, neutral clay/material view and saved-versus-preview comparison. Brief help describes what each control changes. Show clear Finding pieces / Updating preview / Preview of unapplied changes / Saved result / Input changed / Error status. An independently computed, bounded CPU material preview lets users see draft parameter changes without committing them. Apply commits one undoable transaction and full-resolution generation; Revert restores the accepted draft and view. Export/save remains based on accepted document data.

**Advanced**, closed initially, contains representative selection, profile/4×4 editing, thickness, front rise, evidence, analysis tuning, piece/group tools, imported geometry, line settings, overlaps/repairs and export details. No old-method selector. Basic controls manipulate the same persisted SurfacePrototype, not a second set of hidden shape settings. Roundness adjusts the transverse inner-control crown relative to the edges using a shared feasible delta within existing schema bounds; do not truncate unrelated SDK-authored values. Preserve the prior clamp-on-interaction fixes.

The default inspection of a newly created Reconstruction layer should make shape visible using neutral clay / relief plane. Keep an obvious material view and comparison with the saved result. No technical implementation log or full evidence paragraphs in the ordinary form. Advanced may display them. Existing source/ID corrections and accepted map semantics remain.

## Live preview contract

Use a separate coalescing CPU preview worker so drag previews cannot cancel an accepted generation job. No proposals, reconstruction, PNG persistence or native-size copies on the UI thread. Bound preview generation to longest side <=1024, debounce/throttle (about 150–250 ms), cancel superseded work and request repaint while pending. Reuse native draft downsampling/generation. Preview output never enters Document/history/export; no new serialized project fields.

Preview identity includes selected layer, document revision, accepted graph/branch identity, input binding and exact draft settings. Ignore stale results. Clear/hide preview after Apply/Revert, layer switch, upstream mutation, invalid analysis changes or full generation. Never leak one layer's preview into another. Support saving/comparing accepted maps while draft previews are visible.

Frozen cross-task API (owned by preview task):

```rust
// in src/app/surface_preview.rs; module/Workbench field owned by preview task
pub(super) struct SurfacePreviewState { /* worker and state */ }
// Default, no new project serialization
pub(super) struct SurfaceLivePreview {
    pub branch: Arc<ReconstructionBranch>,
    pub bundle: Arc<MaterialBundle>,
}
impl Workbench {
    pub(super) fn poll_surface_preview(&mut self, ctx: &egui::Context);
    pub(super) fn surface_live_preview(&self) -> Option<SurfaceLivePreview>;
    pub(super) fn surface_preview_state(&self) -> serde_json::Value;
    pub(super) fn set_surface_compare_saved(&mut self, saved: bool);
    pub(super) fn clear_surface_preview(&mut self);
}
```

`surface_preview_state` at least returns state (`idle`, `pending`, `ready`, `error`), compare_saved, size, and optional error. `surface_live_preview` is Clone data (Arc only), returns None when saved comparison is selected or identity invalid. Preview owner adds Workbench `surface_preview: surface_preview::SurfacePreviewState`, initializes it and polls before display preparation each frame. UI owner uses that API in reconstruction display/canvas: prefer a valid live bundle in authoring view, mark it preview, disable ID painting on its bounded frame. UI owner does not edit app.rs/jobs/runtime.

## Global constraints

- Native Rust CPU; no AI, CUDA, models, Python processing runtime or new dependencies.
- One effect and Layer properties; no visible legacy choice or separate Reconstruction tab.
- Independent per-layer IDs/settings/drafts; saved project compatibility and source integrity.
- Physical height/normal/affine encoding unchanged; preview is bounded and never exportable as accepted output.
- User authorization permits this reversible refinement. No redundant approval gate. No Git metadata: in-place edits with review snapshots.

## Task 1 — live preview and app job lifecycle

Owner: new `src/app/surface_preview.rs`, `src/app.rs`, `src/app/reconstruction_jobs.rs`, `src/reconstruction/runtime.rs`, new `tests/reconstruction_preview.rs`.

- [x] Implement frozen preview API with meaningful failed-first tests for visible changed draft maps, no Document/revision/history mutation, cancellation/stale/layer isolation, bounds and revert/apply safety.
- [x] Reuse bounded native draft pipeline; retain physical units and confidence. Preview does not block/cancel full material jobs or serialize PNGs.
- [x] Current high-level app creation/analysis/settings calls normalize omitted/null surface to representative settings; legacy saved maps can restore but new authoring cannot select/generate old relief. Selected reconstruction authoring inspector becomes 0 (Layer properties).
- [x] Coordinate UI helper availability, format only owned files, report outputs/reconstruction-ux-2026-10-26/task-1-report.md.

## Task 2 — single effect and simple/advanced Layer properties

Owner: `src/app/{workspace,reconstruction_ui,surface_ui}.rs`, `tests/surface_stack_ui.rs`, new `tests/reconstruction_ux.rs`; existing relevant UI tests may be narrowly updated for the intended routing change.

- [x] Observe failing tests for one entry, Layer properties routing, no legacy selectors/tab, basic controls visible and advanced controls absent until opened.
- [x] Route selected Reconstruction through Layer properties with the usual name/enabled header. Remove fourth tab/duplicate effect; index9 may alias8 internally. Update authoring display/canvas checks to Layer properties while preserving material preview/other-effect behavior.
- [x] Default basic shape controls, explanatory help, clear draft/saved/live state, Apply/Revert/Reset and preview comparison. Advanced closed initially contains detailed controls and tools. Preserve existing stable advanced control IDs where possible.
- [x] Use frozen live-preview API; expose its state in view.get.reconstruction. Preview in main material/texture display, never accepted data. No UI-thread generation.
- [x] Existing legacy layers have no legacy selector; show saved outputs and an upgrade-to-edit draft/action without destroying IDs/maps. Basic edits use representative data.
- [x] Add actual pointer tests for basic controls, compare/revert/apply/undo, advanced disclosure, broad SDK values and layer isolation. Update obsolete opt-in tests to the requested single method. Report task-2-report.md.

## Task 3 — native acceptance

Owner: new `tests/reconstruction_ux_live.py`, narrow adaptation of `tests/surface_stack_live.py` for renamed effect/advanced disclosure; report task-3-report.md.

- [x] Verify real native effect creation under Layer properties, no old option, basic controls, advanced disclosure, live draft maps and saved comparison, Apply/Revert/Reset/undo, source-stale and layer isolation.
- [x] Verify draft preview leaves exported/saved accepted outputs unchanged, bounded preview and portable apply/reload physical maps. Capture and inspect default/advanced/tweaked clay UI on real Roof and non-square fixture.
- [x] Wait for root optimized main executable before launching. Scoped child APPDATA/LOCALAPPDATA in evidence directory. No user app/process/config changes.

## Task 4 — root integration, review and delivery

Owner: `src/app/agent.rs` alias/creation normalization only; Python Client defaults; MCP/API/docs, targeted SDK expectations.

- [x] New SDK add_reconstruction enables representative mode; add_surface_reconstruction remains an alias. Remove documented option to return to old method. Raw layer creation normalizes missing/null surface without changing saved-project parsing. inspector3 accepted as compatibility alias0 only.
- [x] Independent review and resolve important findings. Full offline Rust/SDK tests, bounded native acceptance, optimized build and scoped formatting.
- [x] Deliver main app plus concise guide/captures and actual limitations. Shape quality and 8 GB/4K targets are not established by UX changes.

## Review focus

Preview lifecycle and export/history isolation; no UI-thread generation; no passive patch clamping; Roundness preserves custom baselines/other controls; parameter drafts survive layer changes; old projects restore safely while new creation/editing exposes only the representative method; Layer properties routing preserves other tools.
