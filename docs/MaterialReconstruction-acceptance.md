# Material reconstruction acceptance — 26 October 2026

The model-free native workflow is implemented, built, and exercised in the actual editor. This verifies functionality and measured resource use on the available host. It does not establish universal reconstruction accuracy, artist approval, or compatibility on an unavailable 8 GB GPU.

The newer [independent Reconstruction stack acceptance](ReconstructionStack-acceptance.md) records version 3 stack integration and current tests. Measurements below describe the earlier single-reconstruction workflow.

## Verification

| Gate | Evidence |
|---|---|
| Rust regressions and new analytical/editor tests | **131 passed, 0 failed**; [full log](../outputs/material-reconstruction-tests.log) |
| Optimized native executable | Offline release build passed; `target/release/texture-workshop.exe` |
| Formatting | `cargo fmt --all -- --check` passed |
| Lint | Advisory all-target Clippy completed; existing/new style warnings remain. Strict `-D warnings` is not claimed passing. |
| Real release editor | **10 live checks passed**: SDK, separate MCP process, transformed pointer authoring, undo/redo, repairs, imported maps, portable reload, cancellation/staleness, draft refinement |
| Coarse geometry draft | Actual 1024² draft shown during 2048² refinement in **766 ms** in the release verification; cancellation restored accepted 2K maps exactly |
| Original assets | All 11 original SHA-256 hashes unchanged |
| Native material study | 22 kit cases plus 3 synthetic cases, each in an isolated native process |

See [machine-readable acceptance and source hashes](../outputs/material-reconstruction-2026-10-26/acceptance.json), [release live evidence](../outputs/reconstruction-live-release-acceptance-2026-10-26/verification.json), and [the comparison report](../outputs/material-reconstruction-2026-10-26/index.html). Native captures include IDs, normals, displaced clay under moving light, repairs, comparison, and a real draft preview. Portable reopening produced byte-identical core maps and categorical labels without original source files being available.

## Resource measurements

The host is an AMD Ryzen 9 9950X (16 cores, 32 logical processors), approximately 61.68 GiB usable physical RAM, and an RTX 5080 with 16 GB VRAM. It is not the six-core/16 GB RAM/8 GB VRAM target.

The genuine 4096² synthetic study measured analysis **4.258 s**, generation **13.064 s**, export **9.908 s**, and **33.827 s** including baseline/reference work. Isolated process peak commit was **1.617 GiB** and peak working set **1.621 GiB**. The process-counter reconstruction increase was approximately **1.003 GiB**. This supports the CPU memory target for that case; it is not an allocator-level ownership trace or GPU measurement.

The native display/resource accounting bounds new texture resources conservatively at **384 MiB**, including old/new channel-cache transitions. This is a calculation from owned resource dimensions, not measured driver VRAM. Actual 8 GB GPU compatibility, six-core performance, and 16 GB system behavior remain unverified.

## Quality and remaining limits

The synthetic 4K partition achieved ARI **0.999925** and exact boundary F1 **0.999032**. Height error after affine alignment improved over the grayscale baseline, but the baseline performed better on raw height and mean normal error (approximately **6.06° versus 6.43°**). There is no demonstrated universal best generator.

Roof analysis now finds separate interiors rather than one global ramp, but its 177 proposed IDs include painted fragments. Auto can oversegment paint on metal/plaster and confuse material families. Weave crossings need explicit ordering. The provided fixtures have no ground-truth real relief, and actual artist correction time/approval were not measured. Use the source comparison, roles, guides, and ID tools to judge and correct these interpretations.

Independent review identified six important integration/geometry defects. Each was corrected with behavioral regression coverage: imported-map analysis, repaired-coordinate strokes, appearance support, global line inheritance, failed-candidate preservation, and asynchronous restore validation. A release-only sequencing failure also received a regression: accepting a material branch no longer invalidates the unchanged colour stack.
