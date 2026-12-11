# Agent-driven texturing implementation

## Approved outcome

Implement the 2026-11-14 agent-driven texturing plan across its four releases.
The final acceptance scene models the supplied laundry-room reference, textures
its assets through Texture Workshop commands, and renders the textured scene in
Blender. The stylized chest remains a focused painting fixture.

## Delivery checklist

- [ ] Shared authoring session, GPU backend, native and unattended hosts
- [ ] Asset import, texture sets, archive storage, surface inspection
- [ ] Multi-channel layers, masks, groups and adjustments
- [ ] Brushes, paths, projections, erase and clone
- [ ] CLI, SDK and MCP parity, observation bundles, Unity URP export
- [ ] Production baking, procedural materials and dependencies
- [ ] UDIM, scale, mesh revisions and extended pipeline support
- [ ] Advanced painting and reusable asset library
- [ ] Match the reference environment, camera angle and visible asset arrangement
- [ ] Native interaction, visual review, compatibility and performance evidence

## Capability coverage

### Current work status — 2026-11-18

This table owns current execution state; dated evidence below remains historical.
The full 79-entry/reference/acceptance scope is unchanged.
Execution now follows the [results-first plan](superpowers/plans/2026-11-18-texturing-results-first.md).

| Work | Source implemented | Runtime verified | Native verified | Remaining gates | Next action |
| --- | --- | --- | --- | --- | --- |
| Convert UV texture to Paint | In-place conversion, fixed raster at authored resolution, archive v10, CLI/SDK/MCP, and synchronized usage instructions | 2 GPU regressions, 34 asset contract tests, 11 live metadata checks and 24 Python SDK tests pass. Raster parity, Erase, Clone, signed Height, resampling and cached readback verified. SwordGirl duplicate and 16-bit export pass. [Small preset apply and export](../outputs/convert-to-paint-20261118-preset-03/evidence.json) pass. | Converted a 4K SwordGirl face layer with live mask. Paint and Erase changed the expected region. Undo/Redo, save/reopen and cross-set CLI/MCP conversions passed in [native-03](../outputs/convert-to-paint-20261118-native-03/evidence.json). | Library checkpoint 446 passed, 3 ignored. Remaining integration sweep incomplete. The mixed Height/Clone GPU fixture had an 83 s cold shader compile. The large native save published after the bridge wait expired. Applying a SwordGirl preset bound to the full mesh exceeded the preparation budget. Artist review open. | Use Convert to Paint in the development editor. |
| Faster delivery workflow | Yes | Policy/storage regressions and guidance checks pass | N/A | None for this workflow update | Apply to remaining roadmap |
| Object-space projection (L01/planar L02), owner projection_sol (Sol high) | Source/native/schema ready, including inspector width and drag-start corrections | Focused domain/GPU/UI checks pass. Final native/CLI/MCP and nine-map portable replay pass in 27.93 s on 085b228e…1190. Both real archives and exports verified. | Final native passes. Washer and fresh-open Cloth fixed views reviewed. | Full suite, OS file chooser, artist approval. Adding images in place can exceed the 2 GiB resident budget. | Ready for review in the development editor. |
| Mesh-map foundation (initial K02/K05/K06), owner mesh_maps_sol (Sol high) | Source/native/SDK ready, including documented quality and save/reopen recovery | 19 focused and 23 SDK checks pass. 1K AO8 washer 57.31 s, Cloth 48.72 s. Both fresh 2K nine-map exports exactly match pre-provider outputs. | Synthetic workflow and real bakes pass. All four map previews reviewed. | Full suite. AO32 hit the 120 s debug deadline. Large-save latency, 2 GiB retained preview and coarse-surface curvature remain limitations. | Ready for review. Bake at AO8 or inspect the saved maps. |
| Mesh-aware variation (L05), owner generators_sol (Sol high) | Feature and clone scratch compatibility fix implemented and reviewed | Mixed spatial, strict frozen and procedural clone equality pass. Native controls/presets/CLI/MCP and nine-map portability pass in 38.50 s. | Synthetic workflow passes on 085b228e…1190. Combined washer saved and reopened, with fixed views and 1K export captured. | Combined washer export oracle, combined Cloth and matched Blender proof, final full suite. Cold compiler cost remains. | Review verified mask demo now. Resume the combined export check from the saved washer when work resumes. |
| Portable stacks / channel mixing (L06–L07/L10–L11) | Integrated; v8 mixing, portable material/mask stacks, native cancel, safe CLI entry and immutable sampled-map dependencies | Core snapshot 1,003 pass / 0 fail / 2 ignored; affected cancel/stale-marker cases, five preset cases, five CLI cases, SDK 23 and metadata 10 pass; Clippy 89 baseline, none added | Native-03 mixing, Native-04 independent packs and nine-map reopen; paint/history check 18.74 s and held-worker stack cancel/retry 77.30 s pass; new captures reviewed; subsequent capture-retention fix has shared Rust save/apply/reopen coverage | Reference hardware, scale/performance and artist approval; no native sampling-specific preset walkthrough | Carry existing coverage into the results-first checkpoint; retain reference/artist gates |
| Editable paths / symmetry / wrapping (P01–P09/B05/A05), deferred | Walker/curve resolver groundwork preserved; no curve authoring/API/native expansion | Stage0 walker/endpoint/coincident/interior-exit handoff: 13 CPU cases pass | No | Remaining authoring/identity/evaluation/native work and broader surface quality | Preserve deferred prototype; owner switches to projection |
| CLI invocation validation (A02 follow-up), deferred | Parser/config correction preserved, including independent read-only empty host | Two intended failures reproduced; seven focused cases pass | N/A; actual process checks pending | Actual bridge-inactivity and headless-host/process acceptance | Run prepared cases only at next required shared checkpoint |
| Compact coding skill / feature-owned delegation | Yes, 528 words, Do / Do not; live ownership guideline and current three-feature allocation | Project/installed validators and hashes match; independent-feature and coupled-only application checks pass | N/A | Delivery speedup not yet measured | Apply complete feature ownership and owner-run testing; root coordinates/reviews/integrates |
| Selection / paint protection family (M01/M04/M05) | Integrated; protection/source polygons require v6; v4/v5 retained | Latest combined core snapshot 1,003 pass / 0 fail / 2 ignored; selected draft/document/agent/metadata and SDK 47 cases pass | Native-03 protection/exclusion/loops, CLI/MCP and nine-map reopen pass; common stale-frame feedback fixed and native-verified; exact pending-cancel ownership regressions pass | Large-input/reference-hardware performance and artist approval; no separate temporary-mask brush canvas | Carry performance/artist gates |
| Mask/content effects (M06–M09/L12–L13), extension deferred | Prototype patch preserved; shared shader/cache/UI restored to frozen leaf baseline; stronger rejection regression retained | Stage0 restoration15/0: colour, signed Height/normal, masks/cache and strict frozen replay; no editor build | Native-02 common operators pass; no extension acceptance | Future composed extension and quality gates; known defect remains only in deferred patch | Leaf baseline restored; owner switches to mesh maps |
| L15 image updates | Yes | Latest combined core snapshot 1,003 pass / 0 fail / 2 ignored; SDK 17 passed | Passed: controls, recovery, cancellation, CLI/MCP, nine-map reopen equality | OS source-file dialog, large-input latency, reference hardware and artist acceptance | Continue the approved remaining roadmap |

We paused implementation for a feature review. The normal development editor
at `target/debug/texture-workshop.exe` has SHA-256
`085b228ebfc5e26b36e60f2d17040ef67b5455dd65691d1ac5e483a4b0191190`.
The verified demos are the [projection project](../outputs/artist-agent-object-projection-native-20261118-05/projection.twproj),
the [washer with 1K mesh maps](../outputs/artist-agent-mesh-maps-native-20261118-washer-03/mesh-maps.twproj),
and the [four-mask project](../outputs/artist-agent-mesh-generators-native-20261118-01/mesh-masks.twproj).
Canonical and installed usage files match the recorded
[synchronization hashes](../outputs/artist-agent-texturing-checkpoint-20261118-01/usage-sync-root-01.json).

The [combined washer candidate](../outputs/artist-agent-mesh-generators-combined-20261118-washer-01/washer-combined.twproj)
preserves the authored stack and its review captures. The 1K export check failed
on extra Height and Normal file hash changes. The Height metadata range matched,
and root compared the decoded 16-bit Height pixels and found six one-code
differences. The 8-bit view of the Normal pixels matched. Exact Normal equality
remains open. The [failed run](../outputs/artist-agent-mesh-generators-combined-20261118-washer-01/failure.txt)
stopped before 2K export. Combined Cloth, final Blender review and the full Rust
suite remain pending. The three individual native and focused results stand.

L15 project-wide image updates are functionally verified: bounded inventory/use
pages, atomic replacement, optional source tracking and guarded check/update,
plus selected-layer native controls and shared CLI/SDK/MCP contracts. The full
Rust checkpoint passes 943 cases with zero failures and two intentional ignores.
Seventeen SDK cases and normal-native recovery/cancellation, real CLI/MCP receipt/
stale guards and nine-map PNG16 equality after missing-source reopen pass. The
normal editor was produced by that same checkpoint and reused for both native
runs; no helper app or executable copy was used. A 96 MiB legacy synchronous
import setup exceeded its RPC timeout; the bounded 16 MiB cancellation fixture
passes. Large-input latency, OS source-file dialog, reference hardware and artist
acceptance remain open. Strict Clippy retains 89 baseline diagnostics, with none
added. Evidence:
outputs/artist-agent-resources-20261116-01/progress.md.

M02 screen-area selection is functionally verified: rectangle/lasso drafts,
depth/optional exact opacity, through/material scope, one-undo mask binding,
preserved image/stroke masks and native recovery/cancellation. Real CLI/MCP
candidate-opacity, receipt/stale guards, bounded face reads and nine-map PNG16
reopen equality pass. Fifty-seven focused Rust checks and 14 SDK cases pass.
The broad run records 916 passes, two library failures and two ignored tests;
CLI polling aborted separately. Three corrected test expectations/synchronization
checks pass in focused reruns, covering 925 cases across runs. This is not a new
clean full-suite pass. A native stale-message regression was fixed and verified
with the final normal app. Exact opacity is bounded by preparation scratch;
large projects, hardware performance and artist acceptance remain open. Guidance
and installed usage references are maintained. Evidence:
`outputs/artist-agent-screen-selection-20261116-01/progress.md`.

D10 selective export is functionally verified through native Export controls and
the shared CLI/SDK/MCP job path. Selected sets/maps and per-set resolution,
precision and map overrides preserve authored state; partial deliveries have no
dangling MTL references. Native and unattended selected outputs match, all 18
PNG16 maps match after reopen, and the two-set default PNG fixture is byte-equal
to the existing release binary. The last full Rust checkpoint, at the D10 source
snapshot, passed 899 tests with zero failures and two intentionally ignored tests. Eleven SDK checks,
12 Unity-consumer contract cases, Unity API compilation, metadata and formatting
pass. Strict Clippy retains the same 89 diagnostics with none added. Both changed
usage references are synchronized. Cleanup removed 86 inactive test executables
(10,630,170,112 bytes), leaving 6.027 GiB of development artifacts. Licensed Unity,
reference-machine and artist acceptance remain open. Evidence:
`outputs/artist-agent-selective-export-20261116-01/progress.md`.

D07–D09 export workflows are implemented: portable channel-packed templates,
safe naming, PNG/TGA/TIFF/JPEG and streamed PSD map layers, plus deterministic
UV-border padding. Shared CLI/SDK/MCP jobs, GPU-free paged plans, template file
save/get and manifest-based Unity bindings pass focused checks. Native packing,
format/padding controls, invalid-name recovery and publication pass with Advanced
closed; one scroll surface keeps set overrides reachable. Forty-eight relevant
Rust tests pass across focused runs, along with 12 SDK checks and 18 Unity
consumer cases/API compilation. Independent PSD8/16 Unicode/layer/sample checks,
gray+alpha raster reads and 1,024 padding pixel comparisons pass. Reopen preserves
custom outputs; the default-PNG comparison against the existing release and all
18 PNG16 maps after reopen pass. This is not a new full-suite result. Native OS
template Save/Load dialogs, Photoshop, licensed Unity, hardware and artist gates
remain open. API/artist guidance and installed usage references are updated.
Evidence:
`outputs/artist-agent-delivery-20261116-01/progress.md`.

B10/B11 camera stencil/projection painting now has native Layer Properties,
bounded overlays and shared CLI/SDK/MCP contracts. Focused engine, contract,
cache/replay, guarded draft and native checks pass. Saved native strokes reopen
with identical captures and nine byte-identical PNG16 maps; CLI/MCP projected
painting and undo pass. The 21 Python transport checks pass. The broader suite
remains incomplete; strict Clippy retains 89 existing diagnostics, with none
added against the preceding batch. Camera depth visibility baking, reference
hardware performance and artist approval remain open. Evidence:
`outputs/artist-agent-projector-20261116-01/`. B12 smudge/local blur and B13
composited-material clone now support native Paint Layer Properties and shared
CLI/SDK/MCP authoring. Revision-bound source resources and strokes commit as one
undo entry; saved captures replay independently of later source edits. Normal
native UV/3D painting, stabilized 3D smudge, mask recovery, undo/redo and six real
CLI/MCP strokes pass. Reopen preserves captures and nine byte-identical PNG16
maps. Ten focused library checks and four integration checks pass after correcting
two new test fixtures. The broader run completed with 871 passes, those two
fixture failures and two ignored tests; it was not repeated after corrections.
Thirty-five Python checks pass; fmt passes and strict Clippy retains the same 89
diagnostics. Usage guidance is synchronized. Evidence and limits:
`outputs/artist-agent-sampling-20261116-01/progress.md`.

Smudge is a deterministic directional pull from an immutable gesture source;
fluid per-dab feedback and material-sampling mask edits remain unsupported.
B08/B09 procedural alphas and surface-bound particle painting now have native
Paint properties, shared CLI/SDK/MCP authoring, guarded next-stroke settings,
preset-v4 portability and saved trajectory replay. Native controls, undo,
independent targets, real CLI/MCP strokes and pack-independent reopen/export
passed; nine PNG16 maps were byte-identical. The full run passed 894 cases with
one stale pipeline-count expectation and two ignored tests; the corrected exact
test then passed, covering all 895 non-ignored cases across runs. The full suite
was not repeated after that test-only correction or the final UI warning fix.
Fifty-three Python checks passed; formatting passed and Clippy retained its 89
baseline diagnostics with no additions. Usage guidance is synchronized. Cleanup
removed 86 inactive test binaries and left 5.998 GiB of development artifacts.
Evidence and limits: `outputs/artist-agent-procedural-particles-20261116-01/progress.md`.
These are milestone-7 brush features; surface-wrap quality and milestone-1
acceptance remain open. Particle physics is surface bound; airborne fluids,
SBSAR compatibility and reference-machine performance are outside this acceptance. All remaining roadmap entries and
reference-machine, physical-tablet and artist-approval gates remain in scope.

The [2026-11-15 Painter comparison](AgentTexturing-painter-gap-audit.md) expands
the artist-workflow gaps below and explains existing synthetic pressure support.
It is an audit, not completion of the open releases or their acceptance gates.

“Verified” identifies a completed workflow or focused regression in this run.
“Available” identifies implemented code with acceptance work remaining.
“Partial” identifies incomplete coverage of the capability. “Open” identifies
planned work. Export coverage includes whether the authored result reaches maps
or a supported downstream delivery format.

| Release | Capability | Native | Agent | Persistence | Export |
| --- | --- | --- | --- | --- | --- |
| 1 | OBJ mesh parts, material assignments and multiple texture sets | Verified | Verified | Verified | Verified |
| 1 | GLB/glTF import | Available | Available | Available | Available |
| 1 | Eight material channels | Available | Verified | Available | Verified |
| 1 | Fill layers, opacity and independent instances | Verified | Verified | Verified | Verified |
| 1 | Paint layers and recorded UV/surface strokes | Verified | Verified | Verified | Verified |
| 1 | Image projection and embedded generated images | Available | Verified | Verified | Verified |
| 1 | Adjustments, groups and channel blending | Available | Available | Available | Available |
| 1 | Named geometric selections and layer masks | Available | Verified | Verified | Verified |
| 1 | Paint/erase/clone, alpha stamps and pressure values | Partial | Available | Available | Available |
| 7 | B08 procedural alpha graphs and B09 surface particle flow (functional fixtures) | Verified | Verified | Verified | Verified |
| 1 | Editable paths and stencils | Partial | Partial | Partial | Partial |
| 1 | Seams, mirrored/overlapping UVs and visibility control | Partial | Partial | Partial | Partial |
| 1 | Lit/unlit mesh, UV and channel views | Verified | Verified | N/A | Verified |
| 1 | Picking, channel sampling and observation bundles | Available | Verified | N/A | Verified |
| 1 | Transactions, receipts and revision conflicts | Available | Verified | N/A | N/A |
| 1 | Portable archives, one writer and external-change detection | Available | Available | Available | N/A |
| 1 | Legacy tile/reconstruction session parity | Partial | Partial | Verified | Partial |
| 1 | Unity URP Lit/Unlit material import | Available | Available | N/A | Partial |
| 6 | D10 selective set/map export and per-set overrides | Verified | Verified | N/A (job options) | Verified |
| 6 | D07–D09 templates/packing, formats/PSD and UV padding | Partial (OS file dialogs unverified) | Verified | N/A (portable job templates) | Verified |
| 1 | Dirty-tile reuse, sparse data and device-loss recreation | Open | Open | Partial | Open |
| 1 | Responsive editing and measured RAM/VRAM gates | Open | Open | N/A | Open |
| 2 | High-to-low cage baking and mesh-name matching | Open | Open | Open | Open |
| 2 | Normal, AO, curvature, thickness, position and ID baking | Open | Open | Open | Open |
| 2 | Triplanar fills and reusable material presets | Open | Open | Open | Open |
| 2 | Smart masks, procedural wear/dirt and anchor dependencies | Open | Open | Open | Open |
| 2 | GPU software-BVH baking and bake diagnostics | Open | Open | Open | Open |
| 3 | UDIMs, cross-tile painting and per-tile resolution | Open | Open | Open | Open |
| 3 | Streamed 8K evaluation | Open | Open | Open | Open |
| 3 | FBX and automatic UV generation | Open | Open | Open | Open |
| 3 | Mesh replacement and texture reprojection | Open | Open | Open | Open |
| 3 | High-bit-depth/EXR, HDR environments and color management | Partial | Partial | Partial | Partial |
| 3 | Unity HDRP/Built-in and Unreal presets | Open | Open | Open | Open |
| 4 | Symmetry and radial painting | Open | Open | Open | Open |
| 4 | Smudge, advanced clone/heal and pressure/tilt dynamics | Partial | Partial | Partial | Partial |
| 4 | Surface curves, repeated stamps and dynamic brushes | Open | Open | Open | Open |
| 4 | Decal management and reusable asset shelves | Open | Open | Open | Open |
| 4 | Cross-layer/channel references and reusable effect stacks | Open | Open | Open | Open |
| 4 | Custom channels and shader-preview extensions | Open | Open | Open | Open |

The current reference scene covers the modeled laundry-room workflow. The chest,
realistic worn prop, multi-UDIM mesh-revision asset, character and environment
acceptance fixtures remain open. Unity execution needs a valid editor license.

### 2026-11-15 artist/agent authoring additions

The [expanded implementation plan](superpowers/plans/2026-11-15-artist-agent-authoring.md)
owns the 73 artist and six interface entries from the Painter audit. These
additions do not complete the earlier reference-scene or release checklist.

| Scope | Implemented coverage | Evidence and remaining acceptance |
| --- | --- | --- |
| Agent foundation | Strict schemas, transaction aliases/preflight, JSONL CLI, bounded waits, live library import and input/output discovery metadata | Focused transport/live checks pass. Broader unattended parity remains open. |
| Resident evaluation | Immutable channel reuse, paint-source caching, lazy specialized pipelines and bounded warm submission batches | One 1K group visibility fixture passes p95 below 100 ms on the development GPU. Other latency, total memory, startup and reference-machine gates remain open. |
| B01–B04 | Independent size/flow pressure responses, direction following and seeded flow/position variation | Native controls and agent-authored pressure replay pass. This does not establish physical tablet capture. |
| B06 | Recorded tangent-disc component, normal-angle and relative-depth reach | Nine focused engine/contract checks, exact legacy comparison, native Layer Properties and persistent CLI checks pass. Native/headless nine-map export equality passes. Geodesic wrap, camera occlusion and broader artwork acceptance remain open. |
| B15 | Portable named brush/reach packs, PNG16 alpha, shared guarded drafts, native save/search/apply/recovery | Core/fix reviews, native Layer Properties workflow, CLI portability/history/replay and nine-map equality pass. Checkpoint16 full suite: 653/0/1 ignored; checkpoint17 focused checks and supplemental native lifecycle test pass after lint-only cleanup. Physical tablet, network-filesystem and artist acceptance remain separate. |
| B05/B07 Task A | Tangent, fixed and camera-facing planes with explicit object-metre radius and portable v2 intent | Functionally accepted at checkpoint19: source/fix reviews, CLI/SDK/MCP and native replay, 701/0/1 Rust suite, separate held-worker test and six release-native regressions pass. A reviewed test-only visibility helper fixes the older dynamics harness after the full suite; Rust source and release bytes remain unchanged. Viewport/derivative texture sizing and geodesic wrap are separate tasks; B05/B07 remain partial. |
| B07 Task B | Object metres, Viewport logical pixels and local UV Texture texels across the three planes | Functionally verified at checkpoint21: 730/0/1 Rust suite, separately run three-unit held-worker test, isolated live transport oracles, native slider/preset/recovery and nine-map replay, plus six ordinary native regressions pass. Source/review/fixture hashes and remaining limits are in the current acceptance record. Hardware, reference-machine and artist approval remain open. B05 geodesic wrap is separate. |
| B14 | In progress: strict resolved paths, shared filtering/preparation, primary native controls and worker tether, bounded SDK wait | Checkpoint22 live CLI/SDK/MCP authoring, preparation/imports, large-mask summaries, preset/archive replay and nine-map PNG16 equality pass. Current full-suite, ordinary native/recovery acceptance and usage synchronization remain in progress. Physical pen, reference-machine performance and artist approval remain open. |

B06 native evidence is
`outputs/artist-agent-surface-native-20261115-05/result.json`; its live CLI proof
is `outputs/artist-agent-surface-cli-20261115-02/result.json`, both using the
release08 source/binary checkpoint. The deferred-target cancellation finding is
fixed and independently re-reviewed. These are dated B06 checks; the later
contact/preset checkpoints below and the Task A row above describe subsequent
work. They do not establish a current combined-source full-suite pass.

## Implementation decisions

- Work directly in this source workspace. Git metadata is absent, as anticipated
  by AGENTS.md. Preserve source assets and dated evidence.
- Keep an explicit checklist because this delivery spans multiple subsystems.
- Treat the attached image as visual reference. The user's written request owns
  implementation scope.

## Reference-frame matching

The user clarified that the final environment should match the supplied frame's
camera angle and asset count. The previous wide render is a preliminary study.
The current scene includes two open doors. Visible body and door counts still need
confirmation against the reference because several doors overlap or are cropped.

The close study adds a notice board, extinguisher, detergent, hanging clothes,
foreground laundry, perforated drum and red fabric inside one machine. Door/window,
ceiling lights and room dressing were repositioned for the reference camera. The
renderer imports the Texture Workshop OBJ groups so door pieces remain editable.
Further matching is needed for door placement, surface brushwork, lighting,
prop silhouettes and asset counts before the goal is complete. The latest
camera study is `outputs/laundromat-match-20261114-18/`. It uses nine two-row
positions, with approximately seven lower door centers inside the frame. A
camera fit aligned their centers to positions measured in the reference. Three
editable washer texture revisions vary the visible wear between machines.
This remains a work in progress. The open-door position, painterly treatment,
and the number of visible and cropped machines need further comparison with the
reference. The current preview is 1280 × 663 pixels at 32 Cycles samples.

Dardo Studios describes hand-placed line work, silhouette breaks, smudges and
brushstrokes in the source project's environment art. The source is
https://dardostudios.artstation.com/projects/rzlrGE. A separate command-driven
washer paint revision is being exported under
`outputs/laundromat-painterly-20261114-02/`. Its four new paint layers contain
22 surface-bound strokes, and its 4K export completed. The neutral capture shows
subtle marks, with stronger graphic contours still needed.

## Verification

Baseline on 2026-11-14 used the existing portable Windows GNU toolchain through
`tools/validate.ps1`. `agent_editor` passed 3 tests and `stack` passed 5 tests.
These checks cover the existing revision and layer contracts.

### Foundation implementation

- `EditorSession` now owns Document, history, revision, CPU worker and export
  jobs. Workbench delegates field ownership through `session` and preserves its
  public field access through Deref. New session commands validate isolated
  candidates before committing.
- Added asset mesh/domain types, UV-ready OBJ/glTF/GLB import, surface ray picks,
  UV islands, eight material channels, layer/mask/selection/stroke structures.
- Added version-4 archive save/load, embedded resources, fresh-name atomic
  publication, project leases and external-change checks.
- Added structured CLI client and unattended host entry points. Native dispatch
  forwards asset commands to the same EditorSession. GPU asset evaluation and
  native asset UI remain in progress.
- Tests passed in this run: session 2, asset_document 3, asset_mesh 3,
  asset_archive 2, asset_agent 2, CLI 1, existing agent_editor 3 and stack 5.
- GPU backend task passed its hardware regression, nine workspace tests and
  main-native harness. Review found a native navigation limit freeze. Its fix
  passed three GPU tests, workspace tests and a native long-drag recovery run.
  Scoped review approved the fix. See the GPU task report/review under
  `docs/superpowers/plans/` and fresh evidence under `outputs/`.

### Current work ownership

- Parent owns shared session, asset domain/import/archive, CLI, APIs, UI and
  exports. GPU compositor agent owns `src/asset/evaluator.rs`, shader and tests.
- Compositor interface is `GpuEvaluator::evaluate_set(project, set_id,
  resolution, cancel) -> EvaluatedSet`. Maps use existing Pixels. Color is sRGB,
  data linear, normal encoded +Y, height in signed metres.
- Next integration requires an asynchronous asset runtime and mesh renderer,
  native Add Effect/Layer Properties, SDK/MCP parity, then Blender acceptance.

### Material integration

- Coalescing GPU worker accepts only the current generation and revision.
  Hardware runtime test passed. Cancellable export jobs passed three tests.
- Standard and URP map packing includes opacity, canonical normals, metallic /
  smoothness and normalized 16-bit physical height with range metadata. Packing
  regression passed. Full export integration remains to be exercised.
- Native asset workspace has texture-set stacks, Add Effect, Layer Properties,
  channel controls, mask bindings, UV painting and projection controls. Compilation
  passed. Actual native interaction and the mesh viewport are pending.
- Asset recovery now embeds the portable archive. Recovery regression and four
  existing recovery checks passed. Read-only direct history regression passed.
- Compositor review found invalid transparent normal contributions, transparent
  decal fringes, and unbounded multiplied clone replay work. Fix round 1/5 is
  assigned to the original compositor agent, followed by scoped re-review.
- Remaining geometry acceptance includes folded-surface footprints, overlapping
  UV diagnostics and seam-aware height derivatives. These remain open in the
  release checklist.

- Compositor fix round 1/5 addressed all three findings. Twelve GPU tests passed,
  and scoped re-review passed both compliance and quality. Geometry/performance
  follow-ups remain recorded separately.
- Native fixture passed real Add Effect, duplicate, independent opacity,
  reorder/remove, UV paint, undo/redo and archive reopen. Native and headless
  exported PNG maps matched byte-for-byte. Viewed the actual stroke screenshot.
  Evidence is `outputs/asset-native-20261114-03/`. Earlier attempts preserved
  a harness-coordinate error and a same-frame selection crash, both corrected.
- SDK asset tests passed 2, existing reconstruction SDK tests passed 6, surface
  SDK tests passed 3. Asset MCP tests passed 2 and existing MCP tests passed 2.
- Mesh-view implementer owns render engine/shader/callback/tests. Parent owns
  native integration, observation commands, Unity importer and reference scene.
- Native fixture04 also passed actual 3D surface painting, archive replacement
  and native/headless export equality. The two recorded strokes remain editable.
- OBJ import regression reproduced an existing-mtllib assignment failure. The
  importer now supplies one normalized material library. Four mesh tests pass.
- Mesh-view review found one recoverability gap in capture readback allocation.
  Fix round 1/5 is assigned to the original renderer implementer, with scoped
  rereview after its covering regression.
- Mesh-view fix round 1/5 addressed that finding. The allocation-failure
  regression and eight renderer tests passed. Scoped rereview approved it.
- The reference washer and room completed CLI authoring, portable saving,
  observation capture and 2K export. A Blender Cycles render consumed these maps
  successfully. Scene detail and generated-image projection are being refined.
- Unity implementer owns importer hardening and isolated Unity6.3 acceptance.
  Parent continues core verification and reference-scene acceptance.
- Unity review found incomplete exact binding/alpha assertions and traversal
  fixtures that could fail on missing files. Fix round 1/5 returns both findings
  to the implementer. Actual Unity execution needs a valid editor license.
- Full Rust suite passed 366 tests across 61 targets with isolated cache/profile
  paths. Earlier attempts exposed a mechanical test borrow after session
  extraction and a real-profile cache access error. Both runs are preserved in
  `outputs/asset-full-validation-20261114-01/`.
- Blender reference rendering now consumes exported OBJ geometry and material
  maps directly. Latest scene/render is `outputs/laundromat-render-20261114-05/`.

### Reference revision and integration follow-up

- The latest inspected Blender result is
  `outputs/laundromat-render-20261114-06/`. It uses the revised washer's 4K maps
  and the room's 2K maps, rendered at 1920×995 with 128 Cycles samples. The
  portable projects and exports are in `outputs/laundromat-revision-20261114-01/`.
- The revision script picked observation pixels, resolved triangle/barycentric
  coordinates, painted an editable local correction, sampled the result and
  saved it. Full-resolution export took about 409 seconds on the RTX 5080.
- Shared GPU scope ownership and a two-set 1024 preview replacement budget fix
  passed 29 focused hardware tests. Task review and final native checks follow.
- Strict schema validation exposed a suffix collision between layer remove and
  move. An exact method check corrected it, with a failing-then-passing remove
  regression. The five agent-command tests pass.
- Read-only inspection now allows observation/export while rejecting authored
  edits. Its hardware test captures matching passes, picks a surface and samples
  known color without changing document state, revision or history.
- Installing a populated asset now reserves IDs from its layers and named
  selections as well as texture sets. The inspection test exposed this import
  failure, and a dedicated document regression covers it.
- Unity fix-round review approved the importer and exact binding/import-setting
  assertions. Ten contract tests and compilation pass. Unity editor execution
  remains blocked by its missing license entitlements.
- GPU scope review found that a rejected scene replacement retained resources
  but blocked rendering the accepted scene. Fix round 1/5 also addresses native
  startup contention reproduced in fixtures07/08. Native callbacks will defer
  while application GPU scopes are busy, with readiness reported separately.
- Session/storage review reproduced three Important findings. Malformed archive
  document shapes can panic, reopening an externally changed owned project
  retains an obsolete save hash, and supplied parameter types can silently fall
  back to defaults. These findings require regression fixes before acceptance.
- Replacement saves now choose a fresh randomized staging name. Its new
  regression preserves a leftover process-ID staging file and detects external
  changes. Three archive and five asset-document tests pass.
- SDK transport verification passed all 11 tests in
  `outputs/asset-integration-20261114-02/sdk.log`.
- GPU scope fix round 1/5 addressed the accepted-scene rendering finding and
  native contention. Scoped review approved it. The 17 focused hardware tests
  pass, along with all ten native09 workflow assertions. The initial shader
  held its scope for 17.49 seconds while agent requests remained responsive.
- The 88,632-triangle washer reopened in the native editor with two texture
  sets. Actual Add Effect/Paint controls added one surface-bound stroke and
  saved an editable continuation. Viewed the resulting native screenshot.
  Evidence is `outputs/laundromat-native-20261114-01/`.
- Legacy native workspace verification passed duplicate, drag reorder, orbit,
  zoom, crop handles, map/save roundtrip, preview/export isolation, orientation
  and linear-light mip checks. The checker median was 188 and no GPU error was
  reported. Evidence is `outputs/legacy-native-20261114-02/`.
- Session/storage fix round 1/5 addressed all three findings. Scoped review
  approved the malformed-manifest checks, exact-byte reopen baseline and supplied
  parameter type validation. All 24 focused tests across seven targets pass,
  including hardware inspection and transaction rollback/default compatibility.
  Evidence is `outputs/session-fix1-20261114-retry/`.

### Integrated foundation baseline and next work

- The final combined foundation source passed 380 Rust tests across 62 targets,
  with zero failures or ignored tests. `cargo fmt --all -- --check` passed after
  formatting the changed session access and new modules. `cargo clippy --offline
  --all-targets -- -D warnings` reports 44 legacy library findings and 47 in the
  library-test build. Logs are in `outputs/asset-integration-20261114-02/`.
- The optimized offline build succeeded. The release executable passed all ten
  native/headless workflow assertions in `outputs/asset-native-20261114-10-release/`.
- The measured machine has an AMD Ryzen 9 9950X, 32 logical processors, 61.68 GiB
  usable RAM and an RTX 5080 reporting 16,303 MiB VRAM with driver 617.42.
  The proposed 16 GB RAM / 8 GB VRAM acceptance profile remains unmeasured.
- An optimized-build repetition of observation, surface picking, targeted paint,
  portable saving and 4K export completed in
  `outputs/laundromat-revision-20261114-release-02/`. Export took 327.42 seconds.
  A live system sample reported 99% GPU utilization during export. Selection
  masks currently scan face lists per texel. The next engine task replaces that
  lookup with compiled sorted lists and binary search while retaining its result.
- Debug/release comparison covered all 18 exported PNGs. Fifteen are byte-identical.
  The remaining base-color, roughness and metallic/smoothness maps differ at 12
  channel values total, with maximum difference one 8-bit step. Before/after
  correction samples match. Exact results are in
  `outputs/laundromat-revision-20261114-release-02/debug-release-comparison.json`.
- Current implementation ownership has moved to incremental preview evaluation
  in evaluator/runtime/cache modules. The parent owns integration, native controls,
  documentation and reference evidence. The new task targets conservative dirty
  tiles and channels, unchanged-result reuse, bounded caching and cancellation.
  The full evaluation path remains the independent comparison and export path.

### Flat painterly texturing exercise, 2026-11-14

- The active reference exercise now assesses carpet material authoring on a
  two-triangle UV plane. `examples/painterly_carpet/paint_carpet.py` drives the
  real editor's fills, paint and masks. Its grayscale brush resource provides
  coverage only; all visible colors and ornament remain authored layer data.
- The inspected result is `outputs/painterly-carpet-texturing-20261114-04/`:
  17 layers, 118 paint strokes, 15 masks, 1024-square authoring and nine
  2048-square export maps. Independent checks validated both embedded blob
  checksums and six matched observation passes. Earlier attempts are preserved.
- `examples/painterly_carpet/inspect_native.py` reopened that portable archive
  in an isolated native profile, selected the UV view and paint layer, edited
  opacity through Layer Properties with Advanced closed, restored it with SDK
  undo, and saved/reopened the result. Evidence and viewed screenshots are in
  `outputs/painterly-carpet-native-20261114-02/`.
- Visual review confirms directional dry-brush coverage, layered warm/cool
  color and worn ornament. Stroke distribution remains too uniform and the
  circular boundary too smooth for reference-quality acceptance. Artist approval,
  the original chest benchmark and the wider release gates remain open.

### Reference rug and filled-path follow-up, 2026-11-14

- Continued after the brush-only study failed the user's resemblance criterion.
  Two shallow cloth surfaces now have independent Red_Kilim/Gold_Round texture
  sets. Original generated underpaintings are retained as editable projection
  inputs with source prompts/provenance. The reference image is not projected.
  Native paint layers retain the border, irregular diamonds, hem and star.
- Added uniform filled UV polygon strokes to the shared model, validation,
  GPU evaluation, dirty-region handling, schema and native Layer Properties.
  This replaces hundreds of overlapping hatch strokes with sixteen editable
  triangular facets. Simple polygons have 3–256 finite UV vertices; invalid
  candidates preserve document state and history. Existing paths remain supported.
- Final reference artifact: `outputs/painterly-rugs-20261114-09/`, with 15 enabled
  layers, 52 native strokes, two texture sets and eighteen 2048-square maps.
  Embedded blob checksums and export dimensions were independently verified.
  Native reopen, opacity editing, SDK undo and save/reopen passed in
  `outputs/painterly-rugs-native-20261114-01/` using the rebuilt release.
- The actual exported-map render and packed Blender scene are in
  `outputs/painterly-rugs-render-20261114-03/`. Visual review found convincing
  reference-inspired painterly textiles and recognizable worn ornament. The
  reference retains finer scumbling and more organic ornament; human artistic
  approval is not implied by that review.
- Fresh full Rust verification passed 392 tests across 62 targets, with no
  failures or ignored tests. Focused GPU coverage includes polygon paint, erase,
  clone, inverted masks, channel isolation and incremental/full equality. Native
  invalid-action recovery, Cancel, view invariance, stale drafts and history
  passed in `outputs/filled-polygon-native-20261114-02/`.
- A subsequent equivalent lint-only condition cleanup passed all-target check,
  formatting and a release rebuild. The rebuilt executable passed the ordinary
  native brush/surface workflow and native/headless map equality in
  `outputs/painterly-rugs-native-compat-20261114-01/`. All eleven SDK transport
  checks passed in `outputs/painterly-rugs-sdk-20261114-01/`. Strict Clippy still
  reports the existing 44 library / 47 library-test findings; no new finding
  remains in the changed Rust files. Logs are in
  `outputs/filled-polygon-suite-20261114-01/`.
- The original chest benchmark, target-machine performance and wider release
  gates remain open. This follow-up establishes the scoped rug workflow and
  filled-path authoring feature.

### User-corrected single pentagonal carpet, 2026-11-14

- The user rejected the two-surface interpretation and specified one pentagonal
  carpet. The corrected recipe is `examples/painterly_carpet/paint_pentagon_carpet.py`.
  It creates one connected five-sided mesh, one UV island, one used material and
  one texture set; the gold region is a mask group on the same plane.
- Exact artifact: `outputs/pentagon-carpet-20261114-01/pentagon-carpet.twproj`.
  Six vertices/five triangles form five boundary edges. The project contains
  16 layers and 71 native paint strokes. All embedded hashes and nine exported
  2048-square maps passed independent inspection.
- The exported-map render is `outputs/pentagon-carpet-render-20261114-01/`.
  Native inspection in `outputs/pentagon-carpet-native-20261114-01/` verified
  that its opened copy matched the source bytes, then exercised group opacity,
  SDK undo and save/reopen with Advanced closed.
- `docs/PentagonCarpet-workflow-review.md` provides the exact project link and
  observed gaps: saved-path vertex editing, full Group/Fill mask controls,
  visible group hierarchy, textured filled edges and richer painterly brushes.
  The prior multi-surface runs remain historical evidence. No Rust engine/API
  changed in this correction; no fresh full Rust-suite claim is made.

### Layer visibility correctness and performance review, 2026-11-14

- Reproduced the user's 3D-asset delay with the exact single-carpet project.
  Native group disable/enable took 23.05/23.85 seconds and submitted 8192 tiles
  per change. Baseline measurements are in `outputs/layer-toggle-baseline-20261114-01/`.
  That initial helper later failed a comparison of revision-bearing response
  dictionaries; the final helper compares channel values and pins unique target
  revisions. The baseline timings are evidence, not a clean full-harness pass.
- Added a bounded UV stamp index, per-channel dispatch work and visibility
  invalidation, including Height -> Normal. Native preparation retains the last
  accepted image. Scene replacement shares unchanged map/mip views and geometry
  and preserves rejection behavior. Indexed replay matches original GPU replay;
  resource-exhaustion fallback and 2K replacement/rebinding regressions pass.
- [Performance requirements and review](AssetPerformance.md) set 1K toggle gates
  at p95 100 ms, p99 200 ms and maximum 300 ms, alongside stroke, frame pacing,
  cancellation, startup, export and memory targets. The
  [resident-GPU migration plan](superpowers/plans/2026-11-14-asset-interaction-performance.md)
  removes synchronous CPU material roundtrips and caches layer/group tiles.
- The final run, `outputs/layer-toggle-percentiles-20261114-02/`, records five
  warmups per state and 100 edits on RTX 5080/DX12. Process-local observed prepared
  readiness was 396 ms p95 / 407 ms maximum; external input-to-ready was 583 ms
  p95. The harness correctly **fails** its gate. First open took 51.65 seconds.
  Scene replacement alone took 135 ms p95. Performance acceptance remains open;
  the plan's resident material/layer-cache/scheduling steps are necessary.
- Fresh full Rust verification passed 400 tests across 62 targets, with no
  failures or ignored tests. All eleven SDK checks and formatting passed.
  Strict Clippy retains the existing 44 library / 47 library-test findings, with
  no finding in the changed Rust files. Logs: `outputs/layer-toggle-suite-20261114-01/`.
  Native fill/paint/surface-paint, independent opacity, stack edits, history,
  save/reopen and native/headless map equality passed in
  `outputs/layer-toggle-native-compat-20261114-01/` using the rebuilt release.
- The original project checksum is unchanged. Native before/off/on screenshots
  were inspected; deferred-frame retention is also covered by an actual GPU
  regression. Continuous interaction video, broader layer/stroke cases, physical
  presentation timing, reference-machine performance and total RAM/VRAM remain
  unmeasured. The usage skill's readiness notes were updated and synchronized to
  the installed copy with matching hashes. Its Python frontmatter validator
  could not run because PyYAML is unavailable; frontmatter was unchanged and
  affected local links/paths were checked.
### Artist/agent foundation and pressure dynamics, 2026-11-15

- The approved [artist-authoring plan](superpowers/plans/2026-11-15-artist-agent-authoring.md)
  remains an eight-milestone roadmap. This delivery closes its first B01–B04
  brush slice and several shared-interface foundations; it does not implement
  every entry in the historical Painter gap inventory.
- New evaluator-v2 strokes support independent size/flow pressure response,
  direction-following stamps and deterministic flow/scatter variation. Native
  Layer Properties exposes the main pressure controls with Advanced closed.
  Legacy-v1 replay/defaults remain; dynamic paint/mask strokes save conditional
  archivev5 and legacy-only assets retain v4. Hardware pen capture remains open.
- Agent interfaces gained correlated JSONL CLI streams, bounded client job waits,
  transaction aliases/non-mutating preflight, strict nested schemas and live Rust
  library discovery/image import. Native/CLI/SDK/MCP share session operations.
- Resident canonical/display GPU snapshots now feed native rendering directly.
  Explicit bounded observations keep captured revisions while newer edits proceed.
  Layer-tile cache work, startup/performance gates, true 8K and reference-machine
  acceptance remain open.
- The pre-cache checkpoint passed 455 Rust tests with no failures/ignored across 69
  target summaries, 14 SDK checks and 8 standalone discovery checks. Native normal
  authoring and dynamics checks passed; the live CLI example exported 16-bit maps.
  A subsequent bounded-library-scan correction passed 2 new and 5 existing tests
  and scoped re-review. These results do not establish later cache changes.
- Evidence, exact commands and limits are in
  [the implementation report](../outputs/artist-agent-implementation-20261115-01/implementation-report.md)
  and its [durable progress ledger](../outputs/artist-agent-implementation-20261115-01/progress.md).

### Resident reuse, batching and agent discovery follow-up, 2026-11-15

- Canonical GPU snapshots now support immutable clean-channel reuse and fresh
  dirty-region updates. Per-channel permits, transparency summaries and queue
  fences preserve old frames/observations. An optimized varied-Normal regression
  exposed and fixed global Normal invalidation across first/last Height content.
- Lazy specialized material pipelines remove the general clone interpreter from
  common work. Release canonical comparisons and the frozen-v1 shader remain
  exact; clone programs retain their full general optimization context. Advanced
  compilation and cancellation limits remain open.
- Bounded warm submission batches reduced the same 1K carpet's 100-edit observed
  prepared readiness to p95 99 ms, p99 104 ms and maximum 125 ms, passing this
  scoped visibility gate. Restored pixels and rapid toggles passed. First open
  was 3.24 s; broader startup, opacity/layer, stroke, memory, presentation,
  two-set 2K and reference-machine gates remain open. Exact dated evidence is in
  [AssetPerformance.md](AssetPerformance.md).
- Agent command discovery now includes output schemas, defaults, units, examples
  and host/project prerequisites. `agent schema [command]` inspects the local
  binary without starting a session/GPU/profile. The metadata-aware live CLI
  example passed ten authoring requests, batch validation/application and 16-bit
  export. Usage references were validated and synchronized to the installed copy.
- Configurable surface reach (B06) now records component, normal-angle and depth
  limits on evaluator-v2 strokes. Native Layer Properties provides those controls
  with Advanced closed; default legacy paths retain their existing replay.
  Focused engine/archive/adapter checks, live JSONL CLI authoring and the release08
  main-app workflow passed, including nine-map native/headless equality. Evidence
  is in the implementation ledger's surface-reach section. This establishes the
  supported reach predicate, not camera occlusion or geodesic wrapping.
- Native ordered contact capture (A03) is implemented. Pressure travels with
  each input sample, and deferred surface gestures use a bounded cancellable CPU
  pick worker. Background authenticated injection must remain compatible while
  physical input retains focus-loss cancellation. The checkpoint12 release passed
  native mouse/contact, Settings occlusion, deferred FIFO/history, surface/dynamics
  and polygon checks, plus native/headless map equality. Physical tablet/backend
  fidelity remains open. The broad suite found one scalar GPU scope/cancellation
  failure among 585 passing tests; that unchanged regression and 11 related GPU
  checks pass after a reviewed scope split. A clean integrated full-suite rerun
  remains required. Reusable brush presets (B15) are now being implemented; the
  remaining artist roadmap and release checklist above stay open.


## 2026-11-16 B15 verification checkpoint

Checkpoint16 passes the complete Rust suite:653 passed,0 failed,1 intentionally
ignored native-window test across78 summaries. Eight asset SDK tests pass.
The ignored test was then explicitly run alone and passed: actual Workbench/WGPU,
authenticated native input, stale selection rejection, active/FIFO/in-flight
rejection and cancelled-pick retirement with retained opacity bytes. Test-only
delivery gates leave normal worker results/owner validation intact. This is
supplemental test-configuration evidence, with isolated unattended preferences;
it does not establish release packaging, physical tablet or artist acceptance.

The real CLI proof also passes copied PNG16 alpha, guarded draft apply, alpha
undo/readiness, v4/v5 archives and pack-independent replay. Its nine64x32PNG16
maps match a control authored with explicit settings and no preset calls, across
UV/surface paint and a mask. Evidence is
`outputs/artist-agent-presets-cli-20261116-04/` (checkpoint15).

Normal native checkpoint16 completed core preset/alpha/mask controls but stopped
at a harness-only Windows path-namespace containment check before pack-free
reopen/export. The harness now preserves packs by validated withholding, and adds
a small-radius contrasting localized-mark oracle; its helper regressions pass
and fresh native execution remains pending. fmtall passes. Six new Clippy issues
are being removed while the existing44lib/47libtest baseline remains separate.
The remaining roadmap and all unmeasured performance/hardware/artist gates stay open.

## B15 final functional checkpoint

Checkpoint17's release build passes the ordinary native preset workflow:
`outputs/artist-agent-presets-native-20261116-04/evidence.json`. Native controls
save/select/apply independent drafts, paint in UV and 3D, preserve mask targeting,
recover from missing alpha through undo/redo and Clear/reapply, and save/reopen
with complete packs withheld. Nine exported maps match the unattended host.
A 3.5-texel brush produces a localized continuous light mark on a contrasting
blue panel; sampled mark RGB is 0.8 and the untouched corner retains 0.05/0.1/0.2.
Root visually reviewed the UV/3D screenshots with Advanced closed. This is
functional/visual observation, not artist approval.

The expanded correlated CLI proof passes on the same release:
`outputs/artist-agent-presets-cli-20261116-05/result.json`. PNG16 asymmetric-alpha
portability, stale revision/generation/checksum rejection, alpha history/readiness,
v4/v5 archives, pack-free replay and a direct-authoring control agree across all
nine 64×32 PNG16 maps, including UV/surface paint and a mask.

The explicit real-window delivery/retirement test passes again after private
lint cleanup (`outputs/artist-agent-presets-barriers-run-20261116-02/`, 9.35 s).
Current native pressure controls/dynamics also pass with Advanced closed,
independent instances, reset recovery, history and mixed legacy/v2 archive
roundtrip. The existing contact-pressure harness passes checkpoint16 with no
foreground ownership, masks/FIFO/history/reopen and native/headless equality.

Full Rust verification remains 653 passed/0 failed/1 intentionally ignored across
78 summaries at checkpoint16. After the reviewed alias/let-chain/private-message
boxing cleanup, focused domain/session/native CPU checks and the explicit ignored
native test pass. The full suite was not repeated for that lint-only delta.
fmtall passes; strict Clippy retains exactly the prior 44 library/47 library-test errors,
with all six new unique diagnostics removed and none added. The private cleanup
changes no public workflow/schema, so it needs no additional usage-skill edit.

API/architecture/artist/library/contract/verification guides and canonical usage
references are maintained. The two installed references were synchronized after
divergence checks; canonical/installed validators and hashes match. B15 does not
supply material-stack presets, procedural graphs, physical pen fidelity or
universal filesystem race guarantees. The remaining artist roadmap stays open.
