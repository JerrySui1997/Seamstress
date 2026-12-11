# Model-free material reconstruction

The native editor builds an editable 2.5D interpretation of a stylized texture. All processing is Rust on the CPU: no models, downloads, CUDA, or Python installation are required. The optional Python SDK automates the editor; it is not an image-processing dependency.

The current workflow is documented in [Reconstruction in Layer properties](ReconstructionUX.md). It has one reconstruction effect, three basic shape controls, transient draft previews and a closed Advanced section. The previous procedural method and separate Reconstruction tab are no longer offered.

Wood and Roof now propose IDs from persistent joint contours before generic colour segmentation. Grain, shadows and paint remain inside a physical piece where joint evidence supports it. Roof courses are traced independently per column, including supported partial columns at the image cut. Weak interpretations remain unresolved. See the [quality correction and before/after evidence](StructuralPatternIds-acceptance.md). Existing edited IDs remain unchanged until explicit **Find pieces**. The current detector targets near-axis patterns with modest curvature and narrow grooves; substantial rotation or ambiguous joints may need alignment or artist hints.

## Authoring

1. Select an insertion point and click **Reconstruct**, or add **Reconstruction** from the effects browser. Its controls open in **Layer properties**. Each layer owns independent IDs, constraints, repairs, surface settings and accepted maps. Reorder, duplicate, bypass, delete and undo it like other effects.
2. Start with Auto or choose Roof, Masonry, Weave, Wood or Continuous, then **Find pieces** when a new analysis is needed. IDs are proposals, not certified physical pieces. Reanalysis is explicit; shape editing preserves the existing IDs.
3. Adjust **Relief amount**, **Roundness** and **Edge softness**. Inspect neutral clay or textured material and compare **Draft preview** with **Saved result**. The CPU draft is bounded to 1024 pixels and does not change project data or exports.
4. **Apply changes** commits the settings and generates full-resolution maps; **Revert** restores saved settings; **Reset shape** returns to the automatic proposal. The shared representative patch determines surface shape rather than the previous named procedural profiles.
5. Open **Advanced** only when needed for representative/profile/4×4 editing, thickness, front rise, analysis guides, piece/group corrections, ink, overlaps and repairs. Inspect Piece IDs and Confidence; pick, paint, split, merge, name, group and lock regions. Strokes commit on release as one undo step. Structural IDs receive geometry; Appearance describes paint and Unknown remains unresolved. Apply or revert a bounded preview before painting full-resolution IDs.
6. Select a Reconstruction row to author its own output frame. **Final** shows later effects and disables piece painting. Inspect Height, Normal, Lines, Colour + ink, Repair mask or Clay under Advanced. The relief view intersects a bounded sampled heightfield; sphere/plane/cube remain available. Generated normals and their height are not added twice as bump. Preview is a judging tool, not proof of recovered physical truth.

Undo retains authoring constraints and shared graph planes, rather than every generated PNG. Reconstruction history is capped by retained plane memory as well as the existing entry limit; at least one undo remains available.

## Repairs and imported geometry

Repairs copy a donor patch by integer translation into a target rectangle, optionally restricted to a piece. Colour, labels, confidence, and imported geometry travel together. Locked targets are rejected and pixels outside the repair footprint stay exact. Original source files remain intact. Repair-aware brush processing rasterizes the displayed footprint before mapping source provenance, so a stroke crossing a repair edge does not become a long donor-space segment.

Existing imported-map projects remain supported through the advanced geometry-source compatibility path. H/N assets belong to their layer and must match its input dimensions. Imported height defines canonical relief and matching normals; an additional imported normal can drive lines independently. Basic surface shaping is unavailable while imported geometry is active. Replacing an imported input invalidates the bound result and needs explicit analysis. This is separate from choosing a procedural reconstruction method.

Structural Ink, Detailed Ink, and Soft Sketch are editable presets. Piece boundaries, height changes, angular normal changes, convex/concave curvature, and painted detail have independent weights. Extraction uses multiscale signals, connected-edge hysteresis, thinning, duplicate suppression, and local flow-guided DoG. It does not implement view-dependent apparent ridges or suggestive contours.

## Persistence and export

Independent layers use project version 3. Version 1/2 projects still load; an old document-level reconstruction migrates to a topmost stack layer. Projects embed each layer's graph, constraints, repairs, sources and accepted maps once. Reopening does not require original paths or external processors. Changes before a layer mark its IDs stale without replacing them; changes after it do not. Geometry/line edits in an earlier Reconstruction preserve downstream IDs when its colour is unchanged. Colour repairs invalidate downstream input. Duplicate and workflow insertion copy settings but start fresh source-bound analysis.

Export bundles to a **new directory**: colour, grayscale16 height, RGB8 normals, coverage, transparent ink, confidence/repair masks, separate line-family masks, ID preview, `labels.bin`, and `metadata.json`. Labels are little-endian uint32 in row-major order; metadata supplies dimensions/gutters. Sample them categorically, never as colour. Preview colours are not authoritative IDs. Normal +Y is default; -Y export changes only green. Height metadata supplies global affine encoding and physical relief scale. Data maps are linear.

Final-texture and material exports use the final evaluated pipeline, including later crops/warps. A later enabled Reconstruction supplies the material channels; bypassing it reveals the previous material. Scalar maps follow geometry, IDs use categorical sampling and normals derive from transformed canonical height. Stochastic blending chooses the strongest contributor for IDs; its approximate piece correspondence is recorded in metadata. Colour-only effects preserve geometry. Python effects must preserve dimensions while a material is active. Shared colour recipes/original-source companion replay explicitly reject enabled Reconstruction; export the aligned material instead. Stale, incomplete, and draft results cannot be exported as accepted bundles. Failures preserve existing output files.

## Automation

```python
from texture_workshop import Client
editor = Client(r"D:/materials/session.json")
layer = editor.add_reconstruction({"analysis": {"family": "roof"}})["selected_layer"]
material = editor.wait_for_material(layer_id=layer)
piece = material["regions"][0]["id"]
editor.edit_region({"type": "region", "id": piece, "name": "Front tile"}, layer_id=layer)
editor.wait_for_material()
editor.export_material("roof-material", gutter=4)
editor.save_project("roof-material.twproj.json")
```

Bridge methods: `reconstruction.get`, `.status`, `.regions`, `.select`, `.analyze`, `.generate`, `.cancel`, `.edit`, `.settings`, `.repair`, `.enable`, `.import`, `.remove_map`, `.export`. Reads/edits accept optional `layer_id`; omitted targets use the active layer. Export always produces the final pipeline. `status.stack_ready` includes current downstream material evaluation; `render.status.ready` alone can include explicit pending/stale Reconstruction issues. Mutations/exports require `expected_revision`. Region pages contain at most 256 entries; inspection omits pixel planes. A large edit can return `pending_job`; wait before submitting another edit. Run `texture-workshop agent --session FILE find reconstruction` for available native methods.

## Evidence and limits

See [research/method notes](MaterialReconstruction-research.md), [the material study](../outputs/material-reconstruction-2026-10-26/index.html), and the final acceptance record. Native examples have no ground-truth relief; synthetic fixtures do. Numeric correctness, segmentation hypotheses, correction effort, and artist acceptance remain separate.

Targets are 8 GB VRAM, six CPU cores, 16 GB system RAM, <=512 MiB additional default preview resources and <=2 GiB incremental 4K CPU memory. Measurements on the current host do not certify that target machine. Existing input limits remain (40 million pixels); 4K is the measured performance tier. Automatic results can oversegment paint and miss joins. Hidden undercuts, full repainting, and camera-dependent 3D outlines are outside version one.

The evaluator retains one decoded material cache to bound reconstruction working memory. Multiple accepted nodes retain their own portable state, and reevaluation can decode maps again. Multi-layer 4K latency/memory and actual 8 GB hardware compatibility have not been established by the stack integration tests. See [stack acceptance](ReconstructionStack-acceptance.md) for current verification.
