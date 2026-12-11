# Source-image tiles and reconstruction

To follow the evaluated image in Blender, select an image or Image Texture node and choose **Edit Image in Seamstress** in the Seamstress sidebar. To link an existing Seamstress document, click **Link to Blender** and pick the target in Blender. Check the refined image after geometry edits such as crop. See `docs/BlenderLiveLink.md`.

Repository sources: `docs/TextureWorkshop.md`, `docs/MaterialReconstruction.md`,
`docs/ReconstructionUX.md`, `API.md`, `src/presets.rs`. Some older guides cite
removed `cargo-local.ps1` commands or dated executables; use current
`docs/CodingGuidelines.md` for building/running instead.

## Make a seamless tile

Import PNG/JPEG/WebP/TIFF into the source-image workflow. Preserve an existing
project before replacing it. Select a workflow appropriate to the source:

| Workflow (SDK preset ID) | Use and inspection priority |
| --- | --- |
| Painted surface (`painted`) | Diagnosis and source-preserving periodic cuts; preserve broad colour masses. |
| Irregular surface (`organic`) | Cuts plus seeded stochastic variation for irregular paint/plaster; check duplicated motifs. |
| Directional grain (`grain`) | Preserve orientation and verify boundary continuity. |
| Structured roof preparation (`roof`) | Diagnosis with alignment initially bypassed; place verified correspondences before enabling it. |
| Diagnosis only (`diagnosis`) | Inspect the unchanged image. |

Applying a preset replaces the existing effect stack; do not apply it over edits
you intend to retain. Add/configure individual effects instead when continuing.
Use crop, four-corner perspective or guide-grid warp before cuts where needed.
Handles and numeric settings belong to the selected effect. Coordinates are that
layer's input pixels; reordering geometry changes later coordinate frames. Crop
`[left, top, right, bottom]` excludes right/bottom. Verify resulting dimensions.

Periodic cuts can search an overlap and shrink the output. A protection mask must
match that layer's input size; protected white pixels in overlap strips reject
the cut, while protected interiors survive that layer. Later layers can still
modify them. Periodic-smooth comparison globally changes colour. Stochastic
synthesis may duplicate joints or weave; use visual inspection at equal texel
density, including both repeat axes, rather than optimizing seam score alone.

Save the editable legacy tile project as JSON. Export the final PNG to a fresh
name; a resolved built-in recipe can replay exactly the same geometry on
original-size companion maps. Choose `Colour`, `Data` or `Normal` correctly.
`Normal` replay requires an RGB tangent-normal image, not an RGBA/packed map.
Enabled Reconstruction and Python effects cannot silently use this shared
companion-replay path. Export aligned material maps for Reconstruction instead.
Workflows retain pixel coordinates; verify them on a different source.

## Reconstruct relief, piece IDs and ink

Add **Reconstruction**, select its layer and stay in **Layer Properties**. Choose
Material family and **Find pieces** when analysis is needed. Automatic IDs are
proposals; painted details do not necessarily represent physical joints.

Start with **Relief amount**, **Roundness** and **Edge softness**. Inspect neutral
clay/material and compare **Draft preview / Saved result**. A bounded CPU draft
does not change saved/exported maps. **Apply changes** commits settings and
generates full-resolution results; **Revert** restores accepted settings;
**Reset shape** returns to the automatic proposal.

Use Advanced only for the task: **Shape a piece**, **Fix piece outlines**,
**Draw lines**, **Repair artwork** or **Export maps**. These remain inside that
layer's properties. Apply/revert an outstanding draft before editing accepted
piece data or repairs. Repairs copy colour, labels and geometry from a donor
patch; locked/invalid targets fail without editing. Reanalysis explicitly replaces
the proposed layout; shape adjustment preserves IDs. Selecting **Final** shows
downstream effects and disables per-piece painting.

Wait for accepted full-stack material readiness, then export a new material-bundle
directory, choosing +Y/-Y convention and padding as needed. Keep height scale
metadata and authoritative `labels.bin` IDs; preview colours are not IDs. Each
Reconstruction owns independent settings/IDs/maps. Changing upstream input can
stale them. Stale/incomplete/draft maps must not be delivered as accepted output.
No automatic physical-truth, roof-quality or hardware-performance guarantee is
implied by generated geometry.

## Inspect the tile preview

Use repeat, input/result comparison, grayscale, mips and 1:1 for seams/detail;
view settings do not change authored resolution. In the legacy tile material
preview, primary drag orbits, secondary drag pans, Shift-drag rotates light and
wheel zooms. Sphere/plane/cube use bump shading; Reconstruction's relief view is
a distinct sampled heightfield. Explicit preview maps must already align to the
final tile. Importing/removing a preview map is an authored undoable change,
unlike camera/light adjustments.
