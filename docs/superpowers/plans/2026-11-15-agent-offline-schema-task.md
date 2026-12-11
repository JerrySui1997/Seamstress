# Offline agent schema discovery

This is a bounded milestone-0 discovery slice of the approved
[artist/agent authoring plan](2026-11-15-artist-agent-authoring.md). It exposes
implemented shared contracts from the executable before an agent connects.

## Behavior and boundaries

- `texture-workshop agent schema` returns every shared command description in
  an object keyed by command name.
- `texture-workshop agent schema paint.stroke` returns that command's existing
  metadata description, matching shared `capabilities.schema`.
- Success and failure envelopes identify `source:"local_binary"`; callers must
  verify a connected host's capabilities and schemas before authoring.
- Discovery constructs no session, GPU, workspace or user-profile state. It
  reuses `schema::inspection()` and `CommandSchema::describe()`.
- This route accepts no options and at most one nonempty positional command
  name. Unknown commands, options and extra arguments return a JSON error with
  `error_code:"invalid_request"` and a failing process status.
- Keep session `call`, `stream` and `wait` behavior, validation, authored state,
  schemas, dependencies and project formats unchanged.

## Owning files and checks

`src/cli.rs` owns the route. `tests/cli_schema.rs` exercises the real executable
with an empty cwd and isolated profile paths, compares output with shared CPU
session discovery, checks the listing stays below 2 MB and verifies malformed
arguments fail without filesystem changes. Existing `cli` and `cli_stream`
targets cover connected compatibility. Run focused CPU tests and formatting;
no GPU or native acceptance belongs to this change.

Update `API.md`, `docs/AgentContracts.md` and the canonical texturing usage
`references/automation.md` together. Module ownership and processing conventions
are unchanged, so Architecture/CodingGuidelines need no new rules. The root
implementer owns inspection/synchronization of the installed usage copy.

Fresh before snapshots, diff, commands and verification results belong under
`outputs/artist-agent-implementation-20261115-01/offline-schema/`. Preserve
earlier evidence. CPU discovery checks do not establish connected GPU execution,
native UI acceptance, installed host integration or artist approval.
