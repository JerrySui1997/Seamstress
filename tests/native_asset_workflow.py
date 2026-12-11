"""Exercise actual native egui controls, then reopen the project unattended."""
import argparse
import ctypes
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import traceback

sys.dont_write_bytecode = True
REPO = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / "python"))
from texture_workshop import Client


def wait_until(predicate, timeout=90):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = predicate()
        if result:
            return result
        time.sleep(0.05)
    raise TimeoutError("Native asset condition did not complete")


def close_window(process):
    user32 = ctypes.windll.user32
    callback_type = ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)

    @callback_type
    def visit(hwnd, _):
        owner = ctypes.c_ulong()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == process.pid:
            user32.PostMessageW(hwnd, 0x0010, 0, 0)
        return True

    user32.EnumWindows(visit, 0)
    try:
        process.wait(timeout=15)
    except subprocess.TimeoutExpired:
        process.terminate()
        process.wait(timeout=10)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    parser.add_argument("--executable", type=Path, default=REPO / "target/debug/texture-workshop.exe")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    exe = output / "texture-workshop.exe"
    shutil.copy2(args.executable, exe)
    environment = os.environ.copy()
    environment["APPDATA"] = str(output / "profile/roaming")
    environment["LOCALAPPDATA"] = str(output / "profile/local")
    environment["WGPU_BACKEND"] = "dx12"
    environment["TEXTURE_WORKSHOP_TRACE"] = "1"
    session = output / "native-session.json"
    mesh = output / "panel.obj"
    mesh.write_text("o Panel\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n")
    evidence = {}
    log = (output / "native.log").open("w", encoding="utf-8")
    process = subprocess.Popen([str(exe), "--workspace", str(output), "--session", str(session)],
                               env=environment, stdout=log, stderr=log)
    client = None
    try:
        wait_until(session.exists)
        client = Client(session)
        client.import_asset(mesh, resolution=(64, 64))
        client.wait_for_render(timeout=90)

        def region(name):
            return wait_until(lambda: client.view()["regions"].get(name))

        def pointer(x, y, pressed):
            client.send_input([{"type": "move", "x": x, "y": y},
                               {"type": "button", "x": x, "y": y, "button": "primary", "pressed": pressed}])
            time.sleep(0.1)

        def click_region(name, fraction=0.5):
            left, top, right, bottom = region(name)
            x, y = left + (right - left) * fraction, (top + bottom) / 2
            pointer(x, y, True)
            pointer(x, y, False)

        def capture(name):
            client.wait_for_render(timeout=90)
            wait_until(lambda: client.view()["asset"]["display_ready"])
            path = output / name
            client.capture(path)
            wait_until(path.exists)

        click_region("asset-view-uv")
        click_region("asset-add-effect")
        click_region("asset-add-fill")
        wait_until(lambda: len(client.material_layers(1)["layers"]) == 1)
        project = client.project()
        first = project["asset"]["texture_sets"][0]["layers"][0]["id"]
        client.update_material_layer(1, first, channels={"base_color": [0.36, 0.09, 0.055, 1], "roughness": [0.7, 0.7, 0.7, 1]})
        capture("01-fill.png")
        click_region("asset-duplicate")
        wait_until(lambda: len(client.material_layers(1)["layers"]) == 2)
        layers = client.material_layers(1)["layers"]
        assert len(layers) == 2 and layers[0]["id"] != layers[1]["id"]
        second = client.view()["asset"]["selected_layer"]
        click_region("asset-layer-opacity", 0.25)
        wait_until(lambda: next(layer for layer in client.material_layers(1)["layers"] if layer["id"] == second)["opacity"] < 1)
        layers = client.material_layers(1)["layers"]
        assert next(layer for layer in layers if layer["id"] == first)["opacity"] == 1
        assert next(layer for layer in layers if layer["id"] == second)["opacity"] < 1
        click_region("asset-move-down")
        wait_until(lambda: client.material_layers(1)["layers"][0]["id"] == second)
        click_region("asset-remove")
        wait_until(lambda: len(client.material_layers(1)["layers"]) == 1)
        click_region("asset-add-effect")
        click_region("asset-add-paint")
        wait_until(lambda: len(client.material_layers(1)["layers"]) == 2)
        paint = client.view()["asset"]["selected_layer"]
        client.wait_for_render(timeout=90)
        left, top, right, bottom = region("asset-uv-canvas")
        points = [(left + (right-left)*t, top + (bottom-top)*0.5) for t in (0.25,0.35,0.45,0.55,0.65,0.75)]
        pointer(*points[0], True)
        for x,y in points[1:]:
            client.send_input([{"type":"move", "x":x,"y":y}])
            time.sleep(0.08)
        pointer(*points[-1], False)
        strokes = client.paint_strokes(1,paint)
        assert strokes["total"] == 1, strokes
        capture("02-native-stroke.png")
        client.undo()
        assert client.paint_strokes(1,paint)["total"] == 0
        client.redo()
        assert client.paint_strokes(1,paint)["total"] == 1
        project_path=output / "painted-panel.twproj"
        client.save_asset_project(project_path)
        client.open_asset_project(project_path)
        assert client.paint_strokes(1,paint)["total"] == 1
        capture("03-reopened.png")
        click_region("asset-view-mesh")
        wait_until(lambda:client.view()["asset"]["display_ready"])
        left,top,right,bottom=region("asset-mesh-canvas")
        points=[(left+(right-left)*t,top+(bottom-top)*0.5) for t in (0.48,0.51,0.54)]
        pointer(*points[0],True)
        for x,y in points[1:]:
            client.send_input([{"type":"move","x":x,"y":y}])
            time.sleep(0.08)
        pointer(*points[-1],False)
        assert client.paint_strokes(1,paint)["total"]==2
        capture("04-surface-stroke.png")
        client.save_asset_project(project_path,replace=True)
        job=client.export_asset(output / "native-export",resolution=(64,64))
        client.wait_for_job(job["job_id"],timeout=120)
        evidence.update(native_fill=True,native_duplicate=True,independent_opacity=True,
                        native_reorder=True,native_remove=True,native_paint=True,
                        stroke_undo_redo=True,archive_roundtrip=True,native_surface_paint=True)
    except Exception:
        (output / "failure.txt").write_text(traceback.format_exc(), encoding="utf-8")
        if process.poll() is None and client is not None:
            try:
                (output / "failure-state.json").write_text(json.dumps(client.view(), indent=2), encoding="utf-8")
                client.capture(output / "failure.png")
            except Exception:
                (output / "failure-diagnostics.txt").write_text(traceback.format_exc(), encoding="utf-8")
        raise
    finally:
        close_window(process)
        log.close()
    session=output / "headless-session.json"
    log=(output / "headless.log").open("w",encoding="utf-8")
    process=subprocess.Popen([str(exe),"serve","--headless","--workspace",str(output),"--session",str(session),"--project",str(output / "painted-panel.twproj")],env=environment,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
    try:
        wait_until(session.exists)
        client=Client(session)
        client.wait_for_render(timeout=90)
        job=client.export_asset(output / "headless-export",resolution=(64,64))
        client.wait_for_job(job["job_id"],timeout=120)
        for path in (output / "native-export/set_1").glob("*.png"):
            assert path.read_bytes()==(output / "headless-export/set_1" / path.name).read_bytes(),path.name
        evidence["native_headless_maps_equal"]=True
        client.call("session.close",expected_revision=client.project()["revision"])
        process.wait(timeout=20)
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=10)
        log.close()
    (output / "evidence.json").write_text(json.dumps(evidence,indent=2),encoding="utf-8")
    print(json.dumps(evidence))


if __name__=="__main__":
    main()
