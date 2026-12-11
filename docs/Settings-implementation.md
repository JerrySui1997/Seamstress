# Texture Workshop settings implementation

Approved specification: the seven-section Settings Menu plan in this conversation (2026-10-26).

Implement a native egui Settings window (toolbar gear / Ctrl+,), per-user persisted preferences, separate cache/recovery/log locations, bounded intermediate retention and shared undo/redo history budgets, recovery snapshots, export defaults, extension defaults, and diagnostics. Preserve project compatibility, CLI automation and agent workspace permissions.

## Work ledger

| Task | Ownership | State |
| --- | --- | --- |
| Settings persistence, paths, cache leases and logs | infrastructure agent | implemented; focused tests pass |
| Bounded evaluation and history retention | memory agent | implemented; Python concurrency regression passes |
| Recovery storage and asynchronous lifecycle | recovery agent | implemented; initialization retry and older-valid fallback tested |
| Native window, runtime integration, preview limits, startup and close | root | implemented; native pointer and scale checks exercised |
| Regression, live UI and final review | root + reviewer | complete: 281 tests, native menu/workspace, SDK/MCP and release smoke passed |

## Interface and conflict scan

| Producer / consumer | Decision |
| --- | --- |
| Settings / UI | Flat serde-default AppSettings and AppPaths, fields recorded in task brief. Root owns lib.rs exports. |
| Storage / extensions + recovery | DirectoryLease owns an exclusive lock in a unique app-owned directory. Unknown and linked directories are preserved. |
| Memory / app | Add worker policy and per-layer lookup; full engine evaluate stays compatible. Root updates application stage consumers. |
| Recovery / app | Background writes, explicit retire and document switch, ownership protects live instances. Root owns all save/open/close integration. |
| Each task / tests | Use independent module-specific tests. Root runs whole suite and updates integration tests. |

Ruling: this workspace has no Git metadata, so edit in place with a source snapshot in outputs/settings-baseline; no commits or worktree creation are possible.
Ruling: new application defaults affect missing extension paths only; explicit project configuration wins. Effective configuration changes invalidate runtime trust without editing authored preferences.
Ruling: cache budget is a soft limit for evictable intermediates. Source, final, selection and Python boundaries are pinned; active processing and documents are not a process RAM limit.
Ruling: verification uses tools/validate.ps1 with the existing portable toolchain and workspace Python, without changing global PATH or configuration.

## Reviews and verification

- Module review found in-flight selection/Python cancellation, quoted-container redaction, failed recovery initialization retry and recovery scan memory retention issues. Regression tests reproduced each; fixes were independently reviewed.
- Recovery discovery streams metadata and recovers the selected or an older valid revision from the same owned document. Corrupt snapshots remain preserved.
- Final integration review found worker-only extension defaults disagreeing with authored reconstruction hashes and undo/redo restoring invalidated trust. Fixes keep execution overrides separate from authored Documents and reconcile current permission after history restoration.
- Native UI verification uses the existing bridge's pointer events and viewport capture, covers all seven sections, draft cancellation, Apply, light mode and 200% scaling. A narrow logical viewport regression covers reachable Apply/Cancel controls.
- Tests isolate APPDATA/LOCALAPPDATA beneath outputs, preserving the real user's settings. Full logs and native captures are retained under outputs/settings-*.

Concurrent reconstruction/surface edits in this shared workspace were preserved. Temporary missing-module compilation errors from that work were resolved by its author before subsequent validation.

Final evidence is summarized in [Settings validation](Settings-validation.md). The all-target Clippy check reports approximate-PI constants in the concurrently authored `examples/surface_lab.rs`; that example was left untouched by this feature.

