# Faster feature delivery

Approved 2026-11-17. This changes execution methodology, not the 79-entry artist/
agent roadmap or original artwork/performance/native acceptance.

- One agent, one active observable behavior, one compact symbol/caller map and
  existing batch evidence record. Inspect bounded current sections before editing.
- Connect Rust behavior through the existing shared session and thin native/
  CLI/SDK/MCP adapters before adding adjacent behavior. Preserve revision,
  history, cancellation, compatibility and visual/artist acceptance.
- Use focused Rust behavior tests during development. The existing validation
  wrapper's -FocusedTests mode permits exactly one --lib target with a filter
  or one --test target with an optional filter. Broad suites and editor builds
  use -BuildCheckpoint after a coherent family is implemented. The modes cannot
  be combined; no alternate profiles/cache directories in focused mode.
- Reuse the normal Cargo cache and test artifacts. No executable copies or cache
  cleanup between focused runs. Reuse the editor for harness-only corrections.
- After two similar tool/edit failures, inspect current state and isolate the
  cause. After test failure, run the failing case and affected coverage first.
  Repeat broad suites only for changed dependencies or unresolved evidence.
- Related capabilities share the required native/broad/replay checkpoint. Full
  suites remain required for shared evaluation/persistence/history/worker changes
  and final combined acceptance.
- Keep the current status table in docs/AgentTexturing-progress.md authoritative:
  source/runtime/native verification, remaining gates and next action. Record
  phase durations/failures in the existing batch record, not duplicate reports.
- Immediate work: finish the existing L15 implementation's focused regressions,
  shared-state suite and normal-editor acceptance before starting another feature.
  Correct stale workflow/usage guidance and synchronize installed usage changes.

The cleared automatic goal is not recreated by this plan.
