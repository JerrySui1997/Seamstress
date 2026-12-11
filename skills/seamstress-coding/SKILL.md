---
name: seamstress-coding
description: Use when implementing, debugging, refactoring or reviewing Seamstress code, native UI, CLI/SDK contracts or coding guidance. Not for image-only authoring or unrelated projects.
---

# Seamstress Coding

Resolve the active project through AGENTS.md and Cargo.toml package
texture-workshop. Paths below are project-relative, not relative to this skill.

## Do

- Read AGENTS.md, affected sections of docs/Architecture.md and
  docs/CodingGuidelines.md, plus relevant source/callers/tests. Read API.md for
  automation/formats. Revisit guidance when it changes or required context is lost.
- Define one observable outcome, affected owners and checks. Keep a compact symbol
  map and one current source/runtime/native/gates/next-action status entry. Follow
  existing authorization and the user's current delegation policy.
- Before dispatch, record each feature's owner, outcome, file/shared-symbol scope,
  dependencies, acceptance commands and handoff. Keep coupled model/API/native
  work under one owner; parallelize independent features. Read
  docs/CodingGuidelines.md#feature-ownership-and-subagents when delegating.
- Feature owners implement, run/fix their focused tests, exercise relevant
  CLI/native workflows and update guidance. Root sets goals, coordinates shared
  files/Cargo/GPU access, reviews evidence and integrates the family checkpoint.
  Keep bounded review/research assignments distinct from feature ownership.
- Connect Rust domain logic through the shared session and thin native/CLI/SDK
  adapters. Reuse mutation, history and jobs before adding adjacent behavior.
- Use **Add Effect → selected stack layer → Layer Properties → visible result**.
  Store configuration on that instance's Operation. Keep instances independent,
  effect actions/status and Advanced controls in its properties; app preferences
  belong in Settings and viewing controls in Material preview.
- Make the normal artist workflow work with Advanced closed: useful defaults,
  plain labels, visual adjustment, invalid-action recovery and Undo.
- Use tools/validate.ps1 -FocusedTests during development: one --lib target with
  a filter, or one --test target. Reuse Cargo artifacts. Use -BuildCheckpoint for
  editor builds/broad validation after a coherent feature family; follow the live
  guide's full-suite triggers. Rerun failures and affected coverage first.
- After two similar tool/patch failures, inspect live source and isolate the cause.
  Keep reads bounded and patches separate from shell/document quoting.
- Update affected architecture/coding/feature/API guidance in the same change.
  For texturing changes, follow skills/seamstress-texturing-maintenance/SKILL.md
  and synchronize affected usage instructions. Check divergence before syncing
  this skill's project and installed copies.
- Report actual checks and remaining limits. Verify native changes in the normal
  app; distinguish functional checks, visual review and artist approval.

## Do not

- Dump whole files repeatedly, duplicate progress reports, restart approved design
  decisions or add speculative infrastructure/unrelated refactors. Inspect Git
  changes when available; do not initialize Git merely to satisfy a workflow.
- Build/package the editor per edit, copy executables, clear useful caches between
  tests or repeat broad suites without changed dependencies/unresolved evidence.
- Split a feature into implementation/testing microtasks, duplicate an owner's
  work, route every test through root or fill slots with dependent tasks. Do not
  overwrite shared edits or relink running test/editor executables.
- Put processing loops in UI/CLI/SDK handlers, effect settings in global preferences
  or effect workflows in detached setup windows/top-level tabs.
- Let inspectors or preview controls change authored data/exports. Preserve revision
  guards, atomic rejection/history, stale-job checks, cancellation, supported
  project compatibility and workspace/trust boundaries.
- Treat source checks, old reports or protocol tests as native/artistic acceptance.
  Do not claim automatic skill reload/discovery or leave usage copies stale.
