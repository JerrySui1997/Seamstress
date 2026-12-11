# Seamstress architecture

UV Projection conversion is an atomic prepared edit that preserves layer identity
and stores an optional `PaintBase` on the Paint operation. Its immutable embedded
sources and placement define a raster at the captured authored resolution. The
material shader evaluates its texels on demand and interpolates that grid for
other sizes, avoiding full float copies of large atlases. Ordinary replay, clone
prefix replay and raw paint tiles share the same starting pixels. Mask, effects
and stack mixing remain downstream. Source inventory, presets, history and cache
identity include the fixed bindings. Resource replacement skips them. A nonempty
Paint base requires archive v10.

`asset::object_projection` owns authored object-planar/triplanar frames and
explicit physical Height transfer on the existing Projection operation. Omitted
UV mapping preserves its old serialization/evaluation; stored object modes use
the shared v9 archive boundary. The material compiler adds a bounded cancellable
original-vertex tangent table and frame descriptors to its existing data buffer,
without changing legacy triangle/node strides. The same GPU interpreter samples
all channels at aligned chart coordinates, filters object-source alpha coverage,
reorients normal detail onto smooth
surface normals, blends in object space and returns the actual UV tangent frame.
Height-derived normals use that frame's physical metric for object-mode Height.
Typed image visitors, operation equality, ordinary history/scratch accounting and
shared mutation/preparation paths remain authoritative.
Selected native material placement is an instance/revision-bound unapplied draft.
Properties and view-only handles edit it; Apply submits the existing layer update.
Per-channel image import reuses the prepared completion path and checks revision,
selection and the captured draft before binding. CLI/SDK pass the same stored
operation; they do not implicitly consume native drafts. Projection still writes
the UV atlas, so overlapping texels remain an explicit geometry limitation.

`asset::protection` owns transient protection settings and immutable evaluator-2
stroke snapshots. Selected faces, bitmap red-channel coverage/inversion and
excluded parts/faces remain separate from the persistent layer mask. Session
brush drafts are target/generation-bound; native guards carry small settings to
the existing preparation worker. Compact API `protection_settings` resolves on
that same worker, after transaction aliases, without changing native drafts.
Public protection-draft setters check pending input at command ingress. Native
controls cancel drawing before updating the bound draft; their own control click
can remain reserved until the UI frame ends.
Captured data participates in history/scratch accounting, dirty comparison, raw
paint cache identity and the typed image-resource visitor. Missing source
selections cannot change prior snapshots. Captured protection requires archive
v6 so older readers cannot silently discard it. Material-sampling captures are not
bitmap masks. No separate worker registry or Python processing engine is added.

`asset::polygon_loop` retains bounded source-face identity from OBJ alongside
unchanged triangulation. Optional immutable topology requires archive v6 and is
covered by mesh identity/history accounting; absent metadata keeps old identity
and archive-v4 eligibility. Loop resolution uses a bounded cancellable edge
index, stops at boundaries/non-quads and rejects ambiguous/non-manifold edges.
The shared prepared selection path converts explicit or captured-screen seeds
to ordinary saved face IDs. Native selection drafts retain camera, viewport and
visibility bindings. View-only part/face filters are shared by rendering,
CPU picking and screen selection; they never remove authored/exported geometry.

`asset::polygroups` uses saved selections as face membership. The mesh renderer
maps triangle IDs to review colours, with shared colours for unassigned faces
and overlaps. The preview and observation legend derive from the same selection
IDs. Changes to names or membership use session edits and preserve mask bindings.

`asset::polygroup_split` resolves a connected edge cut within a saved selection.
It uses retained source polygon sides when possible and runs geometry picking,
routing and face connectivity tests on the prepared mutation worker. The shared
session commits both selection masks in one revision and one history entry.


`asset::resources` owns the typed authored-image dependency visitor, bounded
usage pages and isolated replacement candidates. It covers layer projections,
mask images, content/mask brush alphas and captured projector/stencil bindings;
immutable composited-material captures remain separate. Optional
`AssetProject.resource_sources` records workspace-relative/qualified-library
source descriptions, keyed by embedded image hash. Embedded bytes remain the
authority; validation/reopen does not read external sources. Empty source metadata
retains the old representation/archive-v4 eligibility; tracked sources require
archive v5. Candidate scratch accounting includes these copied metadata fields.
The session resource-update adapter resolves validated workspace/library sources,
streams source checks and coordinates isolated candidates. Shared commands run
on the existing prepared-authoring service with revision/receipt/cancel guards;
only replacement and source removal are transaction members. Source metadata
participates in authored equality/history accounting without dirtying material
pixels. Candidate admission covers replacement clone peaks. Native selected-layer
resource pages/checks are revision/selection-bound drafts; transient next-stroke
tools remain independent. Functional/runtime/native evidence and remaining
large-input, hardware and artist gates are tracked in AgentTexturing-progress.md;
compilation alone never establishes those results.

`asset::sampling` owns immutable clone-below/blur/smudge source captures, bounded
UV rectangles, lossless float resources and UV-island arc metadata. The session's
existing preparation worker captures a revision-bound candidate prefix with the
GPU evaluator, then validates and accepts resources plus stroke as one history
entry. Native and explicit API/CLI paths use this helper; transaction members
capture after prior aliased members. `evaluate_source_window` retains authored
resolution, reads selected channels/rectangle and disables height-derived normals
for raw source capture; ordinary preview/export evaluation keeps its normal path.
`Stroke.sampling` is optional evaluator-2 metadata; old JSON omits it. The GPU
stroke layout gains a matching source header, with no changes to legacy stroke
expressions. Captured resource bytes participate in dirty/cache identity and
history accounting. `brush_tools` owns independent transient sampling drafts;
presets preserve these and project reopen resets them.

`asset::projector` owns captured camera placement, stencil coverage contracts and
bounded off-thread thumbnail decoding. Optional `Stroke.projector` adds evaluator-2
metadata without changing legacy serialization. Its image
resources and captures participate in raw paint cache identities and dirty channel
tracking. `session::brush_tools` owns a target-local transient projector draft,
independent of portable brush presets. Native Layer Properties and
`paint.projector.set` update that same generation-guarded draft; gestures embed
the capture before shared document mutation. View-only overlays never author
pixels. One preview worker survives document resets, cancels stale work and
accepts results only for the current document/source identity.

`asset::sampling` owns immutable material-prefix snapshots, conservative source
rectangles, float resource encoding and UV arc knots for blur/smudge/clone-below.
The existing preparation worker captures via the GPU evaluator's bounded,
authored-resolution readback window, omitting height-derived normals. It adds
resources and stroke to the same revision-bound candidate; history, cancellation
and stale acceptance remain session-owned. The GPU stroke layout adds a source
header pointer; absent sampling retains old semantics. Cache identity includes
capture metadata and actual resource bytes. Transaction preparation occurs after
alias resolution against preceding candidate edits. CLI and Python remain adapters.

This guide describes the source layout updated on 2026-11-16 and the boundaries
new work should preserve. Seamstress is the native application and the workspace.
The executable and Cargo package use `texture-workshop` for compatibility.
It is one Rust crate with a small Python SDK. This guide
does not propose a rewrite, a new service or a crate split. The rules below are
review conventions, not an automatically enforced dependency graph.

For the development workflow, see [CodingGuidelines.md](CodingGuidelines.md).
For wire formats and scripting examples, see [API.md](../API.md).

The Windows Blender link uses the native session for pairing, subscription and mesh transfer. `app::live_frames` captures immutable editor inputs, and a worker reuses the Rust material evaluator to produce unlit texture channels. `app::blender_link` owns the subscriber lease, bounded shared mappings and sequence checks. Its gesture preview uses an isolated candidate project. The add-on updates Blender image data on Blender's main thread and retains completed images for scene saves. See [Blender Live Link](BlenderLiveLink.md).

`asset::export::selection` resolves selected sets, portable output definitions,
safe file names, formats, precision and padding before job/GPU work. `template`
owns bounded JSON persistence and component semantics; its sampler is shared by
raster packing, metadata and PSD rows. `padding` computes material UV coverage
and an exact deterministic nearest-source field; `delivery` modifies only the
job-owned evaluated maps and publishes files inside the existing staging area.
`codecs` bounds/cancels integer raster encoding; `psd` streams map layers without
another document-sized bitmap. Existing fresh-name publication, worker ownership
and authored history paths remain unchanged. `session::exporting` supplies
GPU-free paged plans and template file adapters, while native Export and the
CLI and Python adapters share these contracts. Export drafts/templates are job
configuration, never document layer effects or preview preferences. Manifest
output records carry actual files, semantic bindings and normal/height metadata;
Unity consumes them with fixed-name fallback for older v1 manifests.

`asset::procedural_alpha` owns bounded scalar graph validation, CPU reference
sampling and GPU instruction encoding. The evaluator applies it in brush
coverage and admits graph cost per stamp visit. Optional Brush metadata leaves
old serialization and shader expressions intact. `asset::particles` owns fixed
step surface simulation, topology traversal, capacity permits and cancellation;
`brush_geometry` compiles its saved independent dabs. The existing preparation
worker resolves particle intents before atomic session mutation, with the same
revision/binding/history rules as stabilization and sampling. Replay consumes
captures rather than rerunning physics. Target-local `brush_tools` drafts and
preset-v4 envelopes carry both settings; `paint.tool.set` is a guarded transient
adapter. The CLI and Python SDK delegate graph and particle operations to Rust.

## Runtime and data flow

```mermaid
flowchart TD
    Native[Native egui controls] --> App[Workbench UI coordination]
    CLI[CLI client] --> Bridge
    Serve[Unattended host] --> Session[EditorSession]
    Python[Python Client] --> Bridge[Authenticated loopback bridge]
    Bridge --> App
    Bridge --> Serve
    App --> Session
    Session --> Doc[Document snapshot]
    Doc --> Asset[AssetWorker and GPU material evaluator]
    Doc --> Preview[PreviewWorker and Evaluator]
    Doc --> Recon[ReconstructionWorker]
    Recon --> Accept[Validate result identity and binding]
    Accept --> App
    Preview --> Evaluation[Full-resolution evaluation and material maps]
    Evaluation --> Display[Presentation workers and GPU preview]
    Evaluation --> Export[Background export jobs]
```

The arrows show runtime flow, not Rust imports. Some shared types currently cross
logical boundaries: `document.rs` refers to reconstruction and material types,
and reconstruction/export helpers use embedded assets. Do not describe the crate
as already having isolated domain, adapter and UI packages.

1. `main.rs` resolves startup arguments, configures settings, starts the bridge and
   runs `Workbench` or dispatches CLI client and unattended host commands.
2. Native controls and bridge requests edit the same live document. The bridge
   queues requests; the app handles them on its owner thread. It does not let a
   socket thread mutate UI state directly.
3. `EditorSession` owns the document, history, revision, CPU worker and export
   jobs. Its validated asset mutation dispatcher serves native and unattended
   hosts. `Workbench` retains legacy tile/reconstruction coordination while the
   extraction proceeds. Workers operate on captured inputs.
4. A completed worker result becomes visible only after its identity and current
   bindings are checked. Presentation then prepares display data separately.
5. Exports use the accepted evaluation/material pipeline. Export jobs capture their
   source revision and finish during normal application shutdown.

The asset workspace's **Ask Codex** panel holds its link, draft, and transcript
in native UI state. On Send, Workbench reads the live texture set, layer, and
polygroup and passes a bounded text snapshot to a background worker. The worker
uses the installed Codex CLI queue and reads saved history over app-server
stdio. Codex owns chat permissions and history. The panel has no editor
mutation path and receives no authenticated editor bridge descriptor.

## Module ownership

| Area | Existing code | Responsibility |
| --- | --- | --- |
| Entry points | `src/main.rs`, `src/lib.rs`, `src/cli.rs` | Native startup, unattended host, structured CLI and public modules. |
| Shared session | `src/session.rs`, `src/session/commands.rs`, `src/session/schema.rs`, `src/session/contracts.rs` | Revision/history ownership, asset mutation validation, receipts, project ownership and command schemas. Discovery enriches copies with output/default/unit/availability metadata; raw schemas and dispatch retain validation/default ownership. |
| Asset texturing | `src/asset/` | Mesh-bound projects, import, portable archives, GPU material evaluation, asynchronous acceptance and engine exports. |
| Authored document | `src/document.rs`, `src/history.rs`, `src/presets.rs` | Assets, layers, operations, IDs, validation, compatibility, undo/redo and preset construction. |
| Pixel algorithms | `src/pixels.rs`, `src/alignment.rs`, `src/cuts.rs`, `src/smooth.rs`, `src/stochastic.rs`, `src/diagnostics.rs` | Image storage, map semantics, transforms, seam operations and diagnostics. |
| Asset geometry | `src/asset/geometry.rs`, `src/asset/brush_geometry.rs` | Pure camera/ray/projection math, validated brush frames, finite stamp planning, conservative bounds and cancellable staging permits. |
| Stack evaluation | `src/engine.rs`, `src/worker.rs` | Ordered evaluation, invalidation, reuse/retention and background preview work. |
| Reconstruction model | `src/reconstruction/mod.rs`, `graph.rs` | Settings, piece/group identities, graph editing, branches and bundle types. |
| Reconstruction computation | `src/reconstruction/analysis.rs`, `structure.rs`, `relief.rs`, `lines.rs`, `repair.rs`, `surface.rs` | Inference, geometry, line extraction, repairs and representative surfaces. |
| Reconstruction execution | `src/reconstruction/runtime.rs`, `stack.rs`, `export.rs` | Cancellable jobs, aligned downstream transforms, accepted stored maps and bundle export. |
| Editor coordination | `src/app.rs`, `src/app/agent.rs`, `reconstruction_jobs.rs`, `transfers.rs` | Live mutations, API dispatch, worker acceptance, file transfer and export coordination. |
| Native interface | `src/app/workspace.rs`, `reconstruction_ui.rs`, `reconstruction_artist.rs`, `surface_ui.rs`, `asset_ui.rs`, `settings_ui.rs`, `icons.rs` | Widgets, selection, navigation, drafts and native input. |
| Presentation | `src/presentation.rs`, `src/preview.rs`, `src/app/material_view.rs`, `material.wgsl`, `material_mips.wgsl`, `src/gpu.rs`, `src/reconstruction/surface_view.rs` | Display preparation, material slots, GPU shading and relief viewing. |
| Preferences and storage | `src/settings.rs`, `storage.rs`, `recovery.rs`, `local_logs.rs`, `src/app/preferences.rs` | Per-user settings, owned scratch data, recovery, diagnostics and lifecycle coordination. |
| External adapters | `src/bridge.rs`, `src/cli.rs`, `python/texture_workshop/client.py` | Authenticated transport, CLI discovery/execution and SDK convenience methods. |
| Optional effects | `src/extensions.rs`, `python/texture_workshop/effects.py`, `extensions/` | Discovery, explicit trust, subprocess execution and the effect contract. |
| Verification/research | `tests/`, `examples/`, `tools/`, `outputs/` | Regressions, studies, reports and generated evidence. Production behavior belongs in `src/`. |

Paths shortened inside a row are relative to that row's named directory.

`src/library.rs` provides bounded native discovery from live generic/alpha pack
manifests and resolves selected images for guarded session import. Pack data
never grants execution or outside-pack paths. The standalone compatibility helper
remains available:

`tools/asset_library.py` provides read-only authoring-asset discovery from live
pack manifests under `assets/`; [AssetLibrary.md](AssetLibrary.md) defines its
metadata format and selection workflow. It does not own editor state, process
pixels or import resources. Selected inputs still use the shared session's
validated image-import and paint commands.
`src/recipe.rs` owns resolved built-in companion-map replay; `src/jobs.rs` owns
background export status/lifetime. Neither should become a second editor model.

Interactive asset evaluation publishes immutable revision/generation-bound
canonical RGBA32Float textures and worker-produced linear RGBA16Float display/mip
views. The native renderer borrows these views directly. Legacy CPU evaluation
remains the independent replay/export path. Resident snapshots, compiled inputs
and readback batches use bounded ledgers; these do not establish total process
or adapter performance acceptance.

The worker's transactional `ResidentPreviewCache` retains a source-project and
complete resident result together. Each request publishes a new revision and
generation wrapper. Clean channels share immutable canonical/display/mip views;
dirty channels receive fresh storage, optionally seeded by a GPU copy before
localized writes. Canonical plus display/mip permits belong to each channel,
with aggregate preflight, so shared channels retain their actual allocation
charge. Opacity transparency metadata follows its channel. Failed/cancelled work
does not replace the cache baseline; losing the asset resets it. Public full
evaluation remains stateless.

The shared dirty planner compares borrowed data with bounded cancellation checks.
Its Height requirement matches the compiled legacy predicate. A transition in
that global normal-finalization requirement invalidates Normal fully, including
texels outside a newly added/removed Height stroke. Other existing conservative
mask/resource/geometry/order invalidation remains in place.

`asset::evaluator::layer_tiles` owns a separately bounded 1 GiB LRU of raw paint
source tiles plus composition scratch. Keys include actual mesh/resource inputs,
set/layer identity, resolution, paint operation, channel and tile coordinates.
Visibility, opacity, masks and group composition remain outside cached sources.
Producer/consumer submissions finish before admission can retire storage. Normal
and Height retain reference replay; whole-operation invalidation remains
conservative rather than claiming small-stroke footprint caching.

`asset::evaluator::warm_batches` records warm source copies, composition and
output copies with immutable per-tile uniform slots on the existing layout.
Batches bound tiles, parameter bytes, copy commands and estimated shader work,
including geometry/alpha work in cloned masks. A cache read lease and transient
charges survive queue completion; cold misses flush before admission/eviction.
Cancellable encoding finishes before uploading parameters. Rejected submissions
drain pending uploads and fence successful work before retirement. Normal/Height,
cold producers and over-budget work retain the scalar route.

`asset::evaluator::pipelines` lazily owns at most four compiled material pipeline
variants. Feature selection uses all compiled content/mask strokes, geometric
selections and Height metrics. Clone-bearing programs retain the complete general
interpreter context to preserve optimized canonical floats. Other variants prune
unused paint/clone/surface/height work. The fixed binding layout is shared across
variants; frozen-reference tests retain their old layout explicitly. Compilation
stays on the worker and checks cancellation before and after the synchronous
driver call. Per-stage tracing separates actual module/pipeline work from lazy
evaluator construction. Construction alone no longer means shader-ready.
Clone-prefix replay reuses invocation-private frames across sequential calls,
initializing the root frame at entry and each child frame on push. Explicit
bilinear mesh-map taps preserve weighted coverage and avoid indexable sampler
temporaries. These choices bound register duplication in the Windows FXC path
when spatial filters, clone replay, mesh masks and object projection compose.

`src/session/observations.rs` captures immutable project/material bindings and
defers sampling, diagnostics and rendered picks off the owner thread. Responses
retain their wire shapes and captured revision when later edits advance the
document. Completion and receipt bookkeeping occur on the owner. The loopback
bridge bounds concurrent connections while document mutation remains serialized.
Native UV/pick/color observations are separate derived presentation work and
reject stale revision/selection results.

Brush evaluator v1 retains legacy coupling and seed order. Evaluator v2 records
independent size/flow pressure responses and direction/flow/position dynamics on
each stroke. Radius and flow use separate GPU stamp metadata, including spatial
index and dirty-tile footprints. Default brush dynamics serialize compactly;
non-default dynamics require v2. Source polygons/protection select archive v6;
otherwise v2 paint/mask data or tracked sources select v5. Legacy-only saves
remain v4; all three archive versions validate when opened.

Configurable surface reach is a strict evaluator-v2 `SurfaceBrush` path, owned by
the recorded stroke. It stores component, normal-dot and radius-relative depth
limits. Legacy `Surface` keeps its fixed predicate for both evaluator versions.
The compiled aligned reach block drives the same paint/erase/clone/mask coverage;
incremental invalidation conservatively includes depth and scatter. Native
per-layer tool drafts stay transient. An immutable gesture binding captures those
drafts, target and revision before immediate or deferred picking; successful
document replacement clears all project-bound drafts and gestures. Neither
inspector drawing nor presentation-camera changes rewrite saved reach.

`asset::geometry` owns GPU/UI-independent Camera validation, ray and projection
math; `asset::render::Camera` remains a re-export. `brush_geometry` plans strict
evaluator-v2 `SurfaceBrushFrame` strokes off the owner thread. New stamps carry
the old four-vec4 prefix plus plane rows/depth (112-byte stride); old paths keep
their arithmetic and zero extension fields. Source normals drive angle culling,
while selected plane normals drive depth. Actual planned bounds feed conservative
dirty/channel invalidation and Height-derived Normal dependencies.

`asset::surface_walk` owns the existing manifold edge adjacency and f64 surface
traversal, with a thin particle-settings adapter in `particles::topology`.
Position welding remains partitioned by part/material; nonmanifold and outer
edges are boundaries. Optional traced crossings expose both seam-side anchors
and the existing edge rotation for curve chart transport. Ordinary particle
walking creates no trace data and retains its arithmetic, admission and 32-edge
limit. Traced callers admit their own output storage and discard partial motion
after rejection; geometric walking is not an authored document transaction.

`brush_geometry::metric` owns Viewport/Texture sizing. Viewport uses captured
camera forward depth and logical viewport height. Texture projects the source
triangle's full UV derivative metric at the saved reference resolution into the
selected plane. Endpoint covariance, minimal tangent-frame transport, symmetric
square root and inversion use f64; singular or squared-axis condition above
1e12 rejects. Compiled f32 rows/bounds are checked before dispatch. Metric anchors
and scratch participate in the existing staging reservation.

The Object planner retains its original emission/distance arithmetic. The new
units carry dimensionless remaining phase across segments, using the smaller
endpoint minimum world semiaxis for that segment's step. Covariances are
transported into each actual emitted frame before interpolation and square root;
alpha orientation stays attached to that emitted frame. Existing GPU plane rows
and conservative footprint bounds consume the resulting ellipse, including
scatter and largest-semiaxis reach depth. This adds no renderer-owned metric or
adapter processing engine.

Frame planning reserves a separate aggregate 512 MiB CPU staging budget before
allocations, covering live planned/converted stamp capacities and bounded scratch.
Permits follow Program lifetime and release on cancellation/error/retirement.
Optional dirty metadata above 64 MiB falls back to full affected-channel
invalidation. These internal limits are not total process/adapter memory claims.
Owner preflight checks cheap source/count/anchor metrics; positive intermediate
numeric failure is worker-owned and preserves the last accepted image while
marking current readiness/error. Never serve stale maps as current observations
or exports. Distant disconnected jumps can conservatively exceed the stamp bound.

`asset::stabilization` owns strict resolved-dab paths, canonical quarter-unit
filtering, fixed screen spacing, raw generation and resolved import validation.
`asset::picking` owns immutable CPU picking snapshots; render preserves its old
re-exports. Saved dabs are authoritative and emit once through the existing v2
dynamics and metric compiler. Provenance never certifies historical visibility.
Default-Off tags retain their old planners and arithmetic.

`asset::selection` owns bounded homogeneous clipping, scanline region coverage,
depth/opacity resolution and stable face IDs for rectangle/lasso selection.
`session::screen_selection` resolves captured intents on the existing prepared
authoring worker against its transaction candidate. Exact authored-resolution
opacity uses the Rust evaluator with bounded readback windows and scratch
permits. Saved selections keep the existing mesh hash and triangle IDs; no new
project representation or second camera authority is introduced. Native Layer
Properties owns controls/Apply; the viewport supplies an uncommitted draft.
Apply uses the shared selection-create/mask-patch transaction; CLI/SDK share
the same intent, guards, cancellation, history and validation.

Native mask controls submit a typed selection/image/inversion patch alongside
other layer changes. The worker merges it into the captured candidate while
preserving recorded mask stroke arrays. Public `asset.layer.mask.update` exposes
metadata-only edits with omission-preserves/null-clears semantics; it does not
change `asset.layer.update` full-mask replacement semantics. Native pending
properties show Finishing until guarded publication/retirement.

`session::stabilized_paint` prepares captured candidates and history off owner,
then publishes only after current revision/document/resource/target guards.
Authenticated bridge connection threads compute normalized request identity and
resolved-route hints before enqueueing. Owner admission uses those scalar typed
fields; full schema/domain validation remains on the worker. Internal metadata
is absent from public JSON. This avoids hashing or recursively scanning raw/dab
arrays in the editor's admission path. Existing decoded ingress storage remains
the separately disclosed transport bucket below.
Native publication additionally follows current-frame canvas/tool/selection/
view/DPI/origin validation; generic polling stages native results only.
Cancellation keeps reservations and captured leases until actual retirement.
The dedicated preparation service is separate from export jobs and preset I/O.
It bounds accepted work to one preparation and 32 same-ID waiters per session,
with a 120-second admission deadline, up to 64 scalar summaries and 512 receipts.
Unique prepared reply/error bodies share immutable ownership through cached
receipts and queued replies. Each dynamic payload and its prepaid intrusive
retirement node remain charged to the 64 MiB preparation ledger until both are
destroyed off owner; final Arc release alone does not release that charge.
The final Arc drop performs only a short mutex-protected O(1) head splice into
the already allocated node, with no owner allocation or queue-capacity wait.
The disposal worker releases the mutex before destroying payloads; this uses
synchronization and makes no lock-free claim. The process-fixed disposal worker
and queue header are service control overhead, separate from dynamic reply
ownership. A separate 16 MiB terminal-receipt byte cap can evict
receipts before the count limit. Actual hosts serialize shared bodies by
reference rather than cloning a JSON body for each waiter. RPC connection/wire
buffers remain a distinct bounded transport bucket (16 connections, 4 MB wire
messages). Incoming retirement nodes and completion flags belong to existing
transport ingress, separate from preparation; each connection retains its slot
through incoming parameter cleanup. Existing decoded pre-admission JSON DOM storage is a separate
transport-ingress bucket whose heap size can exceed the encoded wire length.
The admitted JSON capacities are charged to preparation without retaining a
duplicate request body. Byte-bounded ingress and total-process RAM acceptance
remain open under A04; none of these limits establishes a 64 MiB RSS guarantee.
Persistent control metadata uses separate bounded storage: 4096 generated
digests, 64 scalar API summaries and 64 native terminal scalar records, with
bounded identity/hash/method/phase fields. Raw arrays, frames and full error or
result bodies do not belong in that bucket. Shared error/reply bodies retain
their preparation charge through their last terminal/cache/queued owner and
subsequent off-owner payload/node destruction. Session close immediately drains
preparation workers and their source resources, then queued body destruction.
External queued replies keep their own charge until their actual cleanup;
session closure does not revoke external ownership.
Active provenance copies and generated metadata remain charged until retirement;
publication may transfer their bounded persistent fields to session control.
The existing 9-second RPC expiry does not cancel accepted work or change its
fixed 120-second operation deadline. Prepared-file input binds
exact bytes by caller-supplied SHA-256 and one bounded worker read.
Archive opens always decode/validate off owner, preserving existing public
fields and writer/saved-hash behavior. Optional unidentified legacy opens cancel
when their sole RPC expires before publication; explicit identities recover
through the accepted-operation policy. Resource/preset-alpha imports on resolved
documents also prepare complete candidates off owner. Ordinary native gestures
use the same guarded prepared publication without changing Off stroke semantics.
Typed native recovery preparation keeps directory leases through retirement,
selected/older snapshot fallback and its existing one-entry history behavior.
The app applies unsaved/recovered-source/runtime/preferences effects only for the
bound successful replacement; recovery paths do not grant writer ownership.

The preview worker owns incremental filter state; `app::paint_tether` converts
bounded native batches and draws only the newest matching scalar follower.
End alone commits the final canonical input endpoint. Ephemeral batch previews
cannot alter authored dab positions. Preparation separately limits 100000 raw
points, 100000 dabs, 200000 aggregate records, 1000000 canonical operations/rays
and 64 MiB aggregate scratch/results, alongside existing staging/GPU ledgers.
These limits do not establish total process memory or artist acceptance.

`app::paint_input` reduces ordered native egui events to bounded begin/sample/end/
cancel actions. Position and normalized pressure travel together through UV input
and deferred surface picks. Contact ownership suppresses duplicate mouse paint;
ordinary mouse samples retain pressure `1`. This is transient input state, separate
from authored stroke pressure and evaluator interpolation. Canvas ownership,
captured camera/rectangle and session target/revision guards prevent input from
crossing windows, geometry frames or document changes. Native `input.send` contact
injection uses this route; it is not a second processing engine or OS automation.

`app::paint_pick` owns one persistent bounded CPU worker for surface-ray batches.
Immutable render picking snapshots retain mesh, material/set lookup and opacity
Arcs, excluding authored layer/resource graphs. The owner preserves FIFO gesture
boundaries and advances remaining bindings only over its own validated commits;
external revisions cancel pending work. Opacity leases remain charged and held
through canceled-worker retirement, including after switching to a tile document.
Read-only native input status distinguishes unfinished input from accepted material
readiness. Default-Off capture retains its authored format and evaluator interpolation.

Native event provenance is captured at the raw-input hook before authenticated
injections are merged with backend input. A bounded transient envelope preserves
origin through a single viewport frame and deferred gestures. There is one input
owner, with origin/device/contact identity separated. Physical focus loss cancels
physical work; injected logical capture does not require OS foreground ownership.
Neither OS nor egui focus is overridden. Unproven provenance remains physical;
revision/frame invalidation discards stale envelopes with the existing input fence.

Common `Workbench::ui` consumes pending native window-size requests before
dispatching to the tile or mesh workspace. Routine one-row status transitions
reserve their normal height so evaluation completion does not resize the canvas
and cancel continuing input. Actual rectangle/camera/density changes retain the
captured-geometry cancellation rules.

## State ownership

Asset export selection lives in `asset::export::ExportSelection`, not in the
document. Its planner resolves unique set/map targets and per-set overrides
before job submission. Export workers capture the revision/project and resolved
options, skip unselected sets and encode only requested files using ordinary
material evaluation (including height-derived normals). Partial manifests declare
only written maps; the complete OBJ retains unexported material slots with no
dangling MTL texture bindings. Native export drafts and CLI and Python adapt this
same contract without changing authored resolution, precision or history.

| State | Authority | Rule |
| --- | --- | --- |
| Portable authored state | `Document` and its layers | Save intent, embedded inputs and supported accepted reconstruction data. |
| Reconstruction layer | That layer's `Operation::Reconstruction { settings, state, sources }` | Each layer owns independent settings, IDs, repairs and maps. |
| Compatibility alias | `Document.reconstruction` | Mirror the active/legacy branch through existing synchronization helpers. Never introduce competing writes. |
| Revision, history and runtime jobs | `EditorSession` | A revision identifies the current authored state. GPU material results carry revision and worker generation. |
| Native selection and navigation | `Workbench` | View state assists the selected effect and commits through the shared session. |
| Evaluation/display caches | Evaluator, workers and presentation/rendering objects | Derived, evictable where allowed, and never a source of new authored intent. |
| Unapplied widget drafts | UI state | Apply through a validated edit; inspector drawing and selection must preserve authored values. |
| User preferences and trust | Settings/runtime extension configuration | Preferences must not silently rewrite project overrides or grant execution trust. |
| Recovery | Recovery subsystem and app lifecycle | Recoverable snapshots stay separate from the saved project and ordinary scratch cleanup. |

Use existing document helpers for reconstruction updates and alias synchronization.
Duplication gets a new layer ID and clears reconstruction state through the
existing implementation; it must not share a mutable accepted result accidentally.
Region and group IDs belong to a reconstruction graph, not a global piece registry.

## Layer effects and Layer Properties

The product convention is **Add Effect / effect browser -> selected stack layer
-> Layer Properties**. Processing features are authored as effects in the ordered
stack. Their configuration lives in **Layer Properties** for that selected
instance. This convention also applies to Reconstruction and representative
surfaces, including analysis, piece/group editing, surface settings and generation.

Each layer stores its own authored parameters in `Operation` or the settings owned
by that operation. A defaults provider or extension manifest can initialize a new
layer, but is not the authority for an existing layer's configuration. Editing
one instance must not change another instance of the same effect. UI drafts and
worker results must remain bound to the intended layer ID.

Creating an effect selects the new layer and opens its properties. Group related
and advanced controls within those properties rather than introducing a separate
top-level feature tab, global configuration toolbar or detached setup workflow.
Viewport tools and overlays may support direct editing while Layer Properties
remains the home for that effect's controls, actions and status. App Settings
owns user-wide preferences; Material preview owns viewing controls.

Reconstruction's detailed editor uses task navigation inside Layer Properties.
`reconstruction_artist.rs` owns the task panes and transient canvas target/source
selection; `surface_ui.rs` owns the shared shape controls and draft actions. Task
selection and drawn selection boxes are view state, not authored project data.
Repair, overlap and piece actions use the existing validated Workbench mutations;
they do not create a second geometry or repair model.

The artist's task and visible result determine the primary controls. Keep useful
defaults and plain visual labels in the main properties; disclose solver details
and raw data progressively within Advanced/diagnostics. The normal workflow must
work without JSON editing. See the
[artist-first UI/UX rules](CodingGuidelines.md#artist-first-ui-and-ux).

Existing legacy labels or alternate entry points do not override this convention.
When adding or revising an effect, follow the
[implementation checklist](CodingGuidelines.md#creating-and-configuring-layer-effects)
and keep the complete creation/configuration path in the main editor.

## Contracts to preserve

### Edits and asynchronous work

- Validate proposed data before changing the document. Native and agent paths
  must provide the same authored semantics, including undo and invalidation.
  Use existing `Workbench` edit methods and `changed(previous)` where appropriate;
  preserve specialized import/load, history and reconstruction acceptance paths.
- API mutations and exports require the current `expected_revision`. A client
  conflict requires a new read and reconciliation. A queued request can expire;
  a disconnected client does not prove its already-started operation was undone.
- Worker generation, document revision, layer/job identity, input hash and stack
  binding serve different purposes. Preserve the relevant checks instead of
  replacing them with a single global ready flag.
- Native shared-history routing retains Redo when its next snapshot restores an
  asset, even after Undo has returned to a legacy tile document. History exposes
  only that constant-time metadata query; revision validation and restoration
  remain on `EditorSession`.
- Reordering, disabling, removing or changing an upstream layer can stale
  reconstruction. Preserve corrected authored IDs until explicit reanalysis;
  do not silently substitute fresh automatic segmentation.
- A completed reconstruction job does not prove the downstream stack is ready.
  SDK material waits and exports must keep checking final stack readiness.
- Keep pixel computation, encoding and heavy display preparation off the UI
  thread. Use cancellable bounded work, captured snapshots and short lock scopes.

### Pixels, geometry and aligned material maps

- Layers evaluate in array order, bottom to top. Each operation uses its input
  layer's pixel coordinates. Crop/warp/reorder changes later coordinate frames.
- Asset paint stores filled UV polygons as version 1 strokes with bounded simple
  vertices. GPU replay evaluates their coverage from vertices; the authoring
  draft is UI state and commits through the same guarded stroke mutation.
- Crop rectangles are `[left, top, right, bottom]` with exclusive right/bottom.
  Their size is `[right-left, bottom-top]`.
- Use `MapKind::Colour`, `Data` and `Normal` deliberately. Colour filtering uses
  the colour-aware helpers; data channels are not gamma-corrected like colour,
  and tangent normals need their normal-aware handling.
- Keep colour, height, normals, lines, masks and labels aligned through supported
  downstream transforms. Categorical IDs need label-specific transformation;
  colour interpolation must not invent piece identities.
- Preserve physical height units, non-square UV scaling and height16 metadata.
  Canonical generated normals use +Y; a requested export flip is a boundary
  conversion. Do not apply relief gain twice through geometry and shading.
- Repeat, mip, grayscale, display limits, lighting and navigation are view state.
  They must not change authored resolution or exports. Use exact evaluation for
  output; do not export a display thumbnail.
- Seeded algorithms must replay deterministically. A resolved recipe records cut
  decisions so companion maps share geometry rather than independently searching.

An enabled Reconstruction operation requires material bundle export; it cannot
be encoded as a shared original-source companion recipe. Python effects likewise
have no declared companion-map replay semantics. Keep these explicit errors.

### Persistence and execution boundaries

- The inspected reader supports project versions 1, 2 and 3, migrating legacy
  reconstruction into stack nodes. Preserve this through compatibility tests.
  Project, recipe, transport, extension and settings versions are separate
  contracts; the package version does not replace any of them.
- Keep portable inputs embedded and checksum-verified. Loading cannot depend on
  the original source file, a cached thumbnail or a report folder still existing.
- Keep Save distinct from fresh-name Save As/export. Preserve existing atomic
  replacement/staged bundle commit, workspace path checks and alias protections.
- Keep the bridge loopback-only and authenticated. Do not widen its filesystem
  permissions from settings or add credentials to diagnostic output.
- Extension subprocesses provide crash isolation, not a security sandbox. Trust
  belongs to the current document/effective discovered paths and must be cleared
  when those paths change or a project is reopened/recovered.
- Cleanup can delete only recognized inactive owned storage after path/link/lock
  checks. Preserve unknown files, live work, projects, exports and recovery.

## Where new work belongs

| Change | Starting point and required connections |
| --- | --- |
| New built-in operation | `document::Operation` and validation, algorithm module, `engine`, effect-browser creation and selected Layer Properties controls, recipe support or explicit rejection, persistence and tests. Add CLI/SDK exposure when it is part of the public workflow. |
| Reconstruction parameter or output | Reconstruction types/validation, hashes/bindings/cache behavior, runtime/generation, stack propagation, export metadata, UI drafts, CLI/SDK contract and old-project defaults. |
| UI control | Relevant `src/app/*_ui.rs` or `workspace.rs`; call a shared edit path. Keep pure calculations in a helper outside the widget body. |
| Automation method | App dispatch plus CLI discovery and SDK wrapper as needed. Preserve validation, revision checks, response bounds and layer targeting. |
| Preference or recovery change | Settings schema/defaults, app preferences, native controls and lifecycle/storage tests. Keep it separate from authored project edits. |
| Experimental algorithm or report | Prototype driver in `examples/`, report tooling in `tools/`, generated evidence in a fresh `outputs/` directory. Promote reusable production computation into `src/` before relying on it in the app. |

Prefer small cohesive modules within the current crate. Extract repeated pure
logic or an expanding orchestration responsibility when a real change needs it;
do not create a generic framework or reorganize unrelated modules preemptively.

## Feature references and quality boundaries

- [Application overview](TextureWorkshop.md) and [API](../API.md).
- [Settings, recovery and storage](Settings.md).
- [Material reconstruction](MaterialReconstruction.md) and
  [independent reconstruction stacks](ReconstructionStack-acceptance.md).
- [Representative surfaces in the main app](SurfaceStack-integration.md).
- [Structural pattern IDs](StructuralPatternIds-design.md).
- [Asset quality validation](AssetValidation.md).

Feature acceptance/progress reports describe particular runs and known limits.
They are not a current pass for later code. Automatic IDs and surface proposals
remain evidence-based inference; tests, seam scores and native screenshots do
not themselves establish artist approval or untested hardware performance.

## Asset projects and GPU execution

`Document.asset` distinguishes mesh-bound version-4 projects from legacy tile
projects. Each texture set owns its bottom-to-top material stack. Mesh identity
binds selections and surface strokes. Embedded images retain checksums and
supplied provenance. Imported geometry uses metres and lower-left UV coordinates.

`EditorSession::edit` validates a cloned candidate before recording one history
entry. Rejected edits preserve IDs, revisions and history. Session-scoped request
receipts recover completed requests without repeating paint. A reused request ID
with different parameters fails. Project openings reset project-scoped history.

`session::brush_tools` owns transient next-stroke brush/reach drafts, bound to
document epoch, texture set, stable Paint layer ID and immutable mesh identity.
Checked global tool generations are never reused after removal/reset. Native
controls and preset apply use that same authority; recorded strokes retain their
own snapshots. Undoing an embedded-alpha import can leave an unavailable draft,
which requires explicit clear/reapply recovery before drawing.

The same authority owns explicit alignment/size units and per-layer remembered
Legacy/Object/Viewport/Texture radii. Settings serialize as an exact legacy shape or strict
explicit union when stabilization is Off; portable envelope v1/v2 matches
that choice. Enabled stabilization adds v3 portable intent, containing separate
UV/screen distances and Finish. Old packs select Off while retaining transient
distance/Finish memories. Dedicated stabilization reset leaves footprint alone. Native mode changes
are deliberate generation-guarded draft edits, never draw-time migrations.
First selecting an explicit plane retains the old native conversion into Object;
first Viewport/Texture selection starts at 16. Reset clears all explicit radius
memories. Portable presets omit captured view/frame/reference context and update
only their chosen unit's radius slot. Existing v1 and Object-v2 bytes stay stable.
Pending picks capture one complete tool snapshot plus camera/logical geometry
and transient density. Binding/generation, target/revision and canvas/DPI changes
cancel stale work. First-hit fixed context is committed once; only acknowledged
own FIFO commits advance queued revision bindings. Native preset selection uses
checked capacity with cancellation/unusable identity on exhaustion, rather than
reusing a saturated token. Density and radius memory never enter authored presets.

`asset::brush_presets` owns strict portable data validation, encoded-alpha
verification and immutable managed pack publication. Its private `path_guard`
contains the narrow platform-specific retained-handle storage machinery.
`session::preset_io` runs bounded cancellable file preparation away from the owner
thread and finalizes through normal session guards/history. It shares request
receipts, permits one active preparation and at most 32 receipt waiters for that
request ID, and rechecks
target/revision/generation/input reservations before apply. Native requests also
capture selection epoch. File operations are excluded from authored transactions.
The native app coordinates raw-input/FIFO/in-flight/retiring-pick and observation
reservations; cancelled workers retain their target/opacity lease until retirement.
CLI/SDK remain adapters to these Rust paths. See
[the pack contract](AssetLibrary.md#portable-brush-packs) for publication limits.

Portable `.twproj` archives contain a manifest and content-addressed mesh/image
resources. Decoding validates names, expanded sizes and checksums without
extracting paths. Windows project leases provide one writer. Replacement saves
check external changes. Legacy tile JSON loading and saving remain supported.
Recovery snapshots embed the asset archive to retain image resources.
Archive manifest object shapes are checked before resource insertion. Reopening
an owned project binds its refreshed save checksum to the same bounded byte buffer
used for successful decoding and keeps the existing ownership handle.

`AssetWorker` coalesces revision snapshots and cancels superseded evaluation. It
accepts complete revision-bound resident materials for interactive use. Legacy
CPU evaluation remains available, with its 512 MiB preview retention bound across
sets. Authoring resolution remains in the project. Export evaluates an immutable
snapshot at the requested resolution and publishes a fresh directory after every
file is complete.

Integer image decoding preserves normalized 8/16-bit samples for 1–4 channels;
PNG encoding retains the selected bit depth through the output boundary. Asset
export options belong to that immutable export request, not authored material
state. Optional 16-bit PNG includes normal, colour/alpha and packed maps; legacy
requests still encode 8-bit material maps with 16-bit height. Manifest precision
metadata is additive and does not change version-4 project serialization.

`gpu::material_limits` negotiates the same bounded material binding/buffer
capacity for native eframe and headless devices, using the adapter's supported
limits up to 1 GiB rather than requiring every adapter to support that size.
The evaluator checks aggregate decoded image/selection bytes against the actual
device capacity before decoding or upload. Encoded resources keep their separate
128 MiB bound. The material compiler collects compact descriptors and references
immutable decoded image payloads. It packs texels after the descriptors in the
existing storage binding on a buffer-cache miss. Cached per-payload digests let
the resident path identify the complete buffer from its descriptors and ordered
payloads without scanning every texel again. Capacity checks count both parts.
Image addresses use two exact 16-bit limbs to preserve indices above 2^24.
The worker copies mapped bytes and checks cancellation outside GPU error scopes.
The layout is transient and stays internal to the evaluator.

wgpu is shared through eframe0.33.3 / wgpu27.0.1. Windows unattended startup tries
Direct3D12 and then Vulkan hardware adapters. The GPU evaluator runs clipped
256-pixel tiles and preserves signed metre heights and canonical +Y normals.
UV paint uses a derived 32-by-32 stamp index, bounded independently to 16 MiB;
budget exhaustion retains the original bounded replay. Candidates preserve
recorded stamp order. Dispatch size follows each channel's indexed work instead
of one global stamp count. Visibility edits invalidate selected output channels;
Height also invalidates final normals. Other uncertain changes remain conservative.
Preview camera and lighting remain outside authored data. Read the current
[asset feature guide](AssetTexturing.md) for supported controls and open gates.

`asset::effects` owns ordered mask/content operation validation and bounded curve
segments. Each MaterialLayer and Mask owns its effects and stable global IDs;
session effect commands commit candidates through normal history/preparation.
Native properties retain target/document-bound unapplied drafts only. Effects
participate in memory accounting, conservative invalidation, layer duplication
and archive v7. Empty stacks preserve old JSON and format eligibility. The image
visitor includes live combine-mask sources by effect ID for shared replacement.

Tonal operations compile into the existing GPU interpreter. Ordered mask/content spatial
passes use `evaluator::spatial_effects` with bounded ping-pong buffers, summed
per-axis halo and fenced cancellation between passes. Only the valid inner tile
is composed; texture edges clamp. Content blur/warp preserve premultiplied
coverage; sharpen retains source alpha. Noise uses seeded Rust-prepared GPU
parameters, and displacement images participate in the normal resource visitor.
Keep legacy Fill/Paint/Projection dispatch direct; spatial raw-source branches
must be compile-time gated. Routing ordinary paint through repeated dynamic
source helpers can duplicate large paint/clone code during shader compilation.
During normal generation a second content plane retains filtered Height, so
cross-channel height samples do not read the current channel's cache. Group and
Adjustment spatial content reject until their dependent source evaluation is
implemented. The working/result scratch shares existing
material/cache limits and raw replay dispatch bounds. No authored pixels or
temporary image files are produced by preparation. Keep signed metre heights,
linear colour and canonical normals distinct when extending content filters.
Mandatory filter scratch is reserved under the hard material cap even when the
optional raw-paint retention budget is zero; its reservation evicts optional tiles
as needed. Disabling that cache must preserve filter results.

`MaterialLayer.channel_mixing` owns optional per-map overrides. Missing entries
inherit; Normal uses its own direction-combination enum. GPU Program data holds
eight bounded descriptors addressed from the existing blend word's high bits,
preserving legacy Node stride and compile-time disabled math. Equality, history
and preparation admission include these maps and owned effect payloads. Extended
mixing requires v8; old eligibility remains. `asset::stack_presets` captures a
subtree/mask into an embedded archive envelope, reusing resource visitation and
archive validation. Geometric captures retain mesh identity; isolated apply
remaps fresh IDs. Existing preset I/O handles list/get/save using pinned reads
and immutable publication. Apply uses shared prepared authoring, memory admission,
native/revision guards, cancellation and one history commit. Archive expansion
is admitted before decoding. Native and CLI/SDK remain thin adapters.

`asset::mesh_maps` owns current-mesh rasterization, canonical geometry data
and provider validation. Each Mesh maps layer owns bake settings and immutable
role bindings scoped to its mesh, texture set and UV0. Shared prepared authoring
checks and publishes generated/imported maps as one history change. Mesh maps
layers add no evaluated channel. Mesh-aware mask sources resolve the last
effectively enabled provider for each required role, before bounded input
preparation. Archive v9 stores these roles and bindings. Portable presets retain
semantic role requirements and resolve them against the destination on apply.

The raw-input hook captures idle frames as well as interactions. Stale revisions
still discard input, rebuild egui state and skip widgets on every repeated pass;
retain the stale frame tombstone until the next raw hook. Cancellation feedback
is for interrupted actions or captured paint, not idle/hover/focus-only frames
after successful authored edits. This changes feedback, never revision rejection.

`asset::render::MeshRenderer` owns shared mesh presentation in `render.wgsl`.
Native `app::asset_view` draws a private color/depth target, then composites it
through `composite.wgsl` into egui. Offscreen observations use the same scene
encoder. Resident scenes borrow worker-produced linear RGBA16Float display/mip
views; legacy CPU scenes retain conversion/upload and the shared mip generator.
Camera and inspection encodings belong to this engine
module. `asset::inspection` binds captures and diagnostics to immutable revision
snapshots and publishes a completed observation directory.
Accepted native targets remain drawable while a changed scene waits for native
preparation; drawable and current-ready are separate states. Scene replacement
reuses validated channel maps by set/material/channel and immutable pixel identity,
and geometry only when mesh contents match. New allocations plus the accepted
scene must fit the replacement budget. Commit staged bindings only after success.

Cloned `GpuContext` instances share ownership of application error scopes.
`error_scope` and `error_scope_cancellable` guard bounded allocation, encoding and
submission regions and drain both validation and out-of-memory scopes before
releasing ownership. Keep CPU conversion, readback waits and complete export jobs
outside these regions. Clone the existing context when sharing its device.
Eframe-owned pass completion and submissions retain eframe's error handling.
Native callbacks acquire scopes nonblockingly and defer preparation while busy.
They preserve the accepted frame, request a repaint and report deferred readiness.
The asset worker constructs its evaluator lazily on the first queued project.

Mesh presentation accounts exact RGBA16Float mip storage, geometry and current
plus candidate scenes against a 448 MiB replacement budget. A separate 192 MiB
viewport/readback reserve gives a 640 MiB presentation accounting bound. Failed
replacement retains the prior scene. Driver allocations and the asset evaluator
have separate accounting. Total VRAM use requires runtime measurement.

Ordinary resident viewport edits avoid material GPU-to-CPU-to-GPU transfers.
Explicit observations and legacy CPU/export evaluation retain readback paths.
Layer-source reuse is a first cache slice; startup, scheduling, small-stroke
invalidation and measured memory/latency gates remain open. Follow the
[performance gates and migration plan](AssetPerformance.md).
`TEXTURE_WORKSHOP_PERF_TRACE=1` emits scalar-only worker, scene-replacement and
native-checkbox timing events for isolated benchmarks.
Native timing ends when a later UI frame observes prepared readiness; it is not
a physical display/compositor timestamp. Normal operation does not emit them.
