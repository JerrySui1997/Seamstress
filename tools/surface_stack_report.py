"""Build a local main-app evidence page from the completed native acceptance run."""
import argparse
import html
import json
from pathlib import Path

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("evidence", help="Completed native acceptance directory")
args = parser.parse_args()
evidence = Path(args.evidence).resolve()
out = root / "outputs/surface-stack-2026-10-26"
record = json.loads((evidence / "verification.json").read_text(encoding="utf-8"))
assert record["success"], "Do not publish an unsuccessful run as acceptance"
assert all(record["checks"].values())
relative = evidence.relative_to(out).as_posix()
tests = json.loads((out / "rust-tests-final.json").read_text(encoding="utf-8"))
assert tests["exit_code"] == 0
checks = "".join("<li>" + html.escape(name.replace("_", " ")) + "</li>"
                 for name in record["checks"])
captures = []
for name in sorted(record["screenshots"], key=lambda n: ("roof-native-neutral-clay" not in n, n)):
    assert (evidence / name).is_file()
    label = name.removesuffix(".png").replace("-", " ")
    captures.append(f'<figure><a href="{relative}/{name}"><img loading="lazy" src="{relative}/{name}" '
                    f'alt="{html.escape(label)}"></a><figcaption>{html.escape(label)}</figcaption></figure>')
page = '''<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Seamstress · Surface reconstruction in the stack</title>
<style>*{box-sizing:border-box}body{margin:0;background:#f2f0e8;color:#1c2d26;font:16px/1.6 system-ui,sans-serif}main{max-width:1380px;margin:auto;padding:36px}header{border-top:4px solid #1c2d26;padding-top:22px}small{color:#52695c}h1{font-size:clamp(32px,4vw,58px);line-height:1.1;letter-spacing:-.045em;margin:18px 0}h2{font-size:25px;margin:0 0 12px}p{max-width:900px}a{color:#08766c}nav{display:flex;gap:20px;flex-wrap:wrap;margin:24px 0}.status{border-left:4px solid #08766c;background:#e3e7dd;padding:15px 20px}.grid{display:grid;grid-template-columns:1fr 1fr;gap:32px;margin:35px 0}.shots{display:grid;grid-template-columns:1fr 1fr;gap:20px}figure{margin:0;background:#1b201e;color:#dee7df;border-radius:5px;overflow:hidden}figure:first-child{grid-column:1/-1}img{width:100%;display:block}figcaption{padding:10px 15px;font-size:13px}section{border-top:1px solid #c7d0c3;padding-top:28px;margin-top:35px}li{margin:8px 0}.small{font-size:13px;color:#52695c}code{background:#e1e6da;padding:3px 6px}footer{font-size:12px;color:#52695c;margin-top:40px}@media(max-width:850px){main{padding:22px}.grid,.shots{grid-template-columns:1fr}figure:first-child{grid-column:auto}}</style>
<main><header><small>SEAMSTRESS / MAIN APP / 26 OCTOBER 2026</small><h1>Surface reconstruction<br>belongs in the stack.</h1><p>Automatic surface guesses and representative-piece editing are integrated into independent native Reconstruction effects. Adjust a shared profile, apply it across the identified pieces, then save and export through the material workflow.</p></header>
<nav><a href="../../target/surface-stack/release/texture-workshop.exe">Main app executable</a><a href="../../docs/SurfaceStack-integration.md">Workflow &amp; verification</a><a href="../../API.md#representative-surface-effect">CLI and SDK examples</a><a href="__EVIDENCE__/verification.json">Native verification JSON</a></nav>
<div class="status"><b>Implemented and exercised in the main app.</b> __TESTS__ offline Rust tests passed. The checks below record native input, scripted edits, layer isolation, undo/reset, stale-input handling and portable project reload. Roof shape quality remains subject to artistic review.</div>
<div class="grid"><div><h2>Use the effect</h2><ol><li>Add <b>Surface reconstruction</b> from the effect browser at the intended stack position.</li><li>Choose an analysis family when needed and inspect/correct the piece IDs.</li><li>Choose a representative and edit the gold profile handles, 4×4 patch, gain, edge width, thickness or front rise.</li><li>Use <b>Apply surface / geometry settings</b>, then <b>Inspect clay</b> and move the camera/light.</li><li>Save the project or export the final aligned material bundle. Each layer retains independent IDs and controls.</li></ol></div><div><h2>Validated behavior</h2><ul>__CHECKS__</ul><p class="small">The acceptance process uses fresh config/cache folders scoped to its own process and children. It does not change global app preferences. Python is the test harness; reconstruction runs on the native Rust CPU worker.</p></div></div>
<section><h2>Actual native captures</h2><p class="small">Captured from the main application, not the prototype lab. The final harness checks the selected clay/ID/normal channel before capture. Click an image for its full resolution.</p><div class="shots">__CAPTURES__</div></section>
<section class="grid"><div><h2>Persistence and physical maps</h2><p>Manual patches, IDs, repairs and accepted outputs save with each layer. Automatic summaries retain their measured evidence and explicit assumptions. Height encoding metadata keeps normals, export, project reload and downstream cropping consistent.</p><p>Older projects retain legacy relief unless the surface mode is selected. Unapplied edits remain drafts. CLI and SDK calls use revision guards.</p></div><div><h2>Quality and hardware limits</h2><p>Roof crowns are curved, but waviness and rough rims remain. The automatic model does not establish absolute depth, hidden overlap or semantic piece recognition. This integration does not prove improved artistic quality across all materials.</p><p>Actual 8 GB hardware compatibility and full-resolution 4K memory budgets remain unmeasured. No AI models, CUDA or Python processing runtime were added.</p></div></section>
<footer>Earlier failed/intermediate native runs are preserved separately; this page references the completed final evidence directory only. The technical page assembles exported evidence and performs no texture reconstruction. EXE SHA-256: <code>__HASH__</code>.</footer></main></html>'''
page = (page.replace("__EVIDENCE__", relative).replace("__TESTS__", str(tests["passed"]))
        .replace("__CHECKS__", checks).replace("__CAPTURES__", "".join(captures))
        .replace("__HASH__", html.escape(record["executable_sha256"])))
(out / "index.html").write_text(page, encoding="utf-8")
print(out / "index.html")
