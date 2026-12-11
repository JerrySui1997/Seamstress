# SDD ledger — plan: docs/superpowers/plans/2026-10-26-representative-surface-prototype.md

User explicitly selected automatic guess plus representative-piece editing. The previous roof shape is rejected. This turn implements the previously proposed focused geometry prototype, with automatic proposals/visible assumptions and a real native editor, before another full production rollout.

Ruling: the user's choice and earlier prototype proposal authorize this reversible work. No redundant design approval is requested. The prototype remains separate from production saved Reconstruction state so existing edited IDs are intact.

Workspace: no Git metadata (verified again); authorized in-place edits only. Source assets and existing evidence preserved. Core, lab/renderer and independent fixture/study owners use disjoint files; root owns module declarations and report/docs.

| Task pair | Interface | Preflight ruling |
|---|---|---|
| Core / lab | Shared surface types/propose/generate/evaluate_patch | API frozen in plan; UI edits only public prototype controls and calls native generation. |
| Core / study | Same public API, physical texel height | Truth is independently authored; no exact-recovery claim from a silhouette alone. |
| Lab / study | surface_view::render and support::surface_cases | Shared fixtures and renderer, no duplicate geometry in a report. |
| All / production | New modules/examples only | Existing settings, projects, worker jobs and stack behavior unchanged. |
| Task1 self | Contour inference plus editable generic patch | Evidence confidence and prior values must be reported separately. |
| Task2 self | Native controls plus accurate displaced preview | Output uses actual CPU geometry, not an illustrative bitmap or albedo-dependent fake. |
| Task3 self | Real case and synthetic truth/layouts | Explicit supervision labels; source hashes and relighting/cross-sections required. |

Status: focused prototype implemented, independently reviewed, optimized binaries built and native smoke captured. Visual report and review notes are in `outputs/representative-surface-study-final/index.html` and `docs/RepresentativeSurface-acceptance.md`. Artistic quality remains pending. Final full-suite validation is blocked by concurrent settings API changes outside this prototype.

TDD baseline: independent legacy roof test fails an interior-crown assertion on a curved-eave fixture (centre is not above endpoint mean). This establishes missing body curvature, rather than just a change in output counts. Core and renderer behavior tests also start from explicit unimplemented stubs and observed failures.

Ruling: u means across/columns and v along/rows for all patch APIs. Corrected a draft unit test that had those axes reversed before production interpolation was implemented. Physical texel height and one-texel derivatives remain the shared normal convention.

Core/fixture checks: 14 core, 4 renderer, 10 independent integration, 3 native-lab and 1 study encoding test passed before separate settings edits destabilized compilation. Failed-first crown/ellipse/real-Roof support cases led to a contour-supported bicubic patch, stable shared axes and filtered chart interpolation. Layout IDs remain immutable. Synthetic layouts and convexity/depth assumptions are explicitly labelled.

Review finding and resolution: a constraint rectangle containing only upper-piece pixels skipped a hidden lower piece. Added lower-region maximum fallback, updated maxima after every dependency-ordered lift and rejected constraints on unmodelled roles. Three observed RED tests became GREEN. Reviewer reran the original native probe and confirmed the required 48-texel clearance; no remaining important finding.

Final native smoke: `outputs/representative-surface-native-final-2026-10-26/verification.json`, exit 0, six viewport captures. The multi-control smoke changes all 75 Roof IDs. The separate study's +0.08 inner-control edit changes 74/75: ID75 has seven border pixels and no inner-control response. Both preserve IDs. Study roof section has 4.274-texel bow vs legacy zero; closed-silhouette priors do not establish recovered truth, and the illustrative edit worsens synthetic RMSE.

Verification limits: owned Rust formatting passes. Full/default, broad scoped and final surface-target test attempts encountered evolving settings-related API errors in other workspace files. Do not erase them or claim a clean full regression gate. Browser policy rejected the report's local file URL; native captures were visually inspected and local report assets/data checked. Actual 8 GB device/4K budgets remain unmeasured. No production settings/stack migration was performed.
