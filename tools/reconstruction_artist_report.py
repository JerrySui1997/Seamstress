"""Assemble current native evidence; this is not an image-processing engine."""
import argparse
import html
import json
from pathlib import Path


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("evidence", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    output = root / "outputs/reconstruction-artist-2026-10-26"
    evidence = args.evidence.resolve()
    record = json.loads((evidence / "verification.json").read_text(encoding="utf-8"))
    tests = json.loads((output / "rust-tests-final.json").read_text(encoding="utf-8"))
    sdk = json.loads((output / "sdk-tests.json").read_text(encoding="utf-8"))
    assert record["success"] and all(record["checks"].values())
    assert tests["exit_code"] == 0 and tests["failed"] == 0
    relative = evidence.relative_to(output).as_posix()
    figures = []
    for name in record["screenshots"]:
        assert (evidence / name).is_file(), name
        caption = html.escape(name.removesuffix(".png").replace("-", " "))
        figures.append(f'<figure><a href="{relative}/{name}"><img loading="lazy" '
                       f'src="{relative}/{name}" alt="{caption}"></a>'
                       f'<figcaption>{caption}</figcaption></figure>')
    checks = "".join(f"<li>{html.escape(key.replace('_', ' '))}</li>"
                     for key in record["checks"])
    page = f'''<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Seamstress · Artist reconstruction controls</title>
<style>*{{box-sizing:border-box}}body{{margin:0;background:#f1eee6;color:#243a35;font:16px/1.6 system-ui,sans-serif}}main{{max-width:1440px;margin:auto;padding:36px}}header{{border-top:4px solid #397b70;padding-top:20px}}h1{{font-size:clamp(34px,4vw,58px);line-height:1.1;letter-spacing:-.04em}}h2{{font-size:25px}}p{{max-width:900px}}a{{color:#086f65}}nav{{display:flex;gap:22px;flex-wrap:wrap;margin:26px 0}}.status{{padding:16px 20px;background:#dfe8dc;border-left:4px solid #397b70}}section{{border-top:1px solid #bdc9be;margin-top:32px;padding-top:20px}}table{{border-collapse:collapse;width:100%}}td,th{{padding:12px;text-align:left;border-bottom:1px solid #c6cfc3}}.shots{{display:grid;grid-template-columns:1fr 1fr;gap:20px}}figure{{margin:0;background:#1c211e;color:#dce5dc;border-radius:5px;overflow:hidden}}img{{display:block;width:100%}}figcaption{{padding:10px 14px;font-size:13px}}li{{margin:8px 0}}.small,footer{{font-size:13px;color:#526960}}footer{{overflow-wrap:anywhere;margin-top:32px}}@media(max-width:850px){{main{{padding:22px}}.shots{{grid-template-columns:1fr}}}}</style>
<main><header><div class="small">SEAMSTRESS / NATIVE APP / 26 OCTOBER 2026</div>
<h1>Choose a task.<br>See what changes.</h1>
<p>Detailed Reconstruction controls now follow artist tasks inside the selected layer’s properties. The navigator stays visible while you scroll. Names, diagrams and canvas selection replace the initial wall of IDs, control points and coordinates.</p></header>
<nav><a href="../../target/reconstruction-artist/release/texture-workshop.exe">Updated main app</a><a href="../../docs/ReconstructionUX.md">Artist guide</a><a href="{relative}/verification.json">Native evidence</a><a href="rust-tests-final.json">Rust checks</a><a href="review.md">Independent review</a><a href="review-fixes.md">Fix review</a><a href="native-feedback-review.md">Shape feedback review</a></nav>
<div class="status"><b>Current verification:</b> {tests['passed']} offline Rust tests, {sdk['passed']} SDK transport tests and {len(record['checks'])} native acceptance groups passed. Native screenshots below show the tested application.</div>
<section><h2>One task at a time</h2><table><thead><tr><th>Task</th><th>Artist workflow</th></tr></thead><tbody>
<tr><td>Shape a piece</td><td>Choose a named Guide piece, see Back/Front and Across/Along, and drag its cross-section. Open Exact control points when you need numbers.</td></tr>
<tr><td>Fix piece outlines</td><td>Select, paint, cut, protect or group pieces by name. Centre and seam hints guide a new analysis.</td></tr>
<tr><td>Draw lines</td><td>Choose a style, stroke width, opacity and colour. Optional source controls distinguish piece edges, surface turns, ridges, grooves and painted detail.</td></tr>
<tr><td>Repair artwork</td><td>Drag the orange target and click the centre of a blue source patch. Crossings use named front/back pieces and a canvas box.</td></tr>
<tr><td>Export maps</td><td>Export accepted maps with explicit normal orientation and padding; use aligned existing maps when needed.</td></tr>
</tbody></table><p>Everyday Relief amount, Roundness and Edge softness remain available with Advanced closed. Settings use draft preview, Apply and Revert. Piece, group, repair and crossing actions are explicit undoable changes.</p></section>
<section><h2>Actual native captures</h2><p class="small">The small window is 1280 × 768 logical pixels, distinct from the fixture’s source dimensions. Screenshots include DPI scaling. Larger captures inspect the detailed tasks and Roof artwork. These are application captures, not proposed mockups.</p><div class="shots">{''.join(figures)}</div></section>
<section><h2>Verified behavior</h2><ul>{checks}</ul><p class="small">The harness uses native pointer/wheel input for controls and SDK calls for fixture setup, readback and accepted exports. Completing the operating system export folder picker is excluded. Failed pilots remain separate from the final record linked above.</p></section>
<section><h2>Scope</h2><p>Processing remains native Rust on the CPU. This controls update adds no models, CUDA or Python processing runtime. Visual inspection and automated interaction do not establish artist approval, better inferred geometry or hardware capacity. The existing reconstruction algorithms retain their earlier quality limits.</p></section>
<footer>Tested executable SHA-256: {html.escape(record['executable_sha256'])}. Source/build records, review fixes and logs are retained alongside this report.</footer></main></html>'''
    (output / "index.html").write_text(page, encoding="utf-8")
    print(output / "index.html")


if __name__ == "__main__":
    main()
