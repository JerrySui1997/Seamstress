# Pentagonal carpet workflow review — 2026-11-14

The user's correction is authoritative: this benchmark is one pentagonal carpet.
The earlier two-surface, two-texture-set interpretation did not meet that requirement.

## Exact deliverable

- [Project used for export/render](../outputs/pentagon-carpet-20261114-01/pentagon-carpet.twproj).
- [Oblique render](../outputs/pentagon-carpet-render-20261114-01/carpet-oblique.png)
  and [top view](../outputs/pentagon-carpet-render-20261114-01/carpet-top.png).
- [Native editor showing the same project](../outputs/pentagon-carpet-native-20261114-01/native-uv-view.png).
- [Independent archive/geometry verification](../outputs/pentagon-carpet-20261114-01/independent-verification.json).
- [Native inspection evidence](../outputs/pentagon-carpet-native-20261114-01/evidence.json).
- [Authoring recipe](../examples/painterly_carpet/paint_pentagon_carpet.py).

The project contains one connected mesh part, one continuous UV island, one used
material and one texture set. Six vertices and five triangles form a surface
with five boundary edges. Every vertex is on the same plane. The gold region is
a pentagonal mask on a layer group; it has no separate mesh or raised surface.
The stack has 16 enabled layers and 71 native paint strokes, plus its group mask.
The nine exported maps are 2048 square.

Project SHA-256:
`b853336fde4d3bf206b711359bc758fa3bcf2685ddc2a0bfc79617b6804a2fed`.
The native inspection opened a byte-identical copy. Opacity editing, SDK undo,
save and reopen passed. The original project linked above was not overwritten
by that inspection.

The broad painted pigment fields are original generated image inputs embedded
in projection layers. The star, border, diamonds, masks, adjustments and glaze
remain separate authored data. Individual bristles within an imported bitmap
are raster pixels rather than native strokes. Their prompts/provenance remain
alongside the inputs in `examples/painterly_carpet/resources/`.

## Missing features and quality-of-life issues

These are findings from this workflow and current owning code, not completed
features or a claim that the application already matches a full painting suite.

| Priority | Current gap | Evidence and impact | Recommended addition |
| --- | --- | --- | --- |
| High | Direct editing of an existing polygon/path | Native properties provide polygon creation, Apply/Cancel and a stroke count. They do not expose selecting a saved polygon and moving its corners. Changing the gold outline currently requires API data replacement or repainting. | Select saved strokes, show vertex handles, move/rotate/scale a path, and commit one undoable edit. |
| High | Complete mask tools on Fill and Group layers | The mask target toggle exists for these layers, but the brush settings and polygon tool selector are inside the Paint-operation properties branch. The selected gold group screenshot exposes no equivalent tool controls. | Put mask brush, erase, polygon controls and isolated mask preview in the selected layer's Mask properties, regardless of layer operation. |
| Medium | Visible group hierarchy | The native layer list draws all layers in reverse array order without a collapsible tree. The gold group's children appear as a flat list, making it harder to audit this project. | Indented, collapsible groups; mask thumbnails; solo/isolate; clear parent-child selection. |
| Medium | Textured/soft filled-shape edges | Filled UV polygons use hard uniform coverage. Brush alpha is rejected and hardness does not feather their edges. Worn boundaries require extra masks and overpainting. | Feather distance, edge roughness/erosion and textured coverage that preserve the filled outline and deterministic replay. |
| Medium | Richer native painterly brushes | The current brush records one constant color per channel per stroke, with coverage alpha and dynamics. This delivery still imports its broad multicolored underpainting. | Multicolor bristle loading, controlled in-stroke color variation, and smudge/mixing tools, with reusable brush presets. |
| Medium | Clear asset-structure inspection | The UV screenshot shows unused atlas pixels at full strength, with the pentagonal mesh visible as faint wireframe lines. Mesh connectivity and boundary counts required separate inspection. | Dim unused UV space, highlight the actual boundary, and expose mesh-part, UV-island and texture-set counts in a compact native inspector. |

The relevant implementation is [native layer properties and canvas](../src/app/asset_ui.rs),
[brush/path data](../src/asset/model.rs), and the
[filled-polygon API contract](../API.md). The first three findings were also
checked against the actual native inspection screenshot. No runtime failure of
the available mask toggle is claimed; the missing part is its complete editing UI.

## Verification run for this correction

```powershell
python examples/painterly_carpet/paint_pentagon_carpet.py outputs/pentagon-carpet-20261114-01
blender --background --python-exit-code 1 --python examples/painterly_carpet/render_reference_rugs.py -- outputs/pentagon-carpet-20261114-01/carpet-export outputs/pentagon-carpet-render-20261114-01 --samples 64 --width 1600 --unlit --name carpet
python examples/painterly_carpet/inspect_native.py outputs/pentagon-carpet-20261114-01/pentagon-carpet.twproj outputs/pentagon-carpet-native-20261114-01 --select-layer "Painted gold field"
```

Commands used the workspace virtual environment and installed Blender executable.
Archive checks independently counted connected vertices, boundary edges, UV
triangle winding, material assignments, texture sets and layer data; validated
embedded hashes; and decoded all nine exported PNG maps. The render used only
the exported carpet maps for surface color. Its plain display support is outside
the texturing project.

Only example scripts, the inspection helper and guidance changed in this
correction. Python syntax and document link checks were run. The Rust engine/API
did not change, so the previous Rust-suite count is not presented as a new run.
