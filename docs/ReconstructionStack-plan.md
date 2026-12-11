# Independent Reconstruction stack layers

The user requests reconstruction on the normal effect stack and explicitly chose independent layers. Each layer owns settings, ID graph, repairs, imported geometry and accepted results. It reads the preceding colour stage, emits repaired colour and material channels, can be added/reordered/duplicated/bypassed/removed/undone, and saves in projects/workflows.

## Implementation contracts

- `Operation::Reconstruction { settings: ReconstructionSettings, state: Option<Arc<ReconstructionBranch>>, sources: preview::Material }`, with defaults for all fields. JSON tag `reconstruction`.
- Document version 3; read v1/v2. Migrate a legacy document-level reconstruction to a topmost layer. Retain the old public `Document.reconstruction` only as a non-authoritative active-layer compatibility mirror. New project serialization stores each state once inside its layer; equality ignores this mirror when layer state exists.
- Document helpers: `reconstruction_ids()`, `reconstruction_state(id)`, `reconstruction_settings(id)`, `reconstruction_sources(id)`, `set_reconstruction_state(id, Option<Arc<Branch>>)`, `set_reconstruction_settings(id, Settings)`, `set_reconstruction_sources(id, Material)`, `sync_reconstruction_alias(Option<id>)`. Duplicate copies settings/sources but clears source-bound analysis; workflows do likewise. Reordering retains authored state and reports input staleness.
- `engine::reconstruction_binding(document, layer_id, settings) -> Result<String,String>` fingerprints only the prefix before that layer and its own imported source maps. Legacy migration preserves the old topmost input binding where possible.
- Evaluation adds `material: Option<Arc<MaterialBundle>>`, `material_layer: Option<u64>`, and `reconstruction_issues: Vec<(u64,String)>`. Restore valid stored material at its layer; unapplied or stale states remain explicit and cannot export a supposedly complete bundle. Expose no pixel arrays in API inspection.
- Downstream colour-only operations preserve aligned geometry/IDs. Crop, warp, cut and variation apply corresponding coordinate changes to material channels and nearest categorical IDs. Final normals derive from transformed height with the originating relief scale. A later enabled Reconstruction replaces generated channels with its own. Disabled layers pass through.
- GUI authoring uses selected Reconstruction layer and its input/output coordinate frame. Final view/export use final evaluated colour/material. Asynchronous requests are associated with their originating layer; changing selection does not move a result to another layer. Analysis input changes preserve edited graphs as stale; edits above a layer do not invalidate it.
- Existing SDK/MCP reconstruction methods default to selected/active layer; add optional `layer_id` and `Client.add_reconstruction`. Add layer-native geometry import. Ordinary stack APIs work with reconstruction. Shared source-companion recipes reject material operations explicitly; material export is the aligned output path.

## Verification

TDD: independent two-node settings/IDs, actual stage input and ordering, bypass/remove/duplicate/undo, per-layer stale prefix, downstream crop/warp/cut/variation alignment, categorical labels, normal consistency, old-project migration, source-independent workflow and portable save/load, selected-layer native controls, SDK/MCP roundtrip, cancellation ownership. Run existing suite and native release checks. No AI dependencies or GPU compute are added.
