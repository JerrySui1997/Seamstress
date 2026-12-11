# Representative surface prototype implementation plan

> **For agentic workers:** use superpowers:subagent-driven-development or superpowers:executing-plans. The selected approach is already authorized; proceed through the focused prototype without another approval gate.

**Goal:** A native automatic surface proposal and representative-piece editor that produces curved interior geometry and propagates edits, with honest evidence/priors.

**Architecture:** A new isolated CPU surface module, an accurate CPU heightfield inspection renderer, a native egui lab and a repeatable fixture/study layer. Existing production reconstruction settings/state/stack serialization remain unchanged pending visual review.

**Tech stack:** existing native Rust/egui/image/serde; no new dependencies or AI. Python may assemble technical verification reports only.

**Spec:** `docs/RepresentativeSurface-design.md`.

## Global constraints

- Native Rust CPU geometry and rendering; no models, CUDA or Python processing runtime.
- Preserve originals, existing accepted IDs, independent stack layers, source compatibility and prior evidence.
- Native geometry units are source texels; normalized export carries offset/span.
- Automatic guesses must distinguish measured contour evidence from shape/depth/overlap priors.
- No Git metadata; work in place inside the authorized workspace.

## Shared interfaces

`reconstruction::surface` exports serde/Clone/Debug types:

- `SurfacePrototype { control: [[f32;4];4], depth_gain:f32, edge_width:f32, thickness:f32 }`. Rows along axis, columns across. Control and thickness values are ratios of transverse piece width; edge_width is a fraction of piece width. Zero is valid for all nonnegative scalar controls. Depth gain applies to the entire generated relief.
- `SurfaceInstance`: at least public `id:u32`, `confidence:f32`; private chart fields chosen by core implementer.
- `SurfaceProposal`: public `prototype:SurfacePrototype`, `instances:Vec<SurfaceInstance>`, `representative_id:u32`, `confidence:f32`, `evidence:Vec<String>`; extra private/serde fields allowed.
- `SurfaceResult`: public `height:Pixels` (physical source-texel units), `normal:Pixels` (encoded +Y unit tangent normals), `confidence:Pixels`, `notes:Vec<String>`.
- `propose(source:&Pixels, graph:&PatternGraph, representative:Option<u32>, cancel:&dyn Fn()->bool)->Result<SurfaceProposal,String>`.
- `generate(graph:&PatternGraph, proposal:&SurfaceProposal, cancel:&dyn Fn()->bool)->Result<SurfaceResult,String>`.
- `evaluate_patch(prototype:&SurfacePrototype,u:f32,v:f32)->f32`: u is across (columns), v is along (rows); returns normalized control height including depth gain (no instance thickness/taper).

`reconstruction::surface_view` exports:
- `SurfaceView { yaw:f32, pitch:f32, light_angle:f32, light_elevation:f32 }` with `Default`.
- `render(height:&Pixels, normal:&Pixels, view:&SurfaceView, width:usize, height_px:usize, cancel:&dyn Fn()->bool)->Result<Pixels,String>`: accurate CPU displaced-heightfield projection/visibility, neutral clay, no albedo. Bound sampling to <=384 on longest side and output <=1024.

`examples/support/surface_cases.rs` exports Clone `SurfaceCase { name:String, source:Pixels, graph:PatternGraph, truth:Option<Pixels>, notes:Vec<String> }` and `cases()->Result<Vec<SurfaceCase>,String>`. Root owns module declarations only, so implementers do not conflict in mod.rs.

## Review focus

- A curved rim must create curved interior normals rather than merely a border.
- Geometry and orientation must not flip with mask aspect ratio, repainting or axis transposition.
- Editing one representative must update other intended instances without reassigning IDs.
- Unsupported shape/overlap guesses must remain explicit priors, especially synthetic supplied layouts.
- Export normalization and preview lighting must preserve physical height/normal scale and visibility.

## Task 1 — surface core

Files: new `src/reconstruction/surface.rs` with focused tests. Root adds module declaration.

- [x] Add/run failing tests for curved rim fitting, interior normal signs, physical units, shared edits and uncertainty.
- [x] Implement contour-derived proposals, stable charts, generic editable control patches and generation.
- [x] Validate malformed graphs/controls, cancellation and dimensions; include low-confidence priors in evidence.
- [x] Run scoped tests and self-review. No existing relief/settings/runtime changes.

## Task 2 — native lab and renderer

Files: new `src/reconstruction/surface_view.rs`, `examples/surface_lab.rs`. Root adds module declaration.

- [x] Implement accurate CPU displaced neutral-clay projection and normals/height display with cross-sections.
- [x] Implement controls, representative selection, reset and automatic-versus-edited views using the frozen surface API.
- [x] Bound previews and coalesce regeneration; keep input responsive. No production UI/schema changes.
- [x] Add UI/control and renderer tests appropriate to the prototype, plus deterministic native smoke screenshots/verification output.

## Task 3 — independent fixtures and study

Files: new `examples/support/surface_cases.rs`, `examples/surface_study.rs`, `tests/surface_reconstruction.rs` (root declarations excluded).

- [x] Author real Roof input and independently specified rounded-stone/embossed layouts and truth; label their supervision.
- [x] Run meaningful failed-before/passed-after geometry acceptance tests; do not equate shape-prior choice with image inference.
- [x] Export auto/edited/legacy maps, curve samples, controls, metadata, source hashes, timings and several neutral-clay light views.
- [x] Inspect actual generated data; flag uncertainty/poor shapes rather than tuning counts or manufacturing success.

## Task 4 — review and delivery

- [x] Independent review of current model, evidence claims, units, charts, rendering and tests; fix important findings.
- [ ] Complete a clean full offline regression gate after concurrent settings changes settle. Optimized lab/study built; native smoke and owned formatting pass. Final full/scoped attempts are blocked by settings API changes; see acceptance record.
- [x] Run actual native lab smoke controls/capture and inspect resulting views/cross-sections.
- [x] Write a readable report and lab instructions. Deliver this as a geometry prototype awaiting artistic review, with explicit production/8 GB/4K limits.
