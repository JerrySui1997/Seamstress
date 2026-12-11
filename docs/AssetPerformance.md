# Asset interaction performance

Performance acceptance requirements established on 2026-11-14 after the native
1K pentagonal carpet took 23 seconds to update a group visibility change. These
are release gates, not claims of current performance. Functional correctness and
latency must both pass. A faster wrong or blank image fails.

## Workloads and limits

Use release builds on Windows x64/DX12. Record CPU, RAM, adapter, VRAM, driver,
display scale, viewport dimensions, build hash and fixture checksum. Run without
concurrent GPU tests. Repeat on a named 16 GB RAM / 8 GB VRAM reference computer
before accepting the original Release 1 performance requirement. Results on the
development RTX 5080 establish only that machine's behavior.
The 2K profile means actual 2048-square material evaluation for both sets, not a
2K authored project evaluated through the current 1024-pixel preview limit.

| Gate | 1K carpet: one set, 16 layers, 71 strokes | Release 1: two 2K sets, 32 layers, about 100k triangles |
| --- | --- | --- |
| Layer visibility/opacity: edit to current prepared frame | p95 <= 100 ms; p99 <= 200 ms; max <= 300 ms | p95 <= 200 ms; p99 <= 400 ms; max <= 500 ms |
| Input handler CPU time | p95 <= 4 ms; max <= 16 ms | same |
| Active stroke: input sample to visible provisional result | p95 <= 50 ms; p99 <= 100 ms | same |
| Orbit at 1024-pixel viewport | p95 frame interval <= 16.7 ms; max <= 50 ms | p95 <= 33.3 ms; max <= 100 ms |
| Superseded work stops consuming GPU submissions | p95 <= 50 ms; max <= 100 ms | same |
| Open to usable asset, shader cache warm | <= 2 s | <= 5 s |
| First shader initialization, separately measured | <= 5 s | <= 5 s |
| Full 4K export, at most 32 layers | <= 10 s per set | <= 20 s total |
| Application peak private committed RAM | <= 2 GiB | <= 4 GiB |
| Application dedicated VRAM | <= 1 GiB | <= 4 GiB |

Memory gates include current/staged scenes, worker results, derived caches,
history, readbacks and transient resources. Report process private bytes and
adapter allocations separately; buffer accounting is not a VRAM measurement.
Allocation failure must preserve the last accepted scene. After 100 off/on
cycles and idle retirement, retained derived storage must plateau: no upward
trend and at most 10 MiB growth beyond the warmed baseline. Shader caches and
driver-managed allocations are identified separately.

No unexpected empty frame, stale revision acceptance, lost edit or change in
restored material samples is allowed. CPU readback, export or UI telemetry must
not be counted as a completed on-screen result. A prepared-frame timestamp
measures encoding readiness; compositor/display latency needs a separate capture
or presentation measurement and must be labeled accordingly.

## Measurement protocol

- Record cold startup separately. Warm each operation five times, then collect
  at least 100 measured edits with at least 50 enables and 50 disables. Measure
  groups and individual paint/fill/projection layers, not only one cheap toggle.
- Use nearest-rank p50/p95/p99 and maximum, retaining raw samples and failures.
  Do not average away slow enables, compilation, cancellation or input stalls.
  Record first post-open edit as a separate worst-case sample.
- Measure native checkbox input through the main app with Advanced closed.
  The external input-to-ready stopwatch is a conservative end-to-end bound;
  process-local edit-to-prepared timings separate bridge/polling overhead.
- Record revision, evaluation tile count, reused channels and scene update cost.
  Distinguish mutation, queue delay, preparation, GPU execution/readback, owner
  acceptance, upload and frame preparation. Timestamp unavailable stages as
  unmeasured rather than estimating them by subtracting unrelated averages.
- Include rapid alternating edits, undo/redo, camera movement during work,
  height/normal dependency updates, non-square maps and two-set isolation.
  Compare restored output and incremental output with independent full replay.
- Retain screenshots and a continuous interaction recording for transient-frame
  inspection. Automated readiness alone cannot prove the absence of flicker.
- Use fresh `outputs/` directories and an isolated app profile/project copy.
  Never log tokens, source pixels or full material payloads.

## Review of the current implementation

The asset worker already coalesces requests, cancels old generations and rejects
stale results. That ownership model is retained. The expensive part is the
representation and transfer of derived material data:

1. `asset/evaluator.rs` replays the program for each texel. Unindexed UV strokes
   visit stamps that cannot cover the texel. A global worst-case work estimate
   previously reduced every channel's tile size: the carpet submitted 8192 tiles
   for a visibility edit, including seven unrelated channels.
2. Each tile is submitted, synchronously read back, copied into CPU floats, and
   unmapped before the next tile starts. This serializes CPU and GPU work.
   Compiled image/stroke/geometry buffers are uploaded again for each evaluation,
   including immutable inputs that have not changed.
3. `app/asset_ui.rs` calls `MeshRenderer::set_scene` on the owner/UI thread.
   Previously this validated, converted and uploaded every map and rebuilt all
   geometry even for one colour change. Selective replacement now shares
   unchanged GPU maps and geometry, but changed-map conversion/upload remains
   on the owner thread and still exceeds the 1K latency budget by itself.
4. The native renderer previously discarded its drawable readiness immediately
   on scene replacement. A deferred frame could therefore draw nothing.
5. Shader construction is lazy. First-open compilation can dwarf editing cost;
   it needs a separate gate and an explicit loading state.

The scoped correction adds bounded UV stamp indexing, channel-aware dispatch and
visibility invalidation, and retention of the previous native target. It is a
compatibility-preserving improvement, not the final interactive architecture.
The first rebuilt native measurement reached 429/624 ms for disable/enable,
with 16/64 tile submissions and seven reused channels. It still fails the 100 ms
p95 gate. Its first open took 59.4 seconds and also fails. This two-edit sample
cannot establish percentiles. Evidence: `outputs/layer-toggle-fixed-20261114-01/`.

## Chosen direction

Keep revision ownership, authored strokes and the reference evaluator. Move the
interactive material path to persistent GPU textures with dirty per-layer tiles
and cached layer/group results. Composite changed channels into a staged target,
then accept the target atomically for the matching generation/revision. The
viewport samples those GPU textures directly. CPU maps become asynchronous,
revision-bound readbacks for explicit sampling, diagnostics and delivery.
Canonical derived channel data must preserve the current f32 evaluator output;
display conversion/mips stay separate. Readback requests pin their snapshot and
use bounded staging. GPU fences govern acceptance and retirement: dropped Rust
handles alone do not establish that in-flight allocations have been reclaimed.

Immediate selective upload/reuse and bounded readback batching can reduce the
current delay while that migration proceeds. They must not be mistaken for the
resident design. Increasing tile-work limits, disabling validation, lowering
authoring resolution, dropping strokes or presenting a stale image as current
are not accepted solutions.

Alternatives considered: retain the current serial replay and tune constants
(small change, does not remove transfer cost); cache complete CPU materials for
each visibility combination (fast repeats, exponential state/memory growth);
persistent GPU layer tiles (more engineering, addresses arbitrary edits and
painting). Choose the third with measured, independently testable migration
steps. Detailed work is in the
[implementation plan](superpowers/plans/2026-11-14-asset-interaction-performance.md).

## Current measured result, 2026-11-14

The final scoped run is
[`outputs/layer-toggle-percentiles-20261114-02/assessment.json`](../outputs/layer-toggle-percentiles-20261114-02/assessment.json).
It used the unchanged 1K carpet, five warmups per state and 100 measured native
checkbox edits (50 enables, 50 disables). The app reported NVIDIA RTX 5080 / DX12.
The retained metadata includes executable/project hashes and the logical viewport
rectangle. This run uses the default native viewport, not a controlled 1024-pixel
frame-rate fixture or the 16 GB / 8 GB reference machine.

| Metric | p50 | p95 | p99 | Maximum |
| --- | ---: | ---: | ---: | ---: |
| Process-local observed prepared readiness | 257 ms | 396 ms | 398 ms | 407 ms |
| External input to observed readiness, including bridge/polling | 444 ms | 583 ms | 604 ms | 604 ms |
| Worker evaluation, including preparation/readback | 93 ms | 257 ms | 261 ms | 263 ms |
| Owner-thread scene replacement | 131 ms | 135 ms | 142 ms | 165 ms |

The performance harness exits **failure**, as required: the 100/200/300 ms
p95/p99/maximum gates are not met. First open was 51.65 seconds, with 50.14 seconds
until evaluator initialization completed; startup also fails. The shader
initialization marker includes scope acquisition and pipeline construction, not
GPU timestamp-query execution time. Warm-open and physical presentation latency
were not separately measured. Stage quantiles must not be added together.

Correctness checks passed: unique current revisions, restored material samples,
rapid-toggle final state, deferred-frame retention, indexed/original replay,
height/normal invalidation and selective GPU-map allocation/rebinding. The main
native painting/save/reopen workflow and native/headless export equality passed.
These checks do not establish every layer's latency, continuous flicker-free
presentation, stroke latency, frame rate, 4K export targets or RAM/VRAM limits.

Release performance acceptance remains **failed/open**. Tasks 3–5 of the resident
material plan are required; the compatible-path optimizations do not close it.

## Resident/cache checkpoint measurement, 2026-11-15

The immutable resident material path and first paint-source tile cache passed
their scoped correctness checks. The optimized cache checkpoint then ran the
same 1K carpet and 100 native checkbox edits, with ten warmup toggles, on
RTX 5080/DX12. Raw evidence and source/executable hashes are in
[`artist-agent-cache-toggles-20261115-01`](../outputs/artist-agent-cache-toggles-20261115-01/evidence.json)
and its [summary](../outputs/artist-agent-cache-toggles-20261115-01/summary.json).

| Metric | p50 | p95 | p99 | Maximum |
| --- | ---: | ---: | ---: | ---: |
| Process-local observed prepared readiness | 465 ms | 680 ms | 681 ms | 708 ms |
| External input to observed readiness | 687 ms | 868 ms | 889 ms | 937 ms |
| Worker evaluation, including preparation | 453 ms | 667 ms | 673 ms | 695 ms |
| Owner scene replacement | 0.213 ms | 0.329 ms | 0.332 ms | 0.408 ms |

The harness correctly failed the unchanged visibility gates. Restored samples
and rapid-toggle final-state checks passed. First open took 98.09 s. A separate
64-square import probe recorded 98.92 s evaluator initialization and became ready
at 100.28 s; the normal native workflow's 90 s initial wait therefore timed out.
These are unacceptable startup/latency results for this checkpoint. Ordinary
material transfer is resident, while all-channel recomputation and submission
scheduling remain work to optimize.

Task 5 is addressing the measured initialization cost using lazy,
feature-specialized shaders. Release-profile canonical float equivalence and
fresh native/performance runs are required before accepting that change. Its
results are separate from the failing checkpoint above. The named reference
machine, continuous presentation, active strokes, remaining layer types,
two-set 2K, total memory and 4K export gates remain open.

## Feature-specialized pipeline measurement, 2026-11-15

The corrected optimized build passed native authoring/history/save/reopen,
pressure controls and native/headless map equality. Release-profile checks
compared all eight canonical channels exactly across 15 fixtures, followed by an
independent frozen-v1 shader comparison. Clone-bearing programs retain the full
general pipeline after a narrowed clone variant differed by one float ULP.

The native 64-square import's material evaluation took 0.739 s, including 0.659 s
for its first pipeline. These are worker/preparation measurements, not physical
presentation timestamps. The same 1K carpet's first open took 3.67 s. This fixes
the 90 s native workflow timeout; the 2 s warm-open target remains unmet.

The repeated 100-edit run is
[`artist-agent-pipeline-toggles-20261115-01`](../outputs/artist-agent-pipeline-toggles-20261115-01/summary.json).
It retained the same development GPU, project, warmups and thresholds.

| Metric | p50 | p95 | p99 | Maximum |
| --- | ---: | ---: | ---: | ---: |
| Process-local observed prepared readiness | 403 ms | 591 ms | 605 ms | 619 ms |
| External input to observed readiness | 618 ms | 799 ms | 833 ms | 841 ms |
| Worker evaluation, including preparation | 389 ms | 577 ms | 597 ms | 604 ms |
| Owner scene replacement | 0.218 ms | 0.307 ms | 0.349 ms | 0.388 ms |

Visibility still **fails** the 100/200/300 ms gates. Material restoration and
rapid-toggle final-state checks passed. Resident evaluation still recomputed
all channels, reporting zero reused channels and 160/240 submissions per edit.
Immutable channel reuse is the next work package; submission batching remains
separate. Test-process advanced clone and painted-Height compilation remain
slow, and synchronous driver compilation cannot be interrupted. Wider startup,
stroke, memory, export, reference-machine and presentation acceptance is open.

## Immutable resident reuse measurement, 2026-11-15

The reuse-only optimized build passed native authoring/history/save/reopen and
native/headless map equality. The live CLI example also passed contract discovery,
batch preflight/application and 16-bit export. The worker shares seven clean
channels for the carpet visibility change. Per-channel permits and failed-work
cleanup passed focused checks; the original optimized Height-transition Normal
reproducer and a stronger 16-bit fixture pass after full Normal invalidation on
the global requirement change.

The same 100-edit harness correctly failed its remaining visibility thresholds.
First open was 3.55 s. Raw evidence is
[`artist-agent-reuse-toggles-20261115-01`](../outputs/artist-agent-reuse-toggles-20261115-01/summary.json).

| Metric | p50 | p95 | p99 | Maximum |
| --- | ---: | ---: | ---: | ---: |
| Process-local observed prepared readiness | 125 ms | 320 ms | 333 ms | 340 ms |
| External input to observed readiness | 341 ms | 528 ms | 548 ms | 549 ms |
| Worker evaluation, including preparation | 111 ms | 306 ms | 319 ms | 327 ms |
| Owner scene replacement | 0.125 ms | 0.184 ms | 0.213 ms | 0.275 ms |

Restored samples and rapid-toggle state passed. Evaluation submissions fell to
48/128 per edit; their synchronization remains the next bottleneck. Bounded warm
submission batching is a separate change under verification. This measurement
does not close opacity, other layer types, active-stroke, two-set 2K, memory,
physical presentation, advanced shader initialization or reference-machine gates.

## Bounded warm submission measurement, 2026-11-15

The optimized batching build passed exact canonical comparisons, mixed
warm/cold eviction, cancellation and rejection-retirement checks. Native
authoring/history/archive and native/headless map equality passed. The same
carpet's 100 native checkbox edits now pass the scoped visibility gate:

| Metric | p50 | p95 | p99 | Maximum |
| --- | ---: | ---: | ---: | ---: |
| Process-local observed prepared readiness | 63 ms | 99 ms | 104 ms | 125 ms |
| External input to observed readiness | 278 ms | 312 ms | 313 ms | 326 ms |

First open was 3.24 s. Restored material samples and rapid-toggle final state
passed. The measured enables used eight evaluation submissions and seven reused
channels; disables retained a scalar/cold route. Evidence and build hashes:
[`artist-agent-batch-toggles-20261115-01`](../outputs/artist-agent-batch-toggles-20261115-01/summary.json).
Prepared readiness remains a process observation rather than physical display
latency. This one group on the development GPU does not establish opacity,
other layer types, provisional strokes, controlled orbit, two-set 2K, memory,
4K export, advanced/cold startup or the named reference-machine acceptance.
The broader release gates therefore remain open.

## Contact-input and scalar-scope checkpoint, 2026-11-15

The preserved checkpoint12 release includes ordered contact capture and the
reviewed scalar encoding/submission scope correction. With other builds paused,
the same 1K carpet and unchanged 100-toggle thresholds passed again: process-local
prepared readiness p95 **97.48 ms**, p99 **104.06 ms**, maximum **104.17 ms**.
External input-to-readiness p95 was 312.72 ms and maximum 340.89 ms. First open
took 3.40 s. Restored samples and rapid-toggle final state passed; enables used
eight submissions and seven reused channels. Exact evidence and executable hash:
[`artist-agent-input-toggles-20261115-01`](../outputs/artist-agent-input-toggles-20261115-01/summary.json).

This checks the corrected release's scoped visibility gate. It does not establish
physical presentation, broader layer/stroke/memory/startup or reference-machine
acceptance, and it does not cover subsequent brush-preset source changes.

## Image payload reuse in layer visibility, 2026-11-24

The release baseline used the same 1K carpet and 100 native group checkbox
edits on RTX 5080/DX12. A separate 16-edit run split the resident evaluation
into stages. On group enables, material program preparation reached 25.11 ms
p95 and GPU buffer lookup and preparation reached 29.43 ms p95. The worker
was copying decoded texels into the program on each revision and hashing the
assembled buffer even on upload-cache hits. Scene replacement was below
0.2 ms p95 on the 100-edit baseline.

The evaluator now retains decoded texels as immutable payloads and writes
their addresses into compact program descriptors. It fingerprints each decoded
payload once and assembles the GPU buffer only on a cache miss. The existing
GPU buffer binding and storage limits cover both descriptors and texels.
This optimization runs behind the documented layer visibility and Paint controls.

| 100 group edits, checkbox change to prepared frame | p50 | p95 | p99 | Maximum |
| --- | ---: | ---: | ---: | ---: |
| Baseline | 62.84 ms | 98.09 ms | 103.94 ms | 103.99 ms |
| With image payload reuse | 34.65 ms | 48.91 ms | 49.32 ms | 55.06 ms |

On group enables the corresponding program and buffer stages reached 1.58 ms
and 1.32 ms p95. Composition was the largest remaining measured stage at
25.77 ms p95. Both builds restored the material sample and passed rapid-toggle
final-state checks. The baseline and updated builds produced identical viewport
pixels in the initial, disabled and re-enabled screenshots. A separate run
of 50 edits on the carpet's Worn diamonds Paint layer reached 48.89 ms p95
and 55.53 ms maximum.

The harness's external input-to-observation p95 was
293.17 ms before and 312.75 ms after, including its injected-input pacing,
bridge calls and status polling. Physical input-to-display timing, cache-cold
latency and the larger reference profiles still need dedicated measurements.

The native workflow exercised UV and surface painting, undo/redo and archive
reopen. Native and headless exports produced byte-identical PNG maps for that
fixture. [Workflow evidence](../outputs/visibility-root-cause-20261124-09-final-workflow/evidence.json)

The broad optimized Rust run was stopped with several shader tests still
running. Two channel-mixing tests reproduced an FXC internal compiler error
in isolation. It occurs during DX12 pipeline creation, before material buffer
preparation. The earlier and updated executables reproduced the same error on
a headless Fill stack.
[Isolated tests](../outputs/visibility-root-cause-20261124-10-rust/focused-mixing-release.log)
[Executable comparison](../outputs/visibility-root-cause-20261124-12-mixing-baseline/comparison.json)

See the [baseline](../outputs/visibility-root-cause-20261124-02/evidence.json),
[stage trace](../outputs/visibility-root-cause-20261124-03-stages/evidence.json),
[group benchmark](../outputs/visibility-root-cause-20261124-07-final-group/evidence.json),
and [individual Paint layer benchmark](../outputs/visibility-root-cause-20261124-08-final-paint-layer/evidence.json).
