# Geometry reconstruction investigation — 26 October 2026

Status: the user selected automatic guesses plus representative-piece editing. The [native prototype and review record](RepresentativeSurface-acceptance.md) and [visual comparison](../outputs/representative-surface-study-final/index.html) now exercise this direction. Production replacement is not yet validated; the prior ramp-based roof shape remains rejected. Existing native CPU/no-model constraints and independent stack layers still apply.

## Confirmed implementation gap

`src/reconstruction/relief.rs` fits a local frame to each label mask using pixel covariance. The Roof profile at line 518 is a linear ramp, `(v + 1) * 0.5`, multiplied by amplitude and an edge-distance bevel. It does not infer a curved cross-section, rim thickness, front/back identity or overlap ownership. Local axes depend on the mask's shape, rather than a stable object frame. The normal field is correctly derived from that height, but the height model itself is insufficient.

The structural detector improved where some pieces are partitioned. Its IDs and local witness tests do not establish their 3D surfaces. Increasing label accuracy or normal contrast cannot supply missing geometry. The current v2 roof relief is rejected as shape reconstruction, even though its functional tests pass.

## Research checked

- [SIRFS — Barron and Malik](https://arxiv.org/abs/2010.03592): one image admits multiple combinations of shape, paint and illumination. Joint estimation needs assumptions/priors. This is a reason to expose ambiguity, not a ready-made solution for stylized materials.
- [Boundary Cues for 3D Object Shape Recovery — Karsch et al., CVPR 2013](https://www.cv-foundation.org/openaccess/content_cvpr_2013/papers/Karsch_Boundary_Cues_for_2013_CVPR_paper.pdf): distinguishes silhouettes, self-occlusions and folds as constraints on shape. The study uses supplied boundary labels; automatic reliable detection remains a separate problem. These are stronger semantics than an untyped image edge.
- [3-Sweep — Chen et al., SIGGRAPH Asia 2013](https://cg.cs.tsinghua.edu.cn/3sweep/): user strokes define a profile and sweep axis; the system fits geometry to image contours and maintains relations between parts. It suggests a practical route for small artist hints. It does not establish automatic stylized texture reconstruction.
- [MATch — Shi et al., SIGGRAPH Asia 2020](https://match.csail.mit.edu/): fits procedural material graphs through rendering. It includes neural graph selection/initialization and photographic inputs; adapting the principle to compact native CPU surfaces would be new implementation work and unmeasured.
- [Bottom-up Modeling of Repeated Elements via Single Image Analysis-by-Synthesis — Kalleli et al., ECCV 2026](https://vayvi.github.io/repeated-elements/): models repeated instances with a shared image-space prototype and per-instance transforms/appearance. The method uses a backbone and transformer and produces a 2D decomposition. Repetition is useful evidence, but this is not a model-free CPU 3D reconstruction implementation.

These sources inform possible formulations; their results do not validate Seamstress. No claim that the proposed combination is a novel research contribution has been established.

## Candidate approaches

| Candidate | Representation and strength | Main cost/risk |
|---|---|---|
| Automatic constrained surface inference | Estimate heights/normals, paint and nuisance lighting together using typed contours, curvature and overlap constraints. Supports continuous/irregular surfaces as well as repeated pieces. | A single painted image may fit several incompatible geometries. Photometric fit alone can reward flat or incorrect shapes; inference and confidence would require substantial investigation. |
| Editable surfaces with shared shape fitting | Propose a small set of freeform surface candidates; fit each to image evidence and relationships. Repeated pieces share a representative surface with per-instance orientation/deformation. A few profile/curvature/overlap edits propagate across the pattern. | Requires occasional artist guidance; correspondence between instances and ambiguous occlusion order remain research problems. |

Selected direction: investigate the second candidate, retaining an automatic first guess and a constrained freeform fallback for non-repeating surfaces. The user explicitly accepted representative-piece editing. The artist edits missing shape information and propagates it across fitted instances.

## What would change fundamentally

The editable state would contain surfaces, local coordinates and relationships, rather than only masks with generic profiles. Useful shared controls include cross-section curvature, ridge/valley position, longitudinal shape, edge thickness and overlap order. A small spline/control grid could represent these without a trained model. Roof/wood/stone names could initialize candidates while the same surface representation supports other motifs.

Piece placement, contours and surfaces would be fitted together, with IDs recording instance ownership. Repetition would share evidence across painted variants. Original colour would stay intact; paint changes should not become height constraints by default. Image shading would be a weak, explicitly weighted cue because stylized art may not obey a single physical lighting model.

For the shown roof, the candidate must express a convex crown across width, a consistent longitudinal direction, a visible rim/drop and one tile lying above its neighbour. Surface normals must vary over the tile body, not only around its border. A 2.5D visible surface can approximate these; hidden undersides, overhangs and full object geometry remain outside the height-field representation.

Native Rust CPU optimization of a compact surface model is a plausible implementation target, not an established speed/memory result. The existing 1024 analysis, bounded previews, final dimensions, stack jobs, saved IDs and export conventions remain constraints on a future prototype.

## Next evidence gate

Before another full integration, a small prototype should compare a roof tile, a rounded irregular stone and an embossed non-rectangular motif. Review actual geometry in neutral clay under several new light directions, with cross-section plots and interior normal directions. Use independently authored known heights for quantitative tests; repainting, rotation, cropping and instance deformation should not change the intended surface. Measure artist correction effort and CPU/memory separately.

The roof should pass curved-body, rim, overlap and orientation checks before region counts or end-to-end regression counts are cited as progress toward its geometry. A visually plausible source-colour rendering is insufficient because the original colour already contains painted shading.
