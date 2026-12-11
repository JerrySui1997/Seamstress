"""Continue editing a CLI-authored prop through the main native application."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import traceback

from native_asset_workflow import Client, REPO, close_window, wait_until


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("project", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--executable", type=Path, default=REPO / "target/debug/texture-workshop.exe")
    args = parser.parse_args()
    source = args.project.resolve()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    executable = output / "texture-workshop.exe"
    shutil.copy2(args.executable, executable)
    shutil.copy2(source, output / "agent-project.twproj")
    environment = os.environ.copy()
    environment["APPDATA"] = str(output / "profile/roaming")
    environment["LOCALAPPDATA"] = str(output / "profile/local")
    environment["WGPU_BACKEND"] = "dx12"
    environment["TEXTURE_WORKSHOP_TRACE"] = "1"
    session = output / "session.json"
    log = (output / "native.log").open("w", encoding="utf-8")
    process = subprocess.Popen([str(executable), "--workspace", str(output), "--session", str(session)],
                               env=environment, stdout=log, stderr=log)
    client = None
    try:
        wait_until(session.exists)
        client = Client(session)
        project = client.open_asset_project(output / "agent-project.twproj")
        texture_set = project["asset"]["texture_sets"][0]
        set_id = texture_set["id"]
        original_count = len(texture_set["layers"])

        def ready():
            client.wait_for_render(timeout=300)
            wait_until(lambda: client.view()["asset"]["display_ready"], timeout=300)

        def click_region(name):
            rect = wait_until(lambda: client.view()["regions"].get(name))
            x, y = (rect[0]+rect[2])/2, (rect[1]+rect[3])/2
            for pressed in (True, False):
                client.send_input([{"type":"move","x":x,"y":y},
                                   {"type":"button","button":"primary","x":x,"y":y,"pressed":pressed}])
                time.sleep(0.1)

        def capture(name):
            ready()
            path = output / name
            client.capture(path)
            wait_until(path.exists)

        ready()
        capture("01-agent-project-reopened.png")
        click_region("asset-add-effect")
        click_region("asset-add-paint")
        wait_until(lambda: len(client.material_layers(set_id)["layers"]) == original_count+1)
        layer_id = client.view()["asset"]["selected_layer"]
        ready()
        view = client.view()
        left, top, right, bottom = view["regions"]["asset-mesh-canvas"]
        size = [round(right-left), round(bottom-top)]
        target = None
        for y in (0.34, 0.39, 0.43, 0.57, 0.63):
            for x in (0.39, 0.43, 0.47, 0.53, 0.57):
                hit = client.call("asset.pick_view",camera=view["asset"]["view"]["camera"],
                                  pixel=[size[0]*x,size[1]*y],size=size)["hit"]
                if hit and hit["material"] == texture_set["material"] and project["asset"]["mesh"]["parts"][hit["part"]].startswith("Front_Porcelain"):
                    target = (left+(right-left)*x,top+(bottom-top)*y,hit)
                    break
            if target:
                break
        assert target is not None, "Could not resolve the visible porcelain surface"
        x,y,hit = target
        for pressed in (True, False):
            client.send_input([{"type":"move","x":x,"y":y},
                               {"type":"button","button":"primary","x":x,"y":y,"pressed":pressed}])
            time.sleep(0.15)
        wait_until(lambda: client.paint_strokes(set_id,layer_id)["total"] == 1)
        stroke = client.paint_strokes(set_id,layer_id)["strokes"][0]
        assert stroke["path"]["mesh_hash"] == hit["mesh_hash"]
        capture("02-native-continued-painting.png")
        client.save_asset_project(output / "native-continued.twproj")
        evidence = {"source":str(source),"texture_sets":len(project["asset"]["texture_sets"]),
                    "triangles":project["asset"]["mesh"]["triangles"],"original_layers":original_count,
                    "new_layer":layer_id,"surface_strokes":1,"saved_revision":client.project()["revision"]}
        (output / "evidence.json").write_text(json.dumps(evidence,indent=2),encoding="utf-8")
        print(json.dumps(evidence),flush=True)
    except Exception:
        (output / "failure.txt").write_text(traceback.format_exc(), encoding="utf-8")
        if process.poll() is None and client is not None:
            try:
                state = json.dumps(client.view(), indent=2)
                (output / "failure-state.json").write_text(state, encoding="utf-8")
                client.capture(output / "failure.png")
            except Exception:
                (output / "failure-diagnostics.txt").write_text(traceback.format_exc(), encoding="utf-8")
        raise
    finally:
        close_window(process)
        log.close()


if __name__ == "__main__":
    main()
