# Seamstress API 1

Native CPU material reconstruction adds revision-guarded analysis, piece/group editing, height/normal generation, geometry-aware lines, cancellation, and portable bundle export. See [the reconstruction guide](docs/MaterialReconstruction.md) for methods, SDK examples, formats, and limitations. Reconstruction is an independent stack operation; add several, target each by layer ID, and export the final aligned material. Enabled Reconstruction cannot be encoded in a shared original-source companion recipe.

Start the desktop app with `--workspace <existing-directory>` and optionally `--session <filename>`. The CLI and Python SDK edit that live document. No built-in effect needs Python.

## Blender Live Link

The Windows desktop host publishes evaluated images and PBR texture sets to the local Blender add-on. See [pairing and material setup](docs/BlenderLiveLink.md). Authenticate through the existing loopback editor session.

| Method | Input | Result |
| --- | --- | --- |
| `live_link.describe` | `{}` | Document identity, revision, kind (`image` or `asset`), source or mesh hash and texture-set bindings. |
| `live_link.poll` | `document`, `after` (last consumed sequence, initially zero), optional `wait_ms` (0–500) | Current sequence, optional immutable frame descriptor, and optional error. A waiting reader wakes on publication. Polling renews the ten-second preview lease. |
| `live_link.mesh` | `document`, `expected_revision` | Poll until `pending` is false, then import the OBJ at `path`. The editor owns its workspace scratch directory. |

Each published frame describes a Windows named mapping, byte length, revision, quality, and maps indexed by texture set and channel. Open the existing mapping read-only and retain the mapped view for the duration of a read. Retry an expired mapping using the last successfully consumed sequence. Rebind after a document change. Keep session credentials outside Blender documents and logs.

Rows run top to bottom. Each map gives its dimensions, offset, length, and interleaved RGBA encoding. Use its `content_hash` with its dimensions, encoding, and height range to detect identical planes. Color uses sRGB, numeric channels use data encoding, alpha is linear, and 16-bit samples are little-endian. Set zero identifies a standalone image. Height metadata gives the physical range in metres. The `provisional` flag identifies a gesture or unapplied draft, `refined` identifies authored resolution, and `quality: "full"` identifies a committed full-resolution snapshot suitable for persistence.

## Layer operations

Layers evaluate in array order, bottom to top. Coordinates and overlaps are input pixels at that layer. Reordering a crop or warp changes the coordinate frame of later operations.

| Operation | Example JSON |
|---|---|
| Read-only diagnosis | `{"type":"diagnose","expected_columns":null}` |
| Crop (right/bottom exclusive) | `{"type":"crop","rect":[0,0,256,256]}` |
| Perspective, clockwise corners | `{"type":"perspective","corners":[[0,0],[255,0],[255,255],[0,255]]}` |
| Rectangular grid of source points | `{"type":"grid","points":[[[0,0],[255,0]],[[0,255],[255,255]]]}` |
| Periodic cuts | `{"type":"cuts","overlap":[null,null],"axes":"Both","emphasis":"Painted","feather":1,"mask":null}` |
| Global colour comparison | `{"type":"periodic_smooth"}` |
| Stochastic synthesis | `{"type":"stochastic","seed":42,"scale":1,"sharpness":4.0,"restore_luminance":true}` |
| CPU reconstruction with representative surfaces | `{"type":"reconstruction","settings":{"analysis":{"family":"roof"},"surface":{}},"state":null,"sources":{"maps":{}}}` |
| Explicitly enabled Python effect | `{"type":"python_effect","plugin_id":"example.warm-paint","parameters":{"warmth":0.1}}` |

Cut axes: `X`, `Y`, `Both`. Emphasis: `Painted`, `Structured`, `Directional`. `null` overlap searches a phase; this can shrink the tile. Explicit overlap must fit the image and feather width. Stochastic `scale` multiplies both dimensions, from 1 to 4, under the 40-million-pixel output limit. It preserves orientation and does not recognize structural joints.

An embedded mask contains `name`, `original_path` (nullable), `sha256` (hex SHA-256 of encoded image file bytes), and `encoded_base64`. It must match that cut layer's input dimensions. `get_project` omits base64 from mask summaries; an unchanged summary can be sent back to **the same layer** with the current revision. It resolves to that layer's stored mask. A new asset needs its actual bytes. Use `mask:null` to remove protection.

## Python scripting

Put the delivered `python` directory on `PYTHONPATH` or prepend it to `sys.path`. The client itself uses only the standard library.

```python
from texture_workshop import Client

editor = Client(r"C:/materials/session.json")
editor.import_source("plaster.png")
editor.apply_preset("painted")
editor.wait_for_render()
project = editor.project()
cut = project["layers"][-1]
operation = cut["operation"]
operation["feather"] = 2
editor.update_layer(cut["id"], operation=operation)
editor.wait_for_render()
editor.export("plaster-tile.png")        # requires a new filename
editor.export_recipe("plaster-recipe.json")
editor.replay_companion("original-normal.png", "normal-tile.png", "Normal")
editor.save_project("editable.twproj.json")
editor.set_view(repeat=3, mip=0, grayscale=False)
editor.capture("native-editor.png")      # accepted capture; written on a following frame
```

Other methods: `presets`, `add_layer`, `remove_layer`, `move_layer`, `open_project`, `wait_for_job`. Exports return completed job status, with `source_revision`. `capture` returns a pending path; wait for file creation if another script needs it immediately. Capture waits for the current presentation as well as processing.

Each edit reads a revision and submits `expected_revision`. A conflict is an error, not an automatic retry over newer work. Re-read/reconcile before trying again. `render.status.ready` describes stack evaluation; `presentation_ready` separately describes the displayed view. View settings do not change the document revision.

## CLI discovery and execution

Start with `texture-workshop agent --help`. Use `find` with an artist task, then
`explain` for the method's required fields, prerequisites, example and receipt.

```powershell
texture-workshop agent find "change layer opacity"
texture-workshop agent explain asset.layer.update --field opacity
texture-workshop agent --session session.json call project.get
texture-workshop agent --session session.json call asset.layer.update --params-file opacity.json
```

Put the example parameters in `opacity.json` and substitute the texture set,
layer and revision from the current project. Add `--session FILE` to `find` or
`explain` to query the running editor. Use `--example NAME` to expand a named
request, such as `paint.stroke --example basic-uv` after `agent explain`.
`agent schema METHOD` provides the full local shared contract.

Use dotted method names in CLI calls. Replace generated host tool registrations
with CLI access to the executable and its session path. `agent wait` checks
completion of a capture or export using the returned `job_id`.

The underlying API uses authenticated JSON-line messages over IPv4 loopback. Requests contain `token`, `method`, and `params`; responses contain `ok` plus `result` or `error`. Limits are 4 MB per message; image bytes belong in project files or workspace source files rather than inspection responses. Paths are constrained to the active workspace, including canonical symlink resolution, and outputs never overwrite existing files.

## Custom effects

See `extensions/warm-paint`. Select an interpreter (Pillow required for this sample) and extension directory in the app. Rescan, enable the named trusted plugin, then add its layer. Plugin code runs as the user outside the process, not inside a security sandbox. A manifest declares `api_version:1`, `id`, `name`, relative `entry` and JSON `parameters`.

The script calls `run_effect(effect)`, and `effect(context)` writes `context.output_path` as PNG. The context provides `input_path`, `parameters`, and optional Pillow helpers. Execution has a 15-second timeout, 1 MB log limit and bounded decoded image dimensions. Errors identify the layer. Source pixel edits are never required. Opening a saved project or changing extension configuration clears trust; a canonical-root binding prevents enabled IDs silently moving into a different plugin directory.

## Native material workspace (0.2)

`Client.view()` / `get_view` returns camera settings, graphics device/status, map summaries and logical UI rectangles. `set_view` accepts `mode` (`split`, `texture`, `material`, `compare`), `target` (`final`, `original`, `input`, `layer`), `shape` (`sphere`, `plane`, `cube`), `browser`, `category` (0–7), `inspector` (0 layer / 1 material / 2 issues), `pixel_exact`, `channel` (null or a map slot), and `window_size` (1150–4096 by 760–2160 logical points). It also accepts `yaw`, `pitch`, `distance`, `tiling`, `light_angle`, `lighting` (0 studio / 1 daylight / 2 raking), `exposure`, `roughness`, `metallic`, `normal_strength`, `height_strength` and `unlit`.

```python
editor.set_view(mode="split", shape="sphere", tiling=2, lighting=0)
editor.import_preview_map("normal", "final-normal.png")
editor.import_preview_map("roughness", "final-roughness.png")
editor.set_view(inspector=1)
editor.capture("material-workspace.png")
```

Window-size requests apply in both native tile and mesh workspaces. Wait for
`view.get` to report the resulting canvas rectangles before supplying input.
Resizing cancels unfinished painting captured against the previous geometry.

Preview slots: `normal`, `roughness`, `metallic`, `height`, `occlusion`. Maps must already correspond to the final tile. Normal RGB uses OpenGL +Y; data maps are linear, using the red channel for scalar slots. Preview-map import/removal are undoable project changes; camera/lighting are view settings. Normal/height relief is never inferred from colour. `remove_preview_map(slot)` clears a slot. CLI methods are `material.import` and `material.remove`.

`send_input(events)` / CLI `input.send` queues egui input inside the native
app. Existing events are `{"type":"move","x":400,"y":300}`,
`{"type":"button","button":"primary","pressed":true,"x":400,"y":300}` and
`{"type":"scroll","delta":100}`. Buttons may be primary/secondary/middle.
The underlying `input.send` call requires `expected_revision`; the SDK obtains
that guard through its ordinary edit helper. At most 64 events per call and 128
queued events are accepted. The whole batch validates before queue insertion.
Queueing is not an authored transaction: wait for native state changes before
assuming a click, drag or completed stroke took effect.

Pressure-capable contact injection uses the same native paint input route:

```json
{"type":"contact","device_id":1,"id":7,"phase":"move","x":400,"y":300,"force":0.4}
```

This is one event fragment, not a complete gesture. Use unsigned `device_id` and
`id`, phases `start`, `move`, `end` or `cancel`, and logical UI-point coordinates
from the intended `view.get.regions` canvas. Coordinates must be finite and within
±8192. Finite force is normalized `[0,1]`; omitted/null means unavailable. A
contact starts at pressure `1` if none has been measured, then retains its last
pressure when force is absent. Explicit zero remains zero. One contact owns a
gesture; other contacts and synthesized mouse events cannot supply its pressure.
Ordinary mouse input retains pressure `1`. Overlapping editor windows, such as
Settings, exclude their covered canvas area from painting. Cancelled or stale
unfinished gestures create no stroke. Physical focus loss cancels physical-device
input. Authenticated injected
events retain logical capture independently of OS focus until End/release,
explicit cancellation or a binding change. Origin comes from the delivery route;
injection never grants physical events background capture. Target/tool/revision
and geometry-frame guards apply to both origins; lighting alone does not cancel.
Raw frame input and retained stroke samples are bounded.

For native stabilized input, `view.get.asset.input.preparation` is null or
`{id,gesture_id,cancel_requested,status}`. The scalar status is null during an
identity transition or contains `state`, `cancel_requested`, `committed_revision`,
`progress` and `error`; progress exposes phase/input_records/canonical_operations/
rays/validated_dabs. `command_pending` reports deferred non-gesture native
commands. `point_count` includes retained prepared raw input. Existing
pending/queued counts keep their FIFO meaning. These observations do not mutate
or expose stroke/pixel payloads. Wait through retirement before reusing a target.
Read-only mode regions are `asset-brush-mode-paint`, `asset-brush-mode-erase` and
`asset-brush-mode-clone`. Stabilization uses `asset-brush-stabilization`,
`asset-brush-stabilization-off`, `asset-brush-stabilization-lazy`,
`asset-brush-stabilization-distance-uv`, `asset-brush-stabilization-distance-screen`,
`asset-brush-stabilization-finish` and `asset-brush-stabilization-reset`.
The visible worker tether has
region `asset-stabilization-tether`. The existing Invert mask checkbox exposes
read-only region `asset-mask-inverted`; all widget allocations still require
clip checks before native input.
`view.get.recovery` exposes `visible`, `pending`, `cancel_requested`,
`unsaved_recovery`, `source_revision` and `message`. The source revision identifies
the snapshot actually recovered after any older-snapshot fallback. Ordinary
controls use `recovery-prepare-{index}` and `recovery-cancel-preparation` regions.
These are read-only observations of native recovery, not a public recovery
mutation API.

Require `view.get.asset.input.contact_event_version:1` before native contact
injection; the running host may be older than its CLI.
For text entry, click the intended text field using ordinary in-app input, then
send `{"type":"text","text":"Dry rake"}`. Require
`view.get.asset.input.text_event_version:1` in an asset project before using this
newer form. Each text event accepts at most 128 Unicode scalar values and no
control characters; unknown fields are rejected. It supplies text to the current
widget caret/selection and does not provide keys, shortcuts or an OS-focus
override. An empty text event does not clear a field. The same queue, revision
and whole-batch validation rules apply.
`view.get.regions["asset-properties-viewport"]` reports the actual properties
scroll clip in logical UI points. A widget's allocated rectangle can extend
outside that clip; scroll within the clip and verify the intended click point
is visible before injecting input. Fixed view tabs and canvases use their own
rectangles rather than the properties clip.
While the brush-preset dropdown is open,
`view.get.regions["asset-brush-preset-options-viewport"]` reports its content
clip. An allocated option can lie below that clip. Scroll inside the open menu
until the intended click point is visible; do not use the properties/window
clip for popup options. The clip's horizontal extent can exceed the menu width,
so place wheel input within an option's horizontal span and the clip's visible
vertical span. This read-only observation is absent when the popup is closed.
The input status reports `events_pending`, `active`, `pending_gestures`, `queued_gestures`,
`point_count`, `pick_running`, `retained_pick_bytes` and the current native
`notice`. Surface input admits at most 64 gestures and 100000 raw samples across
the open/completed/in-flight work, with a deduplicated 128 MiB opacity-lease
budget. Raw event processing is capped at 4096 events per frame. Surface rays run
on a cancellable CPU worker; only the owner can commit validated results. Each
completed valid gesture remains its own undo entry. External document changes
discard stale pending results; earlier successful strokes remain committed.

`events_pending` covers staged events awaiting native frame/UI consumption;
`retained_pick_bytes` covers pinned opacity capacity, not whole-process RAM/VRAM.
For native-driven save/export, first wait for the intended stroke count/revision
and idle input: zero staged events, no active/pending/queued gestures and
`pick_running:false`. Then
check material/display readiness as appropriate. A ready existing material can
coexist with unfinished input; saving/exporting that revision includes only
accepted strokes. Pending native input is not an export job.

This native-only injection is available through CLI `call`/`stream` and the SDK;
it does not control the OS or prove tablet delivery. Agents should normally use
the shared `paint.stroke` contract to author exact pressure paths headlessly.
The locked Windows event backend can conflate zero force with missing force and
does not preserve exact historical pen pressure or pen/finger identity. Physical
tablet, palm-rejection and full platform input acceptance remain open. Recording
stationary pressure changes does not change existing evaluator semantics: a
zero-length segment emits no additional stamp.

## Independent Reconstruction layers

`editor.add_reconstruction(settings=None, name="Reconstruction")` returns `selected_layer`. This is the single reconstruction workflow and uses representative surfaces. `add_surface_reconstruction` remains a compatibility alias. New layers analyze automatically in stack order. `wait_for_material(layer_id=id)` waits for that layer and final stack readiness. To rerun analysis explicitly, use `analyze_material(settings=None, layer_id=id)`; omitted settings preserve that node's settings.

`reconstruction`, `reconstruction_status`, `pattern_regions`, `analyze_material`, `generate_material`, `cancel_reconstruction`, `edit_region`, `set_reconstruction`, `repair_material` and `enable_reconstruction` accept optional `layer_id`. `select_reconstruction(id)` changes the authoring view without an authoring revision. `import_reconstruction_map("height"|"normal", path, layer_id=id)` embeds aligned sources for that layer; `remove_reconstruction_map` removes one. Discover the dotted methods and their targets with `agent find reconstruction`. Ordinary add/update/move/remove operations also work.

`project.get` contains compact Reconstruction state/source summaries, excluding encoded maps and graph planes. Unchanged summaries may be returned to the same layer with `layer.update`; change analyzed settings through `reconstruction.settings`. Use explicit `state:null` to clear analysis. Project files store full per-node data in version 3 and migrate legacy global branches.

`render.status.material_ready` and `reconstruction.status.stack_ready` include current accepted material processing. Pending/stale node issues remain explicit; source-colour `ready` alone is insufficient for a complete material export. `export_material` and normal texture export include downstream geometry. Per-node settings/IDs are authored in the node's own frame, even while another node supplies the final material.

## Representative surface effect

The native **Reconstruction** effect creates an independent node with representative surfaces. Its controls are in **Layer properties**. Basic controls adjust relief amount, roundness and edge softness; **Advanced** reveals representative/profile/4×4 controls, analysis, piece correction and other detailed settings. There is no old-method choice or separate Reconstruction tab. Each node owns its IDs, representative ID, optional manual patch, repairs and accepted maps. Processing uses native Rust on the CPU.

```python
layer = editor.add_reconstruction({"analysis": {"family": "roof"}})["selected_layer"]
material = editor.wait_for_material(layer_id=layer)
settings = material["settings"]
settings["surface"]["representative_id"] = material["metrics"]["surface"]["representative_id"]
patch = material["metrics"]["surface"]["automatic"]
patch["depth_gain"] = 0.8
settings["surface"]["prototype"] = patch
editor.set_reconstruction(settings, layer_id=layer)
editor.wait_for_material(layer_id=layer)
editor.save_project("surface-stack.twproj.json")
editor.export_material("surface-material")
```

`surface.representative_id` is null for automatic selection or a structural region ID. `surface.prototype` is null for the automatic proposal or an object with `control` (4×4 height/width ratios, rows along and columns across the piece), `depth_gain`, `edge_width` (piece-width fraction) and `thickness` (height/width ratio). `metrics.surface` returns the representative ID, heuristic confidence, `automatic` patch and evidence/assumptions, even when a manual override generates the maps. Charts refit to current repaired IDs on the native worker.

To reset the patch, set `settings["surface"]["prototype"]=None` and apply the settings. Omitted/null surface settings in new procedural creation/editing normalize to representative surfaces; they do not select the old method. Previously saved projects can restore their accepted maps without rewriting authored IDs. Editing/updating an older procedural layer uses the new surface method. Imported geometry remains a separate external-map compatibility input; representative surfaces and `imported_geometry=True` are mutually exclusive. Old profile, tilt, bevel, shading-detail and elevation values are not mixed into the representative patch; per-region/group line weights still affect ink. The patch's depth gain controls its physical shape. The common `relief_scale` participates in bundle encoding and must not be applied a second time to these source-texel surfaces.

Native parameter editing uses a coalescing CPU draft preview bounded to 1024 pixels on the longest side. **Apply changes** commits the draft as one undoable settings change and generates full-resolution maps; **Revert** restores saved settings. Comparing Saved/Preview does not change the document. Draft previews never become saved/exported accepted maps. `view.get` exposes the canonical `inspector` and reconstruction preview status. Inspector 0 is Layer properties; the former inspector 3 is a compatibility alias for 0. The detailed editor stays within Layer properties and exposes one artist task at a time. `view.get.reconstruction.artist_task` is `shape`, `pieces`, `ink`, `repair` or `export`. Its `canvas_action` is null or an armed `repair_area`, `repair_source` or `overlap_area`; repair target/source readiness and `overlap_rect` describe transient selections, not accepted project edits. Canvas rectangles use source pixels with exclusive right/bottom. Task navigation and box selection do not increment document revisions. Explicit repair/piece/crossing actions use the existing undoable mutations.

Use the existing revision-guarded `reconstruction.settings` and ordinary `add_layer` operation above. No new protocol or model runtime is required. Automatic depth/convexity and overlap direction remain editable assumptions; these controls do not establish artistic accuracy or 8 GB hardware acceptance. See [the simplified workflow and verification record](docs/ReconstructionUX.md).
## Asset texturing extension

The version-1 transport also exposes the mesh-bound project commands described
in [AssetTexturing.md](docs/AssetTexturing.md). `capabilities.get` advertises
available methods, channels, GPU adapter information and limits.
`capabilities.schema` accepts `{"command":"paint.stroke"}` and returns the
parameter schema for that method plus additive metadata version 1: successful
`output_schema`/`output_schema_status`, actual omission defaults and `x-unit`
annotations, contextual request examples and host/project availability. These
annotations do not change validation, required fields or revision guards. Read
[AgentContracts.md](docs/AgentContracts.md) for the shared/legacy route boundary,
readiness requirements and schema interpretation.

For shared commands, `capabilities.schema` and offline CLI discovery return
`input_schema` and each non-null `output_schema` as self-contained JSON Schema
draft2020-12 objects.
Resolve local `#/$defs/name` references against the root of that individual
schema object, not the catalog or RPC wrapper. Only recursively reachable
definitions are included; no external definition pool is needed. Discovery
compaction preserves strict alternatives, defaults and `x-unit` annotations
without changing authored validation.

`texture-workshop --help` (also `-h`, `help`, `agent --help`, `serve --help`)
prints entry-point usage and exits before initializing a window, session, GPU
or user preferences. Unknown native options or missing option values fail on
stderr with nonzero exit status. Native image launch uses `--image`; opening
`.twproj` projects uses `project.open` or `serve --headless --project`.

Inspect the local executable's shared contracts before connecting:

```powershell
texture-workshop agent schema
texture-workshop agent schema paint.stroke
```

`agent schema [command]` requires no session, GPU, workspace or user-profile
initialization. With no command, `result` is an object keyed by the implemented
shared command names; with a command, it is the same description returned by
`capabilities.schema`. Both use the existing discovery metadata helpers. The
JSON envelope includes `source:"local_binary"` on success and failure. Unknown
command names, options and extra positional arguments fail with `ok:false`,
`error`, `error_code:"invalid_request"` and a nonzero exit status. This command
accepts no options. Local metadata describes this executable; query the connected
host's capabilities and schema before authoring because its build can differ.

The desktop and unattended host use `EditorSession` for asset commands. Start an
unattended session and attach the structured CLI client as follows.

```powershell
texture-workshop serve --headless --workspace D:\Assets\Washer --session session.json
texture-workshop agent --session D:\Assets\Washer\session.json call project.get
texture-workshop agent --session D:\Assets\Washer\session.json call paint.stroke --params-file stroke-command.json
```

`agent` and `serve` validate the complete invocation before reading parameter,
session or project files, contacting a bridge, or initializing the host/GPU.
Use each option once and provide separate, nonempty values (`--option value`);
prefix relative paths beginning with `-` with `./`. Extra operands, unknown or
duplicate options, missing values and options for a different command reject.
Agent options may appear before or after its command. `call` accepts one method
and optional `--params-file`; `stream` accepts only `--session`; `wait` requires
positive `--job` and bounded `--timeout-ms`. All require `--session`. Invocation
errors return one JSON `invalid_request` envelope and nonzero exit status.
`agent schema` keeps its separate, strict offline form described above.

`serve` requires `--headless`; its value options are `--workspace`, `--session`
and `--project`. `--read-only` is an independent flag: it protects authored state
both with an initial project and with the default empty host. Invalid serve
arguments fail on stderr with nonzero exit status before host initialization.

CLI results use JSON on stdout and diagnostics on stderr. Failures include
`error_code`. The Python `WorkshopError.code` exposes that field. Session files
contain authentication material and must remain outside reports and logs.

For repeated calls, use `texture-workshop agent --session <file> stream` and
write JSONL objects to stdin: `{"id":"inspect-1","method":"project.get","params":{}}`.
Each nonempty line receives a flushed JSON response with the same `id`; malformed
requests use `id:null` when correlation cannot be recovered. Unknown/duplicate
envelope fields and lines over 3,900,000 bytes are rejected; later valid lines
remain usable. The final line may end at EOF. Stream IDs correlate responses;
use `session_id` and `request_id` inside `params` for receipt recovery. Streaming
does not infer revisions, retry edits or combine separate lines atomically.

`agent --session <file> wait --job <id> --timeout-ms <milliseconds>` polls on the
client with backoff and a total deadline, including RPC time. Timeout must be
1–86,400,000 milliseconds. Completion returns the normal JSON result envelope;
error, cancellation and timeout fail, with timeout code `timeout`. This does not
cancel the job. The owner continues processing other clients.

### Atomic agent batches and preflight

`transaction.apply` members can declare an `as` alias. Later members may use
`{"$ref":"paint.selected_layer"}` as a parameter value, referring to a prior
member's result field. Aliases are unique ASCII identifiers of at most 64
characters. References traverse named object fields; forward, unknown or
malformed references fail before commit. Numeric IDs remain supported.

```json
{
  "expected_revision": 12,
  "commands": [
    {"as":"paint","method":"asset.layer.add","params":{"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}},
    {"method":"asset.layer.update","params":{"texture_set_id":1,"layer_id":{"$ref":"paint.selected_layer"},"opacity":0.7}}
  ]
}
```

`transaction.validate` accepts the same guarded batch. It validates an isolated
candidate without changing document, revision, history or ID allocation, or
scheduling evaluation. Returned results are provisional: IDs are not reserved.
Apply still needs the observed revision and may conflict. Both commands retain
the 1–64 authored-command bound and project writeability/revision guards.
Jobs/file operations remain separate. Nested misspellings, declared bounds and
malformed vectors reject rather than silently dropping fields, including raw
`paint.stroke_file` input before deserialization. Float fields retain their
declared stored precision when validating native serialized values.

The SDK exposes `validate_transaction(commands, expected_revision=...)` alongside
`transaction`. The CLI describes `transaction.validate` with `agent explain`.

### Live reusable-asset library

`library.list`, `library.search` and `library.get` inspect live generic/legacy
alpha manifests without decoding images or running pack code. Search accepts
optional `query`, `kind`, `pack`, `offset` and `limit` (1–1000, default 20); get
requires a qualified `id`. Results include completeness/errors, metadata,
working/preview paths and deterministic metadata relevance. Visual fit still
requires inspecting the shortlist.

Default roots are application-bundled `assets/` (the source asset directory in
development) and the workspace's managed `.texture-workshop/brush-presets/`.
An optional `root` replaces those defaults and stays within the current workspace.
Discovery budgets 65,536 directory entries across roots and sample-project
enumeration, with one lookahead entry to detect overflow. Exhaustion reports `complete:false` with
errors; narrow the root before treating a missing search result as conclusive.
`library.import` requires `id` and `expected_revision` and embeds a validated
selected image, returning its resource hash as an undoable edit. Image decoding
keeps the existing minimum 8×8 and 40-million-pixel bounds, 128 MiB encoded limit
and supplied alpha-checksum validation. This imports image resources; it does
not open starter projects or execute material/brush scripts.

The SDK provides `library_packs`, `search_library`, `library_asset` and
`import_library_image(..., expected_revision=...)`. See
[AssetLibrary.md](docs/AssetLibrary.md) for manifest and selection guidance.

### Procedural brush coverage and surface particles

Evaluator-2 brush strokes accept optional `brush.procedural_alpha`:
`{"version":1,"nodes":[{"type":"stripes","frequency":6,"rotation_degrees":0,"phase":0,"width":0.45,"feather":0.1}],"output":0}`.
The bounded scalar graph has 1–32 topologically ordered nodes. Inputs refer only
to earlier indices. Nodes are constant, ellipse, rectangle, stripes, seeded
fractal value noise (1–6 octaves), levels/invert and combine
(multiply/add/subtract/minimum/maximum/average). Coverage is clamped to 0–1 and
multiplies bitmap alpha within brush stamps, including masks and erase. Polygon
fills retain their fill coverage. Exact parameter ranges are in
`capabilities.schema` and `src/asset/procedural_alpha.rs`. This is a native graph;
SBSAR files and Substance graph compatibility are unsupported. Omitted fields
preserve legacy JSON and evaluator-1 replay.

Surface Paint/Erase strokes also accept `particles:{"settings":{...}}`. Omit
`capture` to resolve trajectories in the existing cancellable preparation worker
at `expected_revision`. UV and polygon paths, clone and material-sampling modes
are rejected. Raw stabilized requests accept the same particle intent after
resolving screen input. Painting a layer mask is supported.

`ParticleSettings` defaults: count 32, steps 60, duration 1 second, acceleration
`[0,-0.4,0]`, wind `[0,0,0]`, drag 0.7, initial_speed 0.02, spread_world 0.035,
radius_world 0.01, fade 0.6, boundary `stop`, restitution 0.5, seed 0. Distances
and speeds use imported object units and object units/second; acceleration and
wind use object units/second². Limits: 1–128 particles, 1–256 steps, 0.01–10
seconds and 32,896 resolved dabs. Births follow unfolded emitter arc length on
the same/adjacent faces; longer face jumps restart emission without bridges.
Each fixed step applies force with implicit drag, projects velocity onto the
face and advances position. Shared-edge transport crosses welded UV-split
vertices within one part/material; boundary stop/bounce uses retention 0–1.
Nonmanifold edges are boundaries. Every disconnected emitter run receives a birth;
if there are more runs than particles, increase count, add intermediate points
or split the gesture. Compact `paint.strokes` summaries count resolved particle
dabs without returning the capture payload. Each disconnected emitter run receives a birth;
if runs exceed count, increase count, add intermediate surface hits or split the
gesture. Remaining births are distributed by unfolded arc length. More than 32
edge crossings per step rejects
the stroke with advice to increase steps or reduce force. Preparation also
respects shared memory/work limits; reduce mesh, input or simulation settings
when rejected. These are surface streaks, without airborne fluid simulation.

Resolved `particles.capture` stores mesh_hash, texture_set_id and ordered
`dabs:[{point:{triangle,barycentric,pressure},direction,particle,age}]`. Settings
and captures are saved in v5 projects; replay never simulates again. A prepared
stroke, source metadata and resources commit as one edit/undo entry. Invalid,
cancelled and stale deliveries leave the document unchanged. Capture files can
use `paint.stroke_file`; aliases and preflight use the normal transaction path.
GPU work admission includes graph operations and particle stamps. Particle
changes conservatively invalidate affected channel tiles (and derived normals
for height). Interactive 4K and the reference-machine performance gate remain
separate acceptance work.

`paint.tool.set` / Python `set_brush_tool(set_id, layer_id, settings,
expected_revision=..., expected_tool_generation=...)` replaces the complete
native next-stroke draft returned by `paint.tool.get`. The CLI uses the dotted method name. It requires explicit targets,
observed revision and generation, an editable project and no reserved gesture.
It runs outside transactions and advances tool generation when values change,
without document revision/history. Include optional `settings.particles` and
`settings.brush.procedural_alpha`; omitted particle settings disable the draft.
Explicit agent strokes carry their own fields, independently of this draft.
Presets use envelope version 4 for either new feature; old versions 1–3 retain
their fields and byte-preserving settings round trips.

### Captured material sampling strokes

Evaluator-2 `paint.stroke` supports `mode:"clone_below"`, `"blur"` and `"smudge"`.
Send a normal explicit brush/path and optional
`sampling:{"settings":{"blur_radius_texels":4,"smudge_pull":0.5}}`.
The shared preparation worker captures source channels before one atomic commit;
no external image processing or extra import commands are needed. Targets must be
Paint content (`mask:false`). Blur/clone-below accept UV polygons; smudge requires
a path. Raw `paint.stabilized_stroke` requests accept the same `sampling` field.

Clone-below samples the visible stack prefix excluding its target and uses
`clone_offset` in UV units (within ±4). Blur/smudge sample the prefix including
previous target marks. Groups close with their existing composition. Replay then
uses the destination layer's usual mask/blend/opacity. Blur radius is 0.25–64
reference texels (default 4), a nine-tap linear-space filter. Smudge pull is 0–1
(default 0.5), a directional UV arc pull from an immutable gesture source, without
per-dab fluid feedback. At zero it leaves pixels unchanged. Mesh UV islands restart
the arc; at most 4096 bends are recorded. Brush channels choose what is captured;
brush channel values do not replace captured material values.

Prepared `sampling.capture` stores `mesh_hash`, `texture_set_id`, `layer_id`,
`source_revision`, authored `resolution`, exclusive top-left `rect` and channel
resource hashes. Smudge also stores `sampling.knots` as `[u,v,arc,run]` records;
arc is in reference texels, ordered within each run. Preserve these when replaying
or copying a stroke. Existing captures are not refreshed by later source edits.
Embedded `TWSAMP01` resources contain a 24-byte little-endian header (magic,
width/height/channel/zero flags) and RGBA float32 samples. Colour is sRGB encoded,
data linear, normals canonical +Y encoded, height metres. Capture excludes derived
height normals. Total captured bytes per stroke are capped at 32 MiB; the shared
64 MiB preparation budget includes overlapping allocations. Capacity errors request
shorter gestures/fewer channels, never implicit downsampling. v5 archives embed
resources; inspection returns hashes, never pixel payloads.

`paint.stroke` works in atomic aliased transactions; each member captures the
candidate prefix after previous members. `transaction.validate` performs the same
preparation but commits nothing. Current expected revision, request receipts,
cancellation and stale-result checks apply. Reconcile conflicts before retrying.

`paint.sampling.set` / Python `set_brush_sampling(set_id, layer_id, settings,
expected_revision=..., expected_tool_generation=...)` configures the native
next-stroke draft. It leaves document revision/history unchanged, preserves
projector/preset state, and resets on reopen. Explicit API strokes use their own
`sampling.settings` (or defaults), not this draft.
Native test regions add `asset-brush-mode-clone-below`, `asset-brush-mode-blur`,
`asset-brush-mode-smudge`, `asset-sampling-blur-radius`, `asset-sampling-smudge-pull`.

### Camera stencil and projection painting

`paint.tool.get` also returns independent `projector` settings. Use
`paint.projector.set` (SDK `set_brush_projector`) with explicit set/layer,
`expected_revision`, `expected_tool_generation`, and `settings` to configure the
native next-stroke draft. It changes its generation, without document revision or
history. It runs outside transactions. Presets preserve it; reopen resets it.

Agent-authored `paint.stroke`, stroke-file and stabilized requests accept an
optional `projector:{mesh_hash,view:{camera,viewport},settings}` capture. Explicit
strokes require evaluator version 2. Import images first and reference their
resource SHA-256. Draft configuration alone does not modify explicit strokes.
Settings are `enabled`, `stencil:{image,channel:"luminance"|"alpha",inverted,opacity}`
or null, `images` keyed by material channel, `offset`, `scale`,
`rotation_degrees`, `repeat`, `front_faces_only`, `height_scale_metres`, and
`height_midpoint`. Defaults/bounds are in the live schemas. Offset/scale use
captured viewport fractions with lower-left origin; negative scale mirrors.
Stencil coverage is linear and alpha-aware; projected colour uses sRGB, scalar
maps remain data, normals use encoded canonical +Y vectors. Projected height is
`(normalized_red - height_midpoint) * height_scale_metres`.

Each capture is immutable replay data stored in v5 archives. Existing strokes
omit this field and retain their evaluator semantics. Front-face and frustum
clipping apply to surfaces reached by the brush; this does not perform an
independent camera occlusion bake. Native controls and recovery are described in
[AssetTexturing.md](docs/AssetTexturing.md#camera-stencil-and-projection-painting).

### Portable brush presets

`paint.tool.get` requires an explicit Paint `texture_set_id` and `layer_id`.
It returns the current `revision`, `document_epoch`, `tool_generation`,
`settings`, `ready` and `unavailable_inputs`. With stabilization Off, Legacy settings are exactly
`{brush,surface_reach}`. Explicit mesh settings add required
`alignment:{type:"tangent_plane"|"fixed_plane"|"camera_plane"}` and
`sizing:{units:"object"|"viewport"|"texture"}` together. Radius is in metres,
captured logical viewport pixels, or the next stroke's reference texels. Each alignment
is its own strict tagged object; the notation above lists alternatives. Partial,
null or unknown mode/unit combinations reject. These are
next-stroke settings; changing them does not rewrite recorded strokes. Drafts
are session state, not archived brush strokes or authored layer parameters.

Enabled stabilization adds the strict settings object
`stabilization:{algorithm:"lazy_mouse_v1",uv_distance,screen_distance,finish}`.
Both distances are 0.25–512 and finish is `stop` or `cursor`. Disabled intent
omits this field entirely; distance/finish memories remain transient.

`paint.preset.list` accepts optional `root`, nonempty `query`, `pack`, `offset`
(default 0) and `limit` (1–100, default 20). Omit `query` for an unfiltered page.
Check inventory completeness and inspect a shortlist. `paint.preset.get`
requires a qualified `id`, with optional workspace `root`, and returns settings,
optional alpha metadata and `preset_sha256`. Its `available` flag only checks
the alpha's presence/encoded size; `verified:false` means apply must still
verify the checksum and decode it.

`paint.preset.save` requires `expected_revision`, explicit set/layer IDs, `name`
(1–128 characters) and explicit `settings`; optional `tags` contains at most 32
nonempty strings of at most 64 characters. Use `paint.tool.get.settings` to save
the current draft. Save captures that revision and embedded alpha, writes a
portable immutable pack, and returns `source_revision`, current `revision`,
`id`, `path`, `preset_sha256` and `reused`. It does not change the draft or
document. Identical verified saves reuse the pack; conflicts are preserved.

`paint.preset.apply` requires `expected_revision`, explicit set/layer IDs, the
inspected `id` and `preset_sha256`, and the observed `expected_tool_generation`;
`root` is optional. It verifies and prepares the selected pack off the owner
thread, then rechecks revision, target, draft generation and pending input before
committing. Native button requests also retain their selection binding.
On conflict, inspect and reconcile; do not retry stale guards. Release or cancel
pending drawing/picking, then wait for worker retirement before applying.

Apply returns settings, `tool_generation`, `resource`, `resource_imported`,
`ready:true` and `revision`. A newly embedded alpha is one ordinary undoable
document edit. An alpha-free or already embedded preset changes only the draft;
an identical apply changes neither revision nor generation. Undoing an alpha
import can leave the draft unavailable: reapply the preset or Clear alpha before
drawing. Accepted strokes retain their own brush snapshots.

Preset file operations run outside authored transactions, share normal
request-ID receipts, and use one bounded preparation worker (up to 32 receipt
waiters for the same pending request ID; a different concurrent request rejects).
A completed save remains published if its receipt is recovered later.
They are not export jobs; use the ordinary correlated command response/deadline
contract. SDK methods are `brush_tool`, `brush_presets`, `brush_preset`,
`save_brush_preset` and `apply_brush_preset`. Read the live CLI contracts before constructing settings.

For example, with observed Paint IDs and a connected SDK `client`:

```python
source = client.brush_tool(set_id, source_paint_id)
saved = client.save_brush_preset(
    set_id, source_paint_id, "Dry rake", source["settings"],
    expected_revision=source["revision"], tags=["rake"])
reviewed = client.brush_preset(saved["id"])
target = client.brush_tool(set_id, target_paint_id)
applied = client.apply_brush_preset(
    set_id, target_paint_id, reviewed["id"],
    expected_revision=target["revision"],
    expected_tool_generation=target["tool_generation"],
    preset_sha256=reviewed["preset_sha256"])
```

Use `applied["settings"]["brush"]` explicitly in a subsequent unattended
`paint.stroke`; that command does not consume an implicit native draft. Supply
the appropriate UV/surface path and, for `surface_brush`, captured reach.
JSONL stream requests use the same command/params, for example
`{"id":"brush","method":"paint.tool.get","params":{"texture_set_id":1,"layer_id":2}}`.
Substitute actual IDs and read that correlated response before guarded apply.

Portable packs use `texture-workshop-brush-preset`: version 1 for exact legacy
reference-texel settings, version 2 for explicit mesh alignment and size units,
version 3 when stabilization is enabled, and version 4 when procedural alpha or
particle settings are present.
Existing Object-v2 packs retain their exact bytes and metre meaning. Presets do
not save a reference resolution; the next stroke captures its own set resolution.
Old v1 canonical bytes/hashes and radius meaning remain unchanged. A v1 envelope
cannot carry explicit settings; a v2 envelope cannot carry legacy settings.
V3 requires enabled stabilization and accepts either footprint intent; v1/v2
select Off while retaining current transient trailing distances and Finish.
Packs store mode/unit intent, without a captured frame, camera, viewport or target.
Native fixed/camera gestures capture fresh context when they begin. Both use strict JSON and
optional original encoded alpha bytes with SHA-256 and `linear_coverage`
semantics. Pack settings keep `brush.alpha:null`; apply resolves the descriptor
to the embedded resource hash. See [the pack guide](docs/AssetLibrary.md#portable-brush-packs)
for storage bounds and publication limits.

### Temporary paint protection and polygon loops

`paint.tool.get.quick_mask` reports target-local `enabled`, `selection`, `image`,
`inverted`, `excluded_selection` and `excluded_parts`. `paint.quick_mask.set`
accepts the first four as `settings`; `paint.exclusion.set` replaces `parts`
(required, sorted/unique, at most 4096) and optional/null `selection_id`.
Both require explicit set/layer IDs, `expected_revision` and observed
`expected_tool_generation`. They advance tool generation when changed, without
document revision/history, and stay outside authored transactions. Quick-mask
updates preserve exclusions. Project/mesh reset clears these independent drafts.

For agent-authored strokes, supply compact `protection_settings` to
`paint.stroke`, `paint.stabilized_stroke` or prepared `paint.stroke_file`.
Its settings include mask fields plus `excluded_selection`/`excluded_parts`.
The existing worker resolves named selections against the revision-bound
candidate, including earlier transaction aliases, and captures immutable face
IDs. Native drafts are not read or changed. Supply explicit session/request
identity and use existing preparation status/cancel/receipts. Files require
`prepare:true` and reviewed `stroke_sha256` as usual.

Persisted evaluator-2 `stroke.protection` (also accepted on stabilized requests)
contains `mesh_hash`, nullable sorted/unique `triangles`, nullable `image`,
`inverted` and optional sorted/unique `excluded_faces`/`excluded_parts`.
Null triangles admit all faces; an empty list admits none before inversion.
Image red is linear data coverage. Exclusions apply after inversion and always
protect their targets. Raw material-sampling captures cannot be mask images.
Supply a captured snapshot or compact settings, not both. Original strokes
without protection preserve their serialization/replay. Source selection removal
does not retarget accepted snapshots; protection image references participate in
`asset.resource.*` replacement. Large captures may exceed preparation capacity.

`selection.create` accepts `polygon_loop:{triangle,direction}` with the current
mesh hash. Direction 0 traverses source-quad edges 0/2; direction 1 uses 1/3.
Alternatively omit triangle and provide a visible one-pixel `screen` rectangle.
This uses normal prepared transactions, receipts and cancellation, producing an
ordinary saved face selection. Boundaries/non-quads stop traversal; ambiguous
non-manifold edges reject atomically. Loops retain source-part isolation and
cross UV splits by source position identity. Inspect
`asset.mesh.source_polygon_count`; zero means topology is unavailable. Source
polygons are retained for new OBJ imports within 64 MiB/one million faces and
require archive v6; old triangle projects retain v4 support and old mesh identity.
Captured paint protection also requires v6, preventing older readers from silently
discarding its contribution. Owned layer effects require v7; `capabilities.get`
reports v4/v5/v6/v7 support.
Image imports into a document with captured protection use the existing prepared
command service and require observed revision plus explicit session/request IDs.

View settings and screen intents optionally carry sorted/unique `hidden_parts`
and `hidden_faces` (maximum 4096 each). Hidden targets neither draw nor occlude
picking/selection. These are viewing choices and do not change authored maps,
geometry or exports. Native captures invalidate when visibility changes.

### Asset command families

| Commands | Contract |
| --- | --- |
| `asset.import`, `asset.mesh` | Import OBJ/glTF/GLB, inspect mesh hash, bounds, parts and assignments. |
| `asset.pick`, `asset.surface` | Resolve world rays or bound triangle/barycentric coordinates. |
| `asset.capture`, `asset.pick_view`, `asset.sample`, `asset.diagnostics` | Capture revision-bound observation bundles, resolve camera pixels and inspect evaluated channels. |
| `asset.image.import` | Embed a workspace image, retain checksum and optional provenance. |
| `asset.mesh_map.generate/import/inspect` | Prepare/normalize explicitly targeted geometry-data roles, inspect a provider with bounded optional preview. |
| `asset.layers`, `asset.layer.add/update/remove/duplicate/move` | Inspect and edit an explicitly targeted texture-set stack. |
| `asset.layer.convert_to_paint` | Convert a UV Projection into a Paint layer in place, with a fixed texture as its initial content. |
| `asset.layer.mask.update` | Patch selected mask metadata while preserving recorded mask strokes. |
| `asset.effect.list/add/update/remove/move/duplicate` | Inspect/edit the explicitly targeted layer's ordered mask or content effects. |
| `asset.resolution` | Set authoring resolution while retaining stroke reference resolution. |
| `selection.create/get/list/remove` | Name face lists, parts, materials, UV islands, screen regions or source-quad loops; read bounded face pages. |
| `paint.stroke`, `paint.stroke_file`, `paint.strokes`, `paint.remove_stroke` | Record or inspect UV/surface paths, paint, erase and clone. |
| `paint.stabilized_stroke`, `paint.preparation.status/cancel` | Prepare lazy-mouse strokes with recoverable identity, then atomically publish or cancel. |
| `paint.tool.get`, `paint.preset.list/get/save/apply` | Inspect next-stroke drafts and discover, inspect, save or guardedly apply portable brush packs. |
| `transaction.apply`, `history.undo/redo` | Atomic authored batches and revision-guarded history. |
| `project.open`, `project.save` | Portable v4–v9 archives and exclusive writer ownership. |
| `asset.export`, `job.status`, `job.cancel` | Snapshot evaluation and staged fresh-directory publication. |

On the native host, `history.redo` can restore an asset snapshot after Undo
returns to the previous legacy tile document, including an undone recovery.
Use the current `expected_revision` from `project.get`; a stale redo preserves
both document and history. The next redo snapshot retains the shared asset
route across this boundary; ordinary native tile routes retain their legacy
contracts.

### Current-mesh geometry maps

Create `asset.layer.add` with `operation:{"type":"mesh_maps"}`. The data-only
operation owns settings and bindings, has no beauty channels/masks/effects and
uses the normal layer identity, parent, enable, reorder, duplicate and history
paths. Bindings are produced by generate/import; no second project registry exists.

`asset.mesh_map.generate` requires `texture_set_id`, `layer_id` and the standard
mutation guards. Optional `settings` uses `resolution` (default[1024,1024], axes
1–2048), distinct `roles` (`ao`, `curvature`, `object_normal`, `position`; default
all), `ao_distance` (0.00001–2 mesh diagonals, default0.05), `ao_samples` (8–128,
default32) and nullable saved-region `selection`. It runs on the existing prepared
worker; poll/recover/cancel with `paint.preparation.*` and the same request
identity. Results include revision/target, stored roles, covered texels and an
honest peak-byte estimate. Publication is atomic and records one history entry.
If the generation deadline expires, recover that request's receipt and read the
current revision and bindings. When it retired without committing, a fresh
revision-guarded request can keep the map size and use fewer AO samples.

`asset.mesh_map.import` requires the target, `kind`, workspace `path` and `source`:
`mesh_hash`, `bounds_min`, `bounds_max`, `encoding` and positive `curvature_scale`.
Read hash/bounds from `asset.mesh`; these bind the input to the current object.
`canonical` requires a typed `.twmap` blob with matching role and scale1. `unorm`
uses8/16-bit image data: normal RGB becomes signed XYZ then normalizes; curvature
becomes `(2R−1)*scale`; AO/position remain normalized data. `signed` reads normal/
curvature values directly (curvature multiplies scale) and treats position RGB
as object coordinates normalized against the declared bounds. Floating image
files are unsupported; canonical blobs retain unrestricted signed curvature.
No sRGB or export-Y conversion occurs. Imports use the same immutable binding
and validation as generated maps; file changes are captured by source checksum.

`asset.mesh_map.inspect` requires explicit set/layer/kind, expected_revision,
session_id and request_id;
it is read-only and prepared, including on disabled providers. It returns role,
resource identity, actual dimensions, covered-texel count and RGB min/max over
covered pixels. `preview:false` omits pixels for agent reports. Default preview
is at most128px per axis with `preview.resolution` and `preview.rgba_base64`; it
is diagnostic display data and does not replace canonical map values.

Bindings record mesh/set/material/UV0, actual map size, object bounds and generated
or imported provenance. Canonical blobs use top-left RGBA-f32 Data with coverage
alpha: AO[0,1] (1=open), curvature signed dimensionless mean-curvature×mesh-diagonal,
object normal signed unit XYZ, position[0,1]XYZ (degenerate bounds axis0.5). Last
effectively enabled role-bearing provider wins in tree order; validate that
winner, never silently fall back. Disabled stored bindings are validated too.
Map size must match its blob, never current preview/export dimensions:1K inputs
remain valid at2K output. Active/deduplicated typed-map upload is capped at128MiB
alongside existing general/device admission. Generation output is separately
capped at128MiB and transient scratch stays64MiB; preflight reports simultaneous
current resources/output/work. Overlaps and over-budget requests reject before
publication. These representations requirev9 even disabled; legacyv4–v8 rules
remain exact for old documents. Portable consumer templates strip MeshMaps
providers/blobs and defer only semantic-role resolution; ordinary archive reads
and raw image references stay strict, and apply validates destination roles.

### Convert a UV projection to Paint

`asset.layer.convert_to_paint` is a prepared authoring command. Supply the
`texture_set_id`, `layer_id`, `expected_revision`, `session_id` and `request_id`.
It returns `revision`, `texture_set_id`, `selected_layer`, `base_resolution` and
`stroke_count` (initially zero). The Python SDK exposes `convert_to_paint`. Use the normal preparation receipt and
cancellation methods. The command takes applied UV placement and creates one
history entry. It preserves layer settings and the layer ID. Conversion is a
standalone command. `asset.layers` and `project.get` summarize the resulting
operation as `type: paint` with `base_resolution`. The archive v10 Paint base is
generated by the conversion command. Image inventory reports its dependencies
as `paint_base` uses. Resource replacement skips fixed Paint bases.

### Object material projection

The existing `asset.layer.add/update` Projection operation accepts optional
`mapping`. Omit it, or use `{"type":"uv"}`, for the original UV mapping and
archive eligibility. Stored object modes require archive v9, even when disabled.
The same operation is accepted by CLI, Python `add_material_layer` /
`update_material_layer`, the CLI and portable material stacks; target set/layer IDs
and observed `expected_revision` remain required.

```json
{
  "type":"projection",
  "images":{"base_color":"embedded-image-hash","roughness":"embedded-roughness-hash"},
  "offset":[0,0],"scale":[1,1],"rotation":0,"repeat":true,
  "mapping":{
    "type":"triplanar",
    "transform":{"origin":[0,0,0],"rotation_degrees":[0,0,0],"tile_size":[0.25,0.25,0.25]},
    "blend_sharpness":4,
    "height":{"scale_metres":0.01,"midlevel":0.5}
  }
}
```

`object_planar` uses the same transform/Height fields and requires `axis:"x"`,
`"y"` or `"z"`; it omits blend sharpness. Positive tile sizes are object metres
(minimum 0.000001); rotations apply X, then Y, then Z in degrees. The existing
texture offset/scale/radian rotation/repeat apply to every channel after object
placement. Select contributing channels through the layer's `channels` map.
Image normals are encoded canonical +Y tangent normals. Signed chart axes and
texture rotations/reflections reorient detail onto the smooth mesh normal;
triplanar blends directions in object space, then converts to the mesh's actual
UV tangent frame. A neutral +Z image leaves the underlying smooth normal intact.
Object modes bilinearly filter all source channels by alpha coverage. RGB under
fully transparent texels contributes no data, relief or normal direction.
Height becomes `(red - midlevel) * scale_metres` once; use scale 1/midlevel 0 for
an already metre-valued float source. The scale is finite within ±10 metres and
midlevel is 0–1. Ordinary UV Height sampling retains its original behavior.

Object projection still writes the existing UV atlas. Inspect `asset.diagnostics`
first. Overlapping UV islands cannot encode different object-space results in
the same texel. Mirrored islands with distinct UV texels retain their tangent
handedness. Use verified usable regions and keep image sources embedded for portable
reopen. Reconcile revision conflicts before another edit; prepared edits retain
the existing cancellation/receipt and one-Undo behavior.

### Channel mixing and portable stacks

`asset.layer.update` accepts `channel_mixing`, keyed by material channel name.
It replaces the whole override map; `{}` restores inheritance. Each entry has
`opacity` (finite 0–1, default 1), optional `blend` (null inherits the layer blend)
and `normal_blend` (default `reoriented`). Opacity multiplies layer opacity and
source/mask coverage; it does not enable channels absent from `channels`.
Layer-wide and per-channel blends accept `normal`, `multiply`, `add`, `screen`,
`overlay`, `subtract`, `difference`, `minimum`, `maximum`, `average`, `exclusion`.
For destination D/source S, added modes compute D−S, abs(D−S), min(D,S), max(D,S),
(D+S)/2 and D+S−2DS before coverage composition. Colour is linear; signed Height
is not clamped. Normal overrides reject scalar `blend`: use `normal_blend`
`reoriented` (legacy RNM), `whiteout` (XY sums/Z products), `linear` (normalized
direction sum), or `replace` (incoming direction). Degenerate whiteout/linear
sums use +Z. Other channels reject non-default normal modes. Nonempty overrides
or extended blend modes require archive v8, including disabled layers.

`asset.preset.list` requires `kind:"material"|"mask"`, with optional query, pack,
offset and limit (1–100); empty/whitespace query lists all. `asset.preset.get(id)` returns metadata, required_mesh,
layer_count, preset_sha256 and verified:false; full archive validation occurs at
apply. List/get/apply accept library `root`. `asset.preset.save` requires observed
revision, texture_set_id, layer_id, kind and name; tags are optional. Material
captures the selected subtree; mask captures its complete mask/effects. Used
images are embedded; external source tracking is omitted. The existing managed
preset library publishes immutable data-only packs and verifies identical reuse.
Encoded packs are limited to 128 MiB; apply also obeys shared scratch admission.

`asset.preset.apply` requires expected_revision, session_id, request_id,
texture_set_id, id and inspected preset_sha256. Shared prepared authoring owns
receipt/status/cancel guards and one atomic undo step. Material appends a fresh-ID
subtree at the root or optional Group `parent`; mask requires layer_id and
replaces its complete mask. Selection/effect/layer IDs are remapped; resources
are verified. Fill/image stacks work across meshes. Captured painting/selections
retain their source-mesh binding and existing captured texture-set bindings;
mismatches reject. Native controls are in selected Layer Properties under
Per-channel mixing and Reusable material and mask. SDK helpers are
`material_presets`, `material_preset`, `save_material_preset`,
`apply_material_preset`; mixing uses `update_material_layer`. Use `agent explain` to inspect the CLI fields.

### Owned mask and content effects

Read the running command schema before using this family. `asset.effect.list`
requires `texture_set_id`, `layer_id` and `scope: "mask" | "content"`, returning
the ordered `effects` plus revision and scope. Mutations additionally require
`expected_revision`; update/remove/move/duplicate require the stable `effect_id`.
Add requires `operation`. Add/update accept name, enabled, opacity (0–1) and
nonempty affected channels. Move uses the final zero-based bottom-to-top
`destination`. Mutation responses contain revision, selected_layer, effect_id
and scope. Each successful change is one Undo; stale/invalid changes are atomic.
Resolved-document preparation still requires session_id/request_id, with the
normal preparation, cancellation and receipt flow. Authored transactions work
through the same commands. Effects and duplicated layer subtrees keep unique IDs.

`levels` takes input/output bounds and gamma (0.01–100). `curves` takes 2–16
strictly ordered `[input,output]` knots, with `linear` or shape-preserving `smooth`
interpolation and clamped end values. Knot coordinates are finite within ±1e6,
with increasing inputs separated by at least 1e-9. `contrast` takes gain `contrast` (0–16),
`pivot` (default .5) and additive `brightness` (default 0):
`(value-pivot)*contrast+pivot+brightness`. These operate on linear colour or
scalar values; signed Height coordinates remain metres. Normal vectors are
rejected. Content-only `hsl` accepts hue_degrees (−180–180), saturation multiplier
(0–4) and additive lightness (−1–1), on base_color/emission only. Its nonidentity
colour adjustment works within bounded 0–1 linear RGB; identity preserves input.
Alpha is retained by tonal operations.

Mask-only `combine` takes a live source: `{"type":"image","image":"<hash>"}`
(embedded red channel) or `{"type":"selection","selection_id":<id>}`.
Its modes are replace, multiply, add, subtract, minimum, maximum and difference
(absolute difference), with optional source inversion. The effect strength mixes
the prior value with the combined result. Mask coverage clamps to 0–1 after each
effect. Changes to the saved selection or shared image change the evaluated
source; image usage/replacement reports identify `target.kind: "mask_effect"`
and the stable effect_id. These effects do not reference transient quick masks.

The same mask-only operation also accepts a typed mesh-aware source:
`{"type":"mesh_generator","generator":{"kind":"cavity_dirt"}}`.
`kind` is `cavity_dirt`, `convex_edges`, `direction` or `position`; discovery's
`mesh_generator` definition contains all defaults, bounds and units. For example,
`asset.effect.add` with explicit `texture_set_id`, `layer_id`, `scope:"mask"`,
`expected_revision` and
`"operation":{"type":"combine","source":{"type":"mesh_generator","generator":{"kind":"convex_edges","sensitivity":2}},"mode":"multiply"}`
adds edge emphasis to that layer's existing mask. Use the ordinary effect
strength, combination, inversion, order and per-channel material mixing.

Cavity dirt uses weighted `1-AO` and negative signed curvature; default AO weight 1
and curvature weight 0 require only AO. Convex edges use positive curvature.
Curvature sensitivities scale dimensionless mean curvature times mesh diagonal
before clamping to 0–1. Threshold/falloff use smooth transitions. Direction compares
the normalized object normal with a nonzero object-space direction; default is
+Y. Position uses full-object normalized bounds on the selected x/y/z axis:
above/below transition across `range`, while band feathers outside it. Only
active terms require maps; zero structural inputs produce zero coverage.

Optional `"breakup":{"amount":0.1,"frequency":8,"seed":42}` applies smooth seeded
object-space modulation that only reduces the structural mask. Amount defaults
to 0; position is required for breakup only when it is active. Geometry-map
coverage participates in the result, and uncovered texels do not contribute
fabricated map values. The last effectively enabled role-bearing Mesh maps
provider in the destination set is authoritative. Missing, stale or wrong-context
bindings reject atomically; no older-provider fallback or implicit baking occurs.
Generate or import the required maps first. Validation and mutation use the
existing cancellable preparation/receipt path.

Only active, deduplicated typed map inputs upload. Their payloads plus image
descriptors have a cumulative 128 MiB cap and also obey remaining device/material
capacity; use default 1K maps for previews and up to 2K exports. Input dimensions
need not equal output dimensions. Stored generators require archive v9, including
disabled instances. Material/mask templates retain settings and semantic role
requirements, omit source mesh-map layers/blobs, and resolve destination inputs
with full validation before apply. Existing project-format eligibility and old
effect arithmetic are unchanged when these representations are absent.

`blur`, mask-only `dilate`/`erode` and content-only `sharpen` take
`radius_uv: [horizontal,vertical]`, each
0–1/32 of its texture dimension. Resolved radii round up to whole texels. Blur is
a separable rectangular box average; dilation/erosion use rectangular maximum/
minimum. Sharpen is an unsharp mask with amount 0–16 (default 1); its alpha is
retained. Blur uses premultiplied linear colour/coverage, including strength, to
avoid transparent RGB bleeding. They process the previous ordered result, clamp at texture edges and
apply strength after both axes. The summed spatial halo is limited to 256 texels
per axis at the requested evaluation resolution, with the existing GPU memory
budget; excessive requests reject rather than truncate the radius.

Content-only `warp` takes per-axis maximum `displacement_uv` (0–1/32), a full u32
`seed` and noise `frequency` (1–256 UV cells, default 8). With optional embedded
`image`, red/green instead drive U/V displacement in −1–1 (0.5 is neutral), read
as data; the image's alpha is ignored. Noise is deterministic, and noise controls
are retained while an image is selected. Warp samples the previous ordered result
with coverage-safe bilinear filtering and edge clamping. It shares the summed
256-texel halo/budget limit. Its image usages report content_effect/effect_id and
participate in shared replacement. Spatial content filters currently require a
Fill, Paint or Projection layer; groups/adjustments reject atomically. Their
tonal effects and spatial masks remain supported. Group/adjustment spatial
content remains an explicit extension gate.

Each scope supports at most 32 effects, with 4096 total per project. Effect
configuration belongs to that layer; drafts and preview controls are not saved
parameters. Any owned effects, including disabled ones, require archive v7.
Empty stacks retain their old serialized shape and v4/v5/v6 eligibility. Current
native/runtime evidence and remaining extension gates are tracked in
[the execution table](docs/AgentTexturing-progress.md).

`asset.layer.mask.update` requires `expected_revision`, `texture_set_id` and
`layer_id`, plus at least one edit: `selection` (positive selection ID or null),
`image` (64 lowercase hexadecimal resource hash or null), or `inverted` (boolean).
Omission preserves that field; null clears selection/image bindings. The target
selection/image must exist. Unknown fields, including `strokes`, are rejected.
The response is exactly `{revision,selected_layer}`. A no-op preserves revision
and history; invalid or stale edits leave the document unchanged. Existing
optional request identity rules apply; supply explicit `session_id` and
`request_id` when resolved-document preparation applies, then use the preparation
status/receipt flow below. This authored command supports `transaction.validate`
and `transaction.apply`, including aliases and one Undo for the applied batch.
`asset.layer.update` with `mask` retains its full-mask replacement semantics.
SDK `update_material_layer_mask(set_id, layer_id, expected_revision=observed,
**changes)` requires the observed revision explicitly. Read the running command
schema before building the edit; do not fetch/resend stroke arrays to change
mask metadata.

`selection.create` additionally accepts a `screen` intent with `camera`,
`viewport: [width,height]` and `region`. Use a rectangle
`{"shape":"rectangle","bounds":[left,top,right,bottom]}` or a lasso
`{"shape":"lasso","points":[[x,y],...]}` of 3–256 vertices. Coordinates are
top-left pixel edges in the captured logical viewport; rectangle right/bottom
are exclusive. Visible-only, opacity and backface controls default to true;
optional `materials` limits selected faces while other materials still occlude.
Selection resolves whole face IDs at covered pixel centres, not a painted pixel
mask or camera-visibility constraint on future brush strokes.

For a pre-paint review, create named polygroups using `selection.create`
with the current mesh hash and triangles, parts, or a resolved selection intent.
`selection.update` takes a stable `selection_id` and an optional `name` or
replacement `triangles` with the current `mesh_hash`. Use the observed
`expected_revision`. Updates preserve mask references and participate in Undo.
The SDK exposes `create_selection` and `update_selection`.

`selection.split` takes `selection_id`, the current `mesh_hash`, a new
`name` and a `path`. Use `{"type":"edges","edges":[[triangle,side],...]}`
for exact zero-based addresses. With whole source polygons, `triangle`
identifies the containing polygon and `side` indexes its original corners
in winding order. Otherwise `side` indexes the triangle's three corners.
The side joins corner `side` to the next corner, wrapping at the last side.

Use `{"type":"curve","view":{...}}` or `{"type":"pick_edges","view":{...}}`
with `camera`, logical `viewport`, top-left pixel `points`, and optional
`hidden_parts`/`hidden_faces`. Curve samples snap to a nearby visible edge
path. Edge picks resolve to the nearest side of the visible polygon within
12 logical pixels. The cut must separate one connected component into two.
The command is prepared and cancellable. Supply `expected_revision`,
`session_id` and a unique `request_id`. The SDK exposes `split_selection`.
The reply contains the new `selection_id` and the kept `source_selection_id`.
The original retains the larger side and other disconnected regions.

Request `{"type":"polygroups"}` as a view's mode in `asset.capture`.
The capture includes `<view>-polygroups.png` and a `polygroups` legend in
`observation.json` with selection IDs, names, RGB swatches, and reserved
unassigned and overlap colours. The pass uses 3D face membership and geometry
visibility independent of material opacity. Inspect from multiple angles
before using the selections as paint masks.

Supply current `mesh_hash`, `expected_revision`, explicit `session_id` and a
unique `request_id`. Screen resolution uses the existing cancellable authored
preparation worker. Poll/recover/cancel through `paint.preparation.status/cancel`
and receipts as for prepared strokes; retry only the identical request identity.
Nontrivial authored opacity requires GPU evaluation of the guarded candidate at
its exact authoring resolution. Its retained RGBA opacity maps and readback
windows share the existing 64 MiB preparation scratch limit; large maps/many
sets can exceed it. `respect_opacity:false` uses geometry only.
The schema bounds sampling to 4096 per axis and the domain limits raster work;
over-budget selection fails before commit. No camera intent is saved in projects.

To create and bind in one Undo, use `transaction.apply` with `selection.create`
aliased as `region`, then `asset.layer.mask.update` with explicit target IDs and
`selection:{"$ref":"region.selection_id"}`. Existing mask image/strokes/inversion
are preserved. Earlier transaction edits participate in selection evaluation;
an invalid, empty, stale or cancelled selection rejects the entire candidate.

`selection.get` requires `selection_id`; `offset` defaults to 0 and `limit` to
128 (maximum 4096). Limit 0 returns metadata without faces. The read-only result
contains `revision`, `selection_id`, `name`, `mesh_hash`, `total_triangles`,
`offset`, `next_offset` (null on completion) and `triangles`. Python exposes
`selection(id, offset=..., limit=...)` and `create_screen_selection(...)`;
The CLI uses these same shared command contracts.

`paint.stroke` also accepts `path: {"space":"uv_polygon","points":[[u,v],...]}`
for a filled, simple polygon in lower-left-origin UV coordinates. Supply 3–256
vertices inside `[0,1]`; crossing, touching or degenerate edges are rejected.
Use the existing version 1 stroke and brush fields, with `alpha: null`. The fill
has uniform `opacity × flow` coverage; radius, hardness, spacing, jitter and
pressure do not affect it. Paint, erase, clone, channel and mask behavior follows
the existing stroke path. The mutation still requires `expected_revision` and
an explicit texture set and layer.
All mutations and exports require `expected_revision`. Layer commands require
`texture_set_id` and `layer_id`, except creation, which returns the new ID.
Transactions contain 1–64 `{method,params}` entries and accept authored operations
only. Their outer revision protects the entire candidate and one history entry.
Unknown top-level fields and invalid supplied parameter types are rejected before
commit, including transaction members. Omitted optional fields keep their defaults.
Inner transaction commands inherit the outer revision and request identity.

`project.get` returns `session_id`, `revision`, `kind`, mesh metadata, texture-set
and layer summaries, and resource provenance. Large mesh and pixel data remain
outside the response. `paint.strokes` pages recorded paths and enforces the
transport response bound. `paint.stroke_file` reads a bounded workspace JSON file.

Optional `request_id` requires `session_id`. An identical retry receives its
stored receipt before revision checks. Reusing the ID with different parameters
fails. Receipts are session-local and retain up to 512 results. Clients must reconcile a revision
conflict against a new `project.get` response.

The `render.status` response carries accepted `revision`, `rendered_revision`,
`ready`, `material_ready`, `gpu_available` and any evaluation `error`. Accepted
edits become visible when evaluation reaches that revision. Export jobs return
`job_id` and `state="accepted"`. Job states are `running`, `complete`, `error` and
`cancelled`. Cancellation is cooperative and preserves an already published
successful result.

For asset projects, `render.status.evaluation_stats` reports tile dispatches,
reused channels/sets and retained map bytes for the last accepted evaluation.
These counters do not measure total RAM/VRAM or end-to-end latency.
Native `view.get.asset.display_ready` is separate: it requires the current
revision's scene and completed native preparation. The last accepted frame can
remain visible while this is false. Wait for matching `revision` and
`rendered_revision`, no error, and display readiness before a native screenshot.
Readiness describes frame preparation rather than an OS/compositor timestamp.

### Material data

The in-progress L15 storage foundation optionally records `resource_sources` on
an asset project, mapping embedded image hashes to 1–16 workspace-relative or
qualified-library source descriptions. It is absent for untracked projects and
requires archive v5 when present. External files are not required for reopen or
embedded replay. This currently has no shared resource-update commands; consult
the running command catalog before requesting source tracking or replacement.

Channels are `base_color`, `roughness`, `metallic`, `normal`, `height`, `occlusion`,
`emission` and `opacity`. Layer/channel values are four-component arrays. Color
values use sRGB encoding, scalar data remains linear, authored normals are signed
tangent vectors, and height uses signed metres. Evaluated normal textures use
encoded +Y. Images have top-left rows and authored UV paths use lower-left UVs.

Operations are tagged `fill`, `paint`, `projection`, `adjustment` and `group`.
Each layer has enable, parent, opacity, blend, channel selection and a mask.
Masks combine optional selection/image bindings and recorded strokes, then invert.
Groups isolate child output. A clone stroke samples its selected layer before
that stroke, offset by `clone_offset` in UV space.

Stroke settings include evaluator version, reference resolution, paint mode,
brush, path and clone offset. Brush radius uses reference texels for existing
paths; for `surface_brush_frame` it follows the selected Object/Viewport/Texture
unit. Other settings include
hardness, opacity, flow, spacing, angle, seeded size/angle variation, optional
alpha resource and explicit channels. A UV path contains `[u,v,pressure]` points.
A surface path contains mesh hash, world radius and triangle/barycentric samples.
Use `capabilities.schema` for exact field names and current bounds.

For configurable tangent-disc reach, use evaluator `2` and the strict new path
tag `surface_brush`. For example, this path fragment uses a placeholder mesh hash
and triangle; substitute identities and barycentric coordinates from a current
pick before submitting the complete stroke:

```json
{
  "space":"surface_brush",
  "mesh_hash":"<observed mesh hash>",
  "points":[{"triangle":0,"barycentric":[0.2,0.3,0.5],"pressure":0.7}],
  "radius_world":0.01,
  "reach":{"same_component":true,"normal_min_dot":0.1,"depth_radius":0.25}
}
```

`reach` is required; omitted members use the shown defaults. `same_component`
restricts stamps to the picked mesh component. `normal_min_dot` must be finite
and in `[-1,1)`; a target's normal dot must be strictly greater than the threshold.
Exactly `-1` disables this test, including opposite-facing surfaces. Finite
`depth_radius` in `[0,8]` multiplies the effective, pressure-sized and jittered
world radius to set depth on both sides of the stamp plane. Zero restricts depth
to that plane subject to floating-point geometry. This is not a camera visibility
test or geodesic surface wrap. Material assignment and selection/mask restrictions
still apply. The path, reach and point objects reject unknown fields.

The existing `space:"surface"` keeps its original fixed reach for both evaluator
versions. Native default reach records that legacy path; changed reach records
`surface_brush`. Both paint and mask strokes capture their settings, so later
tool changes and camera movement do not rewrite recorded strokes. The new tag
requires evaluator `2` and archive `5`; older readers reject the unknown tag
rather than silently discarding its reach settings.

#### Captured planes and radius units

Use evaluator `2` and strict `space:"surface_brush_frame"` for tangent-plane,
fixed-plane or camera-facing plane stamps. `brush.radius` is the single radius;
this path has no `radius_world`. Its strict `sizing` selects the interpretation:

| `sizing.units` | Radius and captured scale |
| --- | --- |
| `object` | Finite positive metres, including valid values below 0.01. |
| `viewport` | 0.01–8192 logical viewport pixels, scaled at each source stamp's captured-camera forward depth. |
| `texture` | 0.01–8192 texels at the stroke's saved `reference_resolution`, using the source triangle's local UV metric. |

Existing UV/polygon/surface paths and legacy preset radius bounds remain
unchanged. Texture sizing retains anisotropy and shear as a plane ellipse;
mirrored UVs do not reflect the alpha. Output resolution does not replace the
saved reference resolution. Singular or ill-conditioned projected UV metrics
reject with recovery to Object units or another plane.

For example, a fixed-plane path fragment is:

```json
{
  "space":"surface_brush_frame",
  "mesh_hash":"<observed mesh hash>",
  "points":[{"triangle":0,"barycentric":[0.2,0.3,0.5],"pressure":0.7}],
  "reach":{"same_component":true,"normal_min_dot":0.1,"depth_radius":0.25},
  "alignment":{"type":"fixed_plane","frame":{
    "tangent":[1,0,0],"bitangent":[0,1,0],"normal":[0,0,1]}},
  "sizing":{"units":"object"}
}
```

Use `alignment:{type:"tangent_plane"}` to transport orientation between
successive emitted stamp normals, restarting across components. Fixed frames
are object-space right-handed orthonormal bases; axis squared lengths, pairwise
dots and positive determinant must satisfy the 1e-4 tolerances. Source normals
must be nondegenerate; antipodal consecutive source normals require lifting and
starting another stroke. Authored numbers survive readback; compiled copies may
orthonormalize within tolerance.

Camera-plane alignment **or** Viewport units require a non-null
`view:{camera:{eye,target,up,vertical_fov_degrees,near,far},viewport:[width,height]}`.
Viewport dimensions are captured logical UI pixels. Omit `view` exactly when
neither condition holds; redundant context rejects. Source anchors must project within
the captured viewport and inclusive near/far forward depths. CLI callers supply
that context explicitly. Native gestures capture one tool binding/generation,
camera and logical canvas geometry before deferred picking; fixed mode takes
its frame from the first resolved source normal. DPI remains transient input
geometry and is not saved in the stroke.

Each stamp is an orthographic footprint in its selected plane. Its source depth
determines Viewport scale; destination depths do not resize that stamp. At FOV90,
viewport 800×400 and radius 16, source depths 1/2 give world radii 0.08/0.16 m.
Off-axis eye distance does not affect that scale. Oblique Tangent/Fixed planes
retain their foreshortening. Convert screenshot coordinates, dimensions and
radius from physical pixels using the captured pixels-per-point once before
submitting logical context; live DPI is not replay data.

Plane stamps preserve world alpha coordinates across reachable target depths;
they do not perform
perspective projection, visibility testing or geodesic surface wrapping.
Reach uses the selected plane for depth and the source normal for angle culling.
Depth scales with the largest effective world semiaxis. Spacing uses the
unpressured, unjittered minimum semiaxis at segment endpoints. Material, selection and
mask restrictions still apply. Unknown path/point/frame/view/camera fields reject.
The same tag supports paint, erase, clone and masks, with normal guarded history
and archive v5. Old tags retain their prior replay.

Owner validation checks source anchors and conservative stamp counts without a
topology/replay scan. A distant disconnected jump can exceed that conservative
count even if component restart would reduce the final stamps: lift/restart.
The cancellable worker rejects an unrepresentable positive intermediate radius
before dispatch. Exact zero size intentionally emits no coverage. On evaluation
failure, inspect current `render.status.error` and readiness; the last accepted
image can remain visible and is not a current export. Increase radius/minimum
size, shorten the path or undo, then wait for recovery. A successful preflight
does not guarantee later GPU capacity or numeric success.

Current discovery advertises `brush_preset_versions:[1,2,3,4]`,
`brush_alignment_modes:["legacy","tangent_plane","fixed_plane","camera_plane"]`
and `explicit_brush_size_units:["object","viewport","texture"]`. Read the
running host's schemas before using a mode; surface wrap remains separate.

SDK `paint_strokes(set_id, layer_id, offset=0, limit=16, mask=True)` inspects
mask strokes and their parallel Rust-provided digests. Omit mask for the existing
content query; offset/limit pagination is unchanged.

Set `summary_only:true` (SDK `summary_only=True`) to inspect large strokes without
their raw/dab arrays. The response always identifies `result_format` as `full`
or `summary`, including empty pages. Summary entries contain `index`,
`evaluator_version`, `mode`, saved-path `space`, `reference_resolution`,
`input_records`, `dab_records` and `source_reprepare_available`; the parallel
`stroke_sha256` array remains aligned. Old paths report stored point count and
zero saved-dab records. Reprepare availability describes the current bounded
session provenance, not certified historical visibility.

Default full pages retain their existing content and response bound. A single
valid large stroke can exceed 3500000 response bytes even at limit 1; use compact
summaries for its typed digest and guarded replacement. Summary mode hashes on
the worker without constructing a full JSON copy of the dab arrays.

### Stabilized strokes and preparation


`paint.stabilized_stroke` generates a resolved evaluator-2 stroke from ordered
pressure input. It requires explicit `session_id`, `request_id`,
`expected_revision`, `texture_set_id`, `layer_id` and `request`; `mask` defaults
false. These guards belong to the caller's observed state. Do not refresh the
revision or change identity to retry an uncertain result.

The strict request contains `reference_resolution`, `mode`, `brush`,
`clone_offset`, `settings` and `input`. Settings are
`{algorithm:"lazy_mouse_v1",distance:16,finish:"stop"}` with distance 0.25–512.
Input is either `space:"uv"` with ordered `{position:[u,v],pressure}` points, or
`space:"screen"` with points, `mesh_hash`, `view` and `footprint`. Screen positions
are top-left logical pixels in the captured viewport; UV is lower-left. Screen
footprints are strict Legacy `{type:"legacy",radius_world,reach}` or explicit
`{type:"explicit",alignment,sizing,reach}`. Raw explicit alignment carries mode
intent only; the worker captures the Fixed plane at the first valid hit. Read
the running schema for exact Brush, view, reach and tagged alternatives.

UV distance uses saved-reference texels. Screen distance uses captured logical
pixels, independent of Object/Viewport/Texture brush size. Screen dab spacing is
fixed at the first valid hit from the projected unpressured ellipse's smaller
singular value multiplied by brush spacing. It must be 0.25–32768 logical pixels;
out-of-range or undefined metrics reject without clamping. Adjust radius,
spacing or view, then submit a new guarded gesture. The quarter-unit visibility
lattice is approximate; smaller visibility gaps can escape it.

Successful responses retain `revision`, `selected_layer` and `stroke_count`,
adding `generated_in_this_session:true` and `no_hit:false`. A fully missed screen
gesture returns `no_hit:true`, unchanged revision and no history. Leading misses
are skipped until the first valid hit; a later miss or wrong-target hit rejects
the whole gesture. `finish:"cursor"` adds a straight tail to the final cursor
and can cut corners. `stop` leaves the filtered trail.

To regenerate an eligible stroke generated in this loaded project/session,
provide `replace_index` and the
corresponding `replace_stroke_sha256`. Obtain the digest from `paint.strokes`;
its `stroke_sha256` array aligns with the returned strokes, with optional `mask`
targeting. The digest binds Rust's typed Stroke serialization. Do not reproduce
that serialization in Python. Replacement prepares the entire new stroke and
commits once at the observed revision; failed preparation preserves the old one.
Generated-digest provenance retains at most 4096 entries separately from command
receipts. Its persistent digests and scalar preparation summaries form bounded
session-control metadata outside the active preparation ledger; they do not
contain stroke arrays, frames or full error/result bodies. Copied or newly
generated provenance used by active preparation still counts against that
operation's budget. It survives Undo/Redo within the same loaded project and clears on
project replacement/open/import. Baked or evicted provenance cannot authorize
reprepare; its saved dabs still replay normally. Archives do not certify that
their input/settings reproduce the original visibility scene.

#### Preparation identity, waiting and recovery

Filtering, picking and resolved-stroke validation run off the session owner.
Raw generation and resolved-tag inline, operation, mask and transaction imports
share bounded preparation and atomic publication. Supplied dabs are replay
authority: importing provenance does not certify the original visibility scene
and never triggers regeneration against today's opacity.

One preparation is active per session, with at most 32 same-ID waiters. Its
120-second operation deadline begins at admission. An individual RPC waiter can
expire first with `error_code:"timeout"` and message
`Preparation RPC deadline exceeded; recover using the same request identity`.
Accepted work continues; inspect `paint.preparation.status` with `session_id` and
`target_request_id`. States are `preparing`, `ready_to_commit`, `retiring`,
`complete`, `error`, `cancelled`, `conflict` or `unknown`. A published
`committed_revision` during retirement is not yet a complete receipt.

Available terminal summaries carry `result` or cached `error`. Scalar summaries
retain up to 64 entries and command receipts up to 512; retained-result byte
limits (16 MiB for terminal receipts) can evict terminal receipts earlier.
Identical waiters and receipts share one immutable response allocation; its
preparation charge remains until the last retained or queued reply releases it.
Inspect `receipt_available`
and `receipt_evicted`; eviction requires reconciliation and must not cause a
replay under a new identity. An unknown ID permits retrying only the identical
original guarded request. Cancel via `paint.preparation.cancel` using the current
observed `expected_revision`; its optional own request ID differs from the target
ID. Cancellation retires resources and preserves any already published result.

The SDK exposes `paint_stabilized_stroke`, `preparation_status`,
`cancel_preparation` and `wait_for_preparation`. A local
`PreparedRequestTimeout` retains `session_id`, `target_request_id` and
`last_status`. It does not automatically cancel accepted work. Wait on preparation
receipts, then wait for material readiness before sampling or exporting.

Prepared workspace-file import uses `paint.stroke_file` with `prepare:true`,
explicit identity/revision and `stroke_sha256` over the exact file bytes. The
worker pins and reads the bounded file once, then verifies the hash. A same-ID
retry recovers the captured work; changed bytes require a new hash and request
ID. Omitted/false `prepare` retains the synchronous path only for a legacy current
document (no resolved strokes) importing an old-format stroke file. If the current
document contains resolved strokes, even an old stroke JSON file requires `prepare:true`,
the exact-byte `stroke_sha256`, and explicit `expected_revision`, `session_id`
and `request_id`. Resubmit with these guards after reading the current state.

#### Archive and resource edits

All `.twproj` opens decode and validate on a worker, including discovery of
resolved data while the current document is empty or legacy. `project.open`
and its `project.load` alias keep their existing public fields and final response;
there is no archive prepare flag. Prefer explicit session/request identity for
recoverable opens. Legacy optional-ID calls remain valid, using a private
identity; if their sole RPC expires before publication, that unidentifiable
operation is cancelled. It does not acquire a recoverable client identity.

Successful open preserves current one-writer/reused-path/read-only rules and
uses the hash of the exact successfully decoded bytes as the save baseline.
Failed, stale or cancelled loading preserves the old document, history, drafts
and lease. Successful loading resets project history/drafts/provenance as before.
Native archive selection uses the same deferred path. Legacy tile loading keeps
its separate workflow.
The 64 MiB authoring-preparation budget is separate from existing archive storage
limits: 2 GiB encoded archive, 64 MiB manifest and 512 MiB per blob. Existing
decoded mesh/image ownership retains its project/resource limits; additional
new-tag validation/candidate/history scratch remains bounded. These are distinct
allocation buckets, not a total loader or process RAM guarantee.

Native recovery also loads and validates on a worker. It preserves selected-
snapshot/older-revision fallback, reports the revision actually recovered and
clears extension trust. Successful recovery remains unsaved and uses its normal
single Undo entry; it does not use archive-open history reset or obtain writer
authority from a recovery path hint. Failed, stale or cancelled recovery preserves
the current document and ownership. This adds no recovery API command.

Resource imports and missing-alpha preset application must also prepare candidate
validation/history off owner when the current document contains resolved dabs.
File operations remain outside authored transactions. Native controls expose
finishing status while these actions are pending; ordinary strokes retain their
existing data and processing semantics through the same guarded publication path.

#### Saved resolved paths and portable intent

`uv_stabilized` and `surface_stabilized` use evaluator 2 and archive 5. Each saved
dab emits once in order, including deliberately repeated equal mesh anchors.
There is no world-chord resampling between saved dabs. Saved input/settings are
informational provenance; the dabs determine replay. Mesh replay uses matching
mesh identity, per-dab size metrics, sequential tangent transport, first-hit Fixed
context or captured Camera context. Planar scatter is applied once after the
unscattered anchor; only the unscattered anchor is guaranteed on the surface.
These are planar footprints and do not establish intrinsic wrap.

Enabled portable stabilization uses preset envelope 3 with
`stabilization:{algorithm:"lazy_mouse_v1",uv_distance,screen_distance,finish}`.
It stores both trailing distances and Finish intent, without captured geometry,
view, target or radius memories. Off omits stabilization and keeps exact legacy
v1 or explicit v2 bytes, even when transient distance memories were customized.
Applying v1/v2 selects Off and retains the draft's remembered distances and
Finish choice. Reset stabilization sets Off, 16/16 and Stop independently of
radius, dynamics and reach.
Fresh tool drafts after project replacement/open use Off, 16/16 and Stop. Last-
stroke brush, footprint units and reach initialize through the normal draft
rules, including tiny Object radii; saved Fixed frames and views remain stroke
context. Use a v3 preset or explicit live intent edit to enable stabilization.

#### Pressure and brush dynamics

Evaluator version `1` preserves legacy coupled size/flow pressure and seeded
replay. For independent responses, use version `2` and optional `brush.dynamics`:

```json
{
  "size_pressure":{"enabled":true,"minimum":0.1,"exponent":1.5},
  "flow_pressure":{"enabled":false,"minimum":0,"exponent":1},
  "follow_direction":true,
  "flow_jitter":0.15,
  "position_jitter":0.1
}
```

This fragment is the dynamics object, not a complete stroke. Omitted settings
default to enabled size/flow pressure, minimum `0`, exponent `1`, no following or
variation. Enabled response is `minimum + (1-minimum) * pressure^exponent`;
disabled response is `1`. Minimums and jitter are in `[0,1]`, exponent in
`[0.1,8]`. Zero pressure can contribute when both effective size and flow remain
positive. Stroke opacity still caps accumulated stamp coverage.

Direction following adds the local stroke direction to brush angle; UV direction
uses reference texels, including non-square maps. Stationary dots retain fixed
angle. Flow/position jitter use the retained brush seed. Version-1 strokes reject
non-default dynamics. Filled polygons require legacy-default dynamics and keep
uniform opacity/flow coverage; reset dynamics before applying that path.

Asset archives read versions 4, 5, 6, 7 and 8. Per-channel overrides or extended
blends save version 8. Otherwise owned effects save version 7; source polygons
or captured paint protection save version 6.
Otherwise version-2 paint/mask strokes or tracked
sources save version 5; legacy content retains version 4. Opening does not rewrite
the file. Version 4 cannot carry version-2 strokes, and versions 4/5 cannot carry
protection or source polygons. Versions 4/5/6 cannot carry owned effects;
versions 4/5/6/7 cannot carry per-channel/extended blending.
`capabilities.get` reports current/supported formats and
supported stroke evaluator versions. Legacy tile JSON formats are unchanged.

### Delivery

`asset.export` accepts `path`, optional `resolution`, optional integer `bit_depth`
(`8` or `16`, default `8`), and preset `standard`,
`unity_urp_lit` or `unity_urp_unlit`. By default it exports every texture set, OBJ/MTL mesh,
standard channel PNGs, metallic/smoothness packing and `texture-workshop.json`.
Smoothness is `1 − roughness`. Base-color alpha carries opacity. Height is
normalized grayscale16 with minimum/maximum metres in the manifest. The importer
under `integrations/unity/Editor/` configures URP maps and creates a prefab.

With `bit_depth:16`, every channel PNG and metallic/smoothness packing uses 16-bit
integer samples. Height remains 16-bit with either setting. The manifest's
additive `bit_depth` and per-material `map_bit_depths` fields describe the output;
its format version remains 1. Omitted precision preserves legacy 8-bit pixels.
The SDK accepts `export_asset(path, preset="standard", bit_depth=16)`; it still
returns a job receipt. Integer PNG inputs support 8/16-bit colour and alpha;
floating-point/HDR image input and EXR export are not part of this contract.

Optional `texture_sets:[id,...]` selects existing sets; omitted selects all.
Optional `maps:[key,...]` selects output keys in the active template. The defaults are:
`base_color`, `roughness`, `metallic`, `normal`, `height`, `occlusion`, `emission`,
`opacity`, `metallic_smoothness`. Omitted selects every template output (nine by default). Lists must be nonempty
and unique. `set_overrides:[{texture_set_id,resolution?,bit_depth?,maps?},...]`
replaces shared options for individual selected sets. Overrides must have unique,
existing selected targets. A set's override takes precedence over shared options,
then its authored size/default 8-bit precision applies. Invalid requests are
rejected before job submission. Unselected sets are not evaluated; omitted files
are not encoded. Packed metallic/smoothness still reads both source channels;
default base-color alpha includes opacity. Physical height always uses 16-bit samples.

For example, the SDK call below exports one set's normal at 128×64 and height at
16-bit, preserving the project and current revision:

```python
receipt = client.export_asset(
    "selected-export", preset="standard", texture_sets=[set_id],
    maps=["normal", "height"],
    set_overrides=[{"texture_set_id": set_id, "resolution": [128, 64], "bit_depth": 16}],
    expected_revision=observed_revision,
)
client.wait_for_job(receipt["job_id"])
```

The v1 manifest adds `partial` and per-material `bit_depth`; `maps` and
`map_bit_depths` list only written files. OBJ retains the complete mesh and MTL
material slots; a base-color reference exists only when its file was exported.
The Unity importer uses shader defaults for omitted maps and retains OBJ
materials for unexported sets. A partial export does not promise visual parity
with the full material. Source revision, cancellation, workspace confinement and
fresh destination rules are unchanged. The CLI takes `asset.export` with the same argument shape. Export options do not change project settings,
authored resolution, history or preview.

#### Templates, packing, formats and UV padding

Export requests also accept `template` or `template_file` (mutually exclusive),
`format:"png"|"tga"|"tiff"|"jpeg"|"psd"`, `jpeg_quality:1..100` (default 95),
and `padding:{mode:"disabled"|"dilate"|"infinite",width:0..8192}` (default
disabled, width 16). Padding measures export texels, uses the selected material's
UV coverage, and copies one nearest covered texel across all aligned channels.
Finite dilation leaves texels beyond its radius untouched. Infinite fills all
uncovered texels; neither mode wraps the image. Transparency is not UV coverage.
An empty coverage map rejects padding with a resolution/disable recovery message.

Templates are bounded JSON data (256 KiB), version 1, with `name`, a `filename`
stem pattern, and 1–32 `outputs`. Each output has a unique ASCII `id` (1–64
letters/digits/underscore/hyphen), optional `label`, `semantic` (`colour`, `data`,
`normal`, `height`; default data), and 1–4 `channels`:

- `{"source":"channel","channel":"roughness","component":0,"invert":false}`
  samples a material component (0–3; default 0).
- `{"source":"constant","value":1}` supplies a finite 0–1 constant.
- `{"source":"height","invert":false}` normalizes signed metres and records
  the source range; raw height-channel sampling is rejected.

Outputs may override `format`, `bit_depth`, `filename` and an optional standard
`binding` such as `base_color` or `normal`. Bindings declare downstream roles,
must be unique, and require compatible semantics/layouts. Normal outputs use
normal RGB components 0/1/2; only G inversion is allowed and records `-Y`.
Authored normals remain canonical `+Y`. Base-color transparency follows the
actual bound output alpha; an RGB base-color output is opaque.

Filename patterns accept `{map}`, `{set}`, `{set_id}`, `{width}`, `{height}`.
Patterns are file stems within each set folder; traversal, reserved names,
unknown tokens and case-insensitive filename collisions reject before GPU work.
Custom keys participate in `maps` and per-set overrides just like standard keys.

PNG and TIFF preserve 8/16-bit samples. TIFF accepts gray/RGB/RGBA; use PNG for
gray+alpha. TGA is 8-bit; JPEG is lossy, 8-bit gray/RGB. With a shared JPEG
selection, alpha outputs retain PNG; shared TGA/JPEG height retains PNG16.
Explicit incompatible per-output settings or 16-bit TGA/JPEG requests fail.
PSD uses the `standard` preset and puts selected maps into named RGBA layers,
one container per set, with one document precision. Height requires PSD16;
conflicting per-output format/precision overrides reject. The base-color layer
(or first output) supplies the merged preview; other map layers are hidden.
PSD is a map container, not the authored layer stack. Its size limit is 2 GiB;
individual encoded rasters are bounded to 512 MiB. HDR/EXR remains unavailable.

`asset.export.plan` accepts the export options without `path`, requires an
observed `expected_revision`, and returns a paged plan without GPU work/files or
authored edits. `offset` defaults 0, `limit` defaults 8 (maximum 16), and
`summary_only` defaults true. The result includes `total_sets`, `next_offset`,
set sizes, padding, container names and resolved filenames/formats/precision.
Use `summary_only:false` for complete output definitions. Reuse the same options
and revision for `asset.export`; reconcile a conflict before publishing.

`asset.export.template.get {path,expected_revision?}` reads validated data.
`asset.export.template.save {path,template,expected_revision}` atomically writes
a fresh name; both enforce workspace paths and leave authored revision/history
unchanged. They run without a mesh/GPU. SDK helpers are `plan_asset_export`,
`export_template` and `save_export_template`; The CLI exposes the same methods.

```python
template = {"version": 1, "name": "ORM", "filename": "{set}_{map}", "outputs": [
    {"id": "orm", "semantic": "data", "channels": [
        {"source": "channel", "channel": name}
        for name in ("occlusion", "roughness", "metallic")]}]}
options = dict(preset="standard", template=template, format="tiff", bit_depth=16,
               padding={"mode": "dilate", "width": 16})
plan = client.plan_asset_export(expected_revision=observed_revision, **options)
receipt = client.export_asset("packed-export", expected_revision=observed_revision, **options)
client.wait_for_job(receipt["job_id"])
```

The additive v1 manifest `outputs` records actual files, sources, semantics,
bindings, normal conventions, height ranges and PSD layer names; per-material
`padding` and `container` describe delivery. Unity consumes actual bound file
names and applies a `-Y` normal conversion once. Older manifests without
`outputs` retain their fixed-name interpretation. PSD imports are rejected with
an individual-image export instruction before creating material assets.

### Project-wide image updates

These shared commands use the same resource-update preparation in native and
unattended hosts. Inspect the running host's capabilities.schema before use.
All require an observed expected_revision, session_id and a unique request_id,
including the read-only commands. They use existing paint.preparation.status/cancel
and request receipts. Retry recovery preserves the complete original identity
and payload; a new intent uses a new request ID.

| Command | Additional parameters | Behavior |
| --- | --- | --- |
| asset.resource.list | texture_set_id?, layer_id?, offset?, limit? | Page embedded images, excluding immutable material captures. Supply both target IDs or neither. Names are display labels bounded to 256 characters. |
| asset.resource.uses | resource, offset?, limit? | Page typed set/layer image bindings across the project, including disabled layers and recorded mask/content strokes. |
| asset.resource.replace | resource, replacement | Validate both embedded images and replace editable bindings as one undoable candidate edit. |
| asset.resource.source.track | resource, source | Attach a source descriptor only when its current bytes match the embedded image. |
| asset.resource.source.check | resource, source_id? | Read tracked-source states without editing artwork or history. |
| asset.resource.source.update | resource, source_id, expected_source_sha256 | Import reviewed bytes and replace authored bindings as one guarded undoable edit. |
| asset.resource.source.remove | resource, source_id | Remove one descriptor, preserving the embedded image and authored bindings. |

Pages default to offset 0/limit 128, with maximum 512; limit 0 counts only.
A null next_offset ends a page sequence. Image-use targets distinguish projection
channel, fixed Paint base channel, mask image, stroke alpha, stroke projection
channel and stroke stencil;
stroke targets include mask/content and recorded stroke index. The optional
inventory target restricts image/use counts to that layer; uses always inspects
the whole project. Responses include their guarded revision.

Source descriptor examples:

    {"kind":"workspace","path":"textures/paint.png"}
    {"kind":"library","id":"pack/image","root":"optional-workspace-library"}

Workspace paths are relative and reject traversal; library resolution retains
catalogue/manifest checks. Workspace separators normalize to / when tracked.
Each image supports up to 16 distinct descriptors, identified by source_id.
Checks return unchanged, changed, missing or unavailable, an observed_sha256 when
usable and an actionable message otherwise. Library checksum changes require
refreshing the pack. Checking never auto-updates pixels. An update rejects if
the source hash differs from the reviewed value; check again, reconcile document
revision and submit a new request identity.

Only replace and source.remove are authored transaction members; source I/O stays
outside transactions. Same-image/unused replacement is a no-op. Embedded resources
remain authoritative and retained for replay/history; a missing source does not
prevent reopening or exporting. Optional source metadata requires archive v5;
omission preserves v4 eligibility. Geometry, stroke samples/seeds and immutable
material-sampling captures stay unchanged. Transient next-stroke brush/projector
drafts are separate from recorded image bindings and are not silently overwritten.
SDK helpers are image_resources, image_uses, replace_image_resource,
track_image_source, check_image_sources, update_image_source and
remove_image_source; processing remains Rust-owned.

Image resources are limited to 128 MiB encoded each. Referenced images expand to
RGBA32F (16 bytes/pixel); their combined data plus selections for one texture set
must fit the GPU's negotiated storage binding/buffer capacity, capped at 1 GiB.
Two 4K images need over 512 MiB. Oversized sets fail evaluation with a capacity
error; they are not downsampled or quantized automatically. Native and unattended
editors use the same capacity negotiation. Export bit depth does not change this
resource budget or the texture set's authored resolution.

The checked reference workflow reads returned IDs and revisions, authors layers,
waits for evaluation, captures observations and exports editable assets. Its
revision example picks observation pixels and applies a surface-bound correction.
See [texture_assets.py](examples/laundromat/texture_assets.py) and
[revise_asset.py](examples/laundromat/revise_asset.py).

