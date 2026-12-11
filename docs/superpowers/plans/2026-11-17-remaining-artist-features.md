# Remaining artist and AI-agent features

The [2026-11-18 results-first plan](2026-11-18-texturing-results-first.md)
supersedes the execution order and ownership below. This record preserves the
full scope and earlier decisions; deferred work remains in the backlog.

Approved in chat 2026-11-17; apply the faster-delivery policy. The user subsequently
authorized focused subagents. Root coordinates integration and GPU/native access;
feature owners execute and repair their own checks.
The full original reference/artwork/performance outcome remains in scope.

| Order | Entries | Observable outcome |
| --- | --- | --- |
| 1 | M01, M04–M05 | Polygon loops, temporary quick masks and geometry exclusion/hiding. |
| 2 | M06–M09, L12–L13 | Ordered mask/content effects, tonal filters, morphology and source combination. |
| 3 | L06–L07, L10–L11 | Per-channel mixing and portable material/mask stacks. |
| 4 | P01–P09, B05, A05 | Editable paths/ribbons/fills, symmetry and robust surface wrapping. |
| 5 | L01–L03, L08–L09, L14 | Object projections, warp, anchors, instances and semantic channels. |
| 6 | K01–K09, M03, L05 | Baking/cages/diagnostics/corrections/rebake, ID selection and wear. |
| 7 | K10–K12, D01–D03, A04 | Unwrap, mesh reconciliation, static FBX/USD, UDIMs and bounded 8K. |
| 8 | D04–D06, D11–D13 | Color management, HDR/EXR, material models, environment and displacement. |
| 9 | L04 | Native parameterized material graphs; no SBSAR runtime. |

Implemented coverage: B01–B04, B06–B15, M02, L15, D07–D10. Keep open
production/quality gates distinct from missing capabilities. Carry forward
A01–A06, original release follow-ups and outstanding acceptance fixtures.

Family 1 is functionally verified in the current status table, with its shared
feedback/performance/artist gates preserved. Family 2's ten common-layer operators
have normal-editor/CLI/MCP/reopen evidence; Group/Adjustment spatial content
remains guarded and incomplete. Family 3 has the recorded shared core checkpoint,
affected review regressions and native/CLI/reopen evidence. Continue family 4
with editable surface curves and stable vertex edits before adjacent ribbon,
fill, symmetry and surface-footprint work. Temporary drafts
must not edit permanent layer masks; accepted marks retain captured protection.
Preserve source-face topology where available for loops; do not infer quads from
arbitrary triangles. Existing tangent-wrap decisions remain binding.

Use Rust domain logic, shared session/history/preparation, selected Layer
Properties and thin native/CLI/SDK/MCP adapters. Focused behavior tests run during
development; related features share a completed-family editor/native checkpoint.
Follow full-suite triggers in CodingGuidelines.md, update API/artist/usage guides
together and synchronize affected installed usage references. The current table
in AgentTexturing-progress.md owns source/runtime/native/gates/next action.

This plan does not create or resume an automatic goal.

## Previous feature ownership wave

Apply the [subagent workflow](../../CodingGuidelines.md#feature-ownership-and-subagents)
before resuming implementation. Each owner owns implementation, tests, failure
repair, native/CLI acceptance and its guidance through the following outcome.

| Owner | Complete outcome | Acceptance owned by that agent |
| --- | --- | --- |
| surface_paths_design | P01–P03: editable surface curves, stable vertex/tangent/pressure edits and named/enabled/duplicate/remove management | Geometry/ID/budget/transaction regressions; real native handles/properties, CLI/MCP, undo and portable reopen; exact old replay |
| preset_mixing_review | Complete the remaining Group/Adjustment spatial content filters | Independent composition/pixel oracles, nesting/masks/height/tile/cache cases; normal Layer Properties, history/reopen and CLI |
| review_cancel_cli | A02 follow-up: reject invalid agent/serve invocation before side effects | Bounded process/parser tests proving no remote mutation/session/profile access on invalid input; retain valid call/stream/wait/schema behavior |

Curves remain one feature owner; the prior model/API drafts were analysis only.
That owner retains the two unwired surface-walk files and owns their integration.
Curves own `Program::stroke` and curve bounds/equality; spatial filters own
filter-source/composition preparation and effect/group dirty propagation. Their
owners coordinate shared evaluator/incremental file edits before writing.
CLI owns its parser/process tests and does not need those engine files.

Guidance sections follow the same ownership: curves own curve instructions,
spatial filters own filter instructions, CLI owns invocation instructions.
Root coordinates shared-file/Cargo/GPU access, reviews outcomes and handles one
combined installed-reference synchronization. Feature owners run their checks;
one designated owner runs the shared broad/editor checkpoint after related source
is complete. Start GPU/native runs in an announced order, never concurrently.
Reassign a finished lane to a ready independent feature or bounded review; do not
split blocked portions of the curve feature into new microtasks.
