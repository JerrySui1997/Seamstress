# SDD ledger — plan: docs/superpowers/plans/2026-10-26-surface-stack-integration.md

Authorization: user explicitly requested carrying the prototype into the main app as a stack effect. Existing independent-layer decision remains binding. Proceed through implementation and review without another permission gate.

Baseline: no Git metadata or AGENTS.md found. Current `cargo check --offline --lib` passes; the separate settings work that blocked the preceding prototype has advanced. Snapshot relevant files under `outputs/surface-stack-2026-10-26/baseline` for read-only diff review. No unrelated settings cleanup.

| Task pair | Shared contract | Preflight ruling |
|---|---|---|
| Core/UI | Optional settings and automatic summary | Frozen field names in plan; UI consumes metadata, never fits on UI thread. |
| Core/SDK | JSON reconstruction settings | Absent surface serializes absent; existing hashes remain stable. |
| UI/SDK | Independent layer and apply operations | Both use existing mutation/history/revision path. |
| Core self | Physical prototype texels and normalized bundle | Divide by width*relief_scale then affine encode; normal/export/preview reuse established scale metadata. |
| UI self | Draft editor and accepted maps | Explicit Apply; correct layer-scoped draft and reset behavior. |
| Root self | Real native acceptance versus quality | Native workflow must run, but captures/tests do not establish artist approval or hardware limits. |

Ruling: extend existing Reconstruction operation with an opt-in Surface reconstruction entry, rather than adding a parallel material effect schema — preserves stack semantics and compatibility. Existing legacy default remains unchanged.

Ruling: core and UI edits may run concurrently with disjoint file ownership and frozen interfaces to save time; compilation follows when the core types exist. Root owns SDK/docs and coordinates reviews. This follows the current proactive delegation instruction.

Status: complete. Native integration implemented, independent review finding closed, optimized main app built, final full suite and actual native acceptance passed. Known artistic and hardware limits remain explicit.

Core complete: 12 surface-stack tests and existing geometry/runtime/document regressions passed. Standalone surface/core tests remain green. Skip-none compatibility preserves the recorded legacy hash. Native canonical texels convert through the existing affine encoding once; bounded draft falls back if a tiny representative disappears without changing accepted IDs/settings.

UI complete: Add Effect Surface reconstruction and native representative/profile/grid/scalar controls, explicit Apply/reset, per-layer drafts and legacy-only controls. Initial 25 UI/workspace tests passed. Root SDK helper observed RED before implementation, then 2 focused plus 6 existing SDK transport tests passed.

Verification environment ruling: new settings paths write default cache/config outside the writable checkout. Test child processes receive APPDATA/LOCALAPPDATA under this plan's output directory; no global/user settings are changed. This avoids the observed Python-effect scratch AccessDenied. Full offline suite also encountered a concurrent preferences test calling missing Document::to_json; that other work corrected it independently before the current rerun.

Task 2 fix round 1/5: independent review found widgets passively clamped valid pre-existing patches to their narrower comfort ranges, including front-rise, producing changed drafts merely on render. Original UI owner is adding failed-first no-input regressions and disabling passive clamping while preserving explicit editing bounds. Rebuild and scoped re-review required before final delivery.

Task 2 fix round 1 result: passive SDK-value clamping addressed; 27 focused UI/workspace tests passed. Reviewer corrected the original passive front-rise claim because the no-input native-rise case already passed. The same finding remains for intentional front-rise edits: additive tilt clamps every existing 1.2 control to 0.7, losing base shape and requested rise. Fix round 2/5 dispatched to the original UI owner for full-schema/shared-feasible-delta handling and a real pointer-edit regression.

Root verification: full offline Rust suite passed 279 tests before the narrow UI review fixes, with isolated child configuration/cache paths. Native live-main-03 exercised nine integration groups successfully, but its named neutral-clay capture still displayed Colour; it is not accepted clay evidence. Final rebuilt native run will assert channel readback and preserve valid broad SDK patches on no-input inspector frames. No final quality claim from intermediate captures.

Task 2 fix round 2/5: addressed, no open important findings. Actual pointer regression first failed (base 1.2 became 0.6833333), then passed with a shared feasible rise delta using the full +/-10 schema headroom. It also covers +/-9.98 near-boundary bases, scalar preservation, draft isolation and Apply. Seven surface UI tests pass. Scoped reviewer marked the original P2 ADDRESSED with no important fix-induced issue.

Final optimized main executable built successfully after both fixes: `target/surface-stack/release/texture-workshop.exe`. Ten owned Rust files pass scoped rustfmt check. Final full offline suite and new `live-main-final` native acceptance are running against the frozen implementation.

Final verification: 282 Rust tests passed, zero failed; eight SDK transport tests passed; optimized main build exit 0; all ten native integration groups passed in `live-main-final`. Final executable SHA-256 is `1d2124c759c3b2dd3dd44c3e556b085c42bcfbffa6b47a69a3d50ccbbc08a675`, matching the native acceptance copy. All five captures inspected. Roof03 confirms neutral clay and Roof04/05 confirm IDs/normal channels; capture02 is explicitly colour shading, with corrected exact-byte filename/provenance. No owned test process remains running.

Tasks 1–4 complete. Final workflow/validation record: `docs/SurfaceStack-integration.md`; local evidence page: `outputs/surface-stack-2026-10-26/index.html`. No Git commit/branch action was possible or performed. Integration does not claim improved artistic reconstruction, measured 4K budgets or actual 8 GB compatibility.
