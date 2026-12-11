# SDD ledger — plan: docs/superpowers/plans/2026-10-26-structural-pattern-ids.md

Current user correction: whole physical planks/tiles must own IDs across grain, shading and paint. The existing Wood/Roof report is visually rejected as structural piece segmentation. No 175-test/19-live-check claim establishes this quality.

Preflight: analysis.rs owns generic watershed and colour-based refinement; material family currently mostly affects roles/relief. Existing edited graphs are not reanalyzed on load and should remain intact. New structural labels must bypass colour refinement. Seeds/guides are explicit artist instructions and should retain existing IDs. New private module is isolated; no API/version change needed.

Ruling: fix structural inference within the already authorized pipeline, without another design approval gate. User intent and original plan explicitly demand physical pieces rather than painted patches. Cost if a contour remains ambiguous: keep the result conservative/editable and show visual evidence; never declare universal recognition.

Tasks: core structural module/integration; independent fixtures and visual evidence; independent review and full verification.

| Preflight pair/task | Contract | Finding/ruling |
|---|---|---|
| Task1/Task2 | Unchanged public analysis::analyze -> PatternGraph | Independent fixtures run against baseline first; core waits for captured RED. Tests own geometric truth, core owns private implementation. |
| Task1/Task3 | New private structure module and analyzer dispatch | Reviewer checks support/continuity, native lift, artist seeds and conservative fallback. No accepted project is migrated/reanalyzed. |
| Task2/Task3 | Quality metrics + actual source comparisons | Judge physical interior identity/separation and inspect images; region counts alone are explicitly insufficient. |
| Task1 self | CPU/1024 cap/private module only | Compatible; no dependencies, GPU resources or API settings added. |
| Task2 self | Own tests/example/report, source inputs untouched | Compatible; native source evidence is visual/witness-based, not full ground truth. |
| Task3 self | Offline tests/build/native runtime + independent review | Compatible; hardware/artistic acceptance are separate from test pass. |

Workspace check: `git rev-parse --is-inside-work-tree` confirms no Git metadata. Work remains in the authorized project; no branch/commit operation applies. Core and independent fixture agents own disjoint files. The existing study stays available as before evidence.

Baseline RED captured in outputs/structural-baseline-red.log before core implementation. Physical truth fixtures fail from fragmentation (Wood whole-piece recall roughly .37-.58), Roof also has merged IDs (purity as low as .25), and paint-only Wood invents 13 implicitly raised Structural regions. Native Wood/Roof same-piece witnesses also fail. Tests measure dominant-ID recall, purity and IoU rather than colour-count reduction.

Core initial investigation found unrestricted maximum-score paths can stitch unrelated dark grain together and can choose zigzag roof eaves as the longitudinal axis. Correction remains within the planned persistence/shape constraints: bounded line-evidence corridors, then local dynamic-programming contours. This is a specific diagnosed failure, not a lower seed threshold or forced grid. Independent fixtures retain their assertions.

Completed: core inference/integration, independent physical truth fixtures, expanded real-source witnesses, v2 visual evidence, independent review and verification. Real-source inspection caught a false interior Wood seam that vertical witnesses missed; stronger cross-width tests observed RED, then robust lower-tail local groove support removed it. Clipped roof joints observed RED, then visible-span inference restored the partial column. Unknown confidence now remains low for pixels, regions and area-weighted aggregate evidence.

Final evidence: outputs/structural-patterns-2026-10-26-v2 only (base study and edge pilot remain provisional history). Wood 5 coherent boards, Roof 75 regions; native witnesses 64/64 across explicit/Auto, original hashes unchanged. Synthetic safe-interior metrics all1.0 in five evaluated fixture cases; not whole-image artistic acceptance. Full Rust186/186, SDK6/6, actual native stack/MCP9/9 and actual Wood/Roof native ID/clay/export/witness checks pass. Formatting and optimized native build pass. See StructuralPatternIds-acceptance.md for limits, source paths and executable hash.
