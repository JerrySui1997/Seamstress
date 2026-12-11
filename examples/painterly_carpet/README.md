# Painterly rug workflows

## Single pentagonal carpet

The corrected reference benchmark is one pentagonal carpet with one connected
mesh, one UV island and one texture set. Gold pigment is painted through a
group mask on that same surface. The earlier two-surface interpretation is
preserved below as a superseded exercise.

```powershell
python examples/painterly_carpet/paint_pentagon_carpet.py outputs/my-pentagon-carpet
blender --background --python-exit-code 1 `
    --python examples/painterly_carpet/render_reference_rugs.py -- `
    outputs/my-pentagon-carpet/carpet-export outputs/my-pentagon-render `
    --unlit --name carpet
python examples/painterly_carpet/inspect_native.py `
    outputs/my-pentagon-carpet/pentagon-carpet.twproj outputs/my-pentagon-native `
    --select-layer "Painted gold field"
```

The exact inspected project is
`outputs/pentagon-carpet-20261114-01/pentagon-carpet.twproj`. It embeds its mesh
and image resources and has 16 editable layers. See the
[workflow review and missing-feature report](../../docs/PentagonCarpet-workflow-review.md)
for the render, native screenshot, structure verification and current UI gaps.

## Superseded two-surface reference exercise

This workflow follows the supplied room reference with two independently
textured cloth surfaces: a russet rectangular rug and an overlapping ochre round
rug. It combines generated painted fields with precise native ornament and wear.

The images in `resources/` are original generated underpaintings and grayscale
pigment coverage. Each has its prompt and provenance alongside it. They contain
no star, border or diamonds. Texture Workshop imports the colored fields as
editable image-projection layers. Its own painting engine authors the double
border, diamonds, broken hem and sixteen filled polygon star facets. Separate
glaze, mask and overpainting layers integrate the ornament into the surface.

From the repository root, choose fresh output directories:

```powershell
python examples/painterly_carpet/model_reference_rugs.py outputs/my-rug-mesh
python examples/painterly_carpet/paint_reference_rugs.py `
    outputs/my-reference-rugs outputs/my-rug-mesh/rugs.obj `
    --executable target/release/texture-workshop.exe
```

The executable must support `uv_polygon` paint paths. The resulting portable
project embeds the mesh and every input image. It retains the underpaintings as
image resources; individual bristles inside those input bitmaps are not separate
paint strokes. Artists can mask, transform, replace or overpaint them and edit
the native ornament independently.

Render the exported maps without additional surface painting:

```powershell
blender --background --python-exit-code 1 `
    --python examples/painterly_carpet/render_reference_rugs.py -- `
    outputs/my-reference-rugs/rug-export outputs/my-rug-render --unlit
```

The renderer writes top and oblique views and a packed Blender scene. All rug
surface color comes from Texture Workshop's exported maps. The plain matte
display support supplies contact shadows.

The inspected run is `outputs/painterly-rugs-20261114-09/`, with 15 enabled
layers and 52 native paint paths, including 16 filled polygons. Eighteen maps
exported at 2048 square. The final oblique/top render and packed scene are in
`outputs/painterly-rugs-render-20261114-03/`. Native reopen, opacity editing,
SDK undo and save/reopen passed in `outputs/painterly-rugs-native-20261114-01/`.
Visual review found convincing reference-inspired painting; the original still
has finer scumbling and more irregular ornament. Human artistic approval remains
separate from these implementation and review results.

## Original all-native paint study

This example tests painted material authoring on a flat UV surface. It follows
the supplied room reference's muted russet rug, cream ornament, ochre circular
rug, broad color strokes and worn paint. Geometry is a two-triangle plane.

Every visible color is authored through Texture Workshop's fill and paint
layers. Layer masks separate the two rug areas. The embedded grayscale brush
stamp supplies coverage only; it contains no finished carpet color or pattern.
The Python script orchestrates recorded editor commands. Rust and WGSL evaluate
and export the material.

From the repository root, choose a fresh output directory:

```powershell
python examples/painterly_carpet/paint_carpet.py outputs/my-carpet-study `
    --executable target/release/texture-workshop.exe `
    --resolution 1024 --export-size 2048
```

The output contains `editable.twproj`, command requests and results,
`evidence.json`, matched `before`/`after` observations, and `carpet-export/`.
The portable project embeds the mesh and brush resource. The export contains
standard PNG material maps and a URP Unlit manifest. Increasing export resolution
re-evaluates recorded strokes; it does not invent finer authored detail.

Inspect the saved result in the main editor with an isolated profile:

```powershell
python examples/painterly_carpet/inspect_native.py `
    outputs/my-carpet-study/editable.twproj outputs/my-carpet-native
```

This helper opens a copy, selects the UV view and a paint layer through native
controls, changes its opacity, verifies that other layers remain unchanged,
restores the edit through SDK undo, and saves/reopens the continuation. It records
native screenshots and evidence. Advanced brush controls remain closed.

The study assesses texture authoring and editability. Reference-level painterly
quality still requires visual judgment and deliberate art direction. The current
brush records one color per stroke; it has no multicolor bristle loading or paint
smearing. Roughness is uniformly matte, normal is neutral, and height is zero in
this color-focused study. This example does not establish the larger release
plan's completion or its proposed performance targets.

The inspected 2026-11-14 run is in
`outputs/painterly-carpet-texturing-20261114-04/`: 17 editable layers, 118 paint
strokes, 15 layer masks, 1024-square authoring and nine 2048-square exported maps.
Independent checks validated both embedded resource checksums and six matched
observation passes. Native reopen, opacity editing, SDK undo and save/reopen
passed in `outputs/painterly-carpet-native-20261114-02/` with Advanced closed.

Visual review found directional bristle coverage, warm/cool overpainting and
worn ornament. Stroke directions and spacing remain too uniform, and the
circular boundary remains too smooth to establish a match to the reference's
more varied painted surface. Artist approval remains open.
