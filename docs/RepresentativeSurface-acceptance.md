# Representative surface prototype — review record

Update: the representative model now also has an opt-in [main-app stack integration](SurfaceStack-integration.md). The record below describes the earlier separate prototype.

Status: implemented as a separate native lab; artistic acceptance pending. This is the automatic-guess plus representative-piece editor selected by the user. It does not replace the production Reconstruction stack model or migrate saved IDs.

Open the [offline visual comparison](../outputs/representative-surface-study-final/index.html), or run the [native lab](../target/surface-lab/release/examples/surface_lab.exe) from the repository root:

```powershell
.\target\surface-lab\release\examples\surface_lab.exe
```

The native lab needs no Python runtime, AI model, model download or CUDA. Its fixtures are loaded from this checkout, so keep the working directory at the repository root. The executable is a development artifact, not a packaged release.

## What to try

1. Select Roof, RoundedStones or EmbossedMotif, then select a representative ID.
2. Drag the gold handles in the profile editor, or adjust the 4×4 control values. Rows run along each piece; columns run across it. The shared patch fits all current structural instances.
3. Adjust depth gain, edge width, thickness and Front / +axis rise. The last control is an image-coordinate convention, not an inferred roof overlap direction.
4. Move the light and camera. Compare the automatic and edited displaced neutral-clay views, canonical normals and physical height cross-section.
5. Use Automatic, Edited and Reset to inspect the proposal or restore it. Edits live in this prototype session; the repeatable study exports proposal JSON, maps and metadata. Production project persistence for the new patch is deferred.

## Evidence and interpretation

| Case | Layout evidence | Surface evidence | Study edit |
|---|---|---|---|
| Roof, 619×619 | Existing explicit Roof proposal, 75 IDs; not semantic ground truth | 26 compatible unclipped end contours, pooled median sag/width 0.1845. Convexity, depth and front direction remain priors. | Inner transverse controls +0.08; 74/75 IDs change. Unchanged ID75 is a seven-pixel border sliver with no inner-control response. |
| RoundedStones, 240×192 | Six independently supplied elliptical regions | Low-confidence inflated-patch prior; independent analytic target | 6/6 IDs change; truth RMSE increases from 1.224 to 2.079 source texels. |
| EmbossedMotif, 240×192 | Six independently supplied five-lobe regions | Low-confidence inflated-patch prior; independent analytic target | 6/6 IDs change; truth RMSE increases from 0.918 to 3.271 source texels. |

The Roof horizontal section at y=520, x=120..202 has a 4.274-texel midpoint rise above the quarter-endpoint mean; the corresponding legacy ramp has zero rise. Interior normals now vary across the body, away from seams. This establishes curved geometry, not recovered real depth or accepted tile shape. Remaining waviness and rough boundaries are visible in the images. The closed-contour synthetic cases isolate geometry controls from segmentation and deliberately use unrelated bright paint.

The study edit is a shared crown increase, not an optimization toward truth. Its worsened synthetic error is retained. The native smoke exercises a different multi-control edit, including depth gain, thickness and edge width; it changes 75/75 Roof IDs and 6/6 IDs in each synthetic case. These are separate edit demonstrations, not conflicting counts.

Canonical float heights use source-texel units, including non-square textures. Normals derive at one-texel spacing with +Y convention; PNG display normalization does not affect normals. Height16 PNGs have per-export offset/span in `encoding.json`; `height.f32le` preserves unnormalized float heights. Independent height PNG brightness cannot compare absolute relief between states.

Explicit graph overlap constraints lift upper surfaces in dependency order, including when the lower piece is hidden within the constraint rectangle. This prototype defines clearance as `overlap.height × upper transverse width × depth_gain` source texels. It rejects overlaps involving unmodelled Appearance/Unknown roles. This is an explicit prototype convention, not a migration of production overlap units. It does not reconstruct hidden undersides.

## Verification

- Optimized native lab and study rebuilt after the overlap correction; build exit 0. No new dependencies.
- Implementation checks before concurrent settings edits: 14 surface core tests, 4 renderer tests, 10 independent integration tests, 3 native-lab tests and 1 study encoding test passed. Meaningful observed failures preceded crown, contour classification and hidden-overlap fixes. These scoped results do not establish a clean final full-suite gate.
- Independent review reproduced the hidden-lower defect, then verified its correction with the original native probe: upper height 56.710632 equals lower maximum 8.7106285 plus 48 texels clearance. Hidden-lower, chain-order and unsupported-role tests passed. No remaining important defect was found in that review.
- Final optimized [native smoke verification](../outputs/representative-surface-native-final-2026-10-26/verification.json): process exit 0, six actual 2250×1410 viewport captures, automatic and edited state for every case. Controls use the common edit handler; a separate test drives egui pointer dragging. Captures were visually inspected.
- Owned Rust files pass `rustfmt --edition 2024 --check`; originals and study label hashes remain unchanged.
- The report's JavaScript syntax, all 54 case/channel/light/section selector combinations, referenced images, static links and finite physical chart coordinates were checked in a local JavaScript harness. The browser tool rejected local `file:` URLs under its protocol policy, so the report has not received a browser-rendered visual check. Native captures and exported clay views were inspected directly.

Full offline Rust validation was attempted. Separate settings work changed this shared checkout during verification: initial `settings_*` targets referenced absent APIs, then worker/engine changes interrupted the scoped run, and the final surface-target attempt encountered settings UI visibility/API errors (`invalidate_display`, private reconstruction export fields and workspace methods). These files were not edited to make this prototype's checks pass. Logs: [scoped attempt](../outputs/representative-surface-scoped-tests.log), [final surface-target attempt](../outputs/representative-surface-final-targets.log). A fresh full-suite gate is required once the concurrent settings changes settle. Existing test success is not presented as current whole-workspace success.

## Scope and remaining work

The new generic patch supports convex/concave forms, crowns, slopes and asymmetric control values. Contours place it over existing IDs. This is broader than selecting one fixed Roof ramp, but it is not proven general automatic shape recognition. Confidence values are heuristic evidence scores, not calibrated probabilities.

Existing independent Reconstruction stack nodes and project compatibility are preserved. Integration of this surface editor into those nodes, persistent constraints/controls, wider material evaluation and final quality approval remain future work. Actual 8 GB hardware compatibility, 4K peak working memory and additional GPU allocations have not been established. The renderer bounds the mesh to 384 pixels on its longest side and output to 1024; this is an inspection preview, not a full-detail mesh export.

Design: [RepresentativeSurface-design.md](RepresentativeSurface-design.md). Implementation: [surface.rs](../src/reconstruction/surface.rs), [surface_view.rs](../src/reconstruction/surface_view.rs), [surface_lab.rs](../examples/surface_lab.rs). Rebuild using the existing `tools/validate.ps1` with the configured Rust toolchain, `build --offline --release --example surface_lab --example surface_study --target-dir target/surface-lab`. The technical HTML report can be regenerated with `tools/build_representative_surface_report.py`; that script assembles evidence and performs no reconstruction.
