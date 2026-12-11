"""Assemble the offline evidence viewer; all geometry comes from the Rust study."""
from __future__ import annotations

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "outputs/representative-surface-study-final"
study = json.loads((OUT / "study.json").read_text(encoding="utf-8"))
cases = []
for case in study["cases"]:
    name = case["case"]
    states = [s["name"] for s in case["states"]]
    if case["legacyRoofRamp"]:
        states.append("legacyRoofRamp")
    sections = {
        state: json.loads((OUT / name / state / "cross-sections.json").read_text())
        for state in states
    }
    changed = sum(p["maximum_absolute_delta_texels"] > 1e-5 for p in case["propagation"]["per_id"])
    cases.append({
        "name": name, "dimensions": case["dimensions"],
        "layout": case["layout_origin"], "notes": case["notes"],
        "evidence": case["automatic_evidence"], "sections": sections,
        "metrics": {s["name"]: s["metrics"] for s in case["states"]},
        "timing": case["timing_seconds"], "changed": changed,
        "count": len(case["propagation"]["per_id"]),
        "representative": case["representative_id"],
        "unchanged": case["source_and_labels_unchanged"],
    })
payload = json.dumps(cases, separators=(",", ":")).replace("</", "<\\/")
html = r'''<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Seamstress · Representative surfaces</title>
<style>
:root{--paper:#f3f0e8;--ink:#182823;--muted:#5b6961;--line:#cdd3c7;--teal:#117f77;--gold:#ba731d}
*{box-sizing:border-box}body{margin:0;background:var(--paper);color:var(--ink);font:15px/1.55 system-ui,sans-serif}main{max-width:1440px;margin:auto;padding:30px 38px 80px}a{color:var(--teal)}header{border-top:4px solid var(--ink);padding-top:18px;display:flex;justify-content:space-between;gap:24px}.eyebrow{text-transform:uppercase;letter-spacing:.13em;font-size:11px;font-weight:700}h1{font-size:clamp(32px,4.4vw,64px);letter-spacing:-.05em;line-height:1.04;max-width:800px;margin:20px 0}h2{font-size:24px;letter-spacing:-.03em;margin:0 0 15px}h3{font-size:15px;margin:0 0 12px}p{max-width:850px}button,select{font:inherit;color:inherit;border:1px solid var(--line);background:#fffdf7;padding:9px 14px;border-radius:4px}button{cursor:pointer}button[aria-pressed=true]{background:var(--ink);color:#fff;border-color:var(--ink)}button:focus-visible,a:focus-visible,select:focus-visible{outline:3px solid var(--gold);outline-offset:3px}.lead{font-size:18px;max-width:770px;color:var(--muted)}.badge{display:inline-block;border:1px solid var(--line);padding:5px 10px;font-size:12px;border-radius:30px}.status{max-width:290px;font-size:13px;color:var(--muted);padding-top:5px}.notice{border-left:4px solid var(--gold);background:#eae5d7;padding:16px 20px;margin:26px 0}.toolbar{display:flex;flex-wrap:wrap;gap:9px;align-items:center;margin:26px 0 16px}.toolbar label{font-size:13px;margin-left:auto}.tabs{display:flex;gap:6px;flex-wrap:wrap}.case-line{display:flex;justify-content:space-between;gap:20px;margin:16px 0;color:var(--muted);font-size:13px}.viewer{display:grid;grid-template-columns:repeat(3,1fr);gap:14px}.frame{background:#171c1a;border-radius:5px;overflow:hidden;color:#f0f2ed}.frame header{border:0;margin:0;padding:12px 15px;display:block;font-size:13px}.frame img{display:block;width:100%;aspect-ratio:1.48;object-fit:contain;background:#171c1a}.frame small{display:block;padding:8px 15px 13px;color:#b8c2bb}.legend{display:flex;flex-wrap:wrap;gap:18px;font-size:12px;margin-bottom:10px}.key:before{content:'';display:inline-block;width:22px;height:3px;vertical-align:middle;margin-right:7px;background:var(--color)}.section{padding-top:32px;margin-top:30px;border-top:1px solid var(--line)}.grid{display:grid;grid-template-columns:1.2fr 1fr;gap:30px}.chart-wrap{background:#fffdf7;border:1px solid var(--line);padding:16px;border-radius:5px}canvas{width:100%;height:300px;display:block}.small{font-size:13px;color:var(--muted)}table{border-collapse:collapse;width:100%;font-size:13px}td,th{text-align:left;vertical-align:top;padding:10px 8px;border-bottom:1px solid var(--line)}th{font-weight:600}code{background:#e5e8df;padding:3px 6px;font-size:12px;overflow-wrap:anywhere}.source{width:160px;max-width:100%;border-radius:4px}.source-row{display:grid;grid-template-columns:160px 1fr;gap:23px;align-items:start}summary{cursor:pointer;font-size:13px;font-weight:600}details li{font-size:13px;color:var(--muted);margin:8px 0}.native{width:100%;border:1px solid var(--line);border-radius:5px;margin-top:15px}.links{display:flex;gap:18px;flex-wrap:wrap;font-size:13px}footer{font-size:12px;color:var(--muted);margin-top:40px}ul{padding-left:20px}li{margin:8px 0}@media(max-width:900px){main{padding:20px}.viewer{grid-template-columns:1fr}.frame img{max-height:420px}.grid{grid-template-columns:1fr}.status{max-width:230px}header{flex-wrap:wrap}.case-line{display:block}.toolbar label{margin-left:0}}
</style>
<main>
<header><div><div class="eyebrow">Seamstress / geometry study 03 / 26 October 2026</div><h1>Surface shape,<br>now editable.</h1><p class="lead">An automatic surface proposal, one representative control patch, and the same edit fitted across repeated pieces.</p><span class="badge">Native Rust · CPU geometry · No AI models</span></div><aside class="status"><b>Experimental prototype</b><p>Geometry inspection before production integration. Roof quality still needs artistic review.</p><a href="../../docs/RepresentativeSurface-acceptance.md">Native lab &amp; verification notes ↗</a></aside></header>
<div class="notice"><b>A different shape model, with visible assumptions.</b> The earlier roof ramp stayed planar inside each tile. This model fits a curved control surface to piece contours. The image still cannot establish absolute depth, convexity, hidden overlap, or front direction; those remain editable priors.</div>
<div class="toolbar"><div class="tabs" id="cases"></div><label>Inspect <select id="channel"><option value="clay">Displaced clay</option><option value="normal">Tangent normals</option><option value="height16">Height16 display</option></select></label><label>Light <select id="light"><option value="0">A · left</option><option value="1">B · front</option><option value="2">C · right</option></select></label></div>
<div class="case-line"><span id="layout"></span><span id="dims"></span></div>
<div class="viewer"><article class="frame"><header>01 / Automatic proposal</header><img id="auto" alt="Automatic proposal"><small>Contour evidence + explicit shape priors</small></article><article class="frame"><header>02 / Representative edit</header><img id="edited" alt="Representative edit"><small>Same shared crown increase across fitted instances</small></article><article class="frame"><header id="third-title"></header><img id="third" alt="Reference surface"><small id="third-caption"></small></article></div>
<p class="small" id="comparison-note"></p>
<section class="section grid"><div><h2>Actual height, through one piece</h2><div class="toolbar"><label style="margin:0">Section <select id="axis"><option value="0">Across image X</option><option value="1">Along image Y</option></select></label><span class="small" id="section-label"></span></div><div class="chart-wrap"><div class="legend"><span class="key" style="--color:#117f77">Automatic</span><span class="key" style="--color:#ba731d">Edited</span><span class="key" style="--color:#6e7080" id="reference-key">Reference</span></div><canvas id="chart" aria-label="Cross-section chart in source texels"></canvas></div><p class="small">Physical float heights share the same vertical scale. The displayed height PNGs normalize independently; their brightness is unsuitable for comparing absolute depth.</p></div><div><h2>What this case establishes</h2><table><tbody id="metrics"></tbody></table><p id="case-note" class="small"></p><details><summary>Measured evidence and modelling assumptions</summary><ul id="evidence"></ul></details></div></section>
<section class="section grid"><div><h2>Source and layout provenance</h2><div class="source-row"><img class="source" id="source" alt="Unchanged input artwork"><div><p id="provenance"></p><p class="small">Source colour does not directly enter the height fit. Labels are preserved during representative edits.</p><div class="links"><a id="layout-link">Integer layout JSON</a><a id="proposal-link">Automatic surface proposal</a><a id="float-link">Canonical float height</a><a id="encoding-link">Height/normal encoding</a></div></div></div></div><div><h2>Remaining quality gaps</h2><ul><li>Roof bodies still show waviness; boundaries remain jagged. The layout proposal contains a seven-pixel border sliver.</li><li>Closed stone and motif layouts are supplied fixtures. Their inflated shape is a low-confidence prior, not recovered image geometry.</li><li>The demonstration crown edit worsens synthetic truth error. Editing works; improved reconstruction is not established by that edit.</li><li>2.5D cannot represent hidden undersides or overhangs. Roof depth and overlap direction have no real ground truth here.</li></ul></div></section>
<section class="section"><h2>Try the native representative editor</h2><p>Choose a piece, drag the gold cross-profile handles or the 4×4 controls, then adjust depth gain, edge width, thickness and front rise. Every fitted instance updates. Move the light and camera to inspect the actual displaced heightfield. Automatic, Edited and Reset remain available.</p><div class="links"><a href="../../target/surface-lab/release/examples/surface_lab.exe">Native lab executable</a><a href="../../docs/RepresentativeSurface-acceptance.md">Run instructions</a><a href="../representative-surface-native-final-2026-10-26/verification.json">Native capture verification</a></div><p class="small">The native capture used several control edits including gain and thickness; its edit differs from the single crown increase in the study above. The native smoke changed all 75 Roof IDs; the study crown edit changed 74/75 because the tiny sliver has no interior-control response.</p><a id="native-link"><img class="native" id="native" alt="Actual native representative surface editor capture"></a></section>
<section class="section grid"><div><h2>Scope of this delivery</h2><p>A separate native geometry lab and reusable surface core. Existing independent Reconstruction stack layers and saved IDs remain intact. This prototype has not replaced the production relief model.</p><p class="small">CPU processing has no Python runtime or model downloads. The local report only assembles exported evidence. Actual 8 GB hardware, 4K working-memory limits and full eleven-material quality remain unverified.</p></div><div><h2>Verification record</h2><p>Optimized lab and study built successfully. Actual native smoke completed with six viewport captures. Review found and corrected a hidden-lower overlap constraint; regression tests cover hidden pieces, chained constraints and unsupported IDs.</p><p class="small" id="test-status">See the acceptance notes for the final test results. A full-suite attempt encountered unrelated settings API changes in this shared checkout.</p><div class="links"><a href="study.json">Study measurements</a><a href="../../docs/RepresentativeSurface-design.md">Design &amp; units</a><a href="../../docs/RepresentativeSurface-progress.md">Implementation ledger</a></div></div></section>
<footer>All clay images are CPU renders of native generated heightfields under neutral illumination. No generated illustration substitutes for the geometry. Source SHA-256 and float encoding metadata are retained in the study. Artistic acceptance remains pending.</footer>
</main>
<script id="data" type="application/json">__DATA__</script>
<script>
'use strict';
const cases=JSON.parse(document.getElementById('data').textContent);let index=0;
const el=id=>document.getElementById(id), names={Roof:'Roof tiles',RoundedStones:'Rounded stones',EmbossedMotif:'Embossed motif'};
for(let i=0;i<cases.length;i++){const b=document.createElement('button');b.textContent=names[cases[i].name];b.onclick=()=>{index=i;update()};el('cases').append(b)}
const nativeNames={Roof:'roof',RoundedStones:'roundedstones',EmbossedMotif:'embossedmotif'};
function update(){const c=cases[index],roof=c.name==='Roof',channel=el('channel').value;
 [...el('cases').children].forEach((b,i)=>b.setAttribute('aria-pressed',i===index));
 const file=channel==='clay'?`clay-light-${el('light').value}.png`:`${channel}.png`;
 el('light').disabled=channel!=='clay';
 el('auto').src=`${c.name}/actualAuto/${file}`;el('edited').src=`${c.name}/representativeEdited/${file}`;
 el('third').src=`${c.name}/${roof?'legacyRoofRamp':'independentAuthoredTruth'}/${file}`;
 el('third-title').textContent=roof?'03 / Legacy roof ramp':'03 / Independently authored truth';
 el('third-caption').textContent=roof?'Previous production shape, converted to source-texel units':'Synthetic target; not available for the real roof';
 el('layout').textContent=roof?'Real texture · existing Roof layout proposal':'Synthetic fixture · supplied structural layout';
 el('dims').textContent=`${c.dimensions.join(' × ')} pixels · ${c.count} IDs · representative #${c.representative}`;
 el('source').src=`${c.name}/source.png`;el('provenance').textContent=c.layout;
 el('comparison-note').textContent=roof?'Roof evidence: 26 compatible unclipped rim contours initialize a crown. Convexity, depth and front direction remain assumptions.':'Bright paint deliberately disagrees with the supplied layout. Geometry is independent of those painted patches.';
 const a=c.metrics.actualAuto,e=c.metrics.representativeEdited;
 const rows=[['Study edit propagation',`${c.changed}/${c.count} IDs changed; IDs preserved`],['Source / layout integrity',c.unchanged?'Unchanged':'See study.json'],['Automatic generation',`${(c.timing.automatic_generation*1000).toFixed(1)} ms`],['Proposal',`${(c.timing.proposal*1000).toFixed(1)} ms`],['Height / normal agreement',`${a.interior_normal_max_component_derivative_error.toExponential(2)} max component error`]];
 if(!roof)rows.push(['Truth RMSE · auto / edit',`${a.synthetic_truth_rmse_texels.toFixed(3)} / ${e.synthetic_truth_rmse_texels.toFixed(3)} texels`]);
 el('metrics').replaceChildren(...rows.map(([k,v])=>{const tr=document.createElement('tr'),th=document.createElement('th'),td=document.createElement('td');th.textContent=k;td.textContent=v;tr.append(th,td);return tr}));
 el('case-note').textContent=roof?'A measured horizontal section bows 4.274 texels above its quarter-endpoint mean; the legacy ramp bows 0. There is no real roof depth ground truth.':'The manual edit is a propagation demonstration. Its larger RMSE means it moves further from the independent target.';
 el('evidence').replaceChildren(...c.evidence.map(t=>{const li=document.createElement('li');li.textContent=t;return li}));
 for(const [id,path] of [['layout-link','layout.json'],['proposal-link','actualAuto/proposal.json'],['float-link','actualAuto/height.f32le'],['encoding-link','actualAuto/encoding.json']])el(id).href=`${c.name}/${path}`;
 el('native').src=`../representative-surface-native-final-2026-10-26/${nativeNames[c.name]}-edited-native.png`;el('native-link').href=el('native').getAttribute('src');
 el('reference-key').textContent=roof?'Legacy ramp':'Authored truth';draw();
}
function draw(){const c=cases[index],axis=+el('axis').value,roof=c.name==='Roof',runs=c.sections.actualAuto.runs,r=runs[axis],key=axis===0?'x':'y';
 el('section-label').textContent=`ID ${c.representative} · ${r.axis} · fixed ${axis===0?'y':'x'}=${r.constant_coordinate}`;
 const series=[{s:r.samples,col:'#117f77',val:'height_texels'},{s:c.sections.representativeEdited.runs[axis].samples,col:'#ba731d',val:'height_texels'},roof?{s:c.sections.legacyRoofRamp.runs[axis].samples,col:'#6e7080',val:'height_texels'}:{s:r.samples,col:'#6e7080',val:'truth_texels'}];
 const canvas=el('chart'),dpr=devicePixelRatio||1,w=canvas.clientWidth,h=300;canvas.width=w*dpr;canvas.height=h*dpr;const ctx=canvas.getContext('2d');ctx.scale(dpr,dpr);
 const l=57,t=25,rgt=w-17,b=258,values=series.flatMap(v=>v.s.map(p=>p[v.val])).filter(v=>v!==null),lo=Math.min(0,...values),hi=Math.max(...values)*1.1||1,x0=r.samples[0][key],x1=r.samples.at(-1)[key];
 ctx.font='11px system-ui';ctx.fillStyle='#5b6961';ctx.fillText('Height · source texels',l,12);
 for(let i=0;i<=4;i++){const y=b-(b-t)*i/4;ctx.strokeStyle='#e3e7df';ctx.beginPath();ctx.moveTo(l,y);ctx.lineTo(rgt,y);ctx.stroke();ctx.textAlign='right';ctx.fillText((lo+(hi-lo)*i/4).toFixed(1),l-8,y+4)}
 const x=v=>l+(v-x0)/(x1-x0||1)*(rgt-l),y=v=>b-(v-lo)/(hi-lo)*(b-t);
 for(const v of series){ctx.strokeStyle=v.col;ctx.lineWidth=2;ctx.beginPath();v.s.forEach((p,i)=>{if(p[v.val]===null)return;(i?ctx.lineTo(x(p[key]),y(p[v.val])):ctx.moveTo(x(p[key]),y(p[v.val])))});ctx.stroke()}
 ctx.fillStyle='#5b6961';ctx.textAlign='center';for(let i=0;i<=4;i++){const v=x0+(x1-x0)*i/4;ctx.fillText(v.toFixed(0),x(v),b+19)}ctx.fillText(`Image ${key.toUpperCase()} · source pixels`,(l+rgt)/2,h-4);
}
for(const id of ['channel','light','axis'])el(id).onchange=update;window.addEventListener('resize',draw);update();
</script></html>'''
(OUT / "index.html").write_text(html.replace("__DATA__", payload), encoding="utf-8")
print(f"Wrote {OUT / 'index.html'} ({len(cases)} cases)")
