# Example-asset quality validation

The October 26, 2026 run is in [the visual comparison report](../outputs/quality-2026-10-26/index.html). Read [the findings](../outputs/quality-2026-10-26/visual-review.md) for the verdict and material-specific candidates. Numerical seam scores are screening measurements, not artistic acceptance.

## Reproduce

Use Rust 1.88 or later, the pinned Cargo.lock dependencies, and a Python interpreter with Pillow. NumPy is also needed by some existing native workspace tests. Set `TEXTURE_WORKSHOP_PYTHON` to that interpreter so the Rust extension integration tests run against the same environment.

```powershell
$env:TEXTURE_WORKSHOP_PYTHON = 'C:/path/to/python.exe'
New-Item -ItemType Directory -Force outputs | Out-Null
cargo test --offline --no-fail-fast *> outputs/tests-final.log
cargo build --release --offline
cargo run --release --offline --example quality_review -- outputs/quality-new
cargo run --release --offline --example prepared_review -- outputs/quality-new
cargo run --release --offline --example prepared_review -- outputs/quality-new --mips-only
cargo run --release --offline --example border_review -- outputs/quality-new
python tools/quality_report.py outputs/quality-new
python tests/live_kit.py target/release/texture-workshop.exe outputs/quality-new
python tests/live_app.py target/release/texture-workshop.exe outputs/live-new
python tests/large_app.py target/release/texture-workshop.exe outputs/large-new
python tools/audit_quality.py outputs/quality-new
cargo fmt --all -- --check
cargo clippy --all-targets --offline -- -D warnings
```

The integrity audit expects a completed review: write `recommendations.json` and `visual-review.md` in the run directory, regenerate the HTML, then run the live kit check and audit. The saved October 26 review provides the format. The audit pins this eleven-asset study's expected case counts and analytical test count; update those expectations deliberately if the test design changes.

Use fresh output directories: the experiment harness and editor preserve existing texture/project exports. The comparison report and metric summaries can be regenerated. `tools/validate.ps1` optionally accepts a portable GNU Rust/LLVM toolchain root and a Python path, without changing global settings. To pass Cargo's literal `--` through PowerShell, call the script with an explicit `-CargoArguments @('command', '--', 'argument')` array. The conventional Cargo commands above do not need the wrapper. Offline operation requires dependencies already cached.

## What the benchmark measures

Each of the eleven untouched assets is tested at its original resolution. There are 94 comparisons per asset: five existing presets, periodic smoothing alone and after the painted preset, and 87 cut configurations. Cuts cover all three emphasis modes with automatic overlap and feather 0/1/3/6; a 5 by 5 matrix of explicit horizontal/vertical overlaps at 8/12/20/30/40 percent with feather 0/2/6 uses a material-appropriate emphasis.

The follow-up tests remove a 2-pixel perimeter with the existing editable Crop operation, compare smoothing before/after cuts, and evaluate available diagnostic perspective/grid proposals on structured assets. A separate border study tests margins 3/4/6/8 on Brass, Iron and Reed. A proposal is explicitly unverified; a guard rejection is recorded, not bypassed.

Measurements use the actual PNG round trip, including quantization and clamping. Reports include:

- Horizontal and vertical boundary RMS, boundary pixel-error p95, and boundary RMS divided by ordinary interior neighbor RMS. A sampled periodic texture does not require equal first/last pixels.
- Strongest internal row/column energy relative to typical neighbor energy. This exposes a line moved inside a tile that a boundary-only test would miss. Natural mortar and grain can also produce strong lines, so inspect the image.
- Luminance contrast, native neighbor gradient energy relative to the source, output area, unclamped float overshoot, and processing time. Gradient/contrast ratios are distribution indicators: cropping different content changes them even without blurring. They are not SSIM, a geometric-distortion measurement, or a precise count of retained detail.
- Overlap-pair mismatch along the selected cut paths. The diagnostic shortlist combines this with boundary ratios, internal-line energy, area loss, and low gradient energy. Its weights are heuristic; the shortlist is not a global optimum and is ranked only among cut candidates.

All presets and the top five measured cut candidates export PNGs, embedded-source editable projects, and resolved recipes. Those outputs are reevaluated for determinism, replayed through the resolved colour recipe for exact float equality, and inspected at mip levels 0 through 3. Synthetic spatially varying normal maps verify companion footprint and unit length; colour-only smoothing recipes must reject normal replay. The selected cut's unblended interior must remain exactly equal to source pixels at the corresponding coordinates. Original source-file bytes must remain unchanged.

`tests/quality_metrics.rs` includes analytical controls for a broken ramp, a legitimately periodic sampled wave, invisible RGB, a constant visible field, and an internal line with matching outer edges.

## Visual and live checks

The HTML repeats actual exported PNGs at native pixel scale. PNG comparison boards use the same texel scale across alternatives and preserve rectangular tile proportions; their lower panels are unfiltered 240-pixel crops around a four-tile wrap intersection. Default, tuned, organic and smooth alternatives remain available. Source preparation and proposed alignment have separate boards. Looking only at the wrap crop cannot establish that an internal cut is good: inspect the repeated field and full PNG too.

`tests/live_kit.py` opens the selected project for every material in a separate real editor instance, exports it, compares PNG bytes against the native benchmark, and captures its own repeated 2D viewport. It terminates its test instance afterward. `tests/live_app.py` additionally exercises a separate CLI process, revision conflicts, companion/gutter export, source/project reload and clean application exit. `tests/large_app.py` measures responsiveness on an upsampled 4K roof fixture; upsampling adds no source detail.

The current run tests the existing production algorithms. Added files are validation infrastructure and evidence. Final visual decisions in the run report are an automated review, with no claim of a human mouse/keyboard acceptance session or designer approval.
