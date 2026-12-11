"""Assemble verified native UX evidence; no image processing or reconstruction."""
import argparse
import html
import json
from pathlib import Path

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("evidence")
args = parser.parse_args()
evidence = Path(args.evidence).resolve()
out = root / "outputs/reconstruction-ux-2026-10-26"
record = json.loads((evidence / "verification.json").read_text(encoding="utf-8"))
tests = json.loads((out / "rust-tests-final.json").read_text(encoding="utf-8"))
assert record["success"] and all(record["checks"].values()) and tests["exit_code"] == 0
relative = evidence.relative_to(out).as_posix()
figures = []
for name in record["screenshots"]:
    assert (evidence / name).is_file()
    caption = name.removesuffix(".png").replace("-", " ")
    figures.append(f'<figure><a href="{relative}/{name}"><img loading="lazy" src="{relative}/{name}" '
                   f'alt="{html.escape(caption)}"></a><figcaption>{html.escape(caption)}</figcaption></figure>')
checks = "".join("<li>" + html.escape(k.replace("_", " ")) + "</li>" for k in record["checks"])
page = '''<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Seamstress · Reconstruction UX</title>
<style>*{box-sizing:border-box}body{margin:0;background:#f3f0e8;color:#1c2d27;font:16px/1.6 system-ui,sans-serif}main{max-width:1380px;margin:auto;padding:36px}header{border-top:4px solid;padding-top:20px}h1{font-size:clamp(34px,4vw,60px);line-height:1.1;letter-spacing:-.045em;margin:20px 0}h2{font-size:25px}p{max-width:860px}a{color:#087e73}nav{display:flex;gap:22px;flex-wrap:wrap;margin:26px 0}.status{border-left:4px solid #087e73;padding:16px 20px;background:#e2e7db}.grid{display:grid;grid-template-columns:1fr 1fr;gap:30px}section{border-top:1px solid #c7d0c3;margin-top:36px;padding-top:20px}.shots{display:grid;grid-template-columns:1fr 1fr;gap:20px}figure{margin:0;background:#1c211e;color:#dce5dc;border-radius:5px;overflow:hidden}img{display:block;width:100%}figcaption{padding:10px 14px;font-size:13px}.small{font-size:13px;color:#53695d}li{margin:9px 0}footer{font-size:12px;color:#53695d;overflow-wrap:anywhere;margin:36px 0}@media(max-width:850px){main{padding:22px}.grid,.shots{grid-template-columns:1fr}}</style>
<main><header><div class="small">SEAMSTRESS / NATIVE APP / 26 OCTOBER 2026</div><h1>One reconstruction.<br>Clearer control.</h1><p>Reconstruction now lives in <b>Layer properties</b>. Start with three shape controls, see a real draft preview, and open <b>Advanced</b> when you need the detailed editor. The old method choice and separate Reconstruction tab have been removed.</p></header>
<nav><a href="../../target/reconstruction-ux/release/texture-workshop.exe">Updated main app</a><a href="../../docs/ReconstructionUX.md">Workflow guide</a><a href="__EVIDENCE__/verification.json">Native evidence</a><a href="rust-tests-final.json">Rust test results</a></nav>
<div class="status"><b>Verified in the native desktop app.</b> __COUNT__ offline Rust tests passed. Native checks exercise basic/advanced disclosure, actual changed preview maps, saved comparison, Apply/Revert/Reset, undo, independent layers and portable outputs.</div>
<section class="grid"><div><h2>Everyday shaping</h2><ul><li><b>Relief amount</b> raises or flattens the depth of each piece.</li><li><b>Roundness</b> curves the middle relative to the edges.</li><li><b>Edge softness</b> changes the width of the rim transition.</li><li><b>Neutral clay / Material</b> lets you inspect shape with or without painted colour.</li></ul><p>Use <b>Draft preview / Saved result</b> to compare, <b>Apply changes</b> to commit, or <b>Revert</b> to return to saved settings. <b>Reset shape</b> restores the automatic proposal.</p></div><div><h2>Advanced on demand</h2><p>The closed Advanced section holds representative selection, profile/4×4 controls, thickness, front rise, piece corrections, analysis, ink, repairs and export details. These edit the same surface as the basic controls.</p><p>Draft generation runs on a separate coalescing CPU worker, bounded to 1024 pixels. It never writes accepted project settings, undo history or exported maps. Apply produces the full-resolution result.</p><p class="small">Saved project IDs/maps remain compatible. Current procedural authoring uses the new representative method; imported maps retain their separate compatibility path.</p></div></section>
<section><h2>Actual app captures</h2><p class="small">These show default controls, Advanced, exaggerated draft edits and the saved comparison. The fixture texture dimensions and the logical window size are recorded separately in native evidence. Compact-window checks also record DPI-scaled PNG dimensions.</p><div class="shots">__FIGURES__</div></section>
<section class="grid"><div><h2>Acceptance checks</h2><ul>__CHECKS__</ul></div><div><h2>Quality and hardware limits</h2><p>Reconstruction is native Rust CPU processing with no AI models, CUDA or Python processing runtime. Preview and accepted maps use the existing physical height/normal encoding.</p><p>Roof interpretation and rough joints still need artistic refinement. These UI changes do not prove recovered depth, all-material quality, actual 8 GB compatibility or measured 4K memory budgets.</p><p class="small">Python is used only by the acceptance harness and this evidence-page assembler. Native app captures were visually inspected; no illustrative image substitutes for generated geometry.</p></div></section>
<footer>Executable SHA-256: __HASH__. Detailed test/review records remain beside this report. Earlier preliminary native runs are preserved and are not the final acceptance linked above.</footer></main></html>'''
page = (page.replace("__EVIDENCE__", relative).replace("__COUNT__", str(tests["passed"]))
        .replace("__FIGURES__", "".join(figures)).replace("__CHECKS__", checks)
        .replace("__HASH__", html.escape(record["executable_sha256"])))
(out / "index.html").write_text(page, encoding="utf-8")
print(out / "index.html")
