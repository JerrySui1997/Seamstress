# Texturing results first

Approved in chat 2026-11-18. This replaces the execution order and owner allocation
in the [previous roadmap](2026-11-17-remaining-artist-features.md), preserving its
full 79-entry/reference/acceptance scope. No automatic goal is created or resumed.

## Outcome and first wave

Deliver visibly better finished textures on the existing SwordGirl candidate and
laundromat washer. Prioritize material coverage, geometry-aware structure and
controllable variation over feature counts, workflow polish or larger formats.

| Order | End-to-end owner | Model / effort | Outcome |
| --- | --- | --- | --- |
| 1 | projection_sol | Sol high | L01 and planar portion of L02: aligned colour/roughness/normal/height through triplanar and object-space planar projection, with useful object scale and fewer UV seams. Legacy UV projection remains the default. |
| 2 | mesh_maps_sol | Sol high | Initial K02/K05/K06: bounded AO, curvature, object-normal and normalized-position generation from the current UV-mapped mesh, with inspectable results and no required high-poly input. |
| 3 | generators_sol | Sol high | L05: cavity dirt, convex-edge emphasis, directional/position masks and restrained optional seeded breakup through existing layer/mask stacks. |

Select delegated models explicitly: Sol high or Terra extra high, as requested
by the user. Do not inherit Ultra effort. Preserve source and evidence when
changing owners; do not restart a completed implementation or verification phase.

Each owner implements, writes/runs/fixes tests, verifies native/CLI/MCP workflows
and maintains its guidance. Root sets acceptance goals, reviews interfaces and
evidence, coordinates shared resources and integrates the checkpoint.

Agree a narrow mesh-map binding contract before producer/consumer implementation:
map kind, source mesh/texture-set binding, resolution and resource identity.
Imported and generated maps use the same contract, with explicit data/normal
semantics. These are geometry data, not new beauty/PBR channels. The generator
owner can develop against imported/analytic fixtures while the baker progresses.
Keep authored settings in the existing ownership/Layer Properties workflow and
reuse revision guards, jobs, cancellation, resources, presets and blending.

### Agreed implementation boundaries

- Projection extends the existing operation with default/omitted UV mapping;
  object planar/triplanar modes own an object transform, physical tile lengths
  and explicit height conversion. Flat normal inputs must preserve the smooth
  geometric normal; signed charts, perturbations and mirrored tangents need tests.
- A data-only MeshMaps operation owns bake/import settings and typed role
  bindings on its selected layer. It has no beauty-channel contribution. Role
  resolution follows effectively enabled tree order, validates the chosen
  provider and invalidates consumers when providers change.
- Canonical data is AO with 1=open, signed curvature with 0=flat/positive=convex,
  object-normal XYZ and normalized object position with recorded bounds/coverage.
  Imported data is normalized once. Load required roles only. Preserve the
  existing device-constrained material capacity; admit at most 128 MiB of
  cumulative typed mesh-map inputs, including their uploaded descriptors.
  Preflight before allocation and retain the existing decoded-cache bounds.
- Generators extend existing Combine-mask sources; existing combine/invert/
  strength controls remain authoritative. Resolve semantic roles in the
  destination set. Portable templates carry requirements/settings, not source
  geometry/map bindings; a narrow template context permits unresolved semantic
  inputs, followed by full destination validation before apply commits.
- New used projection/map/generator representations share one deliberate v9
  archive boundary. Unchanged documents retain v4–v8 eligibility and replay.

## Safe handoff

- Preserve unfinished curve and composed-filter work/evidence. Retain the tested
  shared walker, verify only pending endpoint/coincident/interior-exit cases, and
  stop curve authoring expansion. Leave unfinished curves unexposed; detach only
  unfinished module wiring if needed for a clean default baseline.
- Preserve the composed-filter prototype as a bounded patch, then restore its
  previous domain/UI rejection, leaf spatial layout/raw dispatch, owned shader
  addressing/composition hunks and dirty-planning fallback. Guards alone do not
  restore the validated leaf path. Preserve other owners' edits.
- Restore guarded-rejection/default acceptance and run the affected colour,
  signed-height/normal, mask/cache and frozen replay regressions. No editor build
  is required for this handoff.
- Freeze CLI expansion. Preserve its implemented parser/config correction and
  prepared process checks; execute those at the next required shared checkpoint.

Only design/contract work proceeds in parallel until this baseline is safe.
Owners announce Cargo/source windows; GPU/native runs and active executable
replacement remain serialized under the live coding guidance.

## Result acceptance

- Preserve original projects. Compare copied SwordGirl/washer projects under
  unchanged cameras, light and exposure, using PBR plus flat-channel inspection.
- Show improved material coverage and deliberate colour/roughness structure.
  Added noise/detail alone does not establish improvement. Default styling stays
  continuous; no topology-shaped colour bands or baked lighting in base colour.
- Verify projection seams/normal orientation, coplanar curvature, smooth curved
  surfaces and cavity AO. Keep aligned material maps, signed Height and canonical
  normals correct.
- Verify independent settings, Undo, atomic rejection, cancellation, portable
  reopen and export. Review exported materials in Blender; do not demand
  pixel-identical shading between different renderers.
- Use 1K previews and up to 2K proof exports initially. Run focused development
  tests, then one required combined broad/editor checkpoint after coherent source
  completion. Link the normal editor and test artifacts once with `--no-run`,
  exercise the ordered native/artwork workflows, then run the full required
  suite and doctests on the stable checkpoint. Owners reuse that editor for
  harness-only fixes. Record any production correction and its affected coverage.

## Deferred, not removed

After these gains: high-to-low normal baking/basic cages and matching; seam/fold
painting quality and mirror/radial painting; then live anchors where useful.

Defer curves/ribbons/surface fills, additional Group/Adjustment filters, linked
instances, general material graphs, extra shader channels, UDIM/8K, unwrap,
additional formats, full colour-management/HDR and further CLI polish. Concrete
painting/preview/export defects damaging the proof assets may interrupt this
order. Hardware, performance and artist approval remain distinct open gates.

Current source/runtime/native status stays solely in
[AgentTexturing-progress.md](../../AgentTexturing-progress.md).
