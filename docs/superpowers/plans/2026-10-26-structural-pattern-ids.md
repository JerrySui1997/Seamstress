# Structural pattern IDs Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans. Steps use checkbox syntax for tracking.

**Goal:** Produce piece IDs from supported plank joints and roof contours rather than interior paint regions.

**Architecture:** Add a bounded structural-analysis module before the generic watershed. Detect continuous joint paths, partition along those paths and per-column eaves, and preserve path topology when lifting to native resolution. Use the existing graph, edit, relief, export and per-layer bindings.

**Tech Stack:** Rust CPU, existing image/Pixels/serde types. No new runtime dependencies.

**Spec:** `docs/StructuralPatternIds-design.md` and original reconstruction plan steps 1/2.

## Global Constraints

- No models, downloads, CUDA requirement or Python processing dependency.
- Analysis longest side <=1024; preserve native output dimensions.
- Existing source files and edited/saved IDs remain intact until explicit Analyze.
- Unsupported requested counts never manufacture grids; ambiguity is visible.
- No Git metadata is available; work in the authorized workspace and do not commit unrelated files.

## Review Focus

- Internal paint more contrasted than real joints must not fragment a piece.
- Equal-colour neighboring pieces separated by joints must keep different IDs.
- Drift/curvature/transposed patterns must not become a forced straight grid.
- A flat painted surface with no supported joints must not become raised patches.
- Seeds/guides and periodic/cancellation/native-resolution behavior must remain usable.

### Task 1: Structural inference and integration

**Files:** create `src/reconstruction/structure.rs`; modify `src/reconstruction/analysis.rs`, `src/reconstruction/mod.rs`; private unit tests in the new module.

**Interface:** private structural candidate result supplying coarse labels, resolved family, confidence and evidence notes to `analysis::analyze`. Keep all public AnalysisSettings/PatternGraph APIs compatible. The implementer owns exact private signature.

- [x] Write a failing physical-piece test; run it against current analysis and record the actual failure.
- [x] Implement persistent joint detection and path tracing for Wood and Roof. Use separate per-column eave partitions to allow staggered courses. Reuse it conservatively for Auto when evidence supports it.
- [x] Prevent colour-based native refinement from fragmenting a structural result. Explicit seeds/guides must retain their existing requested IDs.
- [x] Keep weak/incomplete evidence unresolved rather than claim colour patches are physical pieces.
- [x] Run focused structural + existing analysis tests, self-review; do not change unrelated UI/evaluator/export code.

### Task 2: Independent quality fixtures and real-source evidence

**Files:** create `tests/reconstruction_structure.rs`, `examples/structural_pattern_study.rs`, and an output comparison report; update reconstruction guide/quality evidence.

- [x] Write fixtures with independent geometry truth and unrelated paint/grain; watch piece-consistency/boundary tests fail before the implementation.
- [x] Check deterministic labels, transposed orientation, equal-colour adjacent pieces, paint-only fallback, source invariance, native dimensions and cancellation.
- [x] Evaluate Wood and Roof explicit/Auto on supplied native sources; record actual piece counts, supported/unresolved regions, correction limitations and before/after visuals. No claim from counts alone.
- [x] Inspect native-source label/relief images. Add real-source witness tests only for visually defensible same-piece/different-piece locations.

### Task 3: Review and verification

- [x] Independently review the inferred topology, ambiguity handling, full-resolution refinement, seed/guides behavior, cache compatibility and bounds.
- [x] Run the full offline Rust suite, SDK tests, formatting and optimized build.
- [x] Run the actual native editor/SDK/MCP regression for current stack integration; capture the corrected native Wood/Roof workflow if practical.
- [x] Report quality changes and remaining ambiguities separately from numerical/functional checks.
