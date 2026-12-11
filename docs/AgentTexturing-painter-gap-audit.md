# Substance Painter workflows missing from the agent interface

Audit date: 2026-11-15. Comparison baseline: Adobe Substance 3D Painter 12.2,
released 2026-10-21. This is a workflow-level inventory of built-in artist tools,
including partial equivalents. It does not inventory every shipped material,
alpha, keyboard shortcut or third-party plugin. Priorities below are recommendations,
not implementation commitments.

This inventory preserves the pre-implementation baseline. The
[approved implementation plan](superpowers/plans/2026-11-15-artist-agent-authoring.md)
and [live asset guide](AssetTexturing.md) track newer behavior, including the
first B01–B04 dynamics slice and agent-interface foundations. Do not infer current
absence solely from the historical status column below.

**Synthetic pen pressure is already available through the CLI.** The larger gap
is the range of artistic controls and material workflows that an agent can express.
Most missing workflows need engine and saved-document support, rather than a
new command-line wrapper.

## What pressure means today

`paint.stroke` accepts UV points as `[u,v,pressure]`, with pressure in `[0,1]`.
Surface points carry `triangle`, `barycentric` and `pressure`, plus the path's
`mesh_hash` and `radius_world`. An agent supplies those values directly; no tablet
or simulated operating-system pen event is required. A varying sequence can make
a stroke grow and fade:

```json
{
  "space": "uv",
  "points": [
    [0.15, 0.5, 0.0],
    [0.32, 0.5, 0.25],
    [0.50, 0.5, 1.0],
    [0.68, 0.5, 0.25],
    [0.85, 0.5, 0.0]
  ]
}
```

This is the `stroke.path` fragment, not a complete command. Supply the full brush,
evaluator version, reference resolution, texture-set/layer targets and current
`expected_revision` from the [API](../API.md) and `capabilities.schema`.

Replay interpolates pressure between samples. Each stamp's radius and flow are
both multiplied by that pressure; zero produces no stamp contribution. Stroke
opacity applies after accumulated coverage. Pressure does not affect filled UV
polygons. Separate size/flow pressure switches, response curves and minimum-size
controls are absent. Adobe documents independent pressure controls for
[size and flow](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/painting/paint-tools/paint-brush).

The native UV and surface input handlers currently write pressure `1.0`.
Synthetic agent pressure and hardware-tablet pressure capture therefore have
different coverage. Tablet integration is a native-input gap; adding another
CLI field would not solve it.

Current source evidence: [stroke and brush types](../src/asset/model.rs),
[command schemas](../src/session/schema.rs),
[resampling](../src/asset/evaluator.rs),
[GPU coverage](../src/asset/evaluate.wgsl),
[native input](../src/app/asset_ui.rs). The existing
[GPU regression](../tests/asset_evaluation.rs) includes
`paint_erase_pressure_and_deterministic_replay`; its historical presence is not a
claim that the test was rerun for this audit.

## How to read the inventory

- **Missing:** no corresponding authored capability in the mesh-material model,
  evaluator and shared command schema reviewed here.
- **Partial:** a callable equivalent exists, but lacks the named artistic control.
- **Interface:** support exists through another route, with a specific CLI exposure
  gap. These entries do not mean the agent cannot use the existing route.
- **Acceptance:** implementation exists, but production behavior or quality remains
  unverified. This is separate from feature absence.

The comparison concerns Texture Workshop's **mesh asset workflow**. Existing
image/tile/reconstruction effects are not automatically effects in a mesh material
stack. The CLI forwards structured calls to the same session used by SDK/MCP;
shell scripts or externally generated bitmaps can approximate some missing results,
but do not provide an editable equivalent inside that stack.

## Brushwork and direct painting

Painter references: [brush settings](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/painting/paint-tools/paint-brush),
[tool list](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/painting/paint-tools/tool-list),
[clone](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/painting/paint-tools/clone-tool).
Local evidence: `Brush`, `PaintMode`, `StrokePath` in
[model.rs](../src/asset/model.rs) and coverage/clone replay in
[evaluate.wgsl](../src/asset/evaluate.wgsl).

| ID | Artist capability | Status | What is missing from the current agent workflow |
| --- | --- | --- | --- |
| B01 | Independent size/flow pressure | Partial | Pressure scales both together. |
| B02 | Follow stroke direction | Missing | Stamp rotation is fixed plus seeded angle variation. |
| B03 | Flow jitter | Missing | Seeded size/angle jitter exists; flow variation does not. |
| B04 | Position jitter/scatter | Missing | No stamp-position scatter control. |
| B05 | Camera/tangent-wrap/planar alignment | Partial | UV and tangent-disc footprints; no alignment selection. |
| B06 | Brush culling/depth controls | Partial | Hard-coded surface tests; no artist-configurable thresholds. |
| B07 | Object/viewport/texture sizing | Partial | Reference-texel and world radius; no viewport-relative mode. |
| B08 | Procedural Substance alphas | Partial | Embedded bitmap alphas; no procedural alpha evaluation. |
| B09 | Physical particle painting | Missing | No particle simulation or particle-brush operation. |
| B10 | Camera-space stencil | Partial | UV image masks exist; no independent projected stencil. |
| B11 | View-aligned projection painting | Partial | Projection operation transforms UVs; no captured-camera paint projection. |
| B12 | Smudge and local blur strokes | Missing | Modes are paint, erase and UV-offset clone. |
| B13 | Clone the composited material below | Partial | Clone reads its own layer's earlier strokes only. |
| B14 | Lazy-mouse stroke stabilization | Missing | No saved smoothing/stabilization control; callers must preprocess samples. |
| B15 | Reusable brush/tool presets | Partial | Brush fields can be replayed; no managed preset save/apply contract. |

## Paths, patterns and symmetry

Painter references: [editable surface paths](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/painting/path-tools/path),
[ribbons](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/painting/path-tools/ribbon-tool),
[filled surface paths](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/painting/path-tools/filled-path),
[symmetry](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/painting/symmetry/symmetry).
Local evidence: [path types](../src/asset/model.rs),
[stroke commands](../src/session/commands.rs).

| ID | Artist capability | Status | What is missing from the current agent workflow |
| --- | --- | --- | --- |
| P01 | Editable surface curves with tangents | Partial | Recorded surface polylines exist; no curve handles or tangent modes. |
| P02 | Edit individual path vertices/pressure | Partial | Can read/remove or replace operation data; no stable path/vertex IDs or targeted curve edit. |
| P03 | Named, enabled, duplicated paths | Partial | Stroke list/index exists; no separately managed path objects. |
| P04 | Ribbon paths for stitches/zippers/trim | Missing | No stretched/repeated strip image along a curve. |
| P05 | Filled shapes on the 3D surface | Partial | Simple filled UV polygons exist; no surface-bounded curved fill. |
| P06 | Smudge along an editable path | Missing | Neither smudge nor editable surface curves are implemented. |
| P07 | Mirror painting | Missing | No saved symmetry plane or paired surface stroke generation. |
| P08 | Radial painting | Missing | No saved radial axis/count/phase. |
| P09 | Symmetry on projected fills/effects | Missing | No symmetry transform on a fill/projection instance. |

## Masks and geometric targeting

Painter references: [tools](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/painting/paint-tools/tool-list),
[12.2 polygon-fill changes](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/release-notes/version-12-2),
[mask effects](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/effects/effects).
Local evidence: `Mask` in [model.rs](../src/asset/model.rs),
`selection.create` in [commands.rs](../src/session/commands.rs).

| ID | Artist capability | Status | What is missing from the current agent workflow |
| --- | --- | --- | --- |
| M01 | Polygon-loop selection | Missing | Face lists, parts, materials and UV islands exist; no loop traversal operation. |
| M02 | Occlusion-aware screen selection | Partial | Picking resolves a surface; no screen-area selection with visible-only control. |
| M03 | Select from baked color IDs | Missing | Geometric assignment selection exists; no color-ID map selection with tolerance. |
| M04 | Temporary quick mask | Partial | Persistent layer masks exist; no tool-level temporary paint protection. |
| M05 | Geometry exclusion/hiding for painting | Partial | Selection masks gate contribution; no separately authored geometry-exclusion behavior. |
| M06 | Ordered mask effect stack | Partial | Selection, image and strokes combine in one mask; no independently ordered mask effects. |
| M07 | Mask levels/curves/contrast | Missing | No mesh-mask tonal adjustment effects. |
| M08 | Mask blur, dilation and erosion | Missing | No corresponding mesh-mask filtering operations. |
| M09 | Compare/combine live mask sources | Partial | Basic fixed mask inputs exist; no compare-mask effect or configurable source graph. |

## Materials, layers and procedural effects

Painter references: [fill projections](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/painting/fill-projections/fill-projections),
[effects](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/effects/effects),
[smart materials/masks](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/features/smart-materials-and-masks),
[anchors](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/effects/anchor-point),
[instancing](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/interface/layer-stack/layer-instancing),
[resource updates](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/features/plugins/resources-updater).
Local evidence: `MaterialOperation`, `BlendMode`, `Channel` in
[model.rs](../src/asset/model.rs); [GPU stack](../src/asset/evaluate.wgsl).

| ID | Artist capability | Status | What is missing from the current agent workflow |
| --- | --- | --- | --- |
| L01 | Triplanar material projection | Missing | Image projection currently samples transformed UV coordinates. |
| L02 | Planar/spherical/cylindrical fills | Missing | No object-space projector types. |
| L03 | Warp projection | Missing | No editable deformation cage for projected artwork. |
| L04 | Parameterized Substance materials | Missing | No SBSAR/material graph runtime or equivalent mesh-material generator interface. |
| L05 | Mesh-aware dirt/wear generators | Missing | No curvature/AO/position-driven material or mask generators. |
| L06 | Smart-material presets | Missing | No package/save/apply of reusable mesh-material stacks. |
| L07 | Smart-mask presets | Missing | No reusable mask-effect stack. |
| L08 | Anchor references | Missing | No live dependency from another layer's channels or mask. |
| L09 | Linked layer instances | Missing | Duplicate creates independent layers; no synchronized source/instance relationship across sets. |
| L10 | Per-channel blending and opacity | Partial | Channels can be selected, but blend mode/opacity are layer-wide. |
| L11 | Broader blend/height mixing modes | Partial | Only normal, multiply, add, screen and overlay layer blends. |
| L12 | Rich material filter stack | Partial | Mesh adjustment provides exposure/saturation; lacks levels, curves, HSL, blur, sharpen and warp equivalents. |
| L13 | Effects attached to a layer's content | Partial | Standalone adjustments/groups exist; no separate ordered per-layer effect stack. |
| L14 | Extra PBR and user channels | Partial | Eight fixed channels; no user channels, sheen, coat, anisotropy or scattering model. |
| L15 | Update a resource throughout the project | Partial | Can import a new content hash and edit bindings; no replace-all dependency operation or outdated-resource detection. |

Painter anchors are scoped to their texture set; layer instances can cross sets,
but do not replicate brush actions into other texture sets. Those restrictions
are part of the comparison, rather than requirements for capabilities Painter
does not itself offer.

## Baking and mesh iteration

Painter references: [baking setup](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/baking/how-to-bake-mesh-maps),
[bake visualization](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/baking/baking-visualization-settings),
[skew correction](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/baking/skew-correction),
[cage painting](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/baking/cage-painting),
[12.1](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/release-notes/version-12-1),
[mesh reimport](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/interface/project-configuration).
Local evidence: [asset model](../src/asset/model.rs),
[mesh import](../src/asset/mesh.rs), [command catalog](../src/session/schema.rs).

| ID | Artist capability | Status | What is missing from the current agent workflow |
| --- | --- | --- | --- |
| K01 | High-to-low normal/AO baking | Missing | No bake inputs, job or mesh-map outputs. Painting those channels is a different capability. |
| K02 | Curvature/thickness/position/ID mesh maps | Missing | No baker set or authored mesh-map bindings for procedural use. |
| K03 | Custom/automatic/distance-based cages | Missing | No cage model, distances or bake matching configuration. |
| K04 | Mesh-name bake matching | Missing | No high/low mesh-pair matching and isolation workflow. |
| K05 | Per-map/set bake controls | Missing | No baking resolution, dilation, antialiasing or selected-map jobs. |
| K06 | Bake visualization and diagnostics | Missing | General material diagnostics exist; no cage intersection/bake error observation. |
| K07 | Paint skew corrections | Missing | No saved correction field for bake-ray directions. |
| K08 | Paint local cage offsets | Missing | No saved cage-offset field or cage paint workflow. |
| K09 | Automatic rebaking | Missing | No dependency-triggered rebake of an affected map/region. |
| K10 | Automatic UV unwrapping | Missing | Imports require usable UVs; no unwrap job or hard-surface mode. |
| K11 | Replace mesh and preserve/reproject artwork | Missing | Fresh import is not a mesh migration with layer/UV reconciliation. |
| K12 | Additional production mesh formats | Partial | OBJ/glTF/GLB import exists; no FBX or USD scene import workflow. |

## UV tiles, color, preview and delivery

Painter references: [UDIM creation](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/getting-started/project-creation),
[color management](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/features/color-management/color-management),
[OCIO](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/features/color-management/color-management-with-opencolorio),
[export settings](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/getting-started/export/export-window/export-settings),
[shader/displacement settings](https://experienceleague.adobe.com/en/docs/substance-3d-painter/using/interface/shader-settings/shader-settings).
Local evidence: [model validation](../src/asset/model.rs),
[view settings](../src/asset/render.rs), [export](../src/asset/export.rs),
[schemas](../src/session/schema.rs), [asset guide](AssetTexturing.md).

| ID | Artist capability | Status | What is missing from the current agent workflow |
| --- | --- | --- | --- |
| D01 | UDIM tiles within one texture set | Missing | Sets are material-bound with a single bounded UV canvas. |
| D02 | Paint across UDIM boundaries | Missing | Stroke UV coordinates are restricted to `[0,1]`. |
| D03 | Tile-specific masks/resolution/export | Missing | No tile identity, tile selection or tile output contract. |
| D04 | OCIO/ACES/ICC-managed workflow | Missing | Fixed sRGB color/linear-data conventions; no configurable working/display/export transforms. |
| D05 | HDR/floating-point image inputs | Missing | Integer PNG8/16 inputs are supported; HDR input is not. |
| D06 | Floating-point/EXR output | Missing | PNG8/16 export exists; no EXR16f/32f. |
| D07 | Custom output templates/channel packing | Partial | Fixed standard/URP presets; no arbitrary swizzles, naming or output-map definitions. |
| D08 | Additional output formats/PSD | Partial | Asset export emits PNG maps; no PSD map container or selectable TGA/TIFF/JPEG outputs. |
| D09 | UV-border padding controls | Missing | No dilation width/mode in the asset export contract. |
| D10 | Selective set/map export overrides | Partial | Exports every set with a shared optional size/bit depth; no per-set/map override selection. |
| D11 | Configurable shader/material model | Partial | Fixed material renderer; no shader selection/parameters or OpenPBR material model. |
| D12 | HDR environment lighting | Partial | Agent view settings expose directional/ambient lighting; no HDR environment resource. |
| D13 | Mesh displacement/tessellation preview | Missing | Height maps can be painted/exported; no displacement/tessellation controls in the asset view contract. |

## Agent interface and acceptance gaps

These are separate from the missing Painter tools above.

| ID | Capability | Status | Exact gap |
| --- | --- | --- | --- |
| A01 | Library discovery through the shared CLI/MCP | Interface | `tools/asset_library.py` already discovers assets for an agent. There is no equivalent shared-session library command or managed shelf write/apply API. |
| A02 | Uniform legacy image/reconstruction commands in unattended mode | Interface | Native bridge/SDK support is broader; unattended `EditorSession` dispatch is centered on asset commands. Check each legacy command rather than assuming full headless parity. |
| A03 | Native hardware pen pressure | Partial | Pointer handlers record constant pressure; CLI-supplied pressure is more expressive today. |
| A04 | Production 8K/many-layer interaction | Acceptance | Size limits allow some large maps; that does not establish interactive latency, memory budgets or streamed UDIM support. |
| A05 | Folded/near-touching/overlapping surfaces | Acceptance | Tangent-disc replay exists; robust footprint/seam behavior needs adversarial visual acceptance. |
| A06 | Downstream native integration | Acceptance | URP delivery exists; Unity editor acceptance is still gated in the live guide. No new host integration was exercised here. |

This inventory contains **73 missing or partial artist-workflow entries** (B–D)
and **6 interface/acceptance entries** (A). They are not 79 entirely absent tools;
the status column is essential.

## Already available to an agent

Do not put these on a missing-feature backlog:

| Workflow | Current route |
| --- | --- |
| Synthetic per-point pressure, brush size/hardness/flow/opacity/spacing | `paint.stroke` / `paint.stroke_file`; UV and bound surface samples |
| Bitmap alpha stamps, fixed angle, seeded size/angle variation | Brush fields and `asset.image.import` |
| Paint, erase and same-layer UV-offset clone | `PaintMode` and `clone_offset` |
| Filled sharp UV polygons | `space:"uv_polygon"`, 3–256 simple corners |
| Multi-channel paint/fill | Eight material channels; explicit channel values |
| Editable fills, projections, adjustments, groups and stack actions | `asset.layer.*`; independent instances, order, masks and history |
| Part/material/island/explicit-face masks | `selection.create`, layer mask binding/image/strokes/inversion |
| UV-transformed multi-channel images | Projection operation, per-channel images, offset/scale/rotation/repeat |
| Surface picking, material sampling and matched observations | `asset.pick`, `asset.surface`, `asset.pick_view`, `asset.sample`, `asset.capture` |
| Portable saves and guarded edits | `project.save/open`, revisions, transaction/history/receipt commands |
| PNG8/PNG16 and physical-height/URP delivery | `asset.export`, `bit_depth:8|16`, job polling |
| Read-only asset search/preview | [library helper](AssetLibrary.md); available outside the session command catalog |

## Recommended work order

1. **Expressive brushwork:** independent pressure size/flow controls, minimums and
   response curves; follow-direction stamps; flow/position jitter; smudge;
   composited-source clone; camera projection/stencils. These directly affect
   hand-painted artwork and local corrections.
2. **Authored curves and reuse:** stable editable surface paths, ribbons,
   mirror/radial symmetry, brush presets and reusable material/mask stacks.
3. **Procedural materials:** mesh-map baking, triplanar/object-space projection,
   generators, mask filters and anchors. Treat these as one dependent workflow.
4. **Production scale and interchange:** UDIMs, mesh replacement/reprojection,
   color management, HDR/EXR, configurable packing and measured large-project
   performance. Production project needs can move these earlier.

Tilt, pen rotation, velocity/time-driven dynamics and healing are useful additional
requirements to evaluate, but this audit does not establish them as built-in
Painter 12.2 features. They should not inflate the verified parity-gap count.

Implement processing in Rust and expose the same authored semantics through the
shared session to native, CLI, SDK and MCP. New controls belong to the selected
effect's Layer Properties. Preserve old stroke replay with explicit evaluator
version/compatibility decisions; do not silently alter existing projects when
introducing richer dynamics. Independent instances, undo, revision rejection,
save/load and export need coverage alongside visual pressure/taper fixtures.

## Evidence and limits

The source review inspected current domain types, command schemas/dispatch,
resampling, shader coverage, native input, export, SDK adapters and relevant
tests/guides. This workspace has no Git metadata; no repository was initialized.
No application behavior was changed by this audit.

A fresh [CLI pressure check](../outputs/painter-cli-audit-20261115-01/verify_pressure.py)
uses an isolated profile/workspace and the existing local release executable.
It records UV and surface pressure, reads the authored samples back and compares
exported constant-pressure and tapered strokes. Its
[result](../outputs/painter-cli-audit-20261115-01/pressure-result.json) identifies
the exact executable hash. That executable predates the audit and was not rebuilt;
source inspection and binary observations are separate evidence. It is not a
new main-app tablet test or an artistic approval claim.

The check passed: pressure `1.0` covered 16 pixels vertically, pressure `0.25`
covered 4, and their peak exported red values were 255 and 133 respectively.
The varying-pressure mark measured 2/16/2 pixels at its sampled left/center/right
positions. Visual inspection of the exported base-color map showed a thick
constant mark, a tapered mark and a thin fainter mark. UV and surface sample
roundtrips passed with a `1e-6` numeric tolerance for Rust's f32 storage.

The existing [release checklist](AgentTexturing-progress.md) remains the owner of
implementation/acceptance status. Dated historical passes in that file are not
fresh verification of this inventory. Documentation checks cover local links,
inventory IDs/counts and pressure example fields. The [document checks](../outputs/painter-cli-audit-20261115-01/document-checks.json)
record their results. No full Rust suite or GPU
benchmark is required for these documentation-only changes.

Usage-skill impact: no authored capability, payload, targeting rule or workflow
changed. The canonical `skills/seamstress-texturing/references/automation.md`
already specifies pressure-bearing UV paths, bound surface paths, live schema
lookup and revision guards. No usage-skill files were changed, so no personal
installed-copy synchronization is needed.
