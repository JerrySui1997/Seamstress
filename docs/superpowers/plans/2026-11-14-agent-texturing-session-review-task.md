# Shared session and asset command review

Review the current asset-session implementation against the approved plan's
state, transport and portable-storage contracts. This source copy has no Git
metadata. The supplied review package contains full new source modules and
their focused tests. The renderer, evaluator and Unity importer have independent
reviews and fall outside this task.

## Required behavior

- Validate an isolated candidate before committing one revision/history entry.
  Rejected edits preserve authored state and ID allocation.
- Require expected revisions and explicit texture-set/layer IDs on authored
  mutations and exports. Preserve existing native/SDK/MCP compatibility.
- Validate bounded atomic transactions before committing all commands together.
  Jobs and file operations execute separately.
- Recover retries through session-scoped request IDs. Reused IDs with different
  parameters fail. Accepted edits, evaluated revisions and job completion remain
  distinguishable.
- Keep one writable project owner, permit read-only inspection, detect external
  changes on replacement saves, and preserve safe fresh-name publication.
- Load bounded, checksum-verified portable archives without extracting paths.
  Use workspace path validation for command file references.
- Report defects through Result and structured transport error codes, preserving
  state on failure. Cancel and reject stale worker results.

## Scope

`src/session.rs`, `src/session/commands.rs`, `src/session/schema.rs`,
`src/asset/archive.rs`, `src/cli.rs`, and their focused tests. Check a caller
outside the package only for a concrete named risk. Do not broaden this review
to later-release feature completeness.

Known open limitations include incomplete unattended legacy tile command parity,
string-derived error codes, 512 count-bounded receipt retention, large archive
encoding temporaries and synchronous mesh/resource decoding. Report concrete
correctness failures in scope even if this list mentions the affected subsystem.

## Reported verification

Full Rust suite previously passed 366 tests before recent integration corrections.
Current focused runs pass five asset-agent tests, five asset-document tests,
three asset-archive tests, two asset-MCP tests and one hardware inspection test.
The archive retry regression failed with a stale process-ID staging file before
the random staging correction and passes afterward, preserving that old file and
rejecting an external document change. Native integration is being rerun after
a GPU scope contention correction.

Review read-only. Return compliance and quality verdicts with file/line findings.
Run a focused test only for an unanswered concrete doubt. Do not spawn agents.
