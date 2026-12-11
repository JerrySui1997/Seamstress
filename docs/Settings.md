# Seamstress settings

Open **Settings** with the toolbar gear or **Ctrl+,**. Search by a setting's name or subject. **Apply** validates and saves preferences; **Cancel** restores the committed appearance. Section and full resets affect preferences, preserving projects, recent-file history and recovery snapshots.

## Preferences and data locations

Preferences are shared by copies of Seamstress running under the same Windows user.
The existing `TextureWorkshop` folder name preserves access to preferences and recovery data.

- Preferences: `%APPDATA%\TextureWorkshop\settings.json`
- Temporary files: `%LOCALAPPDATA%\TextureWorkshop\cache`
- Recovery: `%LOCALAPPDATA%\TextureWorkshop\recovery`
- Logs: `%LOCALAPPDATA%\TextureWorkshop\logs`

The Storage section shows resolved paths, usage and available disk space. Choose a different temporary-file folder to use another drive. New processing requests capture the applied folder; running work keeps its original location. Changing folders does not migrate or delete old files.

Cleanup targets recognized inactive Seamstress scratch directories. Live jobs, projects, exports, recovery and agent-session files are preserved. Unknown folders, symbolic links and Windows junctions are excluded. Normal Python-effect completion removes its scratch directory; abandoned directories are eligible for cleanup after seven days by default.

Settings use versioned JSON with defaults for missing fields. Invalid or unsupported settings produce a visible warning and are preserved; automatic recent-file/layout updates do not replace the invalid file. Applying valid preferences explicitly replaces it atomically.

## Menu sections

| Section | Controls |
| --- | --- |
| General & Interface | Dark/light/system appearance, system or 75–200% UI scale, remembered layout, layout reset, starter/last-project startup, ten recent projects and clear history. |
| Storage & Cache | Temporary-file folder, usage/free space, open folder, inactive-file cleanup, automatic cleanup age, separate recovery usage and data paths. |
| Performance & Memory | 512/1024/2048-pixel preview limit, 256/512/1024/2048 MiB intermediate budget, releasable-memory cleanup, 25–200 history steps, 128/256/512 MiB reconstruction-history budget. |
| Saving & Recovery | Separate recovery snapshots enabled by default, 1/2/5/10-minute interval, 1–20 retained snapshots and available recovery inspection. Default: two minutes and five snapshots. |
| Export Defaults | Chosen or remembered export folder, 0–64-pixel wrap padding, OpenGL +Y or DirectX −Y reconstruction normals. PNG export remains supported. |
| Extensions | Per-user Python/folder defaults, interpreter test, effective paths and project overrides, rescan and explicit current-document trust. |
| About & Diagnostics | Version, graphics device/status, active export status, paths, copied diagnostics and local logs. |

## Memory and image quality

The intermediate budget is a soft bound for reusable image stages. The source, final result, selected layer's input/output, Python-effect boundaries and necessary active material data remain available. Running operations and authored document data use additional memory. Estimates count shared image allocations once and do not represent total process RAM or measured graphics-driver VRAM.

Evicted builtin stages are recomputed on demand. Selection and retention requests preserve Python outputs; genuine authored edits retain normal effect execution behavior. Full-resolution recipe/export evaluation remains available independently of bounded interactive retention. Undo and redo share the reconstruction-history budget, with their nearest previous state preserved.

Preview limits apply to texture, material and reconstruction channels. They do not reduce authored coordinates, source pixels or export dimensions. The existing 1:1 texture inspection mode retains its graphics limit, capped at 8192 pixels.

## Saving, recovery and trust

Recovery snapshots contain a portable document and its revision. They run in the background only after changes, leave the saved project untouched and keep the unsaved marker. A single writer coordinates snapshot rotation, successful manual saves, explicit discard and document replacement. Rotation follows a successful snapshot commit.

Recovery ownership is separate for every running instance and document. Startup offers **Recover / Discard / Later** for inactive owners. A damaged newest document can fall back to an older valid snapshot from the same document; the recovered revision is reported. Unresolved recovery is excluded from temporary-file cleanup. Closing unsaved work offers **Save / Discard / Cancel**; accepted export jobs finish during normal shutdown.

Explicit project extension paths take priority over user defaults. Applying defaults does not edit project path overrides. Changed effective paths, reopened projects and recovered projects clear execution trust; rescan and explicitly enable trusted code again. Preferences do not grant new agent filesystem access.

`--workspace`, `--session`, explicit image paths and scripting/export arguments keep their existing precedence. Screenshot-and-close automation remains unattended. The CLI and Python SDK can inspect native UI state through the view response.

Local logs rotate through an active file and four backups at five MiB each. Diagnostic text redacts tokens and embedded pixel fields. No updater, network service or telemetry is introduced.
