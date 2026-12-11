# Coding and change guidelines

These rules apply to Rust, the Python SDK, optional extensions, tests and tooling.
Use [Architecture.md](Architecture.md) to locate the code and understand its state
contracts. [AGENTS.md](../AGENTS.md) is the short entry point for coding agents.
The [Seamstress coding skill](../skills/seamstress-coding/SKILL.md) routes coding
sessions to these live guides and the artist-first layer workflow.

## Change workflow

1. Read the relevant implementation, callers, tests and feature documentation.
   Check existing local changes before editing. When Git is available, review
   status/diff and work on the appropriate branch; preserve unrelated work. A
   source copy without `.git` does not need a repository initialized automatically.
2. Describe the intended behavior and the invariants at risk. For a cross-cutting
   change, name the path through document, evaluation, UI, persistence, CLI/SDK
   and export. Mark each affected area or explain why it is unaffected.
3. Choose the smallest coherent change. Reuse existing mutation, validation,
   storage and transport helpers. Keep refactors, formatting and dependency
   upgrades outside the feature unless needed for correctness.
4. For a bug, capture a failing behavioral regression before fixing it when
   practical. New behavior needs tests of its externally meaningful contract.
   Documentation and trivial reversible edits need proportionate verification.
5. Implement, run the relevant checks below, inspect the final change and update
   public documentation when a contract changes. Preserve failures and unresolved
   limitations in the handoff rather than reporting an unqualified pass.

For changes to state ownership, a public protocol or an on-disk format, record
the decision and compatibility strategy in the relevant feature document and
update the architecture guide. State what is current behavior versus a proposal.
Existing dated plans/progress/acceptance files remain historical records; link a
new run or add a clearly dated correction instead of erasing failed evidence.

Each feature owner keeps one active behavior and a compact symbol/caller map.
Read bounded live sections before patching; avoid large whole-file dumps. Connect Rust behavior
through the shared session/adapters before adding adjacent behavior. After two
similar patch/tool failures, inspect current source and isolate the cause before
another edit. Keep code patches separate from shell commands and documentation
quoting. Related capabilities share native/broad validation at a family checkpoint.
Maintain one current status table with source, runtime, native, remaining gates
and next action; update it at phase boundaries with elapsed checks and failures.

## Feature ownership and subagents

Plan delegation before dispatching implementation. Use parallel owners for
independent artist/agent outcomes; keep a tightly coupled model, evaluator,
API and native workflow with one feature owner. A short task or dependency chain
may need only one owner. Additional agents are useful when they remove work from
the critical path; filling available slots is not itself a goal. Bounded research
or independent review can support an owner without becoming a separate feature.

Each assignment records:

- Observable outcome, roadmap scope and explicit non-goals.
- Named owner, owned files/sections and shared symbols requiring coordination.
- Dependencies, agreed interfaces and the next usable handoff.
- Acceptance cases/commands, CLI/native evidence, compatibility and rejection
  invariants, affected guidance and remaining hardware/artist gates.

The feature owner implements across its necessary layers, writes and runs focused
tests, diagnoses/fixes failures, exercises relevant native/CLI workflows and
updates its guidance. Root sets goals, resolves interface conflicts, reviews the
change/evidence and integrates the shared checkpoint. Root does not take over
routine testing or repeat an owner's investigation without an unresolved concern.
Use focused dispatch context and source pointers; avoid copying the full history
into every assignment. Preserve existing work at handoffs and declare ownership
changes before another agent edits the same scope.

### Shared workspace and verification access

This source workspace may have no Git metadata. Do not create repositories,
duplicate workspaces, copy executables or introduce per-agent Cargo targets just
to force concurrency. Keep a single writer for a shared file or explicitly
coordinate disjoint symbols and a brief edit handoff; Rustfmt also counts as a
write. Owners keep integration boundaries compilable and flag cross-owner
dependency changes before applying them.

Owners execute their own checks through the existing validation wrapper. Announce
short shared Cargo compilation windows: pause writes to compiler inputs,
including shaders and included fixtures, until compilation completes. Then edits
may resume while fixed test artifacts execute; record the tested snapshot and
subsequent changes separately. Keep any fixtures or other files read at runtime
unchanged until their run finishes. All library filters share one test executable on
Windows: never relink that runner while another library test process uses it.
Likewise, do not replace the normal editor during native acceptance or a frozen
suite that may later invoke it through `CARGO_BIN_EXE`.

Serialize GPU/native work with an announced owner/order. Independent CPU checks
can overlap a fixed GPU binary only when their artifacts/resources cannot collide.
Keep competing builds off performance measurements. Coordinate these reservations
between agents; they do not require repeated user approval or root to execute
every command. While a shared resource is occupied, owners implement or run
nonconflicting source/Python checks instead of starting duplicate validation.

At a coherent family checkpoint, designate one runner for the required broad
suite/editor refresh. Feature owners then reuse that editor for their own native
and CLI acceptance; harness-only fixes reuse it. Owners fix failures in their
scope and rerun affected coverage first. Prune inactive test executables only
after related Cargo/test/host processes finish; preserve useful caches.

Handoffs state changed files, actual commands/exit codes, source/binary identity,
phase durations, reviewed visual evidence and remaining gates. Root maintains the
single current status table and synchronizes combined installed usage guidance.
Judge the method by verified outcomes, elapsed critical-path time and rework;
no fixed agent count or speed multiplier is established for this project.

## Keeping guidance current

Maintain documentation as part of the behavior change, using the existing guide
that owns the information:

- Update `Architecture.md` when module boundaries, ownership, evaluation or
  persistence contracts change.
- Update this guide when coding practices, the layer/property workflow, UI/UX
  conventions or verification commands change. Keep essential agent rules
  concise in `AGENTS.md`.
- Update the affected feature guide for artist-facing controls, workflows and
  limitations, and `API.md` for public operation fields, methods and examples.
- For texturing feature changes, use the project
  [texturing maintenance skill](../skills/seamstress-texturing-maintenance/SKILL.md).
  Maintain affected instructions/references in
  [`skills/seamstress-texturing/`](../skills/seamstress-texturing/SKILL.md) alongside
  the feature and synchronize the personal installed copy within authorized
  access. State a concrete no-impact reason or any blocked synchronization in the
  handoff. This is a change-workflow rule, not an automatic watcher or CI check.
- Keep entry links accurate when adding or moving a guide. Keep intended rules,
  applied behavior and tested results distinct; preserve historical evidence.

If no documented contract changed, say so in the handoff instead of manufacturing
a documentation edit. The skill reads these live files; do not copy their full
contents into skill references or create a parallel set of coding rules.

## Rust practices

- The current manifest uses Rust edition 2024 and minimum Rust 1.88. Keep new
  language/library usage within the declared minimum, or deliberately change and
  verify that requirement. Use the existing Cargo dependency set first.
- Use `rustfmt` and normal Rust naming. Keep APIs narrow (`pub(crate)` or private
  when possible). Prefer typed structs/enums for domain logic; use JSON at API,
  persistence and extension boundaries, converting/validating once on entry.
- Follow the existing `Result<_, String>` boundary convention for recoverable
  failures. Add useful context. New user-controlled input paths must not rely on
  `unwrap`, `expect`, unchecked indexing or a panic for validation.
- Reject non-finite floats, invalid dimensions, invalid IDs/graphs, excessive
  counts, unsupported versions and mismatched maps before committing. Use
  checked arithmetic for allocation sizes and preserve existing resource limits.
- Build a validated candidate before replacing authored state. Errors must not
  leave half-applied edits or partly advanced IDs/history. Add failure-atomicity
  coverage when changing multi-step mutations.
- Use existing `Arc` sharing and copy-on-write for large immutable pixel/graph
  data. Do not deep-clone full images every UI frame or serialize embedded maps
  just to form a cache key. New cache keys must include every result-affecting
  input and respect invalidation, trust and map semantics.
- Keep memory estimates explicit about pinned data, soft cache budgets, history
  and temporary allocations. Estimated retained bytes are not measured peak RAM
  or driver VRAM. Test high-resolution changes with actual measurements when
  making performance or hardware claims.
- Preserve cancellation checks inside long loops. Do not hold shared locks over
  computation, subprocess waits, disk I/O or joins. Keep background worker and
  export shutdown behavior explicit.
- Explain units, coordinate frames and non-obvious invariants in comments.
  Prefer named helpers for repeated math; avoid unexplained tolerances and large
  functions combining validation, inference, UI and file output.

## Creating and configuring layer effects

Our standard workflow is **Add Effect / effect browser -> selected stack layer
-> Layer Properties**. Apply this to new effects and revisions of existing ones,
including Reconstruction and representative surfaces.

1. **Create a normal stack instance.** Add the effect through the main editor's
   effect browser/creation path. Use the existing insertion rules, create a stable
   layer ID, select the new layer and show Layer Properties. Reuse the stack's
   enable/bypass, reorder, duplicate, remove, history and persistence behavior.
   Adding another instance is an explicit action; changing a property configures
   the existing instance.
2. **Keep authored configuration on the layer.** Built-ins use typed `Operation`
   fields or operation-owned settings; Python effects use that layer's
   `parameters`. Initialize sensible defaults when creating the instance, then
   edit its stored values. App Settings may provide creation defaults or runtime
   paths, but must not become shared live configuration for existing effects.
3. **Build the effect's UI in Layer Properties.** Show the selected layer's name,
   enabled state, parameters, inputs/masks and relevant actions/status there.
   Use ordinary labeled controls with units/ranges; group advanced settings in
   collapsible sections within the same properties. Keep advanced JSON as a
   fallback. Do not require a separate top-level effect tab, global toolbar or
   setup window to complete the effect's configuration.
4. **Keep specialized authoring in that workflow.** Reconstruction analysis,
   region/group choices, representative profiles, surface controls, generation,
   Apply/reset and relevant job status belong to the selected layer's properties.
   Canvas tools, handles and overlays can edit that layer directly while its
   properties provide the controls. Material preview holds camera/light/display
   controls; Settings holds user-wide preferences.
5. **Bind edits and work to the instance.** Resolve the selected layer by ID and
   call shared validated mutation methods. Preserve revision checks, draft
   isolation and undo. Switch property values when selection changes; prevent
   an unapplied draft or late worker result from being applied to another layer.
   Two instances of the same effect must retain independent configuration.
6. **Connect the entire pipeline.** Implement evaluation, invalidation,
   serialization/defaults and recipe/export support or explicit rejection.
   CLI/SDK edits target that same layer and stored configuration. Keep
   processing algorithms outside UI handlers and transport wrappers.

The existing implementation entry points are
`Workbench::add_effect_at_selection` and the effect browser/`inspector` in
`src/app/workspace.rs`; ordinary operation controls use `properties` in
`src/app.rs`. Reconstruction uses specialized app mutation methods and
`reconstruction_properties` / `surface_properties` helpers within the selected
layer's property view. Extend these paths rather than creating a second editor
or a separate configuration model. Legacy references to a dedicated
Reconstruction tab are not a pattern for new work.

For example, two Periodic cuts layers each own their axes, overlap, feather and
mask. Selecting either layer shows its own settings in Layer Properties; editing
one layer's feather must leave the other unchanged. Reconstruction family,
piece/surface settings and generation controls follow the same ownership rule.

For an effect implementation, verify actual browser creation and selection,
property edits, two independent instances, selection changes, enable/bypass,
reorder, duplicate, undo/redo and save/reload. Include the relevant asynchronous
and export checks. Native interaction must demonstrate that configuration can
be completed through Layer Properties; an SDK-only test is insufficient.

## Artist-first UI and UX

Design the normal workflow around what a texture artist wants to see and change.
Start a UI change by stating the artist's task, the visible result and the
shortest path from the source to that result. Choose the main controls from that
task; the backend parameter list is not the UI specification.

- Keep **Add Effect -> selected layer -> Layer Properties -> visible result**
  understandable without knowing the implementation. Creation defaults should
  provide a useful starting point; make required Analyse/Generate/Apply actions
  apparent and explain unavailable actions at the point of use.
- Lead with visual intent: for example, **Edge softness**, **Relief depth** or
  **Preserve detail**, with units and a short explanation of the visible change.
  A UI label must describe the parameter's actual effect. Keep serialized/API
  names stable; changing the label does not require renaming the wire field.
- Choose a small set of useful primary controls and appropriate presets/direct
  handles. Put solver iterations, regularization weights, raw IDs, diagnostic
  hashes and raw JSON in Advanced or diagnostics when they are useful. Keep
  advanced controls accessible within the selected layer's properties; technical
  expertise must not be required to complete the normal workflow.
- Put the image and material result ahead of implementation diagnostics. Support
  comparison and inspection where the task needs them, and keep property labels,
  selected layer and preview target consistent. Existing IDs/overlays can aid
  authoring without requiring artists to type internal identifiers.
- Use feedback that supports a decision: what is processing, what changed, what
  needs attention and what the artist can do next. Keep detailed traces in logs
  or diagnostics. Preserve edited work and give clear Apply/reset/undo behavior.
- Review the actual native flow with Advanced closed: add the effect, obtain a
  useful result, adjust it visually and recover from a common invalid action.
  Check legibility, hierarchy and interaction as well as functional assertions.
  Record usability observations separately from artist approval; do not claim
  a user test when only an automated native test was run.

This is the standard for future UI work, not a claim that every existing screen
has already been reviewed or redesigned to meet it.

## Native UI practices

- Widgets edit drafts or call existing app methods; algorithms live outside
  widget bodies. Keep JSON editing as an advanced path, with the same validation.
- Opening an inspector, selecting a layer or drawing an unchanged frame must not
  clamp/rewrite valid stored values or generate an undo entry. Widget ranges can
  be narrower than schema ranges; preserve values until an intentional edit.
- Apply a draft as one meaningful authored edit. Preserve Cancel/reset behavior,
  undo/redo and independent per-layer settings. A shared surface patch controls
  pieces in that reconstruction layer, not every Reconstruction in the document.
- Keep source coordinates distinct from screen/zoom/repeat coordinates. Test
  pointer tools with actual native input, including their behavior after geometry
  changes. SDK calls alone do not prove a button or drag works.
- Keep controls responsive during jobs, show pending/stale/error states and
  preserve the last valid result appropriately. Do not hide a missing or stale
  material behind a successful-looking export action.

## CLI, Python and extensions

- Keep `python/texture_workshop/client.py` a standard-library transport client.
  `effects.py` imports Pillow lazily for its optional helpers. Test/report tools
  may use Pillow/numpy; built-in processing must still run without Python.
- Keep SDK methods thin: prepare arguments, target the correct layer, send the
  guarded call and wait for the right job/stack. Do not duplicate Rust algorithms
  or mutate caller-supplied settings dictionaries.
- Do not equate API acceptance, a particular job's completion, render readiness
  and final material readiness. Preserve deadlines, superseded/cancelled/stale
  states and meaningful `WorkshopError` failures.
- Update the relevant CLI discovery contract, SDK wrapper, API examples and
  transport tests together when public behavior changes. Keep method names,
  optional fields and supported older-editor behavior deliberate.
- Keep agent CLI stdout reserved for JSON results. Send diagnostics to the
  appropriate log/stderr and redact tokens and embedded image payloads.
- Keep extension manifests versioned and IDs stable. Require explicit discovery
  and trust; validate subprocess output, timeouts and log/output size limits.
  Never describe extension execution as sandboxed.

## Files and evidence

- Preserve original `assets/kit/` inputs. Use generated fixtures or copies for
  destructive experiments and compare source hashes when claiming preservation.
- Use fresh `outputs/<topic>-<date>-<run>/` directories for evidence; never
  overwrite an earlier acceptance run. Keep source/tools under their source
  directories and builds under `target/`. Do not hand-edit generated HTML as the
  durable fix when a report generator owns it.
- Keep live session JSON/tokens, per-user settings, recovery data, caches and
  machine-specific toolchain paths out of deliverable source changes. Check new
  output files explicitly; the current `.gitignore` does not ignore all reports
  or every possible session filename.
- Native tests must scope `APPDATA`/`LOCALAPPDATA` to fresh test-owned directories
  and restore the environment afterward. Inspect the chosen harness: not every
  older harness isolates settings itself. Close only processes the test owns.
- Reuse existing path and owned-storage checks. Never replace them with broad
  recursive cleanup or treat a user-selected folder as disposable scratch space.

## Verification

During development, use source review, static/Python checks and focused Rust
behavior tests. The validation wrapper's -FocusedTests mode permits exactly one
explicit library or integration-test target; library runs require a module/test
filter. It rejects broad targets, application builds and alternate build settings.
Reuse the normal Cargo target directory and current test artifacts. Compilation
checks alone do not establish runtime behavior. Complete a coherent feature family
before building the editor or running its compiled integration checkpoint.
At that checkpoint, execute the relevant tests from the change-to-test table.
Run the full Rust suite for cross-cutting evaluator/shader, authored persistence,
shared mutation/history or worker-ownership changes, and final combined acceptance.
For an export-only batch that leaves those paths unchanged, use all-target
compilation plus export, session/schema, jobs/path-safety, CLI/SDK and actual
native/reopen checks; add representative and adversarial pixel/codec fixtures
for the changed encoding/padding algorithm. An added export command branch alone
does not require rerunning unrelated shader variants. Record the chosen scope
and snapshot; broaden it when a failure or changed dependency justifies it.
Group adjacent delivery features into one checkpoint. Do not restart a live
validation run just to change its scope. After a failure, check the affected code
and rerun the failing case plus affected coverage first. Repeat a broad suite
only when changed dependencies or unresolved evidence justify it. Tests must
assert observable behavior or independently calculated invariants. Avoid tests
that merely repeat the implementation or inspect source text for a function name.

At a shared checkpoint, run library/binary/integration tests with `--tests`, the
two example test targets (`--example surface_lab --example surface_study`) and
doctests separately with `--doc`. The other examples have no unit tests; cover
them with all-target compilation/linting. Cargo's unqualified test command also
links standalone example programs, which are unnecessary for this coverage.
Maintain the explicit example list when examples gain tests. Inactive example
executables may be removed at a storage checkpoint after checking their paths and
file use; preserve compiler caches, sources and authoring assets.

| Changed behavior | Relevant existing checks |
| --- | --- |
| Pixels, transforms, seams, map handling | `pixels`, `cuts`, `mips`, `protection`, `recipe`, `quality_metrics`, `workflows` Rust targets. Include non-square images, dimensions, map semantics and deterministic replay. |
| Stack evaluation, retention, jobs | `evaluation`, `editor`, `stack`, `jobs`, `settings_memory`; test invalidation, supersession and export/view invariance as applicable. |
| Reconstruction/structural IDs | `reconstruction_analysis`, `reconstruction_structure`, `reconstruction_geometry`, `surface_reconstruction`, `reconstruction_runtime`; include known-answer/adversarial structure fixtures. |
| Independent reconstruction or representative surfaces | `reconstruction_stack_document`, `reconstruction_stack_editor`, `reconstruction_stack_evaluation`, `surface_stack` plus the relevant SDK/native harness. |
| CLI, SDK or bridge | `bridge`, `bridge_delayed`, `agent_editor`, `cli_schema`, `cli_stream`; Python SDK transport tests and a relevant live-editor test when crossing the process boundary. |
| Settings, persistence, cleanup, recovery or trust | `settings_storage`, `settings_recovery`, `settings_extensions`, `settings_memory`, `settings_ui`, `settings` module tests and relevant project/reconstruction roundtrips. |
| Native controls or rendering | Relevant `workspace`, `reconstruction_ui`, `reconstruction_stack_ui`, `surface_stack_ui` tests and main-app native input/captures. A separate lab executable is not main-app integration evidence. |
| Documentation/report tooling | Check local links, referenced paths, examples and generated artifacts. Run the generator on representative input when changing it; no application rebuild is needed for prose-only edits. |

Rust target names in the table correspond to `tests/<target>.rs`; settings module
tests live in `src/settings.rs`. Use `cargo test --lib settings::` for those.
Select the subset relevant to the change; the table is not a claim that every
target proves every property listed.

### Commands from the repository root

Use a configured Cargo toolchain and a Python interpreter with the required test
dependencies. The local virtual environment may be available at
`.tools/venv/Scripts/python.exe`; this directory is environment setup, not a
required shipped asset. Pillow is needed for the sample-effect Rust tests;
native reconstruction harnesses also need numpy.

```powershell
$env:TEXTURE_WORKSHOP_PYTHON = (Resolve-Path '.tools/venv/Scripts/python.exe').Path

# Routine feedback without linking the application or test executables.
cargo check --offline
cargo check --offline --test reconstruction_stack_document
# Check shared interfaces across tests/examples before expensive linking.
cargo check --offline --tests --examples

# Focused behavior feedback during development; one explicit test target.
./tools/validate.ps1 -FocusedTests -CargoArguments @('test','--offline','--lib','app::asset_ui::resources::tests')
./tools/validate.ps1 -FocusedTests -CargoArguments @('test','--offline','--test','asset_document','resource_updates::')

# Only after the feature batch is implemented: compiled runtime validation.
cargo test --offline --test reconstruction_stack_document
cargo test --offline --tests --example surface_lab --example surface_study --no-fail-fast
cargo test --offline --doc

# SDK transport contracts (the scripts select their own import paths).
& $env:TEXTURE_WORKSHOP_PYTHON tests/reconstruction_stack_sdk.py
& $env:TEXTURE_WORKSHOP_PYTHON tests/surface_stack_sdk.py

# Formatting and all-target linting. Inspect their actual exit codes/output.
cargo fmt --all -- --check
cargo clippy --offline --all-targets -- -D warnings
```

Select `--lib <module-filter>` or `--test <target>` for focused runtime checks.
For focused GPU checks, add `--nocapture` to expose shader diagnostics immediately
in the owned output log; no extra executable or debug harness is needed.
A test-name filter by itself still builds the default test targets; `--no-run`
also links test executables. Add regressions to an existing module/target when
appropriate. Compilation checks do not establish runtime, GPU or native behavior.

### Compact builds and storage

Normal `dev` and `test` profiles omit debug information and strip debuginfo,
while retaining their normal debug assertions, overflow checks and incremental
compilation. Use `--profile diagnostic` only for a specific source-level debugger
investigation; it inherits `dev` with full debug information. Release settings
are unchanged. Keep compiler flags and the normal target directory stable so
Cargo can reuse its cache. Reuse one current application binary for CLI/native
scenarios; rebuild it when production Rust changes, not for harness-only edits.
Build optimized releases for delivery or performance acceptance.

`tools/validate.ps1` checks debug/diagnostic storage in the selected Cargo target
directory, including cross-target debug caches. It warns at 15 GiB, blocks further
project linking at 20 GiB, and requires 50 GiB free before a full test-suite build.
Compilation-only checks remain available above the limit. A build that crosses
the limit returns a storage error after completion; its runtime result alone is
not a successful validation invocation. These checks apply through the wrapper;
direct Cargo commands do not enforce the storage budget.
The wrapper defaults to `check --offline`. Use `-FocusedTests` for one explicit
development test target, or `-BuildCheckpoint` after implementing a feature family
for editor builds, broader compiled validation or delivery. The modes are mutually
exclusive. Focused mode permits `test --lib <filter>` or one `test --test <name>`
with an optional filter; broad targets, packages/workspaces, custom profiles and
target directories are rejected. Arguments after `--` configure that test runner.
Keep the usual toolchain/flags stable for cache reuse. Direct Cargo calls must
follow the same policy; neither repeated editor builds nor executable copies are
part of the development loop.
For Rust test invocations the wrapper also assigns fresh workspace-owned
temporary, preference and recovery roots under `target/tmp/validation-*`. This
keeps tests away from the real profile and avoids restricted Windows ancestor
handles when exercising preset storage. Native Python harnesses still isolate
their own profiles. Scratch directories from interrupted tests may be inspected
at batch boundaries; they are not included in `-CleanDebug`.

```powershell
./tools/validate.ps1 -StorageReport
./tools/validate.ps1 -PruneTestBinaries -WhatIf
./tools/validate.ps1 -PruneTestBinaries
./tools/validate.ps1 -CleanDebug -WhatIf
./tools/validate.ps1 -CleanDebug
./tests/validate_storage.ps1
```

Inspect storage at batch boundaries and prune inactive generated artifacts then;
retain useful caches between edits. After full acceptance, `-PruneTestBinaries`
removes inactive Cargo executables matching the declared `tests/*.rs` targets
in `target/debug/deps`. It preserves application/library-test binaries, source,
unknown files and dependency/incremental caches. The next selected integration
target is linked again when needed. `-CleanDebug` removes only the workspace's
`target/debug` and `target/diagnostic` directories after path/link/process checks.
It refuses active builds or an application using those directories, and never
stops processes. It preserves release checkpoints, assets, outputs and evidence;
alternate target directories need separate explicit inspection. Use a dry run
first. Keep one progress record and one evidence directory per feature batch,
with working native/CLI actions and remaining acceptance gaps.

`--offline` requires dependencies already cached. Do not mistake a missing
toolchain/cache/interpreter for a product regression or change global setup
silently. If the interpreter is elsewhere, set `TEXTURE_WORKSHOP_PYTHON` to its
actual path instead.

For the workspace's optional portable Windows GNU toolchain, the existing wrapper
accepts an explicit toolchain root and argument array:

```powershell
# Replace this example path with the local toolchain root; do not commit it.
./tools/validate.ps1 -ToolchainRoot 'D:/path/to/rust-toolchain' `
    -Python $env:TEXTURE_WORKSHOP_PYTHON `
    -CargoArguments @('test', '--offline', '--no-fail-fast')
```

Despite its name, `validate.ps1` executes the supplied Cargo command; it does not
automatically run formatting, linting, Python tests or native acceptance. Older
documents mention `cargo-local.ps1`, which is not present in this source tree.
Use Cargo directly or the checked-in wrapper above.

For native acceptance, first build the executable from the current source. Run
only the relevant harness with a fresh output directory. Scope the native app's
settings/cache/recovery environment to that directory before launching it. This
PowerShell example isolates child-process settings and restores the shell values:

```powershell
cargo build --release --offline
# After confirming build success, select a fresh evidence path.
$evidence = Join-Path (Get-Location) 'outputs/surface-stack-native-new'
if (Test-Path -LiteralPath $evidence) { throw 'Choose a fresh evidence directory' }
$priorAppData = $env:APPDATA
$priorLocalAppData = $env:LOCALAPPDATA
try {
    $env:APPDATA = Join-Path $evidence 'profile/roaming'
    $env:LOCALAPPDATA = Join-Path $evidence 'profile/local'
    & $env:TEXTURE_WORKSHOP_PYTHON tests/surface_stack_live.py `
        target/release/texture-workshop.exe $evidence
    if ($LASTEXITCODE -ne 0) { throw 'Native acceptance failed; inspect evidence' }
} finally {
    $env:APPDATA = $priorAppData
    $env:LOCALAPPDATA = $priorLocalAppData
}
```

The selected harness creates the output directory itself. Use the same isolation
pattern with `tests/reconstruction_stack_live.py`, `tests/settings_live.py` or
`tests/structural_pattern_live.py` when relevant. Their fixtures, dependencies and
evidence differ; read the harness before running it. Do not assume every harness
uses graceful shutdown or verifies the application's normal-close behavior.

Formatting/lint baselines may contain unrelated failures. Report the exact
command, current failure and ownership; do not silently weaken the check or
reformat unrelated files. A targeted pass does not establish an all-target pass.

## Quality acceptance and review

High-fidelity texturing applies across all styles. Visible per-triangle or
normal-band colour quantization is an opt-in artistic treatment, never an
inferred default for stylized, painterly, hand-painted or unlit work. Validate
continuous pigment and brush behaviour under changed triangulation, and inspect
style/reference fidelity separately from protocol, file and numerical checks.
Part masks and intentionally hard motifs remain exact; do not globally blur
authored edges to conceal an authoring-policy failure.

Asset texturing changes also follow [AssetTexturing.md](AssetTexturing.md).
Author asset mutations through `EditorSession::edit` and the shared command
dispatcher. Keep explicit texture-set/layer targets and revision checks. Domain
validation must reject candidates before history or identifiers change. Update
the discoverable schemas, CLI behavior and Python mixin together.
Preserve sRGB authored color values when converting to egui's linear color picker.

Use `tests/native_asset_workflow.py` with a fresh output directory to exercise
actual native UV/surface drawing and native/headless export equality. Focused
asset domain, archive, evaluation, render, runtime and adapter regressions live
under `tests/asset_*.rs`. Unity verification uses `tests/unity_urp_verify.ps1` and
requires a valid editor license. Its contract doubles and API compilation are
reported separately from editor execution and rendered-image acceptance.

Screen-area selection changes use `tests/native_asset_screen_selection.py
<fresh-output> --executable <normal-executable>` at the completed-batch checkpoint.
It exercises actual Layer Properties and rectangle/lasso input, empty-area
recovery, through selection, mask preservation, one Undo, UV-view protection,
CLI candidate opacity/receipts/conflicts and saved-face/export replay.
Queue domain clipping/depth/pixel-edge/UV fixtures in `asset_brush_geometry`,
session pagination/atomicity checks in `asset_agent`, metadata checks in
`agent_contract_metadata` and held-worker cancellation with existing preparation
unit tests. Source-only checks do not establish native or Rust runtime results.

For asset interaction performance, follow [AssetPerformance.md](AssetPerformance.md).
Build release first, then run `tests/native_asset_layer_toggles.py <project.twproj>
<fresh-output> --executable target/release/texture-workshop.exe`. The harness
isolates profile/project data, measures 100 native checkbox edits after warmup,
checks unique current revisions and rapid-toggle restoration, and retains raw
process-local/external timings even when its percentile gates fail. `--layer-name`
selects another initially enabled layer. A one-group run does not establish all
layers, stroke latency, frame rate, memory or reference-machine acceptance.
Do not run competing GPU tests or builds during timing runs. Opt-in
`TEXTURE_WORKSHOP_PERF_TRACE=1` records only scalar stage durations/revisions.

Filled UV polygon changes also use `tests/native_asset_polygon.py <fresh-output>
<executable>`. It exercises Apply, rejected crossing paths and Cancel, viewing
without authored changes, stale-revision draft discard, history and archive
reload with Advanced closed. Preserve ordinary brush/surface painting coverage
through `native_asset_workflow.py` when changing the shared Paint controls.

Native pressure/input changes also use `tests/native_asset_pen.py <executable>
<fresh-output>`. It injects contact events through the actual main app, checks
ordered pressure and gesture/history boundaries, deferred picking, foreground
window protection and native/headless exported maps. Injection does not establish
physical-tablet, palm-rejection or exact OS pressure-history acceptance. Preserve
mouse, polygon and colour-picking behavior; use focused CPU reducer tests before
native checks and keep GPU tests serialized.
Injected native acceptance must not require OS foreground acquisition. Check
legacy background mouse injection and contact pressure through the same app API;
test physical focus-loss cancellation separately with native-origin input.

Brush-preset changes also use `tests/agent_brush_presets.py <current-executable>
<fresh-output>` for correlated CLI guards, PNG16-alpha
portability, history/readiness and pack-independent archive/export replay. Run
`tests/native_asset_brush_presets.py <fresh-output> --executable
<current-executable>` for actual Advanced-closed save/search/apply/recovery,
independent targets, UV/mesh/mask marks and native/headless map equality. Native
helpers must wait for input consumption and stable visible regions, scroll via
ordinary input when needed, and wait for capture completion before shutdown.
Floating preset options use their own `asset-brush-preset-options-viewport`
content clip, rather than the properties or window bounds. Keep wheel input
inside the menu's option-width and visible clip-height; a vertically clipping
rectangle can span the window horizontally. Verify actual scrolling before
claiming that a previously clipped row was selected.

Procedural-alpha/particle changes use `tests/asset_procedural.rs`,
`tests/asset_particles.rs` and `tests/asset_procedural_particles_gpu.rs`, plus
prepared-session atomicity and preset compatibility coverage. At the completed
batch checkpoint run `tests/native_asset_procedural_particles.py <fresh-output>
--executable <current-executable>` for Advanced-closed native controls, invalid
mode recovery, real CLI authoring and portable PNG16 replay. Use the normal
app and isolated profiles; preserve frozen legacy replay and capacity gates.

Selection/protection changes use affected `asset_document`, `asset_agent` and
`asset_evaluation` tests plus brush-tool and renderer/picking regressions. At the
completed family checkpoint run `tests/native_asset_paint_protection.py
<fresh-output> --executable <current-executable>` for selection/image protection,
clear/invert, exclusion/hiding, polygon-loop directions, guarded CLI and
source-independent archive/export replay. Native draft updates must accept their
own control clicks while API setters reject pending input. When storage layouts
grow, pad the frozen legacy shader adapter without changing its calculations.

Brush-frame changes use the CPU geometry/contracts targets and
`tests/asset_brush_frames.rs` for independent footprint, source-normal/depth,
mask/erase/clone, dirty-invalidation and real warm/resident-cache comparisons.
Preserve the frozen legacy shader comparison when changing the stamp layout.
Run `tests/agent_brush_frames.py <current-executable> <fresh-output>` for isolated
CLI/SDK/file-authored rendering, strict rejection, worker precision-failure
recovery and pack-independent replay. Run
`tests/native_asset_brush_frames.py <fresh-output> --executable
<current-executable>` for Advanced-closed alignment/units, radius memory,
precise presets, UV/polygon recovery, captured context and native/headless maps.
These harnesses exercise different boundaries; neither replaces the other.
Sizing changes also need independent source-depth/off-axis viewport checks,
stretched/sheared/mirrored UV metrics, saved reference-resolution invariance,
noncoplanar covariance transport, unit-specific rejection and four draft radius
slots. Keep exact Object replay and v1/Object-v2 pack fixtures. In native tests,
recover from an actual invalid Texture metric by selecting Object, and include
unit changes in held-worker cancellation/retirement checks.

The Windows-only ignored lib test
`app::native_barrier_tests::native_preset_delivery_and_pick_retirement_barriers`
adds deterministic worker-delivery acceptance in a real WGPU Workbench. Run it
alone with `--ignored --exact --test-threads=1`; read its fixture/output controls
before launching. Its process-local `cfg(test)` gates delay delivery, and its
read-only phase observations do not mutate authored state. This is supplemental
test-configuration evidence: isolated unattended preferences disable startup
restore/layout persistence/close prompts. It does not replace the normal release
harness, packaging or physical-input acceptance. Serialize all GPU/native runs.
The same test also exercises captured-frame gestures across held picks and
earlier queued commits, then tool/camera/canvas cancellation with fresh-gesture
recovery. Inspect actual history entries and retained opacity charges; material
readiness alone does not prove that all queued input was committed or retired.

Stabilization changes also use `tests/asset_stabilization.rs`,
`tests/asset_stabilization_mesh.rs`, `tests/asset_stabilization_imports.rs`,
the prepared-session and strict-contract tests, `tests/stabilization_sdk.py`,
`tests/agent_stabilization.py <current-executable> <fresh-output>` and
`tests/native_asset_stabilization.py <fresh-output> --executable <current-executable>`.
Check analytic positions/pressure/source fractions, every batch partition,
stationary pressure, sub-lattice dab density, all ten mesh footprint choices,
repeated anchors/direct-once replay, folds/gaps/seams, content/mask/erase/clone,
archive and pack-independent replay. Keep exact Off v1/v2 fixtures.
Source fractions use f64 and need exact JSON/archive round trips. Preserve
serde_json's float_roundtrip reader feature or an equivalently verified path;
retain the regression that detects a one-ULP fraction/digest change.
Prepared import/transaction tests need atomic rejection, fixed operation versus
RPC deadlines, 64-summary/512-receipt asymmetries and cancellation through actual
retirement. Native held delivery must reject stale current-frame geometry before
publication, retain source opacity through FIFO own commits, and preserve every
active/ready/retiring input reservation. Exercise distance/Finish/reset/tether and
recovery with Advanced closed. SDK mocks do not replace actual native/CLI tests.

Capacity and retirement checks use module-qualified library filters such as
`asset::stabilization::control::json_tests`,
`asset::model::preparation_capacity_tests`, `history::preparation_tests`,
`document::preparation_metadata_tests`, `session::stabilized_paint` and `bridge::`.
Choose exact tests or qualified CPU modules; broad substring filters can also
match GPU tests. Cover admitted validation/history collections, prepaid reply
nodes through off-owner payload/node destruction, incoming cleanup retaining all
16 transport slots, and immediate source/worker drain separately from queued
reply cleanup. Import-route coverage uses the `asset_stabilization_imports`
integration target. `tests/mask_metadata_sdk.py` checks compact mask metadata
transport, and `tests/agent_schema_oracles.py` checks self-contained discovery
readers and strict alternatives. These focused helpers do not establish native
or GPU acceptance; use current execution evidence rather than historical counts.

For texture/reconstruction quality changes, combine automated and visual checks:

- Use representative material families and adversarial known-answer fixtures.
  Strong interior paint/grain must not become false physical piece boundaries.
- Check footprint, retained area, detail, internal lines, deterministic replay,
  reload and aligned map exports alongside X/Y boundary metrics.
- Inspect repeated tiles at equal texel density and the actual native viewport.
  Check connected joints, course continuity, repeated motifs, piece identity and
  relief under changing light. Include non-square outputs when testing geometry.
- Keep stochastic synthesis appropriate to its material. A lower seam score is
  insufficient if it duplicates roof tiles, breaks mortar or interrupts weave.
- Keep functional acceptance, numeric measurements, visual observations and
  artist approval separate. State source resolution, machine and untested limits
  when reporting performance; upsampling does not add source detail.

See [AssetValidation.md](AssetValidation.md) for the existing benchmark/report
workflow. Re-run only the evidence affected by the change, broadening when a
failure or shared dependency justifies it.

Before handing off, review the diff (or changed files in a source-only copy) for
unintended schema changes, stale docs, secrets, machine paths, generated noise
and unrelated edits. Report the resulting behavior, verification actually run
and remaining gaps. Never reuse a historical test count as a current result.
