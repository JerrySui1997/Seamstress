# Ledger: docs/ReconstructionStack-plan.md

User confirmed independent Reconstruction layers. Workspace has no Git metadata; work in place, preserve existing sources/assets and prior evidence. The prior model-free CPU/hardware constraints remain.

Preflight: document operation/state is shared by evaluator, UI and jobs; freeze contracts in plan before dispatch. The active compatibility mirror must never create duplicate serialized maps, change project equality on selection, or become authoritative over node state. Material authoring coordinates and final downstream coordinates are deliberately distinct.

Tasks: document/migration; evaluator/map propagation; UI stack controls; controller jobs/API/export; integration verification and independent review.

Completed: all owned implementation tasks, v3 migration, per-layer source/state serialization, material-aware evaluation, native authoring frames, async owner/status routing, final exports, SDK and MCP targeting. Independent review findings were fixed with regressions. Full Rust suite 175/175 and SDK transport 6/6 passed. Optimized native stack acceptance 9/9 passed; source assets remain intact. Build uses target/reconstruction-stack because the ordinary release executable could not be replaced. See ReconstructionStack-acceptance.md for evidence and limits.

Existing native regression suite also passed 10/10 on the same optimized build. Updated its old post-stack assumptions for explicit layer authoring, prefix staleness and per-node persistence; restored imported-geometry rendering compares exactly against an independent repaired-colour reference. The pointer helper scrolls header controls into view. Candidate-completion revision races are reconciled explicitly in the test; the SDK does not silently retry mutations. Actual 1024 draft shown in 760 ms during 2048 refinement, then cancellation/export retained accepted maps exactly.
