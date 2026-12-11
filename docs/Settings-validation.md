# Settings validation — 2026-10-26

Implemented the approved seven-section menu and its persistence, cache/memory, recovery, export, extension and diagnostic behavior. No dependencies were added; Cargo.toml and Cargo.lock match the starting snapshot. Existing concurrent reconstruction/surface work was preserved.

## Results

| Check | Result | Evidence |
| --- | --- | --- |
| Full Rust regression suite | 281 passed, zero failed | `outputs/settings-all-tests-final.log` |
| Debug build | Passed | `outputs/settings-build-final.log` |
| Release build | Passed | `outputs/settings-release-final.log` |
| Release executable startup/capture/normal automatic close | Passed; screenshot exists and session metadata removed | `outputs/settings-release-smoke/launch.png` |
| Native settings pointer interaction | All seven sections; Apply/Cancel; light appearance; minimum native window at 200% scale; unchanged document revision and export bytes | `outputs/settings-native-03/verification.json` |
| Existing live Python SDK and separate MCP stdio workflow | Passed; revision conflicts, source/project reload, export, companion replay and capture | `outputs/settings-sdk-mcp-final/verification.json` |
| Existing native GPU workspace workflow | Passed; header actions, layer reorder, camera, maps, crop drag, project roundtrip, sphere orientation and gamma-correct filtering | `outputs/settings-workspace-final/evidence.json` |
| Final integration review | Both important findings addressed; no remaining important finding in scoped re-review | `outputs/settings-final-review.md` |

The native settings test uses a 512-pixel display limit and confirms unchanged 619×619 exports. Native graphics reported NVIDIA GeForce RTX 5080 / OpenGL 3.3.0, with no reported GPU error. Screenshots were inspected, including the minimum window at 200% scaling. These checks exercise real native widgets through the established bridge; they are not a claim of human mouse/keyboard acceptance or artistic approval.

Recovery regressions cover simultaneous instances, queued writes/retirement, failed writes and retries, corrupted newest snapshots with older-valid fallback, trust clearing, metadata-only scans and Windows junction exclusion. Memory regressions include actual nondeterministic Python effects, in-flight selection coalescing, permission cancellation, sparse-stage recomputation, shared allocation release and undo/redo budgets. Settings tests cover invalid/future JSON preservation, failed atomic replacement, resets, theme cancellation and narrow viewport layout. Final extension tests cover configured user defaults with authored paths empty, Reconstruction export/save/reopen, and permission reconciliation after history restoration.

## Additional check

`cargo clippy --offline --all-targets` reaches the application/tests but reports four `approx_constant` errors in the concurrently authored `examples/surface_lab.rs` at its orbit/light sliders (`-3.14..=3.14`). Advisory warnings also exist across the workspace. This example is outside the settings change and was preserved; the all-target lint check is not reported as passing.

## Reproduction

The existing portable toolchain is accessed through `tools/validate.ps1`; validation sets APPDATA and LOCALAPPDATA beneath dedicated `outputs/settings-*` directories for each process. Real user preferences are not overwritten. The release executable is `target/release/texture-workshop.exe`.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -Command "& './tools/validate.ps1' -ToolchainRoot 'C:/path/to/rust-toolchain' -Python './.tools/venv/Scripts/python.exe' -CargoArguments @('test','--offline')"
./.tools/venv/Scripts/python.exe tests/settings_live.py target/debug/texture-workshop.exe outputs/settings-native-new
```

Set isolated APPDATA/LOCALAPPDATA paths before rerunning the Rust command, and choose a fresh native-test output directory.
