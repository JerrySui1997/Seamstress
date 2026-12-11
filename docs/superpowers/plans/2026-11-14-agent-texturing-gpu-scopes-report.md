# Shared GPU scope ownership report — 2026-11-14

Implemented in `src/gpu.rs`, `src/asset/evaluator.rs`, `src/asset/render.rs` and `src/app/material_view.rs`. This source copy has no Git metadata. No project, revision, session, export-format or authored-material behavior was changed.

## Ownership and recovery

`GpuContext` now carries a private `Arc<Mutex<()>>` shared by clones. Public `error_scope(label) -> Result<GpuErrorScope, String>` and `error_scope_cancellable(label, cancel)` acquire that owner before pushing OOM and validation scopes. `GpuErrorScope::finish()` drains both scopes and returns a contextual error before releasing ownership. RAII Drop also drains both on early Result returns. Scopes must not nest on the same context. Waiting workers check cancellation every two milliseconds; individual GPU regions remain bounded.

All application-owned push/pop sites now use this helper. Evaluator shader/resource creation and each bounded tile encoding/submission have separate regions. Resource ownership ends before GPU readback waits, CPU row copies, channel buffers and subsequent cancellation checks. Mesh uploads lock only individual map upload/mip submissions and batch allocations, leaving CPU float conversions outside ownership. Mesh viewport allocation, transparency index allocation, private native scene encoding and capture submission also use separate regions; transparency sorting remains outside the guard. Material resource construction, pending-map upload and capture submission use the same context owner.

Rejected material preview resource transactions preserve prior valid views/bind groups and retain pending images for retry, rather than publishing invalid GPU handles. Existing callback-visible diagnostics and recovery remain intact.

This is an application-owned scope protocol, not an alternative GPU engine. Workers must clone the existing context, as the current native initialization does for renderer and session. Independently wrapping the same Device in new contexts does not coordinate ownership. Eframe/egui and other external users of the public device/queue do not participate in this mutex: egui-owned pass completion/submission and public render-pass callback draws remain the external renderer's responsibility. The guard prevents interleaving among the application's scope regions; it does not promise error isolation from arbitrary uncooperative external GPU calls.

## Two-material preview replacement budget correction

The follow-up regression reproduced rejection of a normal edit with two 1024 texture sets. Prior accounting charged each RGBA16F chain as twice its base level, counting 256 MiB per two-set scene and 512 MiB during replacement, against a 320 MiB ceiling.

Accounting now sums exact mip dimensions (including one-pixel axes) at eight bytes/texel. Two square 1024 texture sets with eight channels occupy about 170.67 MiB per scene, 341.33 MiB with current/candidate scenes coexisting. The explicit current-plus-candidate scene ceiling is 448 MiB. Together with the existing 192 MiB bounded viewport/readback reserve, the presentation allocation policy is bounded to 640 MiB. This is an accounting policy, not a measured driver VRAM guarantee. Geometry and current scene remain included; larger workloads still reject before replacement. Invalid replacement preserves the accepted scene.

## Verification actually run

All wrapper commands used:
`./tools/validate.ps1 -ToolchainRoot 'C:/path/to/rust-toolchain' -CargoArguments <arguments below>`.

- `@('check','--offline','--lib')`: pass.
- `@('test','--offline','--lib','gpu::scope_tests','--','--nocapture')`: **2 passed** on hardware DX12. Controlled-overlap threads exercise failing and successful operations sharing one context, correct contextual attribution, subsequent successful work, and validation-scope drainage using an uncaptured safe validation probe. An early Result return also drains scopes. A cancelled waiter returns while another operation still owns its scope. A real multi-tile evaluator run checks at CPU/cancellation checkpoints that ownership is free, preventing whole-evaluation/export serialization. Tests deliberately do not exhaust VRAM.
- RED `@('test','--offline','--lib','two_1024_texture_sets_replace_without_losing_valid_scene','--','--nocapture')`: failed with `Scene replacement exceeds GPU storage budget: 320 MiB including current scene` on the second upload.
- Same budget regression after correction: **passed**. Final `@('test','--offline','--lib','capture_allocation_tests','--','--nocapture')`: **2 passed**, including deterministic capture allocation validation failure, no leaked scopes, subsequent recovery, two-set 1024 replacement and invalid replacement preserving the accepted scene.
- `@('test','--offline','--test','asset_evaluation','--test','asset_render','--test','asset_inspection')`: **12 compositor + 8 renderer + 1 inspection passed**. These include the real native composite callback versus offscreen result and existing transparency/normal/colour/mip/recovery tests.
- `@('test','--offline','--lib','app::material_view::gpu_tests','--','--nocapture')`: **4 passed** (the prior three tests plus a safe rejected GPU upload retaining pending maps and successfully retrying after recovery).
- Portable `rustfmt.exe --edition 2024 --config skip_children=true --check src/gpu.rs src/asset/evaluator.rs src/asset/render.rs src/app/material_view.rs`: pass.
- `@('clippy','--offline','--lib','--','-D','warnings')`: fails on **45 existing unrelated findings**. No findings in the four touched GPU files. The three requested constant-chunk warnings in render.rs were removed using Rust 1.88-compatible `as_chunks`/`as_chunks_mut`. Full diagnostic log preserved.

Fresh evidence logs: `outputs/gpu-scopes-20261114-01/{scopes,covering,material,allocation,clippy}.log`.

No full application or full-repository suite claim is made by this focused task. Native composite hardware tests cover the affected native/capture path; visual artwork quality and artist approval are outside this resource-ownership correction.

## Scoped review correction, round 1 — rejected replacement and native contention

Pre-fix snapshots for this correction are preserved in `outputs/gpu-scopes-review-round1-20261114-01/*.before`. The actual snapshot-based unified diff is `outputs/gpu-scopes-review-round1-20261114-01/round1.patch` (five changed files, 523 lines). This supersedes the prior review package's snapshot limitation for this correction only; it does not reconstruct a baseline for the original scope task.

### Rejected replacement now leaves the accepted scene usable

Reviewer finding reproduced: the test previously resubmitted accepted maps before capturing, masking that `scene_error` blocked all captures/native preparation after a rejected replacement. Revised the test first, removed that resubmission, and observed RED `accepted scene must render immediately after rejected replacement`.

`replacement_error` is now a separate public diagnostic. A rejected replacement retains the accepted scene and existing native image/readiness; it does not become an operational preparation failure. Capture, pick and native preparation use the accepted scene without resubmission. Successful scene changes invalidate native readiness until their scene is actually encoded. Successful rendering does not erase the replacement diagnostic; a successful replacement clears it. The revised regression verifies immediate capture/native preparation/picking and retained diagnostics/readiness after rejection. Existing integration coverage was corrected from expecting capture failure after a rejected replacement to expecting accepted-scene capture success.

### Native UI contention diagnosed and corrected

No nested application scope or mutex inversion was found in source tracing. Native08 reproduced a successful project.get followed by import timeout, then successful view.get/capture, so this was not a permanent deadlock. Eager worker pipeline compilation could win the shared owner after native initialization and block the first native callback longer than the bridge's nine-second queued-request expiry. wgpu27 core pop_error_scope returns a ready future and does not itself wait for GPU completion.

Observed native09 timings confirm the scale: `outputs/asset-native-20261114-09/native.log` line 10 acquired `Material shader`; line 542 finished it after **17489.339 ms**. Between those records, asset.import responded immediately and render.status repeatedly answered with the fix. A later cached pipeline creation took 12.049 ms. Parent ran this main-app harness, and I inspected its trace and evidence.json rather than claiming to have independently rerun it.

- Added `GpuContext::try_error_scope(label) -> Result<Option<GpuErrorScope>, String>`. Native frames defer immediately on None; capture/evaluation retain blocking/cancellable acquisition.
- Material native callbacks retain pending uploads and the accepted image while busy, schedule a repaint, and distinguish contention from preparation failure. A later successful frame uploads pending maps.
- Mesh `prepare_native` now returns `Result<bool,String>`: true means encoded, false means deferred without modifying the accepted native frame, and Err is an actual preparation error. `native_busy` records contention. `native_is_ready()` is exactly `native_ready && !native_busy && last_error.is_none()`.
- Mesh frame preparation owns one bounded guard through viewport resources, geometry transparency ordering/index allocation and private scene encoding, avoiding nested acquisition. CPU image conversion, readback, material evaluation and multi-tile export remain outside that frame guard. Failed GPU resource preparation clears invalid target/order caches for recovery.
- AssetWorker initializes its evaluator lazily on the first real request and checks cancellation before/after initialization. Latest-generation/revision acceptance remains unchanged.
- Optional `TEXTURE_WORKSHOP_GPU_SCOPE_TRACE=1` records scope labels, acquisition wait, hold duration and native deferral, without session tokens or pixel data.

Parent-owned adapter integration was read and checked: `app/asset_view.rs` repaints after a native result other than Ok(true); `app/asset_ui.rs` uses native_is_ready for display readiness. I did not edit those adapter files. Exact source checks passed after the parent's integration.

### Round 1 verification

Using the same portable wrapper/toolchain as above:

- RED/GREEN `@('test','--offline','--lib','two_1024_texture_sets_replace_without_losing_valid_scene','--','--nocapture')`: RED immediate capture failure established; GREEN verified through the allocation group below.
- `@('check','--offline','--lib')`: pass.
- `@('test','--offline','--lib','capture_allocation_tests','--','--nocapture')`: **2 passed**, including immediate accepted-scene rendering after rejection without resubmission and preserving an already prepared native image.
- `@('test','--offline','--test','asset_render','--','--nocapture')`: **9 passed**. New native held-scope test keeps the worker owner locked until native preparation returns, verifies a deferred result with no error, composites the accepted native image and then successfully prepares/captures after release.
- `@('test','--offline','--lib','app::material_view::gpu_tests','--','--nocapture')`: **5 passed**. New actual callback test likewise requires callback completion before scope release, confirms pending maps survive deferral and verifies subsequent visible GPU update. Both held-scope tests use a five-second failure watchdog, not a timer that releases the lock or an elapsed-time threshold to decide success.
- `@('test','--offline','--test','asset_runtime')`: **1 passed**, material_worker_accepts_only_latest_revision.
- Portable rustfmt check on `src/gpu.rs`, `src/asset/render.rs`, `src/app/material_view.rs`, `src/asset/runtime.rs`, `tests/asset_render.rs`: pass.
- Parent native09 main-app harness: **all ten assertions passed** (fill, duplicate, independent opacity, reorder, remove, UV paint, undo/redo, archive roundtrip, surface paint, native/headless export byte equality). Evidence and trace inspected at `outputs/asset-native-20261114-09/`. This run exercises the nonblocking/lazy change; the final rejected-scene refinement is separately covered by the immediate-render regression.

Round 1 command logs: `outputs/gpu-scopes-review-round1-20261114-01/{red,allocation,render,material,runtime}.log`. The original Clippy baseline remains deferred as directed; no unrelated lint edits were made in this correction.
