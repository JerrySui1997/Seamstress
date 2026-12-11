# Drive the editor through the CLI

For a Windows Blender preview, connect to the native desktop session. Use `live_link.describe` to capture the document identity and `live_link.poll` with the last consumed sequence. The add-on handles pixel transfer, channel conventions, and reconnecting. See `API.md` and `docs/BlenderLiveLink.md` in the active checkout.

Repository sources: `API.md`, `src/cli.rs`, `src/session/schema.rs`,
`python/texture_workshop/asset.py`, `python/texture_workshop/client.py`.
Use current schemas for exact payloads rather than guessing from these notes.

## Connect and inspect first

For mesh preflight, create named face selections with `selection.create` and
request mode `polygroups` in `asset.capture`. Read names and swatches from
`observation.json`. Use `selection.update` to correct a name or the selected
faces while retaining the mask binding. Supply the current mesh hash when
replacing triangles and the observed revision for each edit. See `API.md`
for the selection contract.

Use `selection.split` for a separating edge path or captured screen curve.
Reuse the current mesh hash and revision. The prepared command returns the
retained and new selection IDs. Inspect the result in a polygroup capture.

Run `texture-workshop agent --help` once. Search for the artist task, then ask for
the required fields and a request example.

```powershell
texture-workshop agent find "change layer opacity"
texture-workshop agent --session session.json explain asset.layer.update --field opacity
texture-workshop agent --session session.json call project.get
```

Use `call METHOD --params-file FILE` with the observed revision and target IDs.
Use `--example NAME` to expand a named example. Ask for the full shared
`agent schema METHOD` only when you need to inspect the complete contract. The
Python SDK is available for scripts and extensions.

To edit an applied UV Projection directly, call `asset.layer.convert_to_paint`
with `texture_set_id`, `layer_id`, `expected_revision`, `session_id` and
`request_id`. Use the same layer ID for `paint.stroke` after the conversion commits.
Check `base_resolution` and `revision` in the receipt. The fixed starting texture
and future strokes are saved together in archive v10. Retry/recover using the
same receipt identity. Use Undo to restore the Projection.

Inspect `asset.mesh.source_polygon_count` before requesting a polygon loop.
`selection.create` accepts `polygon_loop:{triangle,direction}` (direction 0/1),
or a visible one-pixel screen seed with direction. Retained source quads are
required; use face/part/island/screen selection otherwise. The existing
preparation/receipt/cancel service saves ordinary face IDs. Python adds
`create_polygon_loop_selection(...)`.

For protected agent strokes, pass compact `protection_settings` to `paint.stroke`,
`paint.stabilized_stroke` or prepared `paint.stroke_file`: mask enable/selection/
image/inversion and optional excluded selection/parts. Rust captures faces; do
not expand them into a large client payload. Use evaluator 2, explicit
set/layer/revision/session/request targeting and existing preparation status/
cancel. File input also requires prepare/checksum. Transaction aliases resolve
against the ordered candidate. Do not combine compact settings with an explicit
captured `stroke.protection`.
Source polygons/protection require archive v6; older v4/v5 content still opens.
With resolved/protected strokes already in the document, image imports also use
preparation: supply observed revision and explicit session/request IDs.

`paint.quick_mask.set` / `set_quick_mask` and `paint.exclusion.set` /
`set_geometry_exclusion` configure native next-stroke drafts through observed
revision/tool-generation guards. They change no document revision/history and
stay outside transactions. Explicit API strokes supply their own protection;
these calls do not implicitly decorate them. Snapshots survive draft/selection
changes; bitmap references follow resource updates. View/screen `hidden_parts`
and `hidden_faces` are sorted/unique, at most 4096 each; hidden targets do not
draw or occlude picks/selections, with no export changes.

Screen-area selection uses `selection.create` with current mesh hash, explicit
revision/request/session identity, captured camera/logical viewport and a top-left
pixel-edge rectangle or 3–256-point lasso. Inspect its live schema for defaults
and limits. Visible-only tests all material occluders before optional material
filtering; opacity uses the exact candidate material. Disable respect_opacity for
geometry-only selection. Create and bind to explicit layer/set IDs in one aliased
transaction to retain one Undo and other mask inputs. Use the existing prepared
request status/cancel/receipt flow; reconcile conflicts before a new request.
`selection.get` pages saved faces (limit 0 is metadata only). Python helpers are
`create_screen_selection(...)` and `selection(id, offset=..., limit=...)`.
Exact authored opacity shares the preparation scratch budget; over-budget requests
fail atomically. Use geometry-only selection when deliberate, and inspect the
live guide for functional evidence and remaining production/artist gates.

Camera stencil/projection painting uses optional evaluator-2 `stroke.projector`
(or stabilized request `projector`) with current mesh hash, captured camera/viewport
and settings. Import resources first and bind their returned hashes. Inspect
`capabilities.schema` for `paint.stroke`/`paint.stabilized_stroke`; CLI and Python
forward the same payload. `paint.projector.set` / `set_brush_projector` configures
the native target's independent next-stroke draft, guarded by observed revision
and tool generation. It does not advance document revision/history or implicitly
add capture to explicit API strokes. Keep it outside authored transactions.
Placement uses lower-left captured viewport fractions, rotation degrees and signed
scale for mirroring; height scale is metres. Read readiness after undo/import and
clear or turn Off unavailable bindings before continuing. Saved captures are v5;
portable brush packs preserve the separate draft instead of embedding it.

`texture-workshop --help` prints CLI entry points without opening the editor or
initializing a session/profile. Unknown native options fail instead of launching.
Use `project.open` or `serve --headless --project` for a `.twproj` project;
native `--image` opens an image.

For `agent`/`serve`, unknown/duplicate options, missing values, extra operands and
wrong-command options reject before file/session access or host/GPU startup.
Use separate nonempty option values; prefix relative paths starting `-` with `./`.
`call` accepts a method and optional `--params-file`; `stream` accepts only
`--session`; `wait` needs positive `--job` and `--timeout-ms` in 1–86400000.
Execution commands require `--session`. Invocation errors use JSON
`invalid_request` envelopes. Options may precede or follow the command.
`serve --headless --read-only` protects authored state even without `--project`.

For planning before connecting, `texture-workshop agent schema paint.stroke`
reads one local shared contract; `texture-workshop agent schema` lists them all.
This needs no session, GPU or workspace and accepts no options. Its JSON envelope
labels success and errors with `source:"local_binary"`. A running host can use a
different build; confirm its capabilities and needed schemas before mutations.

Prefer an existing user-identified session when continuing work. If a new
unattended **asset** session is needed, run the built executable with a hardware
GPU, an existing workspace directory and a fresh session filename:

```powershell
texture-workshop serve --headless --workspace D:\Assets\Study --session session.json
texture-workshop agent --session D:\Assets\Study\session.json call capabilities.get
texture-workshop agent --session D:\Assets\Study\session.json call project.get
texture-workshop agent --session D:\Assets\Study\session.json explain paint.stroke --example basic-uv
```

For visible editing use the normal executable with `--workspace` and `--session`.
Read `project.get` and the explanation for the command you need. Retain the
session identity, revision, texture-set/layer IDs and mesh identity.
Schema metadata version 1 adds successful output shapes, actual omission defaults,
units and illustrative request examples. Check `output_schema_status` and
`availability` before choosing a command: native tile handlers have separate
contracts, and GPU/current-material/read-only prerequisites still apply. Examples
use placeholder identities; substitute observed IDs and revision. An annotation
does not apply missing values or relax a required field. See
`docs/AgentContracts.md` for interpretation of result schemas and the CLI envelope.

Shared discovery `input_schema`/non-null `output_schema` from `capabilities.schema`
or `agent schema` are self-contained JSON Schema draft2020-12.
Resolve `#/$defs/name` against that schema object's root, not the catalog or RPC
wrapper. Use its recursively reachable local definitions; no external pool is
needed. Keep strict alternatives and default/unit annotations when reading it.

Mutations and exports require current `expected_revision`; always target the
intended texture set and layer explicitly. A conflict means reread and reconcile.
Do not retry a stale edit blindly or assume a transport timeout undid it.
If native `render.status` reports `Resident material resource budget exceeded`
after an edit commits, check its receipt and current revision, save the project,
then reopen it in a fresh session and wait for the current scene's readiness.

Identical retries can recover receipts with the same `session_id`, `request_id`
and parameters. Different parameters with the same ID fail. The bounded receipt
cache can evict old entries; reconcile state when recovery is unavailable.
`transaction.apply` accepts 1–64 authored edits as one validated undo entry;
file operations and jobs stay separate. Use outer revision/request identity,
not individual identity fields inside transaction members.

Give creation commands an `as` alias and reference returned fields with
`{"$ref":"paint.selected_layer"}` in later transaction members. Use
`transaction.validate` with the same observed revision to check a proposed batch.
Its IDs/results are provisional and reserve nothing; reconcile conflicts before
apply. SDK `validate_transaction` requires an explicit observed revision.

Library queries report `complete` and `errors`. Check them before declaring an
asset absent. Discovery shares a 65,536-entry budget across folders, loose files
and sample-project enumeration; narrow an over-budget workspace root and query
again. Imported images become embedded resources through a revision-guarded edit.
Nested typos and invalid declared bounds are rejected.

For repeated CLI calls, `agent --session <file> stream` accepts JSONL
`{"id":"inspect-1","method":"project.get","params":{}}` and flushes one correlated
response per nonempty line. Envelope `id` is separate from receipt `request_id`
inside params. Invalid lines fail individually; streaming does not choose
revisions, retry edits or make separate lines atomic. Keep bulk data in bounded
workspace files. `agent ... wait --job <id> --timeout-ms <ms>` waits client-side
(1–86400000 ms); timeout does not cancel the job.

Search is also available through `library.list/search/get`, then guarded
`library.import` with qualified ID and current revision. It embeds an image and
returns its resource hash. Default roots are bundled assets; overrides stay in
the workspace. Check inventory `complete` and errors, inspect previews and try a
small proof. These commands do not apply material presets or open starter
projects. The standalone Python helper and `docs/AssetLibrary.md` remain valid.

## Prepare typed geometry-map inputs

Discover `asset.mesh_map.generate/import/inspect`. Add a selected provider with
`asset.layer.add` / `operation:{"type":"mesh_maps"}`, then generate using explicit
set/layer and optional settings: `resolution:[1024,1024]`, roles `ao`, `curvature`,
`object_normal`, `position`, `ao_distance:0.05`, `ao_samples:32`, `selection:null`.
Use session/request/revision guards and the existing preparation receipt/status/
cancel protocol; Generate/Import are separate file/job actions, outside authored
transaction batches. They commit atomically and preserve Undo/Redo.

Imports declare `kind`, workspace `path` and `source:{mesh_hash,bounds_min,
bounds_max,encoding,curvature_scale}` from `asset.mesh`. Encoding is `canonical`
(typed blob, matching role/scale1), `unorm` (normal RGB→signed XYZ; curvature
`(2R−1)*scale`) or `signed` (direct normal/curvature, object-coordinate position).
Raw images are8/16-bit data; canonical blobs preserve unrestricted signed values.
No sRGB or normal export flip applies. Generated/imported roles resolve identically.

Inspect the explicit provider using set/layer/kind and expected_revision. Use
`preview:false` for metadata-only reports; default inspection can return a bounded
RGBA display thumbnail. Never log embedded pixel payloads. Binding dimensions
match the blob, not output size:1K inputs remain valid at2K export. Only active
required roles load, under typed128MiB upload admission plus general/device caps.
Generation output and64MiB transient scratch have separate preflight limits.
Stale selected providers, unusable/overlapping UVs and excess requests reject with
no partial publication. Pick a usable region or lower size/roles/samples.

## Mix channels and apply portable stacks

Discover `asset.layer.update` and `asset.preset.*` on the running host. Pass
`channel_mixing` through `update_material_layer`: it replaces the complete map;
`{}` restores inheritance. Entry opacity multiplies layer opacity. Optional blend
inherits when null. Normal rejects scalar blend: use normal_blend reoriented,
whiteout, linear or replace. Other channels reject non-default normal modes.
Extended blends include subtract/difference/minimum/maximum/average/exclusion.
Colour is linear, Height stays signed metres, and overrides do not enable maps.

Use `material_presets(kind="material"|"mask")`, inspect `material_preset(id)`,
then `apply_material_preset(set,id,preset_sha256,...)` with observed revision and
session/request IDs. Material appends a fresh subtree (optional Group parent);
mask requires layer_id and replaces its complete mask. Apply shares preparation
status/cancel/receipt guards and one atomic history commit.
`save_material_preset(set,layer,name,kind=...,expected_revision=...)` captures the
subtree/mask into the immutable managed library, embedding only used images.
Copy whole packs. Fill/image stacks are mesh-independent; recorded painting and
selections retain source-mesh/captured-set bindings. Reconcile changed checksums
or mismatches. Packs are bounded to 128 MiB encoded and shared preparation memory.
Per-channel/extended mixing requires v8. Rust handles image processing.

## Edit ordered mask/content effects

Discover the running `asset.effect.*` schemas first. SDK helpers `layer_effects`,
`add_layer_effect`, `update_layer_effect`, `remove_layer_effect`,
`move_layer_effect`, `duplicate_layer_effect` forward the same session commands
used by the CLI. Always specify texture_set_id, layer_id and scope (`mask` or
`content`); mutations need observed expected_revision, and existing instances need
effect_id. Move's destination is the final zero-based bottom-to-top index. Use
session/request identity and normal preparation/receipts for resolved documents.
Do not blindly retry a stale edit. Configuration is owned; one action is one Undo.

Operations include levels, curves (2–16 ordered knots), contrast and content-only
hsl (base_color/emission). Scalars/colour are linear; signed Height uses metres,
and tone filters reject normals. Mask-only combine reads a live embedded red
image or saved selection, with replace/multiply/add/subtract/minimum/maximum/
difference and optional input inversion. Image usage/replacement includes the
mask_effect's stable effect_id.

The same mask-only combine operation accepts
`"source":{"type":"mesh_generator","generator":{"kind":"cavity_dirt"}}`.
Discover `mesh_generator` for cavity_dirt, convex_edges, direction and position
settings/defaults. First Generate or Import required destination Mesh maps;
only active roles are required, and breakup 0 needs no position input solely for
noise. Missing/stale/wrong-mesh bindings reject atomically. Use existing effect
IDs, revision/session/request guards and preparation status/cancel. Consumer
presets retain semantic settings and resolve destination providers, with no
source-map blobs or implicit bake. Typed active/deduplicated inputs have a
128 MiB cap plus device capacity; default 1K maps support up to 2K output.
Stored generators require archive v9, including disabled instances.

Mask blur/dilate/erode take normalized per-axis
radius_uv, each at most 1/32; radii round up at evaluation resolution. They are
ordered box-average/maximum/minimum filters with clamped edges. A combined halo
over 256 texels per axis or excessive GPU scratch rejects; reduce active radii.
Read exact defaults/limits from schemas and API.md. Content spatial filters are
available as blur/sharpen/warp for Fill/Paint/Projection; Group/Adjustment spatial
content rejects and remains pending. Sharpen uses radius_uv plus amount (0–16).
Warp uses displacement_uv (same bounds), full u32 seed and frequency (1–256), or
optional embedded image with red/green U/V displacement (.5 neutral, alpha
ignored). Sampling uses the previous ordered result, linear colour and
premultiplied coverage. Shared replacement reports content_effect/effect_id for
warp images. Consult the current execution table for normal-app acceptance.

Any owned effects require archive v7, including disabled instances. Empty stacks
retain their previous format eligibility. Use effect commands to preserve the
other scope and existing mask/stroke inputs; whole-mask replacement still replaces
its full owned data.

## Change mask bindings or inversion

Read the running `asset.layer.mask.update` schema. Use SDK
`update_material_layer_mask(set_id, layer_id, expected_revision=observed,
inverted=True)` to invert without reading or resending mask strokes. Supply
`selection`/`image` only to change those bindings; Python `None` clears either,
and omission preserves it. At least one edit is required; `strokes` is rejected.
Target the intended layer and use the observed revision. When the document has
resolved strokes, supply explicit session/request IDs and follow the preparation
receipt flow below. For a coordinated batch, use transaction validation/apply
with outer revision/identity and aliases; the applied batch is one Undo. See
`API.md` for exact types, response, no-op and rejection behavior.

## Prepare stabilized strokes

Use the running schema for `paint.stabilized_stroke`. Supply explicit set/layer,
observed revision and known session/request IDs with ordered pressure input.
UV trailing distance uses saved-reference texels; screen input uses a captured
logical-pixel camera and explicit footprint. Rust filters, picks and compiles.
Saved dabs determine replay, and imported source provenance does not certify its
original scene. For guarded replacement, read the parallel `stroke_sha256` from
`paint.strokes`; do not reproduce Rust Stroke serialization in Python.
SDK `paint_strokes(set_id, layer_id, mask=True)` selects mask inspection while
retaining ordinary offset/limit pagination; omission retains content inspection.
Use `summary_only=True` for compact saved-path metadata, record counts, the same
parallel Rust digests and `source_reprepare_available`. Check `result_format`;
full pages can exceed the response bound even for one large valid stroke. A
summary does not include the raw/dab arrays or certify their source scene.

Recover an accepted operation through `paint.preparation.status` or SDK
`wait_for_preparation`. Wait through preparing/ready/retiring; only an available
terminal receipt establishes the result. Local PreparedRequestTimeout retains
identity/last status without cancelling. Retry an unknown identity only with
the exact original guarded parameters; reconcile evicted/unavailable receipts.
Cancel explicitly with `paint.preparation.cancel` and current observed revision.
Then wait for actual retirement, and for material readiness before export.

Prepared `paint.stroke_file` needs `prepare:true`, explicit identity/revision
and lowercase SHA-256 of the exact file bytes. Changed bytes require a new hash
and request ID. Omitted/false `prepare` retains the synchronous path only for a
legacy current document (no resolved strokes) importing an old-format stroke file.
If the current document contains resolved strokes, even an old stroke JSON file requires
`prepare:true`, the exact-byte `stroke_sha256`, and explicit `expected_revision`,
`session_id` and `request_id`; read the current state and supply these guards.
Inline, mask, operation and transaction resolved-tag imports
likewise prepare off owner and publish atomically. Consult `API.md` for full
limits and the separate operation/RPC deadlines; ordinary export jobs retain
their own job-status flow.

Archive `project.open`/`project.load` keeps its existing fields and response and
always loads on a worker. Supply explicit identity for recoverable accepted work;
legacy calls without it cancel if their sole RPC expires before publication.
Resource and preset-alpha imports on resolved documents also prepare off owner,
while file operations remain outside authored transactions.

## Guarded brush presets

Read `paint.tool.get` for explicit `texture_set_id`/`layer_id`; retain its revision,
tool generation, settings and readiness. Discover with `paint.preset.list`
(`limit` 1–100, default 20); omit a blank query. Inspect `paint.preset.get` for
the qualified ID and `preset_sha256`. `verified:false` means alpha presence/size
is only a preliminary check; apply verifies and decodes it.

`paint.preset.apply` requires the observed `expected_revision`,
`expected_tool_generation`, reviewed checksum, ID and explicit Paint target.
Optional `root` stays within the workspace. A newly embedded alpha is one
undoable edit; otherwise this changes only the next-stroke draft. It never
rewrites old strokes. On conflict, inspect and reconcile. Finish/cancel input and
wait for actual pick-worker retirement before retrying. Undo can make a draft's
alpha unavailable; reapply or clear it before drawing. Direct unattended
`paint.stroke` still needs its explicit brush snapshot; it does not consume an
implicit native draft.

To save, pass explicit settings (normally `paint.tool.get.settings`), name,
expected revision and target to `paint.preset.save`; tags are optional. It
publishes a portable pack without editing the draft/document. Default Rust
discovery includes bundled assets and workspace `.texture-workshop/brush-presets/`;
copy the complete managed pack directory to another workspace. Applied alphas
are embedded, so project replay does not depend on the original pack.

File preparation is outside transactions and is not a job-status/export flow.
Use normal correlated responses/request receipts; one worker permits up to 32
receipt waiters for the same pending ID and rejects different concurrent work.
SDK methods are `brush_tool`, `brush_presets`, `brush_preset`, `save_brush_preset`
and `apply_brush_preset`. Consult `API.md` and live schemas for exact payloads.

Preset settings are a strict union: exact legacy `{brush,surface_reach}` or that
shape plus required `alignment:{type:"tangent_plane"|"fixed_plane"|"camera_plane"}`
and `sizing:{units:"object"|"viewport"|"texture"}` together. The latter uses the
selected radius unit and portable envelope version 2; v1 bytes/hashes/texel meaning
and existing Object-v2 bytes/metre meaning stay unchanged. Packs contain
intent, without a captured camera/frame/viewport/reference resolution or target. Native gestures derive
fresh context. Partial/null/unknown combinations reject; read the live schema.

Enabled Lazy mouse saves portable envelope 3 with both trailing distances and
Finish intent. Off retains exact v1/v2 settings even with remembered distances.
Old-pack apply selects Off and preserves the target's distance/Finish memories.
No preset stores captured anchors, camera or reference resolution.

For native preset selection, open the dropdown and read
`view.get.regions["asset-brush-preset-options-viewport"]`. Option allocations can
extend outside this popup clip. Scroll until the intended click point is visible;
use the option's horizontal span and visible clip-height for wheel input because
the clip can span the window horizontally. Do not substitute the properties or
whole-window bounds. The popup observation is absent when the menu is closed.

For native-only name entry, require
`view.get.asset.input.text_event_version == 1`. Click the intended text widget,
then send `input.send` events `{type:"text",text:"Brush name"}` (up to 128 Unicode
scalar characters, no control characters or additional fields). Whole batches
validate before queueing. This supplies text to the clicked widget, without
keyboard shortcuts or OS focus changes. Wait for staged events to be consumed.

## Choose commands by task

Use resource updates only when the live schema advertises them. Inspect embedded
images with asset.resource.list (optional explicit set/layer pair), then
asset.resource.uses at the observed revision. Pages support limit 0 for counts,
default 128/max 512. Replacement changes recorded projection/mask/alpha/projector/
stencil bindings in one undoable action. Track workspace-relative files or
qualified library images only when they match embedded bytes. Source checks are
read-only and report changed/unchanged/missing/unavailable plus a usable observed
checksum. Update requires that checksum and the current revision; reconcile changed
files/conflicts before a new request. Only replacement/source removal can be
transaction members. Use existing preparation status/cancel and explicit session/
request IDs for recovery. Every resource command requires session_id, request_id
and expected_revision, including read-only inspection. SDK helpers require these
explicit keyword arguments. Missing sources preserve embedded replay. Immutable
material captures and transient next-stroke tools remain separate. See the
[API fields](../../../API.md#project-wide-image-updates).

| Task | Asset commands |
| --- | --- |
| Inputs and stacks | `asset.import`, `asset.image.import`, `asset.layers`, `asset.layer.add/update/move/duplicate/remove`, `asset.resolution` |
| Part masks | `selection.create/list/remove`, `asset.layer.update` mask binding |
| Editable paths | `paint.stroke`, `paint.stroke_file`, `paint.strokes`, `paint.remove_stroke` |
| Brush recipes | `paint.tool.get`, `paint.preset.list/get/save/apply` |
| Bound inspection | `asset.capture`, `asset.pick_view`, `asset.sample`, `asset.diagnostics` |
| Persistence/delivery | `project.save/open`, `asset.export`, `job.status`, `job.cancel` |

`asset.export` accepts optional `bit_depth: 8|16`. Omitted means the compatible
8-bit material maps, with height always 16-bit. `16` exports all channel PNGs and
metallic/smoothness packing at 16-bit. The manifest records the requested
`bit_depth` and each material's `map_bit_depths`. This setting does not change
authored pixels, project schemas or preview resolution. PNG16 colour/alpha input
is preserved as normalized floating-point samples, rather than reduced to 8-bit.

Use `texture_sets:[id,...]` and `maps:[key,...]` for selective delivery; omission
means all sets/nine maps. Map keys omit `.png`. Use unique nonempty selections.
`set_overrides:[{texture_set_id,resolution?,bit_depth?,maps?},...]` replaces shared
options for that selected set. Unknown, duplicate or deselected override targets
fail before a job starts. Only chosen sets are evaluated and outputs encoded;
packed outputs retain their source dependencies and height stays PNG16. The SDK
`export_asset` passes these arguments unchanged; the CLI uses the same schema.
The manifest records `partial`, actual maps, dimensions and per-set precision.
Mesh geometry remains complete without absent-map references. Unity retains
unexported material slots and defaults for absent maps. These choices leave
authored settings/history unchanged. Always pass the observed revision and wait
for the returned job before reading files; reconcile stale revision errors.

Referenced image/selection data per set is bounded by the actual GPU capacity,
up to 1 GiB. Images expand to RGBA32F (16 bytes/pixel); two 4K sources need over
512 MiB. Encoded resources remain limited to 128 MiB each. Capacity failure must
be resolved explicitly; the evaluator does not silently reduce resolution.

UV paths use `[u,v,pressure]` with lower-left origin; image rows start at the top.
Filled paths use `space:"uv_polygon"`, 3–256 `[u,v]` corners inside `[0,1]`,
version-1 stroke/brush fields and `alpha:null`. Surface paths bind mesh hash,
triangle/barycentric samples and a world-space radius in metres. Preserve stroke
reference resolution when authoring/export resolution changes.

For configurable tangent-disc reach use evaluator `2` and
`space:"surface_brush"`, retaining mesh hash, triangle/barycentric points and
`radius_world`. Its required `reach` object defaults omitted members to
`same_component:true`, `normal_min_dot:0.1`, `depth_radius:0.25`. Normal dot uses a
strict greater-than test in `[-1,1)`; exactly `-1` disables normal culling. Depth
in `[0,8]` is relative to the effective, pressure-sized/jittered radius on both
sides of the stamp plane, not camera occlusion. Material/selection gates still
apply. Unknown path/reach/point fields reject. Query the live schema and use
`transaction.validate` before applying a batch. The legacy `surface` tag retains
fixed reach. `paint.strokes` reads captured settings back; later camera/tool
changes do not alter them. Both paths use the same CLI/SDK stroke mutation.

For explicit planes use evaluator 2 and `space:"surface_brush_frame"`. Keep mesh
hash and triangle/barycentric/pressure points, required reach, and
`sizing:{units:"object"|"viewport"|"texture"}`. `brush.radius` is the single
radius, without `radius_world`: positive finite metres for Object, 0.01–8192
logical viewport pixels for Viewport, or 0.01–8192 saved-reference texels for
Texture. Existing paths retain reference-texel constraints. Texture uses the
source triangle's full projected UV metric and the stroke's saved
`reference_resolution`, including shear/anisotropy without mirroring the alpha.
Choose `alignment:{type:"tangent_plane"}`, or fixed alignment with a validated
right-handed `frame:{tangent,bitangent,normal}`. Camera alignment or Viewport units require
`view:{camera:{eye,target,up,vertical_fov_degrees,near,far},viewport:[w,h]}` in
captured logical pixels; omit view exactly when neither condition holds. Source anchors must project
inside its viewport/near/far boundaries. Supply this authored context explicitly
in unattended strokes; never read the later presentation camera during replay.

Viewport uses source-stamp forward depth, not eye distance or destination depth.
Oblique planes foreshorten. A physical screenshot request converts coordinates,
dimensions and radius to captured logical pixels once. Texture retains its saved
reference scale when output resolution changes. Singular/ill-conditioned source
metrics reject before authoring; recover with Object or another plane.
Plane stamps preserve world alpha coordinates across reachable target depths. They do
not provide perspective projection, visibility or geodesic wrapping. Current
`capabilities.get` advertises preset versions 1/2/3/4, legacy/tangent/fixed/camera
alignment and explicit Object/Viewport/Texture units. Query the running host's
contextual schemas before preflight/commit; older hosts can advertise fewer units.
Cheap preflight does not guarantee later worker numeric/capacity success. A tiny
positive intermediate can reject before dispatch while an exact zero size has
no coverage. On error, inspect current readiness, increase radius/minimum size,
shorten the path or undo, and wait; a retained older image is not a current export.

Use stroke evaluator version `2` with optional `brush.dynamics` for independent
`size_pressure` / `flow_pressure` (`enabled`, `minimum`, `exponent`), direction
following, and seeded flow/position jitter. Defaults retain linear size/flow
pressure with zero minimum and no variation. Minimum/jitter range is 0–1;
exponent is 0.1–8. Disabled response is constant 1; enabled response is
minimum+(1-minimum)*pressure^exponent. Thus zero pressure is not necessarily an
empty mark when minimums/disabled responses keep size and flow positive.
Version 1 retains its old coupling and rejects non-default dynamics. Polygons
require default dynamics; use Reset dynamics before applying their draft.
Per-channel/extended mixing saves v8; otherwise owned effects save v7, and source
polygons/protection save v6.
Otherwise version-2 paint/mask strokes
or tracked sources save v5, and legacy content saves v4. All load without rewriting
files merely opened. Read the live schema/API for
complete payloads and current format metadata.

For native interaction checks, revision-guarded `input.send` also accepts contact
events: `type:"contact"`, unsigned `device_id`/`id`, `phase:"start"|"move"|"end"|
"cancel"`, logical UI-point `x`/`y` and optional normalized `force`. Use the same
identity for a gesture and derive coordinates from the current native canvas
rectangle. Explicit zero is retained; missing/null force starts at `1` then retains
the contact's last value. The whole input batch validates before queueing, but it
is not an authored transaction. Wait for actual stroke/revision/readiness changes.
This route is native-only and does not establish OS/tablet delivery; use
`paint.stroke` for deterministic unattended pressure authoring. The locked Windows
backend has zero-force/history/pen-identity limits described in `API.md`.
Require live `view.get.asset.input.contact_event_version == 1` for this route;
the adapter's schema can be newer than a running editor. Shared `paint.stroke`
remains the exact authored-pressure route for unattended work.
Explicit `input.send` events have logical capture independent of OS foreground
focus; physical-device input still cancels on real focus loss. These are separate
origins under one owner, so injection cannot supply a physical contact's pressure
or promote physical events into background painting. All target/revision/geometry
and overlapping-editor-UI guards still apply. No OS focus automation is required.
`view.get.asset.input` exposes `events_pending`, active/pending/queued counts, `pick_running`,
retained input/opacity counts and the native notice. Before native-driven
save/export, require the intended stroke count/revision, zero staged events and idle input, then
material readiness. Existing `render.status` readiness alone can describe the
older accepted material while a new stroke is still being resolved. Pending
native input is not an export job and is never silently included in saved maps.

For image/reconstruction commands, use the matching sections of `API.md` rather
than asset layer operations. Explicitly pass Reconstruction `layer_id` even where
an omitted active-layer fallback exists.

## Wait, observe, correct, publish

Before a custom delivery, call `asset.export.plan` with the observed
`expected_revision` and the same options intended for `asset.export`. It returns
bounded set pages (`offset`, `limit` 1–16; default 8), compact outputs by default,
and `next_offset`; use `summary_only:false` for component definitions. Planning
needs no GPU, creates no files, and does not change history or revision. Reconcile
a revision conflict before exporting; a successful plan does not reserve state.

`template` or `template_file` selects portable version-1 output definitions
(mutually exclusive, workspace-contained JSON at most 256 KiB). `maps` and
per-set overrides select keys in that template, rather than fixed PNG names.
Components sample channel/component, finite constants or normalized physical
height, with inversion; keep Colour/Data/Normal/Height semantics explicit. Normal
RGB permits only G inversion; the manifest carries +Y/-Y and physical height
ranges. Filename stems accept `{map}`, `{set}`, `{set_id}`, `{width}`, `{height}`.
Unsafe/colliding names, sources and explicit unsupported codecs reject pre-job.

`format` selects png/tga/tiff/jpeg/psd, `jpeg_quality` is 1–100 (default 95),
and `padding:{mode,width}` selects disabled/dilate/infinite with width in export
texels (0–8192). PNG/TIFF retain 8/16-bit data; gray+alpha needs PNG or RGBA TIFF.
TGA/JPEG are 8-bit; JPEG is lossy and cannot carry alpha. Shared JPEG preserves
alpha outputs in PNG; shared TGA/JPEG preserve height in PNG16. PSD requires
`preset:"standard"`, one shared depth and no per-output codec overrides. It is a
map container, not material-stack reconstruction. Padding copies geometry-covered
texels across aligned maps without changing authored data. Never treat alpha as
UV coverage.

SDK `plan_asset_export(expected_revision=..., **options)`,
`export_template(path)` and
`save_export_template(path, template, expected_revision=...)` are thin adapters.
Template save creates a fresh file without document/history edits. the CLI uses
`asset.export.plan`, `asset.export.template.get` and `asset.export.template.save`
and can describe them with `agent explain`. Publication remains a
cancellable export job. Read manifest `outputs`, `maps`, `map_bit_depths`,
`padding` and `container`; never guess a custom filename or normal convention.

Read `render.status`: evaluation must reach the accepted revision with no error.
For Reconstruction also require final material/stack readiness; source-colour
`ready` alone is insufficient. Display/presentation readiness is separate when
taking native screenshots. An accepted edit or completed analysis job is not
proof that the final downstream material is ready.

For asset native captures, require `render.status.rendered_revision` to match
the requested current revision, no error, and `view.get.asset.display_ready`.
The 3D viewer can retain its previous accepted frame while preparation is pending;
do not treat that visible frame as confirmation of a new edit. Diagnostic
evaluation counters are not a latency or total RAM/VRAM measurement.

Sampling, diagnostics and rendered picks read a pinned material snapshot while
the owner continues processing. Their `revision` is the captured source revision;
compare it with the observation intended for the next edit. At most two reads
are queued: wait for existing observations before retrying a queue-full error.
An old completed read does not establish current render readiness.

Capture an asset observation bundle and retain `observation.json` camera, size,
revision and mesh identity. Pick correction pixels through `asset.pick_view`
using that camera, then sample evaluated channels before/after editing. Compare
matched unlit views for pigment and matched lit views for material response;
changing lighting between comparisons obscures what the edit did.

`asset.export` returns an accepted job receipt. Poll `job.status` until `complete`
before consuming files; report `error`/`cancelled`. `job.cancel` is cooperative
and cannot undo an already published result. The asset SDK wrapper returns the
receipt too: call `wait_for_job(receipt["job_id"])`. SDK image-export convenience
methods have different waiting behavior; read their contract.

Save to fresh workspace paths. Asset replacement saves require writer ownership
and detect outside changes; a second opener can be read-only. Session JSON
contains authentication material: never print/copy it into reports or skill
assets. Exclude embedded pixel payloads from logs. Use a fresh `outputs/` directory
and isolated preferences/cache/recovery only when running project acceptance
tests. Do not close another session or delete its files as routine cleanup.

## Captured blur, smudge and clone-below

Use evaluator-2 `paint.stroke` with mode `blur`, `smudge` or `clone_below`, a normal
explicit path/brush and optional `sampling.settings` (blur_radius_texels default
4, smudge_pull default 0.5). The shared worker captures the candidate prefix at the
observed revision and commits source plus stroke atomically. These modes target
Paint content, not masks. Smudge requires a path. Aliased transaction members
sample after previous members; transaction.validate does not commit captures.
Keep captured `sampling.capture` and smudge `knots` intact on replay. Saved v5
projects embed all source bytes. Capacity errors require smaller gestures/fewer
channels; never silently lower authoring resolution. Read the live API for limits.
`paint.sampling.set` / `set_brush_sampling` sets only the native target-local draft
with revision/tool-generation guards; explicit strokes use explicit settings or
defaults. Reopen resets the draft, while saved captures retain their settings.

## Object material projection

Use existing `asset.layer.add/update` / Python `add_material_layer` /
`update_material_layer` with an explicit set/layer and observed revision.
Read the current operation first. Import aligned maps with `asset.image.import`,
bind returned hashes in `images`, and enable only contributing `channels`.
Add `mapping:{type:"object_planar",axis:"z",transform:{...}}` or
`mapping:{type:"triplanar",transform:{...},blend_sharpness:4}`. Transform requires
object-metre `origin`/positive `tile_size` vectors and X/Y/Z `rotation_degrees`.
The existing offset/scale/radian rotation/repeat remain part of the complete
Projection operation. Omit mapping or use `{type:"uv"}` to keep the legacy mode.

Use canonical +Y encoded tangent normals. Object modes use image alpha coverage
when sampling every channel, including Data and Normal. Optional
`height:{scale_metres:0.01,midlevel:0.5}` converts source red to signed physical
Height once; use scale 1/midlevel 0 for metre-valued float input. Inspect diagnostics
and choose usable UV regions first: different object positions sharing one atlas
texel cannot both be represented. Object modes require v9, including disabled
instances. Portable stacks/reopen retain embedded maps and placement. Conflicts,
prepared request/cancel/receipt handling and wait-for-rendered-revision rules are
the ordinary shared authoring path; there is no Python-side projection engine.
Native placement drafts are not read or modified by an explicit API operation.
See `API.md` and `docs/AssetTexturing.md` for exact fields and selected-layer controls.

## Procedural alpha and particle authoring

Inspect `capabilities.schema` and `paint.tool.get`. To configure the native draft,
copy its complete settings and call `paint.tool.set` / `set_brush_tool` with the
observed revision, tool generation and explicit set/layer IDs, outside a
transaction. This updates only the target's next-stroke draft; it does not add a
stroke or history entry. Include `brush.procedural_alpha` (bounded v1 scalar
graph) and optional `particles` settings. New presets containing either use v4;
legacy preset versions remain supported.

For explicit agent strokes use evaluator_version 2, optional
`brush.procedural_alpha`, a surface brush path, Paint/Erase and
`particles:{"settings":{...}}`. Omit capture to resolve at the guarded revision
in the existing cancellable preparation worker. Raw stabilized requests accept
the same intent. UV/polygon, clone and material-sampling particle strokes are
rejected. Mask particle strokes are supported. Use `paint.stroke_file` for large
payloads; transaction aliases/preflight and one-undo atomicity remain available.
Wait for preparation and rendered revision before capture/export. Reconcile
conflicts instead of retrying stale edits. Keep saved capture dabs and settings
intact for replay; replay does not resimulate. Refer to `API.md` for ranges,
object-unit physics, arc continuity and memory/work limits. These native graphs
are not SBSAR import. No Python-side texture processing is involved.

Each disconnected particle emitter run needs at least one birth. If count is too
small, increase it, add intermediate surface hits or split the gesture. Inspect
`paint.strokes` with `summary_only:true` for bounded resolved-dab counts before
requesting full captures; large captures can exceed the response limit.
