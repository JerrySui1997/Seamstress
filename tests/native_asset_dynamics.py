"""Exercise pressure controls in the actual native Layer Properties workflow."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import zipfile

from native_asset_workflow import wait_until, close_window
from native_asset_brush_presets import scroll_for_region
from texture_workshop import Client


def visible_region(client, name, fraction=0.5, timeout=90):
    """Wait for a stable clickable target inside its actual scroll-area clip."""
    deadline = time.monotonic() + timeout
    previous, stable = None, 0
    while time.monotonic() < deadline:
        view = client.view()
        rect = view["regions"].get(name)
        if rect is None or view["asset"]["input"]["events_pending"]:
            time.sleep(0.05)
            continue
        scroll = scroll_for_region(name, rect, view["settings"]["viewport_size"],
                                   view["regions"].get("asset-properties-viewport"), fraction)
        if scroll is not None:
            x, y, delta = scroll
            client.send_input([{"type": "move", "x": x, "y": y},
                               {"type": "scroll", "delta": delta}])
            wait_until(lambda: client.view()["asset"]["input"]["events_pending"] == 0)
            previous, stable = None, 0
            continue
        stable = stable + 1 if rect == previous else 0
        previous = rect
        if stable >= 2:
            return rect
        time.sleep(0.05)
    raise TimeoutError(f"Visible stable control unavailable: {name}")


def main():
    executable = Path(sys.argv[1]).resolve()
    output = Path(sys.argv[2]).resolve()
    output.mkdir(parents=True, exist_ok=False)
    copied = output / "texture-workshop.exe"
    shutil.copy2(executable, copied)
    environment = dict(os.environ, APPDATA=str(output / "profile/roaming"),
                       LOCALAPPDATA=str(output / "profile/local"), WGPU_BACKEND="dx12")
    session = output / "session.json"
    mesh = output / "plane.obj"
    mesh.write_text("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", encoding="ascii")
    result, clicks = {}, []
    with (output / "native.log").open("w", encoding="utf-8") as log:
        process = subprocess.Popen([str(copied), "--workspace", str(output), "--session", str(session)],
                                   env=environment, stdout=log, stderr=log)
        try:
            wait_until(session.exists)
            client = Client(session)
            client.set_view(window_size=[1400, 1000])
            client.import_asset(mesh, resolution=(64, 64))
            client.wait_for_render(timeout=120)

            def region(name, fraction=0.5):
                return visible_region(client, name, fraction)

            def input_consumed():
                wait_until(lambda: client.view()["asset"]["input"]["events_pending"] == 0)

            def point(x, y, pressed):
                client.send_input([{"type":"move","x":x,"y":y},
                    {"type":"button","button":"primary","pressed":pressed,"x":x,"y":y}])
                input_consumed()

            def click(name, fraction=0.5):
                left, top, right, bottom = region(name, fraction)
                x, y = left + (right-left)*fraction, (top+bottom)/2
                view = client.view()
                clicks.append(dict(name=name, rect=[left, top, right, bottom], point=[x, y],
                                   properties_clip=view["regions"].get("asset-properties-viewport")))
                (output / "native-controls.json").write_text(json.dumps(clicks, indent=2), encoding="utf-8")
                point(x, y, True)
                point(x, y, False)

            def draw(y=0.5):
                left, top, right, bottom = region("asset-uv-canvas")
                points = [(left+(right-left)*x, top+(bottom-top)*y) for x in (0.25,0.4,0.55,0.7)]
                point(*points[0], True)
                for x, row in points[1:]:
                    client.send_input([{"type":"move","x":x,"y":row}])
                    input_consumed()
                point(*points[-1], False)

            click("asset-view-uv")
            click("asset-add-effect")
            click("asset-add-paint")
            first = wait_until(lambda: client.view()["asset"]["selected_layer"])
            click("asset-brush-pressure-flow")
            click("asset-brush-pressure-size-response", 0.22)
            draw()
            first_stroke = wait_until(lambda: client.paint_strokes(1, first)["strokes"])[-1]
            assert first_stroke["evaluator_version"] == 2
            assert first_stroke["brush"]["dynamics"]["flow_pressure"]["enabled"] is False
            assert first_stroke["brush"]["dynamics"]["size_pressure"]["enabled"] is True
            assert first_stroke["brush"]["dynamics"]["size_pressure"]["exponent"] != 1
            client.wait_for_render(timeout=120)
            wait_until(lambda: client.view()["asset"]["display_ready"])
            screenshot = output / "native-pressure-properties.png"
            client.capture(screenshot)
            wait_until(screenshot.exists)
            click("asset-duplicate")
            second = wait_until(lambda: (value if (value := client.view()["asset"]["selected_layer"]) != first else None))
            click("asset-brush-pressure-size")
            draw(0.7)
            second_stroke = wait_until(lambda: client.paint_strokes(1, second)["strokes"] if client.paint_strokes(1, second)["total"] == 2 else None)[-1]
            assert second_stroke["brush"]["dynamics"]["size_pressure"]["enabled"] is False
            assert client.paint_strokes(1, first)["strokes"][-1]["brush"]["dynamics"]["size_pressure"]["enabled"] is True
            client.undo()
            assert client.paint_strokes(1, second)["total"] == 1
            client.redo()
            assert client.paint_strokes(1, second)["total"] == 2
            click("asset-brush-reset-dynamics")
            draw(0.85)
            mixed=wait_until(lambda: client.paint_strokes(1,second)["strokes"] if client.paint_strokes(1,second)["total"]==3 else None)
            assert mixed[-1]["evaluator_version"]==1
            project = output / "native-dynamics.twproj"
            client.save_asset_project(project)
            with zipfile.ZipFile(project) as archive:
                assert json.loads(archive.read("manifest.json"))["version"] == 5
            client.open_asset_project(project)
            reopened=client.paint_strokes(1,second)["strokes"]
            assert reopened[1]["brush"]["dynamics"] == second_stroke["brush"]["dynamics"]
            assert reopened[-1]["evaluator_version"]==1
            result.update(native_pressure_controls=True, advanced_closed=True,
                          independent_instances=True, native_stroke_v2=True,
                          undo_redo=True, native_reset_recovery=True,
                          mixed_legacy_dynamic_strokes=True, v5_roundtrip=True, passed=True)
        finally:
            close_window(process)
    (output / "result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
