# Seamstress — native Rust editor

For a Blender image or Image Texture node, see the [Blender Live Link workflow](BlenderLiveLink.md).

Application preferences, cache locations, memory controls and recovery are available from the toolbar gear or **Ctrl+,**. See [Settings](Settings.md) for defaults, storage behavior and recovery details.

Model-free CPU height/normal reconstruction and editable pattern IDs are available in a Reconstruction layer's **Layer properties**. See [the authoring guide](MaterialReconstruction.md) and [current workflow](ReconstructionUX.md).

**Reconstruction** uses automatic surface proposals and representative editing as one independent stack effect. Its **Layer properties** start with relief amount, roundness and edge softness, with bounded draft previews; **Advanced** reveals the detailed controls. The old method is no longer a selectable option. See [the simplified workflow](ReconstructionUX.md) and [CLI and SDK examples](../API.md#representative-surface-effect). Saved projects retain their accepted maps and IDs.

Portable Windows development release (0.2.0). The editor and built-in image operations run in Rust. Python is optional for custom effects; there is no browser frontend or Python image-processing sidecar.

The workspace has an icon toolbar with hover/focus help, a searchable content browser, an exclusive layer column with stable rows and header actions, and a separate contextual inspector. The main canvas switches between material + texture, full 2D, full 3D, and input/result comparison. The browser groups analysis, alignment, seam correction, variation, source images, workflows and trusted extensions. New effects insert above the selected layer with parameters initialized for that stage's actual input. Drag layers to reorder; enable/bypass remains visible.

A live GPU material view supports sphere, plane and cube, orbit/pan/zoom, UV repeat, studio/daylight/raking lights, exposure and unlit inspection. Base colour comes from the final stack. Explicit normal (+Y), roughness, metallic, height and occlusion maps can be embedded in the project and inspected in 2D. Import maps already aligned to the final tile; companion-map replay can produce these from original-size maps. Preview controls never modify exports. Height is a shading bump, not displaced geometry. Camera and lighting controls are session settings.

Processing and presentation run on cancellable background workers. Stale generations cannot become exportable. Normal display is bounded to 2048 pixels per side; 1:1 inspection requests full-resolution display up to the graphics limit, capped at 8192. Authoring coordinates and exports retain native resolution. The 3D material display remains capped at 2048 with gamma-correct colour filtering and linear data maps.


## Run and build

The repository's `cargo-local.ps1` uses the workspace-local toolchain and does not alter global PATH:

```powershell
./cargo-local.ps1 build --release --offline
./target/release/texture-workshop.exe --workspace C:/path/to/your/material-workspace
```

For a conventional Rust installation use `cargo build --release`. This Windows build currently targets GNU and uses LLVM's linker; the workspace script records the tested setup. Cargo.lock pins the tested dependency resolution.

The app starts with an embedded Shikumen roof study. Import PNG, JPEG, WebP or TIFF through the editor, or use `--image <path>`. Source pixels are embedded in saved project JSON, so moving the original image does not break the project. Save As and image exports require a new filename. Save updates the project you opened or saved. Importing a new image replaces the current material after confirmation; the source replacement is one undoable change.

## Workflows and effects

- **Painted surface:** read-only diagnosis followed by source-preserving periodic cuts.
- **Irregular surface:** diagnosis, cuts and seeded stochastic variation.
- **Directional grain:** preserve source orientation while testing periodic boundaries.
- **Structured roof preparation:** diagnosis, a bypassed perspective layer to set up verified correspondences, and structured cuts.
- **Diagnosis only:** inspect the unchanged image.

Available built-in layers: diagnosis, crop, four-corner perspective, guide-grid warp, periodic cuts, periodic-smooth comparison, stochastic variation and independent Reconstruction. See [material reconstruction](MaterialReconstruction.md) for per-layer IDs, relief, repairs and geometry lines. Crop, perspective and grid layers expose draggable image handles as well as numeric positions. Bypassed alignment layers are clearly labelled. A grid that folds or causes excessive local deformation is rejected. Perspective output retains the selected region's proportions.

Colour sampling/blending uses linear sRGB and premultiplied alpha. Packed data and tangent-normal math are distinct in the core library. Grayscale16 PNGs are preserved; high-depth multichannel colour and floating-point source formats are rejected. The image limit is 40 million pixels, with a maximum of 128 effect layers. Long operations cancel between stages; presentation cancels between image rows. Native evaluation is not an interactive-frame-rate guarantee at the maximum limit. Imported colour is expected to be sRGB; arbitrary colour-profile conversion is not implemented.

This remains a texture-authoring tool, not semantic roof recognition. Long dark edges and spacing are evidence candidates. Verify actual joints and transverse course phase. The original roof was visually rejected; no Rust port, seam score or successful export establishes artistic approval. Stochastic blending can double structural features and is intended mainly for irregular materials.

## Agent CLI

Give the agent the executable and session paths. Start the editor in the intended
workspace, then use CLI discovery to locate the native command and its contract.

```powershell
./texture-workshop.exe --workspace C:/material-work --session C:/material-work/session.json
./texture-workshop.exe agent --session C:/material-work/session.json find "analyze reconstruction"
./texture-workshop.exe agent --session C:/material-work/session.json explain reconstruction.analyze
```

Read `project.get` for the current revision and layer IDs. Adapt the request
example to the project and pass it to `agent call` with `--params-file`. Check
`render.status` before exporting and use `agent wait` with the returned job ID.
[CLI examples and the bridge contract](../API.md#cli-discovery-and-execution)

The editor constrains paths to the workspace and preserves existing output files.
Keep the session file private because it contains the local access token. If a
session might still be live, choose a fresh filename for a new editor. When a
client disconnects during a request, read the current revision before retrying.

## Python scripting and custom effects

Add the delivered `python` directory to your script's module search path:

```python
from texture_workshop import Client

editor = Client(r"C:/material-work/session.json")
editor.apply_preset("painted")
editor.add_layer("Inspect an area", {"type": "crop", "rect": [0, 0, 96, 96]})
editor.wait_for_render()
editor.export("result.png")
editor.save_project("editable-project.json")
```

The scripting client uses only Python's standard library. For custom effects, choose a Python executable and plugin directory in **Extensions**, rescan, enable trusted plugins, then add their effect layers. Parameters are editable JSON. `extensions/warm-paint` is a working SDK example; its optional image helpers require Pillow in the selected interpreter.

An effect manifest contains `api_version: 1`, stable `id`, display `name`, a relative `entry` Python file and default `parameters`. The script uses `run_effect(function)` and receives an `EffectContext` with input/output paths and parameters. It must write a PNG output. Scripts run outside the editor process, with a timeout and log-size limit. This is crash isolation, not a security sandbox: enabled extensions are trusted code with the user's filesystem access. Opening a saved project clears enabled extensions for explicit re-trust. Changing interpreter or extension directory clears trust and discovery; enabled effects are bound to the canonical discovered directory. Rescan before enabling them again.

## Verification and remaining work

```powershell
$env:TEXTURE_WORKSHOP_PYTHON = 'C:/path/to/python.exe'
./cargo-local.ps1 test --offline
python tests/live_app.py target/release/texture-workshop.exe C:/new-verification-folder
```

The live test drives the actual desktop app through the Python SDK and a separate CLI process, edits its real stack, checks revision conflicts, exports files and captures the app's own native viewport. It does not substitute for interactive mouse/keyboard review or prove artistic quality.

Earlier release verification covered native startup/capture; Python SDK and separate MCP process editing the same visible stack; revision conflicts; identical-source/project reload; companion normal replay/gutters and colour-only rejection; actual Python SDK sample execution; full regression suite; all eleven kit sources across five workflows; 4K responsiveness. See the supplied verification report for measurements and evidence.

Limitations of the earlier release verification. No human mouse/keyboard acceptance test is claimed. Native-resolution engine evaluation retains exact export decisions; this is not a separate reduced-resolution draft engine. Default display is bounded to 2048; use 1:1 mode for finer inspection within the GPU limit. The original roof's structural correspondence remains unverified and seam quality still requires visual judgment. No AI image-generation dependency or semantic shingle detector is included. There is no installer or auto-updater.

## Masks, companion maps and reusable workflows

A cut layer can embed a black/white protection mask matching that layer's input size. White input pixels in the cut overlap strips cause a clear rejection; a protected interior is retained exactly at this layer. Later layers can still change it. **Export and workflow files** exports the full resolved built-in recipe and replays its crop/warp/cut/stochastic coordinates on an original-size companion map. Choose `Data` for packed channels, `Normal` for RGB tangent normals. Global colour correction and custom Python effects cannot silently process undeclared data/normal semantics.

The same panel saves and loads source-independent workflow JSON. Geometry coordinates remain authored in pixels: verify guides when moving a workflow to another source. Mip and grayscale controls affect display only. Optional wrap gutters pad exports with actual opposite-edge/corner pixels; preview repeats show the tile interior. Save As and exports require a fresh filename; Save updates the active project. Accepted export jobs finish during normal application shutdown.

For agent operation fields and a copyable script, see [API.md](../API.md).

## Workspace controls

- Ctrl+I imports a new image; Ctrl+O opens a project; Ctrl+S saves; Ctrl+Shift+S saves a copy; Ctrl+E opens export. File shortcuts also work while editing a layer name.
- Ctrl+B toggles the browser. Ctrl+D duplicates a layer; Delete removes it; Ctrl+Z / Ctrl+Shift+Z undo/redo layer changes outside text fields.
- 3D: left-drag orbits, right-drag pans, Shift+drag rotates the light, wheel zooms, double-click resets the camera.
- 2D: wheel zooms; middle/right-drag pans. Fit resets navigation; 1:1 uses physical screen pixels. Repeat, border, grayscale and mip controls support seam inspection.
- Select a layer to edit its properties. Material preview and Image issues are separate inspector tabs. Advanced JSON remains available for nested extension parameters; simple values have ordinary controls.

The material renderer uses analytic GPU surfaces and direct GGX lighting with a procedural studio fill. It does not yet load HDR environments, custom meshes or true displacement. The seam algorithms are unchanged by this UI revision. A preview is a way to judge a texture, not proof that structural correspondence or its artistic quality is correct.
