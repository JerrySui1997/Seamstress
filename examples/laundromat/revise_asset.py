"""Resolve pixels in an observation, revise their surface, and deliver a 4K asset."""
import argparse
import json
from pathlib import Path
import shutil
import time

from texture_assets import AgentSession


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("project", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--executable", type=Path, default=Path("target/debug/texture-workshop.exe"))
    parser.add_argument("--export-size", type=int, default=4096)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    executable = output / "texture-workshop.exe"
    shutil.copy2(args.executable, executable)
    shutil.copy2(args.project, output / "source.twproj")
    client = AgentSession(executable, output)
    try:
        project = client.call("project.open", edit=True, path="source.twproj")
        client.ready()
        client.job("asset.capture", path="before", size=[1024, 1024])
        observation = json.loads((output / "before/observation.json").read_text(encoding="utf-8"))
        camera = observation["images"][0]["settings"]["camera"]
        points = []
        material = None
        for pixel in ([282, 390], [287, 397], [293, 404]):
            picked = client.call("asset.pick_view", camera=camera, size=[1024, 1024], pixel=pixel)["hit"]
            if picked is None:
                raise RuntimeError("The selected inspection pixels missed the washer surface")
            if material is not None and material != picked["material"]:
                raise RuntimeError("The correction crosses a material assignment")
            material = picked["material"]
            points.append({"triangle": picked["triangle"], "barycentric": picked["barycentric"], "pressure": 0.7})
        texture_set = next(item for item in project["asset"]["texture_sets"] if item["material"] == material)
        before_sample = client.call("asset.sample", texture_set_id=texture_set["id"], uv=picked["uv"])
        values = {"base_color": [0.73, 0.69, 0.56, 1], "roughness": [0.57, 0.57, 0.57, 1]}
        layer = client.call("asset.layer.add", edit=True, texture_set_id=texture_set["id"],
                            name="Localized enamel touch-up", channels=values, operation={"type": "paint"})
        stroke = {
            "evaluator_version": 1, "reference_resolution": texture_set["resolution"], "mode": "paint",
            "brush": {"radius": 12, "hardness": 0.4, "opacity": 0.65, "flow": 0.8, "spacing": 0.25,
                      "angle": 0, "size_jitter": 0.1, "angle_jitter": 0, "seed": 914, "alpha": None, "channels": values},
            "path": {"space": "surface", "mesh_hash": picked["mesh_hash"], "radius_world": 0.009, "points": points}}
        client.call("paint.stroke", edit=True, texture_set_id=texture_set["id"], layer_id=layer["selected_layer"], stroke=stroke)
        client.ready()
        after_sample = client.call("asset.sample", texture_set_id=texture_set["id"], uv=picked["uv"])
        assert before_sample["channels"]["base_color"] != after_sample["channels"]["base_color"]
        client.job("asset.capture", path="after", size=[1024, 1024])
        client.call("project.save", edit=True, path="washer-revised.twproj")
        started = time.monotonic()
        client.job("asset.export", path="washer-export", preset="unity_urp_lit",
                   resolution=[args.export_size, args.export_size])
        evidence = {"source_revision": project["revision"], "revised_revision": client.revision,
                    "selected_texture_set": texture_set["id"], "paint_layer": layer["selected_layer"],
                    "before_sample": before_sample, "after_sample": after_sample,
                    "export_size": args.export_size, "export_seconds": time.monotonic()-started,
                    "surface_pick_source": "before/observation.json"}
        (output / "revision-evidence.json").write_text(json.dumps(evidence, indent=2), encoding="utf-8")
        print(json.dumps({"revision": client.revision, "export_size": args.export_size,
                          "export_seconds": evidence["export_seconds"]}), flush=True)
    finally:
        client.close()


if __name__ == "__main__":
    main()
