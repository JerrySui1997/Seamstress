"""Embed a prepared alpha library using the editor's existing guarded SDK."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import zipfile

REPO = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / "python"))
from texture_workshop import Client


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("pack", type=Path)
    ap.add_argument("output", type=Path)
    ap.add_argument("--resume", action="store_true", help="Revalidate and refresh an existing starter")
    ap.add_argument("--executable", type=Path, default=REPO/"target/release/texture-workshop.exe")
    a = ap.parse_args()
    pack, out = a.pack.resolve(), a.output.resolve()
    out.mkdir(parents=True, exist_ok=False)
    manifest = json.loads((pack/"manifest.json").read_text(encoding="utf8"))
    panel = out / "practice-panel.obj"
    panel.write_text("o PracticePanel\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n"
                     "vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n")
    env = os.environ.copy()
    env["APPDATA"] = str(out/"profile/roaming")
    env["LOCALAPPDATA"] = str(out/"profile/local")
    session = out/"session.json"
    exe = a.executable.resolve()
    log = (out/"host.log").open("w",encoding="utf8")
    process = subprocess.Popen([str(exe),"serve","--headless","--workspace",str(REPO),
        "--session",str(session)],env=env,stdout=log,stderr=log,
        creationflags=subprocess.CREATE_NO_WINDOW)
    client = None
    try:
        deadline=time.monotonic()+90
        while not session.exists():
            if process.poll() is not None or time.monotonic()>deadline:
                raise RuntimeError("Editor startup failed; inspect host.log")
            time.sleep(.1)
        client=Client(session)
        path=pack/"Stylized-Marks-Starter.twproj"
        project=client.open_asset_project(path) if a.resume else client.import_asset(panel,resolution=(1024,1024))
        sid=project["asset"]["texture_sets"][0]["id"]
        resources={}
        existing={r['sha256']:r['name'] for r in project['asset']['resources']}
        for i,b in enumerate(manifest["brushes"]):
            if existing.get(b['alpha_sha256'])==Path(b['alpha']).name:
                r={'resource':b['alpha_sha256']}
            else:
                r=client.import_asset_image(pack/b["alpha"],provenance=json.dumps(dict(
                    pack=manifest["id"],brush=b["id"],original=b["original_name"],source=b["provenance"]["source"])))
            assert r["resource"]==b["alpha_sha256"]
            resources[b["id"]]=r["resource"]
            if (i+1)%25==0: print(f"Embedded {i+1} alphas",flush=True)
        if not a.resume:
            client.add_material_layer(sid,"01 Warm paper ground",{"type":"fill"},
                channels={"base_color":[.19,.22,.24,1],"roughness":[.9,.9,.9,1]})
        samples=[("sm-poster-square-strokes-07","02 Poster Paint — broad pigment",[.23,.68],[.85,.46,.23,1]),
                 ("sm-surface-plaster-stamp-02","03 Painterly Surfaces — plaster",[.5,.68],[.78,.74,.57,1]),
                 ("sm-chunky-big-shape-01","04 Chunky Wear — cut shape",[.77,.68],[.38,.57,.60,1]),
                 ("sm-poster-square-strokes-03","05 Practice — paint here",[.23,.29],[.9,.68,.31,1])]
        for key,name,point,color in samples:
            if a.resume:
                break
            layer=client.add_material_layer(sid,name,{"type":"paint"},
                channels={"base_color":color})["selected_layer"]
            brush=dict(radius=120.,hardness=1.,opacity=1.,flow=1.,spacing=.15,
                angle=0.,size_jitter=0.,angle_jitter=0.,seed=0,
                alpha=resources[key],channels={"base_color":color})
            client.paint_stroke(sid,layer,dict(evaluator_version=1,reference_resolution=[1024,1024],
                mode="paint",brush=brush,path={"space":"uv","points":[[*point,1.]]}))
        client.wait_for_render(timeout=180)
        client.save_asset_project(path,replace=a.resume)
        original=client.material_layers(sid)["layers"]
        client.open_asset_project(path)
        client.wait_for_render(timeout=180)
        assert client.material_layers(sid)["layers"]==original
        diagnostics=client.asset_diagnostics()
        assert diagnostics["diagnostics"]["embedded_resources"]==len(resources)
        with zipfile.ZipFile(path) as archive:
            assert archive.testzip() is None
        job=client.export_asset(out/"starter-export",resolution=(1024,1024),preset="unity_urp_unlit")
        client.wait_for_job(job["job_id"],timeout=180)
        evidence=dict(embedded_resources=len(resources),layers=len(original),
            sample_strokes=4,save_reopen_preserved_layers=True,archive_crc_valid=True,
            project_sha256=hashlib.sha256(path.read_bytes()).hexdigest(),
            executable_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
            authoring_resolution=[1024,1024],diagnostics=diagnostics)
        (out/"evidence.json").write_text(json.dumps(evidence,indent=2),encoding="utf8")
        print(json.dumps(evidence),flush=True)
    finally:
        if process.poll() is None and client is not None:
            try:
                client.call("session.close",expected_revision=client.project()["revision"])
                process.wait(timeout=30)
            except Exception:
                process.terminate();process.wait(timeout=10)
        elif process.poll() is None:
            process.terminate();process.wait(timeout=10)
        log.close()


if __name__=="__main__":
    main()
