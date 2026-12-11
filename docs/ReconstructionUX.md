# Reconstruction in Layer properties

Add **Reconstruction** to the stack and select its layer. Its settings, shape tools, piece corrections, lines, repairs and map exports live in **Layer properties**. Each Reconstruction layer is independent. There is one reconstruction workflow; the previous procedural method is not selectable.

[Run the updated main app](../target/reconstruction-artist/release/texture-workshop.exe) from the repository root. [Native screenshots and verification](../outputs/reconstruction-artist-2026-10-26/index.html).

## Start with the shape

Choose the expected **Material** and use **Find pieces** if the initial pattern needs another guess. Use **Relief amount** to raise or flatten pieces, **Roundness** to curve their middles, and **Edge softness** to broaden the rim transition. **Neutral clay** makes the shape easier to inspect; **Material** shows it with the artwork. Returning to the simple controls opens clay relief so shaping has visible feedback.

Changes request a native CPU draft preview, bounded to 1024 pixels on its longest side. **Draft preview / Saved result** compares the same view. **Apply changes** commits settings and generates full-resolution maps. **Revert** restores accepted settings; **Reset shape** returns to the automatic proposal. Unapplied previews never replace saved/exported material data.

## Choose the task you want to do

Open **Advanced** to reveal a task navigator that stays visible while the task's controls scroll. Only the selected task is shown, with shared status and Apply/Revert/Reset controls above it. All tasks still belong to the selected stack layer.

| Task | What to do |
| --- | --- |
| **Shape a piece** | Choose a **Guide piece**, inspect its cross-section and drag the gold handles. Entering this task opens the clay relief view. The orientation diagram relates the edited cross-section to the back and front of the piece. The same shape fits the other pieces. Using a piece picked on the canvas returns to the relief view. Open **Exact control points** for the numeric 4 by 4 grid. |
| **Fix piece outlines** | Select a piece on the canvas or by name. Paint its area, cut a new piece, protect it, assign a named group, or mark it as painted detail. Centre/seam hints guide a subsequent **Find pieces** analysis. |
| **Draw lines** | Choose clean outlines, outlines with detail or a soft sketch. Adjust stroke width, opacity and colour. Optional line-source controls distinguish piece edges, relief and painted detail. Inspect **Colour + ink**. |
| **Repair artwork** | Drag a box over the area to replace, then click the centre of a same-size source patch. Orange marks the target; blue marks the source. Apply the repair as one undoable change. Overlaps use named front/back pieces and a box drawn over their contact area. |
| **Export maps** | Export the accepted material bundle with an explicit OpenGL +Y or DirectX -Y normal convention and optional edge padding. Existing aligned height/normal maps are available under the existing-map disclosure. |

Piece names replace manual numeric-ID entry. Names do not change the stable IDs stored in the project. Grouping does not claim that a painted colour patch is a physical piece. Piece/group line emphasis controls affect ink; they are not a second surface generator.

Choosing another guide piece requires **Apply changes** to fit it before fine editing its automatic shape. **Exact control points**, precise repair placement and inference evidence are optional. Units and neighboring explanations describe what a control changes; exact API values remain available.

## Corrections and recovery

Settings are drafts until **Apply changes**. Piece/group buttons, painting strokes, overlap actions and **Apply repair** are explicit undoable authoring operations. They use accepted full-resolution geometry. Apply or revert an unapplied draft before drawing a repair or changing accepted piece data.

Finding pieces again replaces the proposed layout explicitly; changing shape does not reassign IDs. Undo restores a previous authoring change. Locked pieces are protected from painting and repair. Invalid references, overlap cycles and out-of-bounds nonperiodic donor patches are rejected without changing the document.

Repairs copy colour, piece labels and geometry together from the pre-repair source state. Pixels outside the selected footprint remain exact. The original source stays intact. **Inspect result** exposes source comparison, individual maps and the changed-area mask. Periodic repairs use wrapped source sampling; exact placement remains available when needed.

Switching tasks and selecting boxes do not edit the document. Armed canvas actions are tied to the current layer/revision. Material preview and Image issues retain the selected reconstruction geometry; painting belongs to Layer properties.

## Compatibility and scope

Existing projects, independent layers, stable IDs, repairs and portable outputs remain supported. Current procedural authoring uses representative surfaces. Explicit imported aligned maps supply geometry through the existing input path; choosing them does not expose the superseded procedural method.

Built-in processing and previews run in native Rust on the CPU. No models, CUDA or Python processing runtime were added. Python scripts in tests and tools only drive acceptance or assemble reports. The CLI and Python SDK use the same revision-guarded editor operations.

These changes improve access to the existing tools. They do not establish artist approval, improved automatic roof geometry, all-material accuracy, actual 8 GB hardware compatibility or measured 4K working-memory targets.

## Verification

Final executable: `target/reconstruction-artist/release/texture-workshop.exe`, SHA-256 `e13f309ba561c015dbe945436d8d4a035e72435bb04de8d79e1b07b4436cf53b`. The binary matches the native acceptance record and current production-source build manifest.

- **318 offline Rust tests passed, zero failed**, across 49 reported groups. [Summary](../outputs/reconstruction-artist-2026-10-26/rust-tests-final.json), [log](../outputs/reconstruction-artist-2026-10-26/rust-tests-final.log).
- **Nine SDK transport tests passed**. [Results](../outputs/reconstruction-artist-2026-10-26/sdk-tests.json).
- **Eleven final acceptance checks passed**, including actual native pointer/wheel editing, Undo, group history/API reconciliation, source-preserving repairs, crossing rejection/recovery, independent layers, accepted-only exports and real Roof inspection. The record contains **21 native captures, all opened and visually inspected**. [Final evidence](../outputs/reconstruction-artist-2026-10-26/live-final-4/verification.json), [native report](../outputs/reconstruction-artist-2026-10-26/native-report.md).
- A real 1280 by 768 logical window was tested separately from the 128 by 96 fixture. At this machine's DPI, small captures are 1920 by 1152 pixels. The pinned header is approximately 104 logical pixels high; the full scroller below it is approximately 175 pixels, and task content after the layer-name row is approximately 150 pixels. Detailed controls remain scrollable. The larger inspection window is 1700 by 1200 logical pixels.
- Shape entry, confirming a canvas-picked guide and returning to simple controls restore the clay relief view. A profile draft changes the actual rendered clay pixels (mean RGB code difference approximately 0.634 in the measured material-canvas footprint) as well as generated map data. This proves feedback changes, not that an inferred shape is accurate.
- The repair fixture changed exactly 256 mask pixels. Colour and piece labels outside the target remained exact; source hashes remained unchanged. Unapplied drafts did not change accepted exports or revisions.
- Eleven owned Rust files pass scoped formatting. [Build](../outputs/reconstruction-artist-2026-10-26/build-final.json), [formatting](../outputs/reconstruction-artist-2026-10-26/format-final.log). Existing dependencies and revision-guarded mutations are reused.

[Independent review](../outputs/reconstruction-artist-2026-10-26/review.md) found invalid exact-target arithmetic and stale group drafts after Undo/API changes, plus a percentage-input parser issue. [Fix review](../outputs/reconstruction-artist-2026-10-26/review-fixes.md) confirms all are addressed. [Native feedback review](../outputs/reconstruction-artist-2026-10-26/native-feedback-review.md) confirms the explicit view-restoration correction preserves drafts and authored state.

The export pane was exercised and accepted exports were verified through the SDK; completing the operating system folder picker is not counted. Test configuration/cache directories are isolated under the evidence directory. Failed pilots remain separate from the final record. The [previous UX acceptance](../outputs/reconstruction-ux-2026-10-26/index.html) is historical evidence for the earlier basic/draft workflow; its counts are not current acceptance for these task panes.

Roof still has rough/rippled joints. The new controls expose existing reconstruction behavior; this run does not establish artist approval or improved automatic geometry. The HTML evidence page is checked for assets and links; native appearance is established by the application captures, not a browser-rendered page check.
