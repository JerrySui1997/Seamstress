# Shared agent command contracts

`capabilities.get` lists implemented shared command names. Read
`capabilities.schema` with `{"command":"paint.stroke"}` before constructing a
request. The response preserves `method`, `description`, `read_only` and
`input_schema`, and adds metadata version 1:

| Field | Meaning |
| --- | --- |
| `metadata_version` | Version of these additive discovery annotations, separate from transport/project formats. |
| `output_schema_status` | `complete` describes the current successful response shape, including deliberately open dictionaries; `partial` marks incomplete description; `undescribed` accompanies a null schema. Treat unknown statuses conservatively. |
| `output_schema` | JSON Schema 2020-12 for the successful shared session result, before transport envelopes. Local `$defs` retain reusable shapes without recursively expanding discovery itself. |
| `availability` | Host/project applicability and GPU, accepted-material, read-only and transaction prerequisites. These describe requirements; they do not grant permission or prove current readiness. |
| `examples` | Schema-valid illustrative request parameters and context. Substitute observed IDs/revision, bound mesh identity and valid workspace paths. |
| `notes` | Contract scope and interpretation. |

For shared commands, `input_schema` and each non-null `output_schema` returned
by `capabilities.schema` or full offline CLI discovery are self-contained JSON Schema draft2020-12 objects. Resolve
`#/$defs/name` from the root of that individual schema object, not its catalog
entry or RPC wrapper. Each schema carries only its recursively reachable local
definitions and needs no external definition pool. Strict alternatives and
default/unit annotations are retained; compaction does not change validation.

Input annotations include actual omission defaults, plain field descriptions and
`x-unit` where the unit is known. A default annotation does not make a required
field optional or fill missing data. For example, `paint.strokes.limit` defaults
to 16, `paint.stroke.mask` to false, and `asset.export.preset` to
`unity_urp_lit`. An omitted export resolution uses each texture set's authored
size, so it has a description rather than a constant default. Omitted layer
update fields retain existing values. IDs and revisions never have defaults.

## Compact discovery

`agent find QUERY` returns up to five matches with canonical names and project
applicability. `agent explain METHOD` shows required inputs, a request example,
and known receipt fields. Use `--field PATH` to inspect one field, with dots for
nested properties and `[]` for array items. For example, explain `input.send`
with `--field 'events.[].force'`. When a field belongs to several schema
alternatives, the result contains the distinct field summaries.

Use `--example NAME` to select one of the returned `example_names`. Examples
use illustrative identities. Read `project.get` and substitute the observed
revision, IDs, and workspace paths before sending the command.

By default discovery labels its source `local_binary` and includes native and
unattended command routes. With `--session FILE`, the editor handles
`capabilities.find` and `capabilities.explain` and the CLI labels the result
`live_session`. A native tile command can differ from a shared asset command
with the same name. Read the returned route before constructing a request.
If an older editor rejects live discovery, inspect a matching binary offline
or update the running editor.

## Full offline executable discovery

`texture-workshop agent schema [command]` reads this executable's shared registry
without connecting to a session or initializing a GPU, workspace or profile.
Omit `command` for an object keyed by all implemented shared command names; supply
one, such as `paint.stroke`, for the same metadata object returned by
`capabilities.schema`. It reuses the same description helpers and does not add a
second schema or validator. Full discovery is bounded by the existing registry.

The CLI envelope includes `source:"local_binary"` on success and errors; the
shared result schemas remain unchanged. This source describes the local build,
not the capabilities or readiness of another running host. Read that host's
`capabilities.get` and `capabilities.schema` before mutations. The offline route
accepts no options and at most one nonempty positional command name. Unknown
names, options and extra arguments return one JSON error envelope with
`error_code:"invalid_request"` and a nonzero exit status. Existing session-based
`call`, `stream` and `wait` routes keep their contracts.

The registry still owns input validation, dispatch/serde owns omission behavior,
and domain validation checks relationships such as mesh bindings, resource
existence and total pixel capacity. Discovery annotations operate on copies;
they do not alter authored values or validation. Numeric bounds already in the
input schema remain applicable. Response bounds for native `f32` fields use
their exact promoted JSON values, so a valid native `0.01f32` radius remains
valid after serialization. Resolution also has a 40-million-pixel total
limit and GPU capacity constraints; an 8192 axis bound alone does not promise 8K
processing acceptance.

## Host and project scope

`native_project_kinds` and `unattended_project_kinds` say where the *shared*
response contract applies. Library reads, capabilities and mesh import are
available before an asset is imported. Asset layer, paint and selection commands
require an asset project. The unattended owner can also inspect its initial tile
document through shared `project.get`, while native tile project/history/render
and job commands use legacy handlers with different response contracts. Native
`project.open` uses the shared archive route for `.twproj` paths. Legacy image
and Reconstruction commands are documented separately in [API.md](../API.md);
their presence is not implied by this shared registry.

`requires_gpu` describes direct command execution. Starting `serve --headless`
still requires a hardware GPU. `asset.sample`, `asset.pick_view` and
`asset.capture` require accepted material evaluation at the current revision;
`asset.diagnostics` can return geometry diagnostics without channel ranges while
evaluation is pending. Read `render.status` and handle evaluation errors before
observing. Native display readiness remains separate.

The `read_only` command classification does not replace
`availability.allowed_read_only`. In particular, non-mutating
`transaction.validate` currently rejects a project opened read-only. Export and
capture can operate on read-only projects; saves and authored edits cannot.
Project opening validates workspace paths and exclusive writer ownership.

Portable brush discovery (`paint.preset.list/get`) is available before importing
an asset. `paint.tool.get` and preset save/apply require an explicit Paint target.
Tool inspection returns revision/epoch/generation/readiness separately: a valid
draft can still have an alpha removed by undo. Inspect the preset checksum and
tool generation before guarded apply. Save takes explicit settings and a source
revision; it publishes a file pack without editing the document. Apply can be a
draft-only change or one undoable missing-alpha import. These file-preparation
commands are outside transactions and are not export jobs. Their deferred
responses use normal bounded request receipts. See
[API.md](../API.md#portable-brush-presets) for reconciliation and recovery.

Captured mesh-plane paths use complete contextual stroke-schema branches for
Object, Viewport and Texture radii, separate from existing reference-texel paths.
Object permits valid positive sub-.01 metre values; the other explicit units use
the 0.01–8192 range. Tool and
preset settings likewise use a strict legacy/explicit union. `capabilities.get`
advertises `brush_preset_versions`, `brush_alignment_modes` and
`explicit_brush_size_units`. Query the running host rather than assuming its units
match the adapter. View is required exactly for Camera alignment or Viewport
units. Texture uses each stroke's recorded reference resolution. Recorded
camera/frame/reference context belongs to each stroke, not the portable preset.
These units do not imply perspective projection or geodesic wrap.
Preflight validates cheap source/count constraints; later worker numeric/capacity
failure still requires handling current readiness and error before observation.

Stabilized raw authoring and resolved-dab imports use bounded worker preparation
and atomic revision-bound publication. Use `paint.preparation.status/cancel`
with the accepted request identity; a local RPC/wait timeout does not cancel
accepted work. Committed-retiring is distinct from a complete receipt. Inspect
availability/eviction and reconcile unavailable results rather than replaying a
new identity. Prepared stroke/operation/transaction imports require explicit
observed revision and known session/request IDs; they do not consume native
selection or tool drafts. Archive opens keep their optional identity contract;
an unidentified sole RPC expiry cancels before publication instead of becoming
recoverable accepted work.
Prepared file import additionally requires `prepare:true` and SHA-256 of exact
bytes. See [the lifecycle contract](../API.md#stabilized-strokes-and-preparation).

## Result shapes and safe use

Current descriptions cover capabilities, project summaries/persistence, library
discovery/import, transactions, mesh and surface queries, layers, strokes,
selections, render status, observations, capture/export receipts and job status.
Project/layer summaries replace recorded paint and mask strokes with counts;
use `paint.strokes` for bounded pages. Library metadata is an intentionally open
object owned by the pack, and error records can include path or pack identity.
Output objects permit additive fields; clients should consume known fields and
retain the source revision rather than reject every new property.

Transaction results occur in member order and omit the outer revision and alias
name. Creation results expose IDs such as `selected_layer`, `texture_set_id` and
`selection_id`. Preflight adds `provisional:true` to the response and each
result, reserves no identities and does not authorize applying against a later
revision. Only `availability.transaction_member:true` commands belong in a
batch. See the [transaction contract](../API.md#asset-texturing-extension).

Capture/export return `{revision, job_id, state:"accepted"}`. Poll `job.status`
for `running`, `complete`, `error` or `cancelled`; its `source_revision` belongs to
the captured job, and its `path` is the output destination. A receipt is not a
completed artifact. Errors retain the existing transport/SDK contract; these
output schemas describe successful results only.

Compact discovery lists known successful receipt fields. Full shared contracts include the machine-readable input schema and available output schema.

## Maintenance and verification

`src/session/schema.rs` owns validation and the stable `CommandSchema` fields;
`src/session/contracts.rs` owns additive annotations and output definitions.
Read each command's dispatcher and serialized owning type before describing its
response. Missing future response definitions report `undescribed` rather than
guessing a shape. Keep input defaults aligned with actual serde/dispatch
omission behavior, and distinguish examples from defaults.

`tests/agent_contract_metadata.rs` exercises discovery, schema-valid examples,
revision/history invariance, observed CPU response shapes and bounded full
inspection size. The size guard stays below 2 MB, comfortably inside the 4 MB
bridge request/response budget. CPU tests do not establish GPU execution,
main-app interaction, installed host integrations or artist approval.

`tests/cli_schema.rs` runs the executable from an empty directory with isolated
profile paths. It checks named/full shared metadata parity, the bounded listing,
JSON failures and absence of session/workspace/profile files. The existing CLI
and stream tests cover connected one-shot, stream and wait behavior separately.
