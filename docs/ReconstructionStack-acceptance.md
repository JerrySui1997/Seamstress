# Independent Reconstruction stack acceptance — 26 October 2026

Reconstruction is a native CPU effect on the normal stack. Each instance owns its IDs, groups, modifiers, settings, imported height/normal maps, repairs and accepted outputs. No AI models, downloads, CUDA or Python processing runtime were added.

| Gate | Current evidence |
|---|---|
| Full Rust suite | **175 passed, 0 failed**, including 11 document, 20 evaluator, 6 controller and 5 stack UI tests. [Full log](../outputs/reconstruction-stack-tests.log). |
| Python SDK transport | **6 passed**; real local authenticated requests, optional layer targets, job origin and completion handling. |
| Actual optimized native editor | **9 stack checks passed**, including a separate MCP process and fresh offline reopening. [Report and captures](../outputs/reconstruction-stack-live-final-2026-10-26/index.html), [machine-readable results](../outputs/reconstruction-stack-live-final-2026-10-26/verification.json). |
| Existing native material regression | **10 live checks passed**, including native pick/split/undo/redo, repairs, imported geometry, exact renderer restoration, portable maps and real draft cancellation. [Results](../outputs/reconstruction-stack-full-native-2026-10-26/verification.json). A 1024-pixel draft displayed in **760 ms** while refining 2048-pixel accepted maps; cancellation restored those accepted maps exactly. |
| Build and formatting | Offline optimized release build and `cargo fmt --all -- --check` passed. |
| Advisory lint | All-target Clippy completed; style warnings remain. Strict warning-free Clippy is not claimed. [Log](../outputs/reconstruction-stack-clippy.log). |
| Independent review | Addressed ordinary-stage preview override, repeated UI-thread worker-result validation, unnecessary downstream staleness after geometry-only edits, and cross-layer job supersession. Each behavior has regression coverage. |

The tested executable is `target/reconstruction-stack/release/texture-workshop.exe`, SHA-256 `8ec8ac52deae2e86c9ab63731dd52f0b3792792adf335df3a8e00f8c2099f426`. The ordinary release destination could not be replaced, so this build uses a separate target directory. Existing running editors were left intact.

## Behaviors exercised

Two actual Reconstruction nodes preserve distinct IDs, names, settings and sources. Selection is a view change. A worker result lands on its originating node; superseding work reports cancellation for the previous node without erasing accepted IDs. New nodes analyze in stack order. Failed candidates retain previous accepted authoring; explicit cancellation does not restart automatically.

Each node reads its preceding colour stage. Later colour-only effects preserve geometry; crop, perspective, grid, cuts and variation carry aligned channels and categorical IDs. IDs above float precision survive transformations. Normals derive from canonical transformed height with the originating relief scale. Repaired colour is emitted at the node and final texture/material exports include later geometry. A later Reconstruction supplies final material channels; bypassing it reveals the earlier material.

Changing the prefix marks edited IDs stale and preserves them for recovery. Changing later effects does not stale earlier nodes. Geometry/ink-only edits in an upstream Reconstruction preserve downstream IDs when colour is unchanged. Colour-changing repairs invalidate downstream input. Ordinary selected Layer output, Input and Original frames do not receive final generated channels; Final and selected Reconstruction authoring have separate coordinate frames.

Version 3 stores state once per node. Existing v1/v2 global branches migrate to topmost nodes, including bypass state and imported geometry. Portable two-node projects reopened in a fresh native process with original source files unavailable and produced byte-identical core maps/labels. Duplicate/workflow insertion starts fresh source-bound analysis. Shared source-companion recipes explicitly reject enabled Reconstruction.

## Limits

The evaluator keeps one decoded material cache to bound processing memory; multiple nodes can require repeated decoding during reevaluation. This turn did not measure multi-layer 4K peak memory or latency. Earlier single-reconstruction resource measurements remain historical evidence, not multi-node measurements. Actual 8 GB hardware compatibility and artistic acceptance remain unverified. See the [material guide](MaterialReconstruction.md) and [earlier reconstruction study](MaterialReconstruction-acceptance.md).
