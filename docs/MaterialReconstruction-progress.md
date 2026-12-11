# Implementation ledger: docs/MaterialReconstruction-plan.md

Ruling: no Git metadata exists in the supplied source folder. Work in the explicitly authorized workspace in place; no Git initialization, commits, or copies into unrelated directories.

Pre-flight interfaces:

| Producers / consumers | Contract | Finding |
|---|---|---|
| Shared types / analysis+geometry+UI | reconstruction module types and functions | Freeze signatures before delegation. |
| Analysis / relief | full-resolution u32 labels, region metadata, constraints | No semantic claims for uncertain regions. |
| Relief / lines+preview+export | float height, RGB encoded +Y normals, source-aligned colour | All channels same dimensions; preview does not double bump. |
| Runtime / document+UI+bridge | generation and source revision guarded acceptance | Cancel and stale are explicit; no automatic replacement. |
| Each task / tests | analytical + native integration evidence | No model dependency; correctness and visual acceptance separate. |

Task 1: complete (see final acceptance below).

Task 1: shared contracts and portable v2 branch complete; v1 documents load.
Task 2: initial watershed/graph tests green; real roof collapse found in native check, adaptive markers under correction.
Task 3: 26 analytical geometry/line/export tests passed before final self-review.
Task 4: 9 existing workspace and 5 new native UI interaction tests passed; real OpenGL relief and imported-map restoration verified.
Task 5: revision/cancellation/portable cache tests green (5 editor + 2 worker).
Ruling: generated cache refresh is not an undo step; only authored changes enter history.
Ruling: undo retains constraints and shared integer planes, drops derived PNG caches, and bounds retained reconstruction planes to 256 MiB (at least one undo retained). This prevents 100 full-resolution brush histories consuming consumer memory.
Ruling: analysis-setting changes require explicit Analyze; global relief/line changes regenerate the existing IDs.
Task 6: all-kit/4K study and native SDK/MCP evidence in progress; 8 GB hardware unavailable and will remain unverified.

## Final acceptance

Tasks 1-6: implementation and available-host verification complete. Full current Rust suite131/131; offline release build and format check passed; release native SDK/MCP/UI10/10. Research/report25 cases and unchanged11 original assets audited. See docs/MaterialReconstruction-acceptance.md and outputs/material-reconstruction-2026-10-26/acceptance.json.

Independent review: all six Important findings accepted and fixed with regression coverage. No Critical findings.
- Imported geometry now travels through initial and replacement analysis.
- Repair-aware brushes rasterize before composing provenance; large graph edits execute on the native worker.
- Appearance masks borrow structural geometry; global/group/piece line inheritance is consistent.
- Failed candidates keep accepted maps; explicit cancellation remains cancelled.
- Restore validation and streamed binary-plane hashes execute on the worker.
- Derived cache refresh does not change authoring revision or enter undo history.
- Bounded1024 draft geometry is separate UI state and cannot become accepted/exportable.
- Release sequencing RED/GREEN: accepted material does not invalidate unchanged colour input.

Minor review handling: storage cancellation now checks between encodes; UI drafts survive derived updates; working-byte estimates remain explicitly separate from measured counters. Advisory Clippy style warnings are deferred.

Ruling on declined review judgments: artistic acceptance and8GB/six-core/16GB hardware cannot be claimed; report them unverified. Native quality remains a proposal (paint fragmentation, manual crossings, baseline normal-error wins retained). Source-companion recipes remain intentionally separate. Cancellation and CPU/process resource evidence include native runs; no driver-VRAM peak measurement was inferred.
