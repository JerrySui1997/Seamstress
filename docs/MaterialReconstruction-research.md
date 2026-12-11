# Native material reconstruction: method and evidence

The implementation is a CPU authoring system for an editable interpretation of painted material. A colour image does not uniquely determine its geometry. The kit crops have no known height, normal or semantic piece labels, so their region counts and map previews are review evidence, not accuracy scores. No trained model, model download, Python runtime or new dependency is required by the application.

## Research basis and implementation boundary

- [EPFL: SNIC superpixels](https://www.epfl.ch/labs/ivrl/research/snic-superpixels/) describes a non-iterative clustering method with connected superpixels and a smaller memory requirement than its predecessor. It is a useful alternative when predictable compact partitions matter. **SNIC is not implemented here.** A compact superpixel is not automatically a roof tile, brick or plank; a later graph/model interpretation would still be necessary.
- [scikit-image: marker-controlled watershed](https://scikit-image.org/docs/stable/auto_examples/segmentation/plot_marked_watershed.html) demonstrates low-gradient markers separated by higher-gradient barriers. The native implementation follows that general construction with a deterministic priority flood, rather than calling scikit-image. It uses perceptual luminance/chroma differences, edge-preserving filtering and multiple edge scales. Automatic markers also use distance to observed edges when incomplete contours leave one connected low-gradient area. User markers and barrier guides remain explicit authoring controls.
- [Winnemöller, Kyprianidis and Olsen: XDoG](https://www.kyprianidis.com/p/cag2012/) surveys extensions of difference-of-Gaussians for stylized edges and illustration effects. It motivates keeping line appearance independently adjustable. The implemented structural line families combine piece boundaries and geometry cues; they are **not a reproduction of the XDoG paper** and do not inherit its reported results.
- [Wang et al.: depth/normal fusion for grotto line drawings](https://isprs-archives.copernicus.org/articles/XLIX-B4-2026/729/2026/) uses projected depth and normals from an existing mesh, with separate structural and detail optimization. That supports the design choice of combining geometric cues, while its input already contains geometry. It does not establish that this implementation can recover equivalent geometry from one painted colour image.

These are method references and comparisons, not validation of this code or its outputs. The cited pages were checked on 2026-10-26.

## Implemented analysis and authoring

The original colour-watershed results were rejected as physical-piece identification on Wood/Roof. The current [structural correction](StructuralPatternIds-acceptance.md) precedes that fallback with persistent local joint-valley evidence, bounded line voting, contour tracing and independent per-column eaves. Geometric lifting avoids colour-centroid fragmentation. This is a custom evidence-based CPU detector, not an implementation or quality claim inherited from the cited papers. Its verified orientation/curvature limits and unresolved fallback are recorded separately.

Analysis runs at at most 1024 pixels on the longest side. Area averaging retains source coverage, perceptual bilateral filtering preserves stronger transitions, and multiscale edges feed the watershed. A structure tensor estimates orientation. Projection autocorrelation reports spacing only when repeated ridges and a separated correlation peak support it; a single broad edge or its filtering width is insufficient evidence.

When painted contours are weak, an adaptive threshold can expose their support. Strongly separated images retain the requested threshold, to avoid turning weaker paint variation into pieces. Interior distance maxima supply additional markers without imposing a regular grid. Expected course counts affect marker suppression only when measured spacing agrees within 40 percent. Unsupported counts cannot draw a grid into a blank image. Explicit material families are retained; automatic family suggestions remain heuristic. Roof, masonry, weave and wood are not semantically recognized objects.

Labels stay categorical `u32` IDs. The generic fallback compares source colour with nearby region interior representatives at full resolution; the new structural path interpolates traced joint geometry instead. Neither solves a full watershed at 4K. Periodicity wraps filters and records edge adjacency, while opposite edge pieces are never automatically merged merely because their RGB values match. Seeds that share one analysis cell retain their exact source-resolution marker IDs; this can leave a very small marked island and needs review.

The graph supports paint, brush split, merge, region metadata, groups, overlap constraints and removal. Pixel changes protect locked regions and use copy-on-write storage. Metadata changes retain the existing label and confidence planes. Group references, ID allocation and the directed overlap order are validated. Repair-aware brushing first rasterizes the displayed stroke, then maps each covered pixel through ordered repair provenance; mapped islands are never joined by an invented source-space stroke.

The strict action objects accepted by `graph::edit` and `graph::edit_repaired` are:

```json
{"type":"paint","id":7,"points":[[10,20],[15,22]],"radius":3}
{"type":"split","id":7,"points":[[10,20],[15,22]],"radius":3}
{"type":"merge","ids":[7,19],"target":7}
{"type":"region","id":7,"name":"Tile","role":"structural","group":23,"locked":false,"modifier":{"amplitude":0.2}}
{"type":"group","name":"Course","modifier":{"bevel":4}}
{"type":"overlap","upper":7,"lower":19,"rect":[0,0,40,25],"height":0.2}
{"type":"remove_overlap","index":0}
```

Paint targets an existing ID or unknown/background zero. Split creates a fresh child ID inside the named parent and must leave some parent pixels. Merge IDs are unique and include the retained target. Region `name`, `role`, `group`, `locked` and `modifier` are optional; roles are `structural`, `appearance` or `unknown`. Explicit null clears group/modifier. A modifier object replaces that override, filling unspecified modifier fields with defaults. Group's optional `id` updates an existing group; omitting it allocates a new ID. Overlap rectangles use exclusive right/bottom coordinates and a normalized height separation in [0,1]; upper/lower must exist and their global order must remain acyclic. Brush coordinates are finite source/display pixel coordinates, clipped by the image bounds; total raster work is capped at 80 million samples per stroke. Repair-aware operations map this footprint after validating ordered donor rectangles and selection masks. Other actions use ordinary metadata semantics.

The relief implementation fits region-local profiles, bevel/groove distances and a screened multiscale solve in shared height units. Normals derive from that canonical float height with a physical relief scale. Explicit continuous materials use conservative settings in the study; colour islands do not justify separate elevation. Imported maps are separate cues. Shape templates and limited geometric evidence cannot recover unseen backsides, true overhangs, large perspective distortion or arbitrary semantic object geometry.

## Reproducible study

`examples/reconstruction_study.rs` runs each case in a fresh native process. It loads all eleven immutable kit images at their native dimensions, then compares one specified material family with Auto. Explicit mappings are Roof→roof; Brick/Paving/Stone/Trim→masonry; Reed→weave; Wood/Sage→wood; Brass/Iron/Plaster→continuous. Family-appropriate profile settings are recorded in each JSON file. No manual seeds, guides, repairs or post hoc shape edits are used to improve the scores.

The study exports native colour, IDs and binary labels, float-derived height/normal PNGs, lines, ink, repair mask, confidence and feature masks with metadata. A luminance-to-height baseline uses the same normal derivation and physical scale. `tools/reconstruction_report.py` is a verification-only Pillow tool that builds the contact sheets, two-by-two colour/ink tile comparisons, CSV and HTML report. Non-square Reed and Sage dimensions are retained. Source file bytes and decoded float pixel hashes are checked before and after.

The small 512×384 and native 4096×4096 synthetic cases are independently authored at their actual resolution. Their analytic reference consists of smooth rectangular humps and flat mortar, rendered with lighting and unrelated painted variation. Reference height, analytic normals and categorical IDs are exported. They are not an enlarged kit image and do not supply markers to the analyzer. Metrics include raw and globally affine-fitted height RMSE, normal angular error, adjusted Rand index, majority purity and exact-pixel boundary precision/recall/F1. Purity alone rewards oversegmentation, so it must be read with ARI and boundary precision. The fitted height score removes a single global scale/offset; it does not prove correct physical amplitude. Negative or poor fitted scale and baseline wins must remain visible.

The initial study exposed a real failure: Roof, Brick, Reed and Stone collapsed to a single region. The preceding outputs are retained under `outputs/material-reconstruction-2026-10-26-before-marker-fix`. The revised marker study separates observed interiors but still fragments some painted details. The final report must be read as a regression and inspection artifact, not an artist-approved reconstruction.

## Reading runtime and memory measurements

Windows `GetProcessMemoryInfo` records process working set, private bytes, peak working set and peak commit (`PeakPagefileUsage`). Each case has its own process, so the 4K peak does not include previous kit cases. Snapshots cover source loading, analysis, generation, export and completion. Peak commit through generation minus current private bytes after source creation is a **process-delta estimate** of incremental reconstruction memory; it is not an allocator trace or exact ownership accounting. Completion peak additionally includes export, baseline and analytic-reference verification. The bundle's estimated working bytes remain a separate estimate.

The requested/default settings are retained in every case: analysis cap 1024, finest-level solve iterations 24, with the solver's recursive coarse passes. Stage wall times exclude compilation and are separate from export and verification work. Background machine activity can affect time and working set. The isolated CPU measurements can be compared with the 2 GiB incremental target. They do not measure texture uploads, editor preview allocations or GPU memory.

An 8 GB GPU, a six-core CPU/16 GB RAM target machine, native interactive performance during a 4K solve, and artist acceptance remain separate acceptance gates. Passing on the current host or staying below a CPU process-memory target does not certify those hardware or visual requirements. The HTML/CSV and per-case JSON files contain the measured results; the surrounding acceptance report should quote those files rather than treat these method notes as a benchmark result.

## Measured 2026-10-26 snapshot

The final [25-case study](../outputs/material-reconstruction-2026-10-26/index.html) completed with every decoded source hash and every kit file-byte comparison unchanged. Native 4096² analysis took 4.258 s, generation 13.064 s and export 9.908 s; total including baseline/reference verification was 33.827 s. This isolated process peaked at 1,736,187,904 bytes commit (1.617 GiB) and 1,740,193,792 bytes working set (1.621 GiB). Its through-generation commit increase above the loaded source's private bytes was 1,076,789,248 bytes (1.003 GiB). These are CPU results on this host; they are not GPU allocations or a six-core-machine measurement.

The controller verified an AMD Ryzen 9 9950X 16-Core host with 32 logical processors and 66,229,084,160 bytes physical RAM, plus an NVIDIA RTX 5080 reporting 16,303 MiB dedicated memory and driver 617.42. The report's [hardware.json](../outputs/material-reconstruction-2026-10-26/hardware.json) records that supplied host evidence and the untested target. The CPU-only example does not exercise the GPU despite its presence on the host.

The 4K synthetic label ARI was 0.999925 and exact boundary F1 was 0.999032. Raw height RMSE was 0.218842 versus the luminance baseline's 0.138619: **the baseline was better in raw height units**. After fitting one global height scale/offset, RMSE was 0.057010 versus 0.081502. Mean normal error was 6.427° versus 6.055°: **the baseline also had the lower normal error**. The synthetic shape is an independently authored polynomial profile; the generated template is not its exact inverse. High label accuracy therefore does not imply recovered geometric shape or amplitude.

Explicit-family kit outputs had the following ID counts and exported height standard deviations. Their true semantic counts and geometry are unknown.

| Material | IDs | Height standard deviation |
|---|---:|---:|
| Brass | 1 | 0.000000 |
| Brick | 204 | 0.077260 |
| Iron | 1 | 0.000000 |
| Paving | 110 | 0.073355 |
| Plaster | 1 | 0.000000 |
| Reed | 80 | 0.077467 |
| Roof | 177 | 0.054834 |
| Sage | 26 | 0.068897 |
| Stone | 170 | 0.075312 |
| Trim | 108 | 0.073175 |
| Wood | 171 | 0.072896 |

Inspection of the Roof ID and tiled colour/ink boards confirmed that many tile interiors and edges now appear, with extra fragments around painted patches. Auto misclassified some material families or retained a conservative continuous interpretation, and generated many appearance islands in continuous metal/plaster crops. Explicit-family selection and graph correction remain necessary authoring tools. The unchanged source, completed exports and regression checks are verified; the visual results are not artist-approved.
