# Painterly rug reference implementation plan

> **For agentic workers:** Use superpowers:subagent-driven-development. Continue the user's authorized implementation and visual correction without another approval gate.

**Goal:** Deliver an editable textured rug pair whose visible color organization,
ornament and worn painted surface convincingly follow the supplied room reference.

**Architecture:** Two independent UV-ready cloth surfaces enter the existing asset
project. Agent commands author fills, masks and recorded paint in the shared Rust
core. Exported maps supply all rug color in the final oblique render.

**Tech stack:** Existing Rust/wgpu editor, Python command orchestration, OBJ, PNG,
portable twproj archive, Blender for presentation.

**Spec:** User-supplied room image and the latest correction: resemblance is a
required deliverable; a functional capability demonstration is insufficient.

## Constraints and review focus

- Preserve previous attempts and use fresh output directories.
- Keep texture processing in the application. External scripts author command
  parameters and mesh geometry; they do not rasterize a finished color texture.
- Maintain explicit targets/revision guards and editable layer data.
- Judge color masses, filled star, small perimeter ornament, close double binding,
  cloth edge and varied local brush direction against the reference.
- Verify saved-resource portability and native continuation separately from visual
  resemblance. Do not substitute layer counts or tests for artistic review.

## Tasks

- [x] Create `examples/painterly_carpet/model_reference_rugs.py`, producing
  Red_Kilim and Gold_Round with independent 0–1 UV sets and irregular shallow
  cloth edges. Check winding, UV areas and material assignment through import.
- [x] Add bounded, uniform filled UV polygon paths in the shared paint engine,
  with native Layer Properties Apply/Cancel, schema discovery and persistence.
  Verify invalid-edit atomicity, old strokes, non-square GPU paint/erase/mask,
  clone, incremental/full equality, native recovery/history and the Rust suite.
- [x] Create `paint_reference_rugs.py`: authored oxblood/russet color masses,
  narrow irregular bindings, small perimeter diamonds, subdued ochre/olive
  circular field, filled eight-point star facets, local dry-brush wear. Inspect
  the first capture and correct the identified visual defects.
- [x] Create `render_reference_rugs.py`, bind only exported material maps, render
  top and reference-like oblique views, and inspect both. Reopen the accepted
  archive in the native editor, change/restore one layer and save/reopen.

## Current decision

Carpet04 remains a failed resemblance benchmark. It is preserved as evidence.
The new attempt replaces its all-over diagonal marks and oversized ornament
with deliberate color regions and independently textured cloth surfaces.

The production workflow uses generated painted fields as editable projection
inputs, as allowed by the approved agent-texturing plan. Native layers retain
the filled star, borders, motifs, glaze and wear. Earlier all-native brush-only
attempts and their failed resemblance judgments remain preserved.
