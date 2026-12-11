# Artist authoring and AI interface implementation plan

> Execute the user-approved roadmap in usable native-editor and CLI batches.
> This is a source workspace without Git metadata; do not initialize Git.

## Goal and binding decisions

Deliver the 73 artist-workflow entries and six interface/acceptance entries in
[the audit](../../AgentTexturing-painter-gap-audit.md). Expressive painting is the
first artist-facing milestone after the shared performance foundation. Implement
native procedural equivalents; Adobe SBSAR compatibility is out of scope.
Focused bundled native standard libraries are permitted; separately installed
applications are not a runtime requirement.

Keep Rust processing and one EditorSession authoring model. Native Layer
Properties, CLI, SDK and MCP expose the same validated document operations.
Preserve revision/history/ID atomicity, deterministic replay, canonical normals,
physical height, old projects and stale-worker rejection. Preview controls do
not change authored results. Preserve original sources and dated evidence.

## Milestones and exact audit ownership

| Milestone | Audit IDs | Deliverable |
| --- | --- | --- |
| 0 | A01–A02 | Resident-GPU foundation, shared geometry, stable identities, compatibility migration, discovery, agent contracts and unattended authoring parity. |
| 1 | B01–B07, B10–B15, A03, A05 | Independent pressure/dynamics, stamps, alignment, stencils/projection, smudge, composite clone, stabilization, brush presets, native pen input and robust surface footprints. |
| 2 | P01–P09, M01–M02, M04–M05 | Editable curves/ribbons/surface fills, symmetry, loops/visible selections, quick masks and exclusions. |
| 3 | M06–M09, L01–L03, L06–L15 | Content/mask effects, object projections, presets, anchors/instances, per-channel mixing, semantic channel registry and resource updates. |
| 4 | K01–K09, M03, L05 | High/low baking, cages, mesh maps, diagnostics, skew/cage painting, rebake, ID selections and wear. |
| 5 | K10–K11, D01–D03, A04 | Unwrap, mesh reconciliation/reprojection, sparse UDIMs and genuine bounded 8K processing. |
| 6 | D04–D13, A06 | OCIO/ICC/HDR/EXR, exports, material models/environment/displacement and downstream acceptance. |
| 7 | B08–B09, L04, K12 | Native procedural alpha/material graphs, deterministic particles and bundled static FBX/USD import. |

Native-library boundaries: OpenColorIO, LittleCMS, xatlas, ufbx and OpenUSD behind
private Rust-owned adapters. Validate pinned builds, redistribution, packaging
and bounded failure before integration. FBX/USD cover evaluated static geometry,
transforms, UVs, units, normals and assignments. PSD means a map container.

## Agent contract

- Additive self-describing input/output schemas, defaults, units, examples,
  limits and host/project availability. Advertise implemented features only.
- Explicit stable object targeting, compact paged summaries and artifact paths.
- Transaction-local named results, candidate validation, preflight, complete
  rollback and one undo entry. Jobs and file operations remain outside batches.
- JSONL stdin CLI with correlated JSONL responses and stderr diagnostics.
- Typed actionable errors retaining old error text; no blind conflict retries.
- Revision-bound observations, batch picks/samples and selected/region captures.
- Shared library discovery/import and preset save/apply preserving pack manifests.
- Bounded cancellable jobs with phases/progress/bindings and client-side waits;
  no blocking wait in the owner thread or serial bridge listener.
- Move document commands into shared sessions; disclose genuinely UI-only tools.

## Compatibility and acceptance

Read v4 archives and legacy tile documents. New representations save v5 through
guarded persistence. Old evaluator-v1 strokes retain exact samples/seeds/replay;
new semantics use evaluator-v2. Camera/stencil/symmetry authoring context is
captured. Channels use semantic registry identities rather than truncated masks.

Each slice requires meaningful regression, relevant transport/native checks,
save/reopen/history/revision coverage, guide/API updates and usage-skill sync.
Follow [the performance gates](../../AssetPerformance.md), including the named
16 GB RAM/8 GB VRAM reference machine; an unavailable machine/license/device
leaves its acceptance open. Serialize GPU acceptance. Keep functional, numeric,
visual and artist-approval evidence separate, in fresh outputs directories.

## Initial independently reviewable work packages

The approved [2026-11-17 remaining-feature plan](2026-11-17-remaining-artist-features.md)
owns the updated execution order. Dated packages below retain prior decisions
and evidence; old active/pending labels do not override the current status.

### Delivery policy updated 2026-11-17

This supersedes source-only/no-development-binaries rulings below; dated evidence
remains historical.

Continue with one agent; do not spawn or resume sub-agents. Keep one active
feature family, one short progress record and one evidence directory. Use source
review, static/Python checks and focused Rust behavior tests during development.
The wrapper's `-FocusedTests` mode selects one explicit library/integration target;
library runs require a module/test filter. Editor builds and broad validation use
`-BuildCheckpoint` after implementing the coherent family. Reuse current Cargo
artifacts and the editor for harness-only changes; never copy executables or clear
useful caches between focused runs. After two similar edit/tool failures, inspect
current state and isolate the cause. Use the current status table in
[AgentTexturing-progress.md](../../AgentTexturing-progress.md). Follow the
compact profiles, isolated test storage and cache limits in
[the verification guide](../../CodingGuidelines.md#verification).

Finish current stabilization acceptance, then deliver stencil/projection and
smudge/blur/composite-clone batches. Continue surface-wrap quality and the other
milestones without making wrap a prerequisite for unrelated tools. All 79 audit
entries remain in scope. Infrastructure work must address a demonstrated blocker.
Report working native/CLI actions and remaining gaps every 60–90 minutes;
reassess an investigation after 30 minutes without concrete progress. Preserve
revision/history, cancellation, deterministic replay and compatibility gates.

### Remaining execution order (2026-11-16)

Completed functional batch: **L15 project-wide image resource updates**. Focused,
shared-state and native/reopen acceptance passes at the 2026-11-17 checkpoint;
remaining production gates are explicit in the current status table. The design
below remains the accepted L15 contract. Embedded image
bytes remain authoritative and portable. Add a typed Rust dependency visitor
covering projection images, masks, brush alphas and captured projector/stencil
bindings across sets and recorded strokes. Plan/read interfaces page stable
set/layer targets and usage locations; replacement validates images and candidate
bindings before one revision/history commit. Preserve immutable material-sampling
captures, geometry, stroke samples/seeds, physical height and normal conventions.
Track optional workspace-relative or qualified-library source descriptors, with
explicit changed/missing/unchanged checks. Retain workspace containment and library
manifest/trust validation; checking never updates artwork automatically. Missing
external sources must not break embedded replay. Use existing cancellable jobs/
preparation, native selected Layer Properties and shared CLI/SDK/MCP contracts.
Queue domain/session/archive/transport regressions, update affected guidance and
installed usage references, then validate the completed batch. Editor builds wait
for the checkpoint; no helper apps or executable copies. Focused Rust tests are
permitted by the current delivery policy. This is the already-approved L15 entry; other
selection/mask entries remain in scope and M03 still follows baking.

M02 functional checkpoint: native rectangle/lasso/through selection, selected
mask binding, recovery and actual preparation cancellation pass. CLI/MCP exact
candidate opacity, receipts/conflicts, one Undo and nine-map reopen equality pass.
The broad suite ran once; three harness issues pass focused corrections without
repeating unchanged shader matrices. Preparation scratch still bounds exact
opacity. Performance, hardware, artist and full-roadmap acceptance remain open.
Evidence: `outputs/artist-agent-screen-selection-20261116-01/progress.md`.

Implemented selection slice: **M02 screen-area selection**. M01 polygon loops and
M03–M09 remain in scope; M03 still follows baking. Implement rectangle/lasso
geometry in a Rust domain module, strict captured camera/viewport settings,
visible-only or through selection, material scope and optional opacity handling.
Use homogeneous clipping, pixel-centre coverage, deterministic depth ties,
bounded allocation/raster work and cancellation. Resolve the intent to ordinary
saved triangle IDs on the existing prepared-authoring worker before mutation;
the saved project does not depend on the original camera or screen resolution.
Layer Properties owns the tool controls and Apply/Cancel; the viewport provides
the drag/overlay. Apply creates a named selection and binds the selected layer
mask in one existing transaction, preserving image/stroke mask inputs. SDK/CLI/MCP
use the same intent and revision/history guards. Keep authored geometry/pixels
unchanged until Apply. Queue independent clipping/occlusion/opacity/tie/selection
fixtures first, then shared preparation/contracts, native controls, guidance/skill
updates and source checks. Because this changes prepared authored transactions,
run the full required compiled checkpoint only once the slice is implemented;
include real native/CLI/MCP, cancellation/conflicts, undo/reopen and export proof.
These are implementation decisions within the approved scope, not a new approval
gate or a reduction of the 79-entry/reference/acceptance outcome.

Continue the full scope, easiest first within dependencies:

1. D10 selected sets/maps and per-set export overrides (functionally verified), then D07–D09
   output templates, formats and semantic padding in one delivery batch.
2. M01–M09 selection/mask tools (M03 follows baking), L06–L07/L10–L13/L15
   reusable stacks, channel mixing, filters and resource replacement.
3. P01–P09 editable paths, ribbons, surface fills and symmetry; complete B05/A05
   surface wrap/occlusion quality alongside these geometry tools.
4. L01–L04/L08–L09/L14 projections, material graphs, dependencies/instances and
   semantic channels; K01–K09/L05/M03 baking, generators and ID selection.
5. D04–D06/D11–D13 color/HDR/material presentation; K10–K12/D01–D03 unwrap,
   interchange, mesh reprojection and streamed UDIMs.
6. Finish A02–A06 parity, hardware, performance, adversarial and downstream
   gates and all original reference/artwork deliverables. These gates remain
   open throughout implementation; no batch stands in for whole-plan acceptance.

D10 design: additive `texture_sets`, `maps` and `set_overrides` export arguments;
omission preserves all sets/nine maps. A set override can replace resolution,
precision and map selection. Validate selections before job submission, evaluate
only chosen sets and encode only chosen outputs. Keep complete mesh geometry;
MTL/manifest reference only written maps. Native Export exposes the same shared
request. Partial Unity deliveries retain unexported material slots and use shader
defaults for omitted maps. Export options never edit authored data/history.
Modules: Rust asset export/planning, shared session/schema/contracts, native
export controls, thin Python adapter and Unity manifest consumer. Verify empty,
duplicate/unknown/deselected targets, precedence, non-square dimensions, PNG
precision, packed-map dependencies, legacy byte equality, atomic publication,
revision guards and actual native/CLI/MCP use.
Ruling: queue Rust runtime regressions during development and run them at the
completed-batch checkpoint, per the user's explicit no-development-binaries rule.
Ruling: select runtime checks by changed ownership/dependencies, following the
updated verification guide. D10's current full suite is retained. Its long
unchanged-shader cases demonstrate why the next export-only batch should share
one focused checkpoint. Full cross-cutting and final combined acceptance remain
required; a targeted pass must never be described as a whole-suite pass.

### D07–D09 delivery batch (active)

2026-11-16 checkpoint: shared export/template/plan contracts and native controls
are implemented. Focused Rust, SDK/MCP/CLI, native packing/publication/recovery,
save/reopen, old-default PNG, independent PSD/raster and padding-oracle checks
pass. Native OS template file dialogs remain unverified because the automation
inventory did not expose the isolated window. Photoshop, licensed Unity,
reference-machine and artist acceptance remain open. Keep this remaining
acceptance visible while progressing through the full execution order; this
checkpoint does not complete the 79-entry roadmap or original artwork work.
Evidence: `outputs/artist-agent-delivery-20261116-01/progress.md`.

Artist result: export reusable channel-packed outputs with deliberate names,
PNG/TGA/TIFF/JPEG or a layered PSD map container, and configurable UV-border
padding. Keep export configuration outside authored layers/history. Default
requests retain the D10 nine-PNG output and bytes. Implement in Rust export
domain modules; session, native, Python/CLI/MCP adapt one validated job plan.

Design decisions for this approved scope:
- Versioned templates have stable output keys, display labels, component sources
  (channel/component, normalized physical height, constants), inversion, semantic
  kind, optional format/precision and a safe filename pattern. Existing `maps`
  keys retain their spelling; custom keys extend the selection. Per-set overrides
  retain precedence. Validate keys, source semantics, case/name collisions,
  reserved/traversing filenames and codec constraints before GPU/output work.
- JSON templates are portable data with native save/load and shared CLI/SDK/MCP
  file/inline use. Native controls edit map names and R/G/B/A sources directly;
  raw JSON is not the normal workflow. Manifests describe actual files, packing,
  precision, normal convention, height range and usable engine bindings.
- TIFF preserves 8/16-bit samples. TGA/JPEG are 8-bit. Default alpha/height outputs
  retain lossless PNG when the requested codec cannot preserve their structure;
  explicit incompatible per-output settings fail, never quantize silently. JPEG
  is labelled lossy. PSD is a map container with named layers and explicit depth,
  not a recreation of the authored material stack or an SBSAR substitute.
- Padding uses rasterized UV coverage for the exported material and a deterministic
  exact nearest-source Euclidean field. Disabled, finite dilation width and
  infinite dilation are export-only choices. Copy the same source texel across
  aligned channels; preserve interior pixels, transparency, normals and metres.
  No wrapped borders, opacity-as-coverage shortcut or authored pixel mutation.
- Stream PSD rows/sections rather than creating an extra whole-document bitmap.
  Keep cancellation, bounded raster/allocation work and atomic fresh-name staging.

Sequence: queued independent packing/codec/padding regressions, domain modules,
shared job/metadata integration, native controls and template portability, thin
SDK/API/usage updates, metadata/Python checks, then one focused compiled/native
checkpoint. Full-suite reruns follow the dependency rules above. Native/CLI/MCP,
save/reopen, old-default byte equality, adversarial padding fixtures and an
independent PSD reader are required; artist and downstream host approval remain
separate. PSD format reference: [Adobe File Formats Specification](https://www.adobe.com/devnet-apps/photoshop/fileformatashtml/).

### Original foundation work packages

1. Resident evaluation and direct native GPU consumption: continue existing
   performance plan tasks 3–5, preserving the reference evaluator and public
   sample/export contracts. Introduce no authored schema changes here.
2. Atomic transaction aliases and non-mutating preflight, strict shared schema
   validation, discoverability and corresponding session/SDK/MCP regressions.
3. Persistent JSONL CLI and bounded client-side waits, keeping one-shot behavior.
4. Shared library discovery, versioned public feature metadata and compact
   observations. Continue the remaining milestone-0 tasks after integration.

No milestone is complete merely because an individual work package passes.
