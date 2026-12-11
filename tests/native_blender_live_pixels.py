"""Check Windows live-link shared pixels against native exports of the same revision."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

import numpy as np
from PIL import Image

from native_asset_workflow import Client, REPO, close_window, wait_until

sys.path.insert(0, str(REPO / "integrations/blender/seamstress_live_link"))
from transport import Mapping


def settled(client, document, revision):
    sequence = 0
    qualities = []
    started = time.monotonic()
    while time.monotonic() - started < 180:
        response = client.call("live_link.poll", document=document, after=sequence)
        if response.get("error"):
            raise RuntimeError(response["error"])
        frame = response.get("frame")
        if frame:
            assert response["document"] == document and frame["revision"] == revision
            sequence = response["sequence"]
            qualities.append(frame["quality"])
            if frame["quality"] == "full":
                memory = Mapping(frame["mapping"], frame["byte_length"])
                try:
                    data = bytes(memory.buffer)
                finally:
                    memory.close()
                return frame["maps"], data, qualities
        time.sleep(0.03)
    raise TimeoutError("Native live frame did not reach full detail")


def samples(record, data, png):
    with Image.open(png) as image:
        assert image.size == (record["width"], record["height"])
        if "16le" in record["encoding"]:
            # Pillow exposes unsigned 16-bit scalar PNGs without quantization.
            assert image.mode in ("I;16", "I")
            scalar = np.asarray(image, dtype="<u2")
            expected = np.stack([scalar, scalar, scalar, np.full_like(scalar, 65535)], axis=-1).tobytes()
        else:
            expected = image.convert("RGBA").tobytes()
    got = data[record["offset"]:record["offset"] + record["length"]]
    assert got == expected, f"Channel {record['channel']} differs from exported {png.name}"
    return hashlib.sha256(got).hexdigest()


def check_asset(client, folder, mesh, report):
    # OBJ materials are read from usemtl assignments by the Seamstress importer.
    source = folder / "source.obj"
    shutil.copyfile(mesh, source)
    result = client.import_asset(source, resolution=[96, 64])
    sets = [s["id"] for s in result["asset"]["texture_sets"]]
    assert len(sets) == 2, "Supply a representative OBJ with two material assignments"
    for index, set_id in enumerate(sets):
        values = dict(base_color=[0.8-index*0.4, 0.18, 0.03+index*0.6, 1],
                      roughness=[0.3+index*0.55]*4, metallic=[0.8-index*0.5]*4,
                      opacity=[0.75+index*0.25]*4)
        client.add_material_layer(set_id, "Test finish", {"type": "fill"}, channels=values)
    layer = client.add_material_layer(sets[0], "Witness stroke", {"type":"paint"})["selected_layer"]
    brush = client.brush_tool(sets[0], layer)["settings"]["brush"]
    brush.update(radius=9, hardness=0.7, channels={"base_color":[0.06,0.16,0.99,1],
                                                   "height":[0.003]*4, "roughness":[0.9]*4})
    client.paint_stroke(sets[0], layer, dict(evaluator_version=2, reference_resolution=[96,64],
                        mode="paint", brush=brush, path=dict(space="uv",points=[[.21,.7,1],[.58,.38,.7]])))
    desc = client.call("live_link.describe")
    assert desc["kind"] == "asset"
    doc = desc["document"]
    def check(label):
        revision = client.project()["revision"]
        maps, data, qualities = settled(client, doc, revision)
        path = folder / label
        job = client.export_asset(path, preset="standard", expected_revision=revision)
        client.wait_for_job(job["job_id"], 180)
        manifest = json.loads((path/"texture-workshop.json").read_text(encoding="utf-8"))
        assert manifest["source_revision"] == revision and len(maps) == len(sets)*8
        entries = {m["texture_set_id"]:m for m in manifest["materials"]}
        hashes = {}
        for record in maps:
            entry = entries[record["set_id"]]
            if record["channel"] == "height":
                assert record["height_range_metres"] == [entry["height_min_metres"],entry["height_max_metres"]]
            key = f"{record['set_id']}/{record['channel']}"
            hashes[key] = samples(record, data, path/entry["directory"]/(record["channel"]+".png"))
        report[label] = dict(revision=revision, qualities=qualities, map_hashes=hashes)
        return hashes
    painted = check("painted")
    client.undo()
    undone = check("undone")
    assert undone[f"{sets[0]}/base_color"] != painted[f"{sets[0]}/base_color"]
    assert all(undone[k] == v for k,v in painted.items() if k.startswith(f"{sets[1]}/"))
    client.redo()
    assert check("redone") == painted


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--executable", type=Path, required=True)
    parser.add_argument("--mesh", type=Path, required=True, help="OBJ with exactly two used materials")
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir(parents=True, exist_ok=False)
    session = root/"session.json"
    (root/"profile/temp").mkdir(parents=True)
    env = dict(os.environ, APPDATA=str(root/"profile/roaming"), LOCALAPPDATA=str(root/"profile/local"),
               TEMP=str(root/"profile/temp"), TMP=str(root/"profile/temp"),
               SEAMSTRESS_BLENDER_INVITATION_DIR=str(root/"invites"), WGPU_BACKEND="dx12")
    report = {"state":"running", "blender_viewport_test":False, "mesh":args.mesh.name,
              "executable_sha256":hashlib.sha256(args.executable.read_bytes()).hexdigest()}
    with (root/"editor.log").open("w", encoding="utf-8") as log:
        host = subprocess.Popen([str(args.executable.resolve()),"--workspace",str(root),"--session",str(session)],
                                cwd=root, env=env, stdout=log, stderr=log,
                                creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            client.wait_for_render(120)
            client.add_layer("Crop test", {"type":"crop","rect":[11,13,299,152]})
            revision = client.project()["revision"]
            desc = client.call("live_link.describe")
            assert desc["kind"] == "image"
            maps, data, qualities = settled(client, desc["document"], revision)
            assert len(maps) == 1 and (maps[0]["width"],maps[0]["height"]) == (288,139)
            path = root/"cropped.png"
            client.export(path, 120)
            report["standalone_crop"] = dict(resolution=[288,139], revision=revision, qualities=qualities,
                                             sha256=samples(maps[0],data,path))
            check_asset(client, root, args.mesh, report)
            report["state"] = "passed"
            print("Matched a cropped image and 48 mesh channel maps across paint, undo and redo.")
        finally:
            if host.poll() is None:
                close_window(host)
            if host.poll() is not None and session.is_file():
                # This directory was freshly and exclusively created by this run.
                session.unlink()
            if report["state"] == "running":
                report["state"] = "failed"
            (root/"pixel-checks.json").write_text(json.dumps(report, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
