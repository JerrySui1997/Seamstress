# Working on Seamstress

Seamstress is the application and project name. The existing compatibility
identifiers are `texture-workshop` for the executable and Cargo package and
`texture_workshop` for the Rust crate and Python import.

Use `$seamstress-coding` for project coding, review and UI work. If it is not in
the current skill catalog, read the
[project skill source](skills/seamstress-coding/SKILL.md) directly. It routes to
the current guides; it does not replace them.

For texture/material authoring, use `$seamstress-texturing` or read its
[project source](skills/seamstress-texturing/SKILL.md). When implementing, fixing,
removing or reviewing a texturing feature, use
[$seamstress-texturing-maintenance](skills/seamstress-texturing-maintenance/SKILL.md)
even if it is absent from the current skill catalog. Update affected usage-skill
instructions with the feature, and synchronize the personal installed usage copy
within authorized access. Report any blocked sync or explain a concrete no-impact
case; do not silently leave the texturing skill stale.

Read [the architecture](docs/Architecture.md) before changing module boundaries,
then follow [the coding guidelines](docs/CodingGuidelines.md). Read the relevant
feature guide and tests before editing that feature. These are working rules;
they do not imply that CI or static dependency checks enforce them.

## Before editing

- Inspect the working tree and existing changes. If Git metadata is available,
  use `git status --short` and review the relevant diff. This workspace may be a
  source copy without `.git`; do not initialize a repository or move files just
  to satisfy a workflow.
- State the intended behavior, affected modules and verification scope. Keep
  unrelated code, dependency updates and formatting out of the change.
- Treat existing source assets and dated reports as evidence. Put new generated
  evidence in a fresh directory under `outputs/`.
- Update affected architecture, coding, feature and API guidance in the same
  change when their contracts or workflows change. Keep intended rules, applied
  behavior and verified results distinct; preserve dated evidence.

## Architecture rules

- Keep built-in image processing and reconstruction in Rust. The CLI and Python SDK are adapters to the same running editor, not alternative processing engines.
- Put algorithms in the domain/engine modules. `Workbench` coordinates document
  edits, history, workers and UI; do not put new pixel loops in widget handlers,
  SDK methods or CLI routing.
- Commit authored edits through the existing `Workbench` mutation paths, including
  history, revision changes and invalidation. Validate before committing. A rejected
  edit must leave the document unchanged.
- Require `expected_revision` on API mutations and exports. On conflict, read and
  reconcile; do not retry a stale edit blindly. Preserve explicit layer targeting.
- Keep reconstruction state authoritative inside each `Operation::Reconstruction`.
  `Document.reconstruction` is a compatibility mirror, not a second editable state.
- Reject stale worker results using the existing generation/revision and binding
  checks. Keep heavy computation off the UI thread and preserve cancellation.
- Preview resolution, repeat, mip, grayscale, camera and lighting must not alter
  authored pixels, geometry, recipes or exports. Drawing an inspector must not
  change authored values; keep unapplied drafts separate.

## Layer effects and Layer Properties

- Use **Add Effect / the effect browser -> a selected stack layer -> Layer
  Properties** as the standard effect workflow. New processing features must
  integrate as layer effects with the normal enable, reorder, duplicate, remove,
  undo/redo and save/load behavior.
- Put each effect's configuration and effect-specific actions in **Layer
  Properties** for the selected instance. This includes Reconstruction analysis,
  piece/surface controls and generation. Group advanced controls inside those
  properties; keep the complete workflow there.
- Store authored parameters on that layer's `Operation` (or its owned settings),
  never in global app preferences or shared mutable effect settings. Two instances
  of the same effect must be independently configurable. Defaults initialize a
  new instance; subsequent property edits configure that existing layer.
- Select the newly added layer and show its properties. Changing selection must
  display the selected layer's values and keep edits/jobs bound to that layer ID.
- Keep app-wide preferences in Settings and viewing controls in Material preview.
  Do not distribute effect configuration across separate top-level tabs, global
  toolbars or detached setup windows. Viewport editing tools may assist the
  selected effect; their configuration and Apply/reset actions belong in its
  Layer Properties.
- Follow the implementation checklist in
  [CodingGuidelines.md](docs/CodingGuidelines.md#creating-and-configuring-layer-effects).

## Artist-first UI and UX

- All texturing styles default to continuous, deliberate material and colour
  structure. Do not infer a mesh-facet/low-poly painting style from stylized,
  painterly, hand-painted or unlit requests. Visible per-triangle/normal-band
  colouring requires an explicit user request; part/material masks do not imply it.

- Design for the artist's task and visible result. The normal path must work
  through Add Effect and Layer Properties with useful defaults, plain labels and
  obvious actions. A backend parameter list is not a UI specification.
- Put useful visual controls first; keep solver details, raw IDs/hashes and JSON
  in Advanced/diagnostics. Advanced effect controls still belong to the selected
  layer's properties. Preserve precise technical fields in the API.
- Verify the main native workflow with Advanced closed, including visual
  adjustment and clear recovery from an invalid action. State what was actually
  tested; automated checks do not establish artist approval.
- Follow [the UI/UX guidance](docs/CodingGuidelines.md#artist-first-ui-and-ux).

## Data and safety rules

- Preserve layer order (array order evaluates bottom to top), stable layer IDs,
  layer-local coordinates and deterministic seeded operations.
- Crop rectangles are `[left, top, right, bottom]`, with exclusive right/bottom.
  Assert the resulting dimensions when testing geometry changes.
- Preserve `Colour`, `Data` and `Normal` semantics, aligned material maps, physical
  height units and canonical +Y normals. Apply an export normal flip only once.
- Evolve project/API/settings/recipe schemas deliberately. Preserve supported old
  documents and add compatibility coverage when changing serialization.
- Preserve workspace path validation, fresh-name exports, extension re-trust and
  owned-directory cleanup. Extensions are trusted code, not sandboxed code.
- Never include live session tokens or embedded pixel payloads in reports or logs.
  Isolate native-test preferences/cache/recovery from the user's real directories.

## Verification and handoff

- Use focused Rust behavior tests during development through -FocusedTests:
  one explicit library/integration target, with a filter for library runs.
  Editor builds and broad validation wait for a coherent family checkpoint.
  Reuse current artifacts; do not copy executables or clear useful caches.
- Use the change-to-test table and commands in
  [CodingGuidelines.md](docs/CodingGuidelines.md#verification).
- Fixes need a regression that demonstrates the original failure. Test behavior
  and independent invariants; do not add tests that only repeat the implementation.
  Documentation-only changes need link/path/content checks, not a GPU test run.
- UI behavior needs actual main-app interaction evidence. SDK/protocol tests alone
  do not establish native UI behavior or host-plugin installation.
- Algorithm quality needs representative/adversarial fixtures and visual review
  alongside metrics. Low boundary error is not proof of connected joints, correct
  piece IDs, plausible relief or artistic approval.
- Report what changed, commands actually run, results and unresolved limitations.
  Historical reports are historical evidence; do not present them as a current pass.
