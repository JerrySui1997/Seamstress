# Automatic surface proposals with representative editing

The [main-app stack integration](SurfaceStack-integration.md) follows this prototype. The design below records the original isolated geometry study.

The user selected “automatic guess plus representative-piece editing.” This authorizes the focused native prototype proposed in `ReconstructionGeometry-investigation.md`: roof, rounded stone and an embossed motif, reviewed through cross-sections, actual neutral-clay relighting and interior normals before a production stack rollout.

The missing capability is editable shape, not another colour partitioner. This prototype preserves the existing application's saved/edited reconstruction layers and public operation schema. Its new surface model is exercised in a separate native lab and repeatable study so geometry can be judged before migration into normal stack authoring.

## Representation and units

Use one shared bicubic 4×4 height control patch for a representative piece. Rows are along the piece axis and columns are across it. Control values are physical height / transverse piece width. Artist changes to the patch propagate through all fitted instances. The patch supports a swept crown, longitudinal slope, concave/convex forms and asymmetric corners; it is not a material-name switch selecting a fixed ramp.

Each instance owns a stable image-space axis and a chart into the patch. Pattern orientation is shared when supported, rather than recalculating axes from each mask's aspect ratio. Piece contours can warp the local chart. A visible edge thickness/taper and consistent front/back direction may initialize a lip, but uncertain depth/overlap assumptions must be named and editable. Explicit graph overlap constraints take precedence if available. Hidden undersides and overhangs remain outside 2.5D.

Canonical height is float height in source-texel units. Derivatives therefore use one texel spacing on both axes; normals can reuse `relief::normals_from_height(height, 1/width, periodic, cancel)`. Display/export normalization has an explicit offset and span and must never alter normals or shape. A depth scale change must affect both height and its derived normal.

## Automatic first guess

Fit representative contour profiles and pool compatible instances. Curvature in a visible rim can constrain a cross-section; colour and brightness do not directly become height. Roof rim arcs should yield an interior crown and physically meaningful normal variation. Absolute height, camera/foreshortening and overlap direction can remain ambiguous, and default values are priors, not recovered facts.

Compact closed contours without decisive 3D evidence may suggest an inflated patch, but the lab must label this a low-confidence shape prior. A stone silhouette or painted emblem alone cannot establish convexity or depth. The artist can flatten, inflate, invert or reshape it. Never report synthetic layout hints as automatic segmentation.

The implementation must describe which evidence was measured, what is assumed, and what the representative controls change. It is a geometry prototype, not proven universal recognition or a novel research result.

## Native lab

Provide `examples/surface_lab.rs`, a native egui application with automatic/edited states, case and representative selection, a draggable cross-section/4×4 patch editor, depth/edge/front controls and reset. Show source, height, normals, accurate displaced neutral clay under movable lighting, and cross-sections through the selected piece. Changes are computed natively on the CPU; bound working display resolution and update on meaningful changes. No AI/runtime downloads, Python processing dependency or web-based reconstruction.

Use actual Roof source/layout proposals as the real-data case. Rounded-stone and non-rectangular embossed cases can use independently authored synthetic layouts/known surfaces, visibly labelled as such. These isolate geometry from segmentation, and must not imply automatic whole-material reconstruction. A representative edit should visibly propagate across the real roof pieces.

Produce a reproducible native study with auto/edited maps, controls/proposal JSON, float-height encoding metadata, cross-sections, multiple clay-light images and measurements. It must include a legacy roof-ramp comparison and source hashes. The original source remains unchanged. A native smoke mode should exercise controls, save screenshots and close only its own process.

## Acceptance and limits

Check curved-body normals away from seams, rim/edge height differences, shared edit propagation, stable object orientation under transposition, albedo-independent proposal geometry, physical height/normal agreement and cancellation. Compare against independently authored truth for synthetic cases; do not claim exact real-roof heights. Actual visual inspection and user review remain essential.

CPU and memory measurements describe only the tested lab inputs/host. Existing 1024 analysis and bounded display rules apply. Actual 8 GB compatibility, new full-resolution 4K memory, broad material coverage and a final production workflow remain unverified by this prototype.
