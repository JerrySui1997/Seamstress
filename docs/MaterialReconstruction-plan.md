# Model-free material reconstruction implementation

Approved scope: native Rust CPU reconstruction; no ML runtime or model downloads. Editable piece/group IDs, shape-based height, derived tangent normals, bounded source-preserving repairs, geometry-aware texture lines, native authoring and SDK/MCP integration. Target 8 GB VRAM / six-core CPU / 16 GB RAM; hardware compatibility and artistic acceptance require measured evidence.

## Tasks and ownership

1. Shared typed reconstruction contracts and portable document branch (controller).
2. Analysis, watershed, pattern graph editing and identity tests (analysis agent).
3. Relief, repairs, geometry lines, exports and analytical tests (geometry agent).
4. Native editor authoring, preview channels and displaced surface (UI agent).
5. Cancellable runtime, revisions, bridge/SDK/MCP, regression tests (controller).
6. Kit benchmark, research notes, memory/runtime and live validation; independent code review and fixes (controller/reviewer).

## Constraints

- Immutable colour input snapshot; hash/dimension stale checking. Accept only jobs for their source revision.
- Internal label IDs are u32 and never interpolated. Zero is unknown. Appearance IDs do not imply elevation.
- Height is float32; final generated normals derive from the same height with explicit physical scale.
- Periodic boundaries affect filters and topology. Only accepted correspondence merges pieces across edges.
- Repairs change only their footprint and carry colour and labels together.
- Analysis <=1024 longest side, full resolution final output, preview <=2048. Global constraints remain global.
- Native results reopen and export offline. Existing documents still load.
- Targets: <=512 MiB new default GPU resources; <=2 GiB incremental 4K reconstruction memory. Targets are not measured results.

## Acceptance

Analytical geometry/normal/precision tests; region identity, split/merge/brush/group/lock; cancellation/stale/version/export tests; imported-map lines; original source hashes; all 11 kit reports and synthetic ground truth; live native/SDK/MCP authoring. Explicitly report untested 8 GB hardware and artist review.
