---
name: seamstress-texturing
description: Use when authoring, editing, inspecting or exporting textures and materials with Seamstress, including mesh painting, reference-image projection, seamless tiles and reconstruction. Not for implementing the editor or unrelated image editing.
---

# Seamstress Texturing

Use Seamstress's editable layers and its live editor/session. The executable
and Cargo package use `texture-workshop`, and the Python import is
`texture_workshop`.

## Find the right workflow

For execution or precise version-sensitive instructions, locate the Seamstress
checkout from the workspace or the user's supplied path (`Cargo.toml` names
`texture-workshop`). All repository paths below are relative to that checkout,
not this installed skill. Read its live feature guide and `API.md` for the task.
If no checkout/session is identified, obtain its location before making edits;
conceptual advice can use these references with its version limits stated.

| Artist's task | Read only the relevant reference and live guide |
| --- | --- |
| See texture edits on an image or model in Blender while working | `docs/BlenderLiveLink.md` and the mesh or tile reference below |
| Texture a UV-ready model: paint/smudge/clone, project materials, generate mesh maps, mask parts or geometry, deliver Unity maps | [Mesh texturing](references/mesh-texturing.md); `docs/AssetTexturing.md` |
| Make an image repeat, align a source, reconstruct relief/IDs/ink | [Tiles and reconstruction](references/tiles-and-reconstruction.md); `docs/TextureWorkshop.md`, and reconstruction guides when needed |
| Discover agent commands with the CLI or script the app | [Automation](references/automation.md) plus the relevant artist workflow; `API.md` |

Check current capabilities before relying on a feature. Bundled procedures are a
starting point; live schemas/code establish supported fields. Dated acceptance
reports establish only their recorded run. Do not reuse their test counts or old
binary paths as current verification.

## First step for mesh painting

Study the bare model before choosing brushes, placing motifs or blocking in colour.
Identify the limits and changes of plane of each focal feature in 3D, locate them
on the authored UVs, and prove an uncertain boundary with a removable test mark
viewed from a second angle. Use the [mesh form study](references/mesh-texturing.md#study-the-form-before-painting)
for both new work and corrections where existing paint obscures the shape.

## Discover and choose reusable assets

Before choosing or generating brushes, stamps, motifs, source maps or other
reusable inputs, use the checkout's live discovery and selection workflow in
`docs/AssetLibrary.md`. Query the current inventory for the task, shortlist by
material and intended mark, then inspect previews to judge visual fit. Search
rank is metadata relevance, not artistic quality. Choose suitable existing assets,
read their usage/semantics, and test a small proof before broad application.
If none fit, report the search and choose another approach. The inventory scans
pack manifests on each invocation; new packs must not require skill edits.

## Author for the visible result

- Default to continuous material structure for every style. Stylized, painterly,
  hand-painted and unlit do not authorize visible mesh facets. Do not quantize
  triangle normals into colour bands or scatter geometry-centred short strokes
  as a substitute for authored form. Facet colouring is opt-in only when the user
  explicitly requests it. Build large coherent shapes before local brush detail.

- Inspect the existing document, selected texture set/layer, input dimensions and
  reference before editing. Save existing work before replacing its source/project.
- Use **Add Effect -> selected layer -> Layer Properties**. Keep a base material,
  projected artwork, motifs and corrections independently editable where useful.
  Configure that instance rather than adding a new effect for every adjustment.
- Choose channels deliberately. Base colour/emission are sRGB; scalar maps are
  linear data. Authored asset normals are signed tangent vectors; exported normals
  encode canonical +Y. Height uses physical units. Convert normal convention once
  at export when the chosen exporter supports it.
- Keep source art intact. Embedded input bitmaps remain raster inputs; projected
  bristles do not become editable native strokes. Matching a style/reference needs
  visual judgment, not just successful commands or low seam error.
- Preview repeat, mip, grayscale, lighting and camera affect inspection. Set
  authoring/export resolution explicitly; zooming or upsampling adds no detail.
- Preserve the required input/output bit depth separately from image dimensions.
  Integer PNG inputs support 8/16-bit colour and alpha. Asset export defaults to
  8-bit with 16-bit height; select 16-bit PNG for high-precision masters when needed.
  More bits preserve authored variation; they do not repair a faceted source.

## Inspect and deliver

Use **PBR material** for the complete material, including hand-painted/unlit
authoring styles; use **Show channel** only for flat channel inspection.
Wait for current accepted evaluation, compare colour unlit and the material lit,
inspect relevant individual maps, seams and masked edges, and check undo/save/reopen
as appropriate. Save the editable project alongside requested exports to fresh
workspace paths. For automation, preserve revision guards and wait for publication
as described in the automation reference.

Report files delivered, actual edits/checks, visible shortcomings and remaining
uncertainty. Separate functional checks, visual review and artist approval. If
changing the editor rather than using it, use `seamstress-coding` and the project's
`skills/seamstress-texturing-maintenance/SKILL.md`.

Procedural brush alphas and gravity-driven surface particles use the selected
Paint layer's normal properties. See [mesh texturing](references/mesh-texturing.md)
for templates, radius units and invalid-mode recovery, and
[automation](references/automation.md) for guarded tool drafts and saved captures.
