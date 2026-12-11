# GPU compositor review — 2026-11-14

## Verdicts

**Spec compliance requires changes.** The implementation exposes the requested interface and implements tiled GPU composition, isolated groups, masks, UV projection, brush replay, clone snapshots and mesh-bound surface coverage. The default Paint workflow and normal painting fail on valid inputs. Cancellation is checked between tiles, but accepted clone programs can expand into impractically large indivisible dispatches.

**Code quality requires changes.** Two output-correctness defects are reproduced below. The replay bound also needs to account for actual stamp work. The implementation report explicitly records the tangent-plane surface footprint and atlas-space height-derivative limitations. Those disclosures satisfy the task's request to identify remaining geometry work, and remain acceptance gaps for arbitrary meshes.

Review scope covered the task, implementation report, supplied source package, live evaluator/shader/model/mesh/pixel sources, and evaluator tests. Parent integration, native UI and Blender delivery are separate work. This source copy has no `.git` directory. No production source was edited by this review.

## Findings

### P1 — Skip transparent normal contributions before normalization

`src/asset/evaluate.wgsl` lines 155–158 normalize `src.rgb` even when `src.a` is zero. Empty paint output and uncovered pixels return `[0,0,0,0]`. Normalizing that RGB produces non-finite values, which contaminate the otherwise opaque destination through the RNM/composite calculation. Evaluation then rejects the entire set with `GPU produced non-finite normal samples`.

Reproduced with both an empty `MaterialLayer::new(..., Paint { strokes: [] })` and a Normal-only brush covering part of a 32×16 map. The default constructor selects all channels, so simply adding a Paint layer reaches this failure. Existing paint tests constrain layer channels to BaseColor and miss it. Return the unchanged destination for zero source coverage before normal math, and avoid normalization of transparent accumulator values. Add regressions for empty/default paint, normal paint outside its footprint, erased normal paint and transparent groups.

### P2 — Filter projected color with premultiplied coverage

`src/asset/evaluate.wgsl` lines 79–81 bilinearly interpolate straight RGB and alpha independently, then `composite` multiplies the interpolated RGB by alpha again. Transparent texel RGB therefore changes the visible edge of an image projection. A two-texel image containing opaque white and transparent black, sampled at its midpoint over black, yields sRGB **0.5370987**. White at half coverage must yield approximately **0.735357**. This produces dark fringes on cutout decals, labels and partially transparent source artwork.

Premultiply decoded linear color by coverage for interpolation, then convert back to the representation expected by `composite`, handling zero coverage explicitly. Preserve scalar-mask sampling semantics. Add a regression that changes the RGB of fully transparent texels and verifies identical projected color.

### P2 — Bound expanded stamp work per GPU dispatch

`src/asset/evaluator.rs` lines 691–704 bound expanded stroke visits, while `src/asset/evaluate.wgsl` lines 161–163 iterate every stamp per visit. Lines 235–249 recursively replay a clone's prefix even when its destination coverage is zero. The accepted sixteen-clone limit consequently permits one 1,000-stamp paint stroke followed by sixteen clone strokes to replay that paint up to 65,536 times per pixel. A 256×256 tile can consequently require over four trillion stamp visits. The one-million-stamp allocation bound does not constrain this multiplied workload.

The work count is derived from source. GPU timeout behavior remains unmeasured. The evaluator checks cancellation before submission and waits up to thirty seconds inside `device.poll` at lines 236–241. Cancellation cannot interrupt that work unit. Skip zero-coverage clones and bound expanded stamp work, or split replay into bounded submissions with retained tile intermediates and cancellation between submissions. Add adversarial clone-history coverage proving rejection or bounded completion without submitting pathological work to the driver.

## Verification performed

An initial normal repository test invocation was blocked by the parent's transient missing `asset_ui` module during concurrent integration. A temporary review test target was removed afterward.

The focused probes were then compiled against the actual production evaluator, shader, GPU context, model, mesh and Pixels modules through a small isolated Cargo harness. Only the unused mesh-file path adapter is stubbed. Fixtures construct their meshes directly. The harness uses the repository's dependency versions and shared build directory.

```powershell
./tools/validate.ps1 -ToolchainRoot '<configured cached toolchain>' -CargoArguments @('test','--offline','--manifest-path','outputs/asset-compositor-review-20261114-01/Cargo.toml','--test','probe','review_','--','--test-threads=1','--nocapture')
```

The build passed. All three new probes failed on their intended independent invariants in 14.50 seconds. Nine inherited tests were filtered out. Probe source and complete final output are in `outputs/asset-compositor-review-20261114-01/probe.rs` and `probes.log`. The implementation report's earlier nine-test pass was reviewed as historical evidence and was not repeated or claimed as a current pass. Native interaction, representative material visual review, full-suite verification and Blender rendering were outside this review.

## Scoped fix-round-1 rereview — 2026-11-14

**Spec-compliance verdict for the reviewed fixes — PASS.** All three original findings are addressed. **Code-quality verdict for the reviewed fixes — PASS.** Review of the supplied fix diff and corresponding live source found no additional actionable regression introduced by these fixes.

### Finding 1 — ADDRESSED

`src/asset/evaluate.wgsl` lines 141–144 return before normalization when either contribution is transparent. The normal branch therefore receives occupied accumulators for the reviewed empty/uncovered/erased cases. Projection skips fully transparent normal samples at line 344. The scalar active accumulator in `painted` preserves suspended clone destinations explicitly and clears fully erased contributions. Its push/pop order retains the immutable-prefix clone behavior.

`regression_transparent_normals_preserve_destination`, starting at `tests/asset_evaluation.rs` line 368, covers empty default Paint, uncovered normal paint, known covered normal output, complete erase and a transparent group. The recorded final run passes this regression and the existing clone, pressure/erase and group cases.

### Finding 2 — ADDRESSED

`src/asset/evaluate.wgsl` lines 79–89 premultiply decoded color samples before interpolation and unpremultiply the filtered result with an explicit zero-alpha path. Scalar sampling continues through the scalar branch. `regression_cutout_filter_ignores_transparent_rgb`, starting at `tests/asset_evaluation.rs` line 401, asserts the independently calculated half-covered-white value and verifies output invariance when fully transparent RGB changes. The recorded final run passes both checks.

### Finding 3 — ADDRESSED

`Program::tile_extent`, starting at `src/asset/evaluator.rs` line 303, accounts for selected-channel paint, painted masks and the four height-neighbor evaluations. `expanded_stamp_work` at line 743 doubles prior prefix cost for selected clone strokes, counts actual stamp visits and retains the loop cost of unselected strokes. The conservative bound therefore includes the multiplied workload from the original finding. `bounded_tile_extent` at line 759 rejects excessive per-pixel cost and reduces dispatch dimensions by powers of two. At the maximum accepted per-pixel cost, a 16×16 dispatch reaches the stated 16,777,216-visit ceiling. GPU allocations retain their original maximum tile capacity, and clipped output dimensions control dispatch, readback and row copies.

The shader skips zero-coverage clone replay at line 248. The preflight call occurs before GPU buffer creation/submission. `regression_clone_stamp_expansion_rejected_before_dispatch`, starting at `tests/asset_evaluation.rs` line 425, covers the original pathological history and passes in the recorded final run.

### Evidence and remaining scope

This rereview inspected `2026-11-14-agent-texturing-compositor-fix1.diff`, the live changed source, the appended fix report, and the actual `outputs/asset-compositor-fix-round1-20261114-01/tests-final.log`. That log records **12 passed, 0 failed in 61.79 seconds**. The same twelve tests were not rerun during rereview. Earlier failed probes remain historical evidence of the original defects.

Deferred acceptance work includes the already-disclosed arbitrary-mesh surface/height limitations and measured latency on representative geometry/hardware. The stamp-work cap establishes the reviewed computational bound. Geometry lookup cost and end-to-end responsiveness still require representative measurements. Native and Blender acceptance remain with the parent task. No additional out-of-scope defect was promoted into this fix round.

