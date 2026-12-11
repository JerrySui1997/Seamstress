"""Verify injected contact routing in the main editor, not physical tablet delivery.

Usage: python tests/native_asset_pen.py <release-executable> <fresh-output>
The caller must serialize GPU/native acceptance and build the executable first.
"""
import json
import ctypes
from ctypes import wintypes
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import traceback
import zipfile

from native_asset_workflow import Client, wait_until, close_window


def pressures(stroke):
    points = stroke["path"]["points"]
    return [point[2] if isinstance(point, list) else point["pressure"] for point in points]


def expect_pressure(stroke, values):
    actual = pressures(stroke)
    assert len(actual) == len(values), (actual, values)
    assert all(math.isclose(a, b, abs_tol=1e-6) for a, b in zip(actual, values)), (actual, values)


def main():
    executable, output = map(lambda value: Path(value).resolve(), sys.argv[1:3])
    output.mkdir(parents=True, exist_ok=False)
    copied = output / "texture-workshop.exe"
    shutil.copy2(executable, copied)
    environment = dict(os.environ, APPDATA=str(output / "profile/roaming"),
                       LOCALAPPDATA=str(output / "profile/local"), WGPU_BACKEND="dx12")
    session = output / "native-session.json"
    mesh = output / "plane.obj"
    mesh.write_text("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", encoding="ascii")
    result = {"physical_tablet_acceptance": "open", "stationary_stamp_emission": "unchanged"}
    project_path = output / "native-contact.twproj"
    with (output / "native.log").open("w", encoding="utf-8") as log:
        process = subprocess.Popen([str(copied), "--workspace", str(output), "--session", str(session)],
                                   env=environment, stdout=log, stderr=log)
        result["native_pid"] = process.pid
        client = None
        try:
            wait_until(session.exists)
            client = Client(session)
            client.set_view(window_size=[1400, 1000])
            client.import_asset(mesh, resolution=(64, 64))
            client.wait_for_render(timeout=120)

            def region(name):
                return wait_until(lambda: client.view()["regions"].get(name))

            def pointer(x, y, pressed):
                client.send_input([{"type": "move", "x": x, "y": y},
                                   {"type": "button", "button": "primary", "pressed": pressed, "x": x, "y": y}])
                time.sleep(0.12)

            def click(name):
                attempted = []
                for _ in range(10):
                    left, top, right, bottom = region(name)
                    attempted.append([left, top, right, bottom])
                    visible_top = 90 if name.startswith("asset-brush-") else 0
                    visible_bottom = client.view()["settings"]["viewport_size"][1] - 16
                    if visible_top <= top and bottom <= visible_bottom:
                        time.sleep(.15)
                        stable = region(name)
                        if any(abs(a-b) > .5 for a, b in zip((left, top, right, bottom), stable)):
                            continue
                        pointer((left + right) / 2, (top + bottom) / 2, True)
                        pointer((left + right) / 2, (top + bottom) / 2, False)
                        return
                    client.send_input([{"type": "move", "x": (left + right) / 2, "y": 800},
                                       {"type": "scroll", "delta": -400 if bottom > visible_bottom else 400}])
                    time.sleep(0.2)
                raise RuntimeError(f"Control remained outside viewport: {name}, rectangles={attempted}")

            def contact(canvas, phase, x, y, force=None, identity=7):
                left, top, right, bottom = region(canvas)
                return {"type": "contact", "device_id": 1, "id": identity, "phase": phase,
                        "x": left + (right-left) * x, "y": top + (bottom-top) * y, "force": force}

            def strokes():
                return client.paint_strokes(1, paint)["strokes"]

            def wait_count(count):
                return wait_until(lambda: (data if len(data := strokes()) == count else None))

            def ready():
                def input_idle():
                    state = client.view()["asset"]["input"]
                    return (state if not any(state[key] for key in
                            ("events_pending", "active", "pending_gestures", "queued_gestures",
                             "point_count", "pick_running", "retained_pick_bytes")) else None)
                wait_until(input_idle)
                client.wait_for_render(timeout=120)
                wait_until(lambda: client.view()["asset"]["display_ready"])

            def foreground_is_owned():
                api = ctypes.WinDLL("user32", use_last_error=True)
                api.GetForegroundWindow.restype = wintypes.HWND
                api.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
                owner = wintypes.DWORD()
                api.GetWindowThreadProcessId(api.GetForegroundWindow(), ctypes.byref(owner))
                return owner.value == process.pid

            click("asset-view-uv")
            for _ in range(3):
                if client.view()["regions"].get("asset-add-paint"):
                    break
                click("asset-add-effect")
                time.sleep(0.2)
            click("asset-add-paint")
            paint = wait_until(lambda: client.view()["asset"]["selected_layer"])
            assert "asset-brush-follow-direction" not in client.view()["regions"]
            ready()
            assert client.view()["asset"]["input"]["contact_event_version"] == 1
            result["foreground_owned_before_settings"] = foreground_is_owned()

            # Foreground Settings owns pointer/contact input over the UV canvas.
            click("action-settings")
            wait_until(lambda: client.view()["settings"]["open"])
            window = region("settings-window")
            canvas = region("asset-uv-canvas")
            search = region("settings-search")
            x, y = (search[0] + search[2])/2, (search[1] + search[3])/2
            assert canvas[0] < x < canvas[2] and canvas[1] < y < canvas[3], (canvas, search)
            before = client.project()["revision"]
            client.send_input([{"type": "move", "x": x, "y": y},
                               {"type": "button", "button": "primary", "pressed": True, "x": x, "y": y},
                               {"type": "move", "x": x + 4, "y": y},
                               {"type": "button", "button": "primary", "pressed": False, "x": x + 4, "y": y}])
            client.send_input([{"type": "contact", "device_id": 1, "id": 90, "phase": "start", "x": x, "y": y, "force": .2},
                               {"type": "contact", "device_id": 1, "id": 90, "phase": "move", "x": x + 4, "y": y, "force": .8},
                               {"type": "contact", "device_id": 1, "id": 90, "phase": "end", "x": x + 4, "y": y}])
            time.sleep(.25)
            assert strokes() == [] and client.project()["revision"] == before
            (output / "settings-occlusion.json").write_text(json.dumps(
                dict(canvas=canvas, window=window, input_point=[x, y], revision=before), indent=2), encoding="utf-8")
            occlusion_capture = output / "native-settings-occlusion.png"
            client.capture(occlusion_capture)
            wait_until(occlusion_capture.exists)
            click("settings-cancel")
            wait_until(lambda: not client.view()["settings"]["open"])
            wait_until(lambda: not client.view()["regions"].get("settings-window"))
            time.sleep(.25)
            result["foreground_owned_before_pressure"] = foreground_is_owned()
            (output / "before-contact-view.json").write_text(json.dumps(client.view(), indent=2), encoding="utf-8")
            result["settings_excludes_mouse_and_contact_paint"] = True

            # One frame: all pressure samples, second contact ignored, one undo edit.
            before = client.project()["revision"]
            client.send_input([contact("asset-uv-canvas", "start", .2, .4, .2),
                               contact("asset-uv-canvas", "start", .9, .8, .9, identity=8),
                               contact("asset-uv-canvas", "move", .7, .8, 1., identity=8),
                               contact("asset-uv-canvas", "move", .5, .4, .8),
                               contact("asset-uv-canvas", "end", .7, .8, None, identity=8),
                               contact("asset-uv-canvas", "move", .8, .4, .2),
                               contact("asset-uv-canvas", "end", .8, .4)])
            expect_pressure(wait_count(1)[-1], [.2, .8, .2])
            assert client.project()["revision"] == before + 1
            result["foreground_owned_after_pressure"] = foreground_is_owned()
            result["first_pressure_stroke_revision"] = before + 1
            client.undo()
            assert client.paint_strokes(1, paint)["total"] == 0
            client.redo()
            wait_count(1)
            result["uv_ordered_pressure_contact_ownership_history"] = True

            before = client.project()["revision"]
            client.send_input([contact("asset-uv-canvas", "start", .2, .6, .3),
                               contact("asset-uv-canvas", "move", .5, .6, .9),
                               contact("asset-uv-canvas", "cancel", .5, .6)])
            time.sleep(.25)
            assert len(strokes()) == 1 and client.project()["revision"] == before
            result["cancel_is_unapplied"] = True

            client.send_input([contact("asset-uv-canvas", "start", .5, .8, 0),
                               contact("asset-uv-canvas", "move", .5, .8, .7),
                               contact("asset-uv-canvas", "end", .5, .8)])
            expect_pressure(wait_count(2)[-1], [0, .7])
            result["stationary_pressure_samples_retained"] = True

            click("asset-paint-mask")
            client.send_input([contact("asset-uv-canvas", "start", .5, .5, .3),
                               contact("asset-uv-canvas", "end", .5, .5)])
            wait_until(lambda: next(layer for layer in client.material_layers(1)["layers"] if layer["id"] == paint)["mask"]["stroke_count"] == 1)
            click("asset-paint-mask")
            result["native_mask_target"] = True

            click("asset-view-mesh")
            ready()
            # A already active; its end and a complete B arrive in the next frame.
            client.send_input([contact("asset-mesh-canvas", "start", .48, .5, .2, identity=20)])
            time.sleep(.15)
            client.send_input([contact("asset-mesh-canvas", "move", .5, .5, .6, identity=20),
                               contact("asset-mesh-canvas", "end", .5, .5, None, identity=20),
                               contact("asset-mesh-canvas", "start", .52, .5, .4, identity=21),
                               contact("asset-mesh-canvas", "move", .54, .5, .9, identity=21),
                               contact("asset-mesh-canvas", "end", .54, .5, None, identity=21)])
            data = wait_count(4)
            expect_pressure(data[-2], [.2, .6])
            expect_pressure(data[-1], [.4, .9])
            result["surface_sequential_gesture_boundaries"] = True

            # Transparent opacity makes exact picking deferred until first interaction.
            client.add_material_layer(1, "Transparent", {"type": "fill"}, channels={"opacity": [.5, .5, .5, 1]})
            click(f"asset-layer-{paint}")
            ready()
            events = []
            for identity, row, force in [(30, .48, .25), (31, .52, .75)]:
                events += [contact("asset-mesh-canvas", "start", .49, row, force, identity=identity),
                           contact("asset-mesh-canvas", "move", .53, row, force, identity=identity),
                           contact("asset-mesh-canvas", "end", .53, row, None, identity=identity)]
            client.send_input(events)
            data = wait_count(6)
            expect_pressure(data[-2], [.25, .25])
            expect_pressure(data[-1], [.75, .75])
            result["deferred_surface_gesture_boundaries_pressure"] = True

            ready()
            capture = output / "native-contact-properties.png"
            client.capture(capture)
            wait_until(capture.exists)
            client.save_asset_project(project_path)
            with zipfile.ZipFile(project_path) as archive:
                manifest = json.loads(archive.read("manifest.json"))
                stored = next(layer for layer in manifest["document"]["asset"]["texture_sets"][0]["layers"] if layer["id"] == paint)
                expect_pressure(stored["mask"]["strokes"][0], [.3])
            client.open_asset_project(project_path)
            assert strokes() == data
            receipt = client.export_asset(output / "native-export", resolution=(64, 64))
            client.wait_for_job(receipt["job_id"], timeout=120)
            result["save_reopen_samples_preserved"] = True
        except Exception:
            (output / "failure.txt").write_text(traceback.format_exc(), encoding="utf-8")
            if client is not None:
                try:
                    (output / "failure-view.json").write_text(json.dumps(client.view(), indent=2), encoding="utf-8")
                    client.capture(output / "failure.png")
                    wait_until((output / "failure.png").exists, timeout=10)
                except Exception:
                    pass
            raise
        finally:
            close_window(process)

    session = output / "headless-session.json"
    with (output / "headless.log").open("w", encoding="utf-8") as log:
        process = subprocess.Popen([str(copied), "serve", "--headless", "--workspace", str(output),
                                    "--session", str(session), "--project", str(project_path)],
                                   env=environment, stdout=log, stderr=log,
                                   creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            client.wait_for_render(timeout=120)
            receipt = client.export_asset(output / "headless-export", resolution=(64, 64))
            client.wait_for_job(receipt["job_id"], timeout=120)
            maps = sorted((output / "native-export/set_1").glob("*.png"))
            assert len(maps) == 9
            for path in maps:
                assert path.read_bytes() == (output / "headless-export/set_1" / path.name).read_bytes(), path.name
            client.call("session.close", expected_revision=client.project()["revision"])
            process.wait(timeout=20)
            assert process.returncode == 0
            result.update(native_headless_maps_equal=True, passed=True)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
    (output / "result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
