# Structural pattern ID quality correction — 26 October 2026

The earlier Wood/Roof results were colour-patch partitions, not acceptable physical-piece identification. Passing functional tests did not establish that quality. This correction adds a structural inference path before the colour watershed and keeps its geometric contours intact at native resolution.

See the [before/after comparison](../outputs/structural-patterns-2026-10-26-v2/index.html). **v2** records the final ID comparison for that iteration; the unsuffixed study and edge pilot preserve intermediate failures. Subsequent user review rejects the roof relief as shape reconstruction. This record verifies ID/functional behavior, not accepted geometry quality. See the [geometry investigation](ReconstructionGeometry-investigation.md).

## Observed results

| Unchanged native source | Earlier output | Corrected output | Actual quality check |
|---|---|---|---|
| Wood, 619 × 619 | 171 colour-patch IDs | 5 coherent plank IDs | Same-plank witnesses cross paint along length and across width; neighboring boards remain separate. 24/24 pairs in explicit and Auto. |
| Roof, 619 × 619 | 177 fragmented IDs | 75 tile-region IDs | Curved eaves remain independent per drifting column; clipped right-edge tiles stay separated. 8/8 local pairs in explicit and Auto. |

Counts describe these outputs; they are not accuracy scores. Source hashes match the historical originals. Both modes preserve encoded files and decoded pixels exactly. The native sources have local visual witnesses, not whole-image ground truth or artist approval.

Independent synthetic fixtures define geometry before paint. They include stronger internal paint/grain, equal-colour adjacent pieces, modestly curved/drifting joints, staggered roof courses, axis transposition and native lifting through the 1024-pixel analysis cap. All evaluated safe interiors have recall, purity and IoU of 1.0 in these five fixture cases. [Metrics](../outputs/structural-patterns-2026-10-26-v2/quality-metrics.json), [tests](../tests/reconstruction_structure.rs). Additional tests reject raised paint-only pieces and check relative-brightness invariance and low Unknown confidence.

## Method and limits

The detector compares narrow joint valleys against both local flanks, gathers persistent line evidence, then traces bounded contours. Robust lower-tail relative groove depth rejects a paint/grain path that survived mean-contrast checks. Roof eaves are traced inside each independently drifting column. Supported clipped contours can continue to the image cut; unseen geometry is not generated. Native labels interpolate these contours rather than using colour-centroid refinement. Weak or unsupported structured interpretations remain Unknown with low pixel/region/aggregate confidence. Auto uses Masonry for two-direction networks; roof-specific shape remains an explicit preset.

Current line hypotheses target near-axis patterns (slopes up to ±0.16 around either axis), modest curvature within bounded corridors, and narrow dark grooves. Independent reviewer probes with 15-degree rotation, 12-pixel sinusoidal bends or 24-pixel grooves at 240 × 192 returned Unknown. These cases need alignment, explicit markers/guides or further detector work. Periodic flank sampling and adjacency wrap, but automatic shared IDs for pieces crossing the tile cut are not established. Confidence measures image support, not a calibrated probability of semantic correctness.

Existing accepted/edited layer IDs are preserved. New analysis is used when adding a layer or explicitly selecting **Analyse pieces**. Marker/guide authoring uses the existing path and retains its requested IDs. Other material families retain their existing fallback; this correction is not a claim that the entire material kit has semantic piece recognition. Geometry still uses editable shape profiles; exact physical height cannot be certified from these colours.

## Verification

- **186 Rust tests passed, 0 failed**: [full log](../outputs/structural-pattern-tests.log). Includes eight physical-pattern integration tests, three new structural module tests and existing editor/SDK/MCP/geometry/cancellation/project regressions.
- **6 SDK transport tests passed**; formatting check passed; optimized offline native build passed.
- **9 actual native stack/SDK/separate-MCP checks passed** on the corrected build: [results](../outputs/structural-pattern-stack-live-2026-10-26/verification.json).
- Actual native Wood/Roof editor analysis, full material export, local witnesses, immutable sources and GPU ID/clay captures passed: [results](../outputs/structural-pattern-live-final-2026-10-26/verification.json), [Wood IDs](../outputs/structural-pattern-live-final-2026-10-26/wood-native-ids.png), [Roof IDs](../outputs/structural-pattern-live-final-2026-10-26/roof-native-ids.png).
- Independent review inspected final comparisons/captures and reran the focused suites. The false Wood width split, clipped roof seam and confidence findings are closed.

The tested executable is `target/structural-quality/release/texture-workshop.exe`, SHA-256 `ee6eac588202c482c2209f8233e46bdb5bf98c909872890fa259536e5a9b76d0`. It uses native Rust CPU reconstruction without AI models, CUDA or a Python processing runtime. Native 619-pixel case analysis took 0.264–0.340 seconds on the available host; this is not a six-core hardware benchmark. New 4K peak working memory and actual 8 GB GPU compatibility were not measured in this correction.
