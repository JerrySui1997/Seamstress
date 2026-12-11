"""Exercise surface reach in native Layer Properties and compare unattended export."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import traceback
import zipfile

from native_asset_workflow import Client, wait_until, close_window


def main():
    executable = Path(sys.argv[1]).resolve()
    output = Path(sys.argv[2]).resolve()
    output.mkdir(parents=True, exist_ok=False)
    copied = output / "texture-workshop.exe"
    shutil.copy2(executable, copied)
    environment = dict(os.environ, APPDATA=str(output / "profile/roaming"),
                       LOCALAPPDATA=str(output / "profile/local"), WGPU_BACKEND="dx12")
    session = output / "native-session.json"
    mesh = output / "plane.obj"
    mesh.write_text("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", encoding="ascii")
    result = {}
    project_path = output / "native-surface-reach.twproj"
    with (output / "native.log").open("w", encoding="utf-8") as log:
        process = subprocess.Popen([str(copied), "--workspace", str(output), "--session", str(session)],
                                   env=environment, stdout=log, stderr=log)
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
                client.send_input([{"type":"move","x":x,"y":y},
                    {"type":"button","button":"primary","pressed":pressed,"x":x,"y":y}])
                time.sleep(0.12)

            def click(name, fraction=0.5):
                for _ in range(8):
                    left, top, right, bottom = region(name)
                    # Toolbar and layer controls can be above the properties
                    # scroll area. Only brush rows need that area's clip bounds.
                    visible_top=90 if name.startswith("asset-brush-") else 0
                    if top >= visible_top and bottom <= 945:
                        time.sleep(0.15)
                        stable=region(name)
                        if any(abs(a-b)>0.5 for a,b in zip((left,top,right,bottom),stable)):
                            continue
                        x, y = left + (right-left)*fraction, (top+bottom)/2
                        pointer(x, y, True)
                        pointer(x, y, False)
                        return
                    client.send_input([{"type":"move","x":(left+right)/2,"y":800},
                                       {"type":"scroll","delta":-400 if bottom > 945 else 400}])
                    time.sleep(0.2)
                raise RuntimeError(f"Control remained outside viewport: {name}")

            def draw(y=0.5):
                client.wait_for_render(timeout=120)
                wait_until(lambda: client.view()["asset"]["display_ready"])
                left, top, right, bottom = region("asset-mesh-canvas")
                points = [(left+(right-left)*x, top+(bottom-top)*y) for x in (0.48,0.51,0.54)]
                pointer(*points[0], True)
                for x, row in points[1:]:
                    client.send_input([{"type":"move","x":x,"y":row}])
                    time.sleep(0.08)
                pointer(*points[-1], False)

            def open_effect_browser():
                for attempt in range(1,4):
                    if not client.view()["regions"].get("asset-add-paint"):
                        click("asset-add-effect")
                    deadline=time.monotonic()+3
                    while time.monotonic()<deadline:
                        if client.view()["regions"].get("asset-add-paint"):
                            result.setdefault("effect_browser_click_attempts",[]).append(attempt)
                            return
                        time.sleep(0.05)
                raise RuntimeError("Effect browser did not open after bounded native clicks")

            click("asset-view-mesh")
            open_effect_browser()
            click("asset-add-paint")
            first = wait_until(lambda: client.view()["asset"]["selected_layer"])
            click("asset-brush-surface-component")
            click("asset-brush-surface-normal-limit")
            click("asset-brush-surface-depth", 0.35)
            assert "asset-brush-follow-direction" not in client.view()["regions"]
            draw()
            authored = wait_until(lambda: client.paint_strokes(1,first)["strokes"])[-1]
            assert authored["evaluator_version"] == 2
            assert authored["path"]["space"] == "surface_brush"
            settings = authored["path"]["reach"]
            assert settings["same_component"] is False
            assert settings["normal_min_dot"] == -1
            assert settings["depth_radius"] > 0.25
            client.wait_for_render(timeout=120)
            wait_until(lambda: client.view()["asset"]["display_ready"])
            screenshot = output / "native-surface-reach-properties.png"
            client.capture(screenshot)
            wait_until(screenshot.exists)
            click("asset-duplicate")
            second = wait_until(lambda: (value if (value:=client.view()["asset"]["selected_layer"])!=first else None))
            click("asset-brush-surface-component")
            draw(0.55)
            strokes = wait_until(lambda: (s if len(s:=client.paint_strokes(1,second)["strokes"])==2 else None))
            assert strokes[-1]["path"]["reach"]["same_component"] is True
            assert client.paint_strokes(1,first)["strokes"][-1]["path"]["reach"] == settings
            client.undo()
            assert client.paint_strokes(1,second)["total"] == 1
            client.redo()
            assert client.paint_strokes(1,second)["total"] == 2
            client.wait_for_render(timeout=120)
            wait_until(lambda:client.view()["asset"]["display_ready"])
            (output / "before-reset-view.json").write_text(json.dumps(client.view(),indent=2),encoding="utf-8")
            click("asset-brush-surface-reset")
            (output / "after-reset-view.json").write_text(json.dumps(client.view(),indent=2),encoding="utf-8")
            draw(0.45)
            mixed = wait_until(lambda: (s if len(s:=client.paint_strokes(1,second)["strokes"])==3 else None))
            (output / "after-reset-strokes.json").write_text(json.dumps(mixed,indent=2),encoding="utf-8")
            assert mixed[-1]["path"]["space"] == "surface"
            assert mixed[-1]["evaluator_version"] == 1
            client.save_asset_project(project_path)
            with zipfile.ZipFile(project_path) as archive:
                assert json.loads(archive.read("manifest.json"))["version"] == 5
            client.open_asset_project(project_path)
            reopened = client.paint_strokes(1,second)["strokes"]
            assert reopened[0]["path"]["reach"] == settings
            assert reopened[-1]["path"]["space"] == "surface"
            receipt = client.export_asset(output / "native-export",resolution=(64,64))
            client.wait_for_job(receipt["job_id"],timeout=120)
            result.update(native_reach_controls=True,advanced_closed=True,
                          independent_instances=True,native_surface_brush_v2=True,
                          undo_redo=True,native_reset_recovery=True,mixed_surface_paths=True,
                          v5_roundtrip=True)
            # Replace the project with a separate archive whose layer IDs collide.
            # Reopening either archive must initialize its own stored tool state.
            client.import_asset(mesh,resolution=(64,64))
            open_effect_browser()
            click("asset-add-paint")
            replacement=wait_until(lambda:client.view()["asset"]["selected_layer"])
            assert replacement==first
            draw()
            assert client.paint_strokes(1,replacement)["strokes"][-1]["path"]["space"]=="surface"
            other=output / "other-project.twproj"
            client.save_asset_project(other)
            client.open_asset_project(project_path)
            draw()
            assert client.paint_strokes(1,first)["strokes"][-1]["path"]["reach"]==settings
            client.open_asset_project(other)
            draw()
            assert client.paint_strokes(1,replacement)["strokes"][-1]["path"]["space"]=="surface"
            result["colliding_project_ids_reset_drafts"]=True
            # An API-authored valid angle may be narrower than the native slider.
            # Merely displaying its properties must not clamp the stored draft.
            angle_stroke=json.loads(json.dumps(authored))
            angle_stroke["path"]["reach"]={"same_component":True,
                "normal_min_dot":0.999999,"depth_radius":0.25}
            client.paint_stroke(1,replacement,angle_stroke)
            precise=client.paint_strokes(1,replacement)["strokes"][-1]["path"]["reach"]
            narrow_project=output / "narrow-angle-project.twproj"
            client.save_asset_project(narrow_project)
            client.open_asset_project(narrow_project)
            region("asset-brush-surface-angle")
            draw(0.6)
            after_inspection=client.paint_strokes(1,replacement)["strokes"][-1]
            assert after_inspection["path"]["reach"]==precise
            result["angle_inspection_preserves_external_precision"]=True

            # Park outside the mesh before making opacity transparent. Exact
            # opacity picking is requested only on the next mesh interaction.
            left,top,right,bottom=region("asset-add-effect")
            client.send_input([{"type":"move","x":(left+right)/2,"y":(top+bottom)/2}])
            client.add_material_layer(1,"Transparent material",{"type":"fill"},
                                      channels={"opacity":[0.5,0.5,0.5,1]})
            click(f"asset-layer-{replacement}")
            client.wait_for_render(timeout=120)
            wait_until(lambda:client.view()["asset"]["display_ready"])
            count=client.paint_strokes(1,replacement)["total"]
            left,top,right,bottom=region("asset-mesh-canvas")
            x,y=left+(right-left)*0.51,top+(bottom-top)*0.5
            client.send_input([{"type":"move","x":x,"y":y},
                {"type":"button","button":"primary","pressed":True,"x":x,"y":y},
                {"type":"button","button":"primary","pressed":False,"x":x,"y":y}])
            transparent_stroke=wait_until(lambda:(s[-1] if len(s:=client.paint_strokes(1,replacement)["strokes"])==count+1 else None))
            assert transparent_stroke["path"]["reach"]==precise
            result["transparent_material_surface_click"]=True
        except Exception:
            (output / "failure.txt").write_text(traceback.format_exc(),encoding="utf-8")
            if client is not None:
                try:
                    client.capture(output / "failure.png")
                    (output / "failure-view.json").write_text(json.dumps(client.view(),indent=2),encoding="utf-8")
                except Exception:
                    pass
            raise
        finally:
            close_window(process)
    session = output / "headless-session.json"
    with (output / "headless.log").open("w",encoding="utf-8") as log:
        process = subprocess.Popen([str(copied),"serve","--headless","--workspace",str(output),
                                    "--session",str(session),"--project",str(project_path)],env=environment,
                                   stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            client.wait_for_render(timeout=120)
            receipt = client.export_asset(output / "headless-export",resolution=(64,64))
            client.wait_for_job(receipt["job_id"],timeout=120)
            maps = sorted((output / "native-export/set_1").glob("*.png"))
            assert len(maps) == 9
            for path in maps:
                assert path.read_bytes() == (output / "headless-export/set_1" / path.name).read_bytes(),path.name
            client.call("session.close",expected_revision=client.project()["revision"])
            process.wait(timeout=20)
            assert process.returncode == 0
            result.update(native_headless_maps_equal=True,passed=True)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
    (output / "result.json").write_text(json.dumps(result,indent=2),encoding="utf-8")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
