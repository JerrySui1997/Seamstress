# Session and archive fix round 1

The root implemented the shared session and archive. Independent scoped review
reproduced the following three Important findings. Fix these and their direct
regressions, preserving supported existing command inputs.

## Findings

1. Malformed manifests panic during archive loading. `src/asset/archive.rs:123`
   indexes the untrusted `Manifest.document` as nested objects before validating
   its shape. A valid ZIP with `document: 0`, a checksum-correct mesh blob
   containing `{}`, and an empty resource index panics with `cannot access key
   "asset" in JSON number`. Opening such a file can terminate the editor or
   unattended session. Validate both object levels with fallible access before
   inserting the mesh. Add coverage for scalar/array document and asset values.
2. Reopening an externally changed owned project preserves the obsolete save
   hash. `src/session.rs:135–153` reuses the existing lease when reopening the
   same path, while `src/asset/archive.rs:284` compares subsequent saves against
   its original `saved_hash`. Reproduction loaded an external name change
   successfully, then immediately failed replacement saving with the instruction
   to reopen again. Refresh the lease baseline from the successfully loaded file
   while retaining ownership, and cover external change → reopen → edit →
   replacement save.
3. Invalid parameter types silently change command behavior.
   `src/session/schema.rs:29–58` checks field names and required presence but
   does not validate declared types. `src/session/commands.rs:222` converts
   malformed `read_only` values to `false`. Reproduction sent
   `"read_only":"true"` and successfully opened a writable session. Similar
   defaults affect `mask`, `replace`, and `preset`. Reject supplied values with
   invalid types before executing commands, including transaction members.

## Boundaries and compatibility

Own `src/session.rs`, `src/session/schema.rs`, `src/asset/archive.rs` and directly
affected tests. Change commands.rs only where needed for these findings.
Parent owns native UI, GPU integration, reference-scene scripts and documentation.
Coordinate public API changes. The shared session must remain UI-independent.

Compute a reopened lease baseline from the exact bytes that successfully decoded
into the new document. Keep the old document/lease/revision when loading fails.
Reuse the existing ownership handle when reopening its canonical path.

Reject supplied primitive types consistently using the existing command schema
where practical. Preserve omitted optional fields and supported serde defaults.
The schema advertises some nested fields that serde currently defaults, so broad
new required-field enforcement would need compatibility justification. Keep
the change scoped to the reported permissive-type failure and equivalent fields.
Domain validation continues to enforce semantic ranges and bindings.

## Verification and evidence

Capture baseline source snapshots before editing and produce a focused unified
fix diff. This workspace has no Git metadata. Show each regression failing before
its fix, then run asset_archive, asset_agent, asset_document, session, asset_mcp,
CLI and hardware inspection coverage affected by the changes. Use the portable
tools/validate.ps1 wrapper and isolated profile/cache locations under a fresh
outputs directory.

Current command
`./tools/validate.ps1 -ToolchainRoot 'C:/path/to/rust-toolchain' -CargoArguments @('test','--offline',...)`.

Read AGENTS.md, docs/Architecture.md and docs/CodingGuidelines.md. Record exact
commands, outcomes and any limitations in
`docs/superpowers/plans/2026-11-14-agent-texturing-session-fix1-report.md`.
Do not initialize Git, run broad formatting, add dependencies or modify unrelated
features. Do not dispatch subagents.
