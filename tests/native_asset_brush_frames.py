"""Normal-release captured brush plane acceptance through visible native controls.

Root owns serialized execution. Each output must be fresh and profiles are isolated.
No test-only gates, OS focus acquisition or direct authored paint mutations are used.
"""
import argparse
import copy
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import time
import traceback
import zipfile

from native_asset_workflow import Client, close_window, wait_until
from native_asset_brush_presets import scroll_for_region, withhold_preset_packs


def control_scroll(name, rect, viewport, properties, fraction=0.5):
    popup = (name.startswith("asset-brush-alignment-")
             or name.startswith("asset-brush-size-units-")
             or name in ("asset-brush-tool-option", "asset-polygon-tool-option"))
    if popup:
        name = "popup-option"
    elif name in ("asset-paint-tool", "asset-polygon-apply", "asset-polygon-cancel"):
        name = "asset-brush-polygon-control"
    return scroll_for_region(name, rect, viewport, properties, fraction)


def assert_panel_fixed_frame(frame):
    # Both authored triangles face +Z. The specified tangent convention for
    # this normal gives +Y and its right-handed bitangent is -X.
    expected = {"tangent": [0, 1, 0], "bitangent": [-1, 0, 0], "normal": [0, 0, 1]}
    assert frame.keys() == expected.keys()
    for axis, values in expected.items():
        assert len(frame[axis]) == 3
        assert all(math.isclose(actual, wanted, rel_tol=0, abs_tol=1e-6)
                   for actual, wanted in zip(frame[axis], values)), (axis, frame[axis])


def preset_popup_scroll(rect, viewport, clip, fraction=0.5):
    if clip is None:
        raise ValueError("Missing actual preset popup viewport")
    left, top = max(0, clip[0]), max(0, clip[1])
    right, bottom = min(viewport[0], clip[2]), min(viewport[1], clip[3])
    if not all(math.isfinite(value) for value in clip) or left >= right or top >= bottom:
        raise ValueError("Invalid preset popup viewport")
    x = rect[0] + (rect[2] - rect[0]) * fraction
    y = (rect[1] + rect[3]) / 2
    if not left <= x < right:
        raise ValueError("Preset option clickpoint outside horizontal popup clip")
    if not top <= y < bottom:
        delta = min(400, (bottom - top) * 0.75)
        # Egui's vertical ScrollArea can retain the full window horizontal clip.
        # Hover the option column so the wheel reaches this popup's scroll area.
        return (x, (top + bottom) / 2, delta if y < top else -delta)
    return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    parser.add_argument("--executable", required=True, type=Path)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    executable = output / "texture-workshop.exe"
    shutil.copy2(args.executable.resolve(), executable)
    environment = dict(os.environ, APPDATA=str(output / "profile/roaming"),
                       LOCALAPPDATA=str(output / "profile/local"), WGPU_BACKEND="dx12")
    session = output / "native-session.json"
    mesh = output / "panel.obj"
    mesh.write_text("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n"
                    "vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", encoding="ascii")
    evidence = {"artist_approval": "open", "physical_pen_acceptance": "open",
                "binary_sha256": hashlib.sha256(executable.read_bytes()).hexdigest(),
                "configuration": "normal release native Workbench"}
    client = None
    with (output / "native.log").open("w", encoding="utf-8") as log:
        process = subprocess.Popen([str(executable), "--workspace", str(output), "--session", str(session)],
                                   env=environment, stdout=log, stderr=log)
        try:
            wait_until(session.exists)
            client = Client(session)
            client.set_view(window_size=[1400, 1000])
            client.import_asset(mesh, resolution=(128, 128))
            background = [0.05, 0.1, 0.2, 1.0]
            fill = client.add_material_layer(1, "Contrasting background", {"type": "fill"},
                                             channels={"base_color": background},
                                             expected_revision=client.project()["revision"])
            evidence["background_layer"] = fill["selected_layer"]
            client.wait_for_render(timeout=120)

            def input_consumed():
                wait_until(lambda: client.view()["asset"]["input"]["events_pending"] == 0)

            def region(name, fraction=0.5):
                deadline = time.monotonic() + 90
                previous = None
                stable = 0
                while time.monotonic() < deadline:
                    view = client.view()
                    rect = view["regions"].get(name)
                    if rect is None or view["asset"]["input"]["events_pending"]:
                        time.sleep(0.05)
                        continue
                    if name.startswith("asset-brush-preset-option-"):
                        popup_clip = view["regions"].get("asset-brush-preset-options-viewport")
                        if popup_clip is None:
                            time.sleep(0.05)
                            continue
                        scroll = preset_popup_scroll(rect, view["settings"]["viewport_size"],
                                                     popup_clip, fraction)
                    else:
                        scroll = control_scroll(name, rect, view["settings"]["viewport_size"],
                                                view["regions"].get("asset-properties-viewport"), fraction)
                    if scroll is not None:
                        x, y, delta = scroll
                        client.send_input([{"type": "move", "x": x, "y": y},
                                           {"type": "scroll", "delta": delta}])
                        input_consumed()
                        previous, stable = None, 0
                        continue
                    stable = stable + 1 if rect == previous else 0
                    previous = rect
                    if stable >= 2:
                        return rect
                    time.sleep(0.05)
                raise TimeoutError(f"Visible stable control unavailable: {name}")

            def pointer(x, y, pressed, button="primary"):
                client.send_input([{"type": "move", "x": x, "y": y},
                                   {"type": "button", "x": x, "y": y, "button": button, "pressed": pressed}])
                input_consumed()

            def click(name, fraction=0.5):
                left, top, right, bottom = region(name, fraction)
                x, y = left + (right - left) * fraction, (top + bottom) / 2
                pointer(x, y, True)
                pointer(x, y, False)

            def idle():
                wait_until(lambda: not client.view()["asset"]["preset_pending"])

            def add_paint():
                previous = len(client.material_layers(1)["layers"])
                click("asset-add-effect")
                click("asset-add-paint")
                wait_until(lambda: len(client.material_layers(1)["layers"]) == previous + 1)
                return client.view()["asset"]["selected_layer"]

            def choose(preset_id):
                click("asset-brush-preset-refresh")
                idle()
                entries = client.brush_presets()["assets"]
                index = next(i for i, entry in enumerate(entries) if entry["id"] == preset_id)
                click("asset-brush-preset-choose")
                click(f"asset-brush-preset-option-{index}")
                idle()
                wait_until(lambda: client.view()["asset"]["preset_selected"] == preset_id)

            def paint(layer, canvas, fractions, mask=False, row=0.5):
                client.wait_for_render(timeout=120)
                wait_until(lambda: client.view()["asset"]["display_ready"])
                def stroke_count():
                    if mask:
                        return next(item for item in client.material_layers(1)["layers"]
                                    if item["id"] == layer)["mask"]["stroke_count"]
                    return client.paint_strokes(1, layer)["total"]

                count = stroke_count()
                left, top, right, bottom = region(canvas)
                points = [(left + (right-left)*fraction, top+(bottom-top)*row) for fraction in fractions]
                pointer(*points[0], True)
                for x, y in points[1:]:
                    client.send_input([{"type": "move", "x": x, "y": y}])
                    input_consumed()
                pointer(*points[-1], False)
                wait_until(lambda: stroke_count() == count+1)

            def capture(name):
                client.wait_for_render(timeout=120)
                path = output / name
                client.capture(path)
                wait_until(path.exists)

            def authored(layer):
                return client.paint_strokes(1, layer, limit=100)["strokes"]

            def tool(layer):
                return client.brush_tool(1, layer)

            def alignment(mode):
                click("asset-brush-alignment")
                click(f"asset-brush-alignment-{mode}")
                expected = {"tangent": "tangent_plane", "fixed": "fixed_plane", "camera": "camera_plane"}
                layer = client.view()["asset"]["selected_layer"]
                wait_until(lambda: ("alignment" not in tool(layer)["settings"]) if mode == "legacy"
                           else tool(layer)["settings"].get("alignment", {}).get("type") == expected[mode])

            def gesture_idle():
                def idle_input():
                    state = client.view()["asset"]["input"]
                    return (state["events_pending"] == 0 and not state["active"]
                            and not state["pending_gestures"] and not state["queued_gestures"]
                            and not state["pick_running"])
                wait_until(idle_input)

            def units(unit):
                click("asset-brush-size-units")
                click(f"asset-brush-size-units-{unit}")
                selected = client.view()["asset"]["selected_layer"]
                wait_until(lambda: tool(selected)["settings"]["sizing"] == {"units": unit})

            def raw_drag(canvas, fractions=(0.48, 0.51, 0.54)):
                left, top, right, bottom = region(canvas)
                points = [(left+(right-left)*fraction, (top+bottom)/2) for fraction in fractions]
                pointer(*points[0], True)
                for x, y in points[1:]:
                    client.send_input([{"type":"move", "x":x, "y":y}])
                    input_consumed()
                pointer(*points[-1], False)
                gesture_idle()

            def polygon_points():
                left, top, right, bottom = region("asset-uv-canvas")
                for x, y in ((0.2,0.7),(0.35,0.7),(0.2,0.55)):
                    pointer(left+(right-left)*x, top+(bottom-top)*y, True)
                    pointer(left+(right-left)*x, top+(bottom-top)*y, False)

            click("asset-view-mesh")
            first = add_paint()
            initial = tool(first)
            assert initial["settings"]["brush"]["radius"] == 16
            assert "alignment" not in initial["settings"]
            assert "asset-brush-follow-direction" not in client.view()["regions"]
            paint(first, "asset-mesh-canvas", (0.48,0.50,0.52))
            old = copy.deepcopy(authored(first)[0])
            assert old["path"]["space"] == "surface" and old["evaluator_version"] == 1
            client.undo()
            assert authored(first) == []
            client.redo()
            assert authored(first) == [old]

            before_revision = client.project()["revision"]
            alignment("tangent")
            object_tool = tool(first)
            expected_radius = 16 / 128  # The authored mesh has maximum extent one metre.
            assert object_tool["settings"]["brush"]["radius"] == expected_radius
            assert object_tool["settings"]["sizing"] == {"units":"object"}
            assert client.project()["revision"] == before_revision and authored(first) == [old]
            assert object_tool["tool_generation"] > initial["tool_generation"]
            region("asset-brush-size-units")
            paint(first, "asset-mesh-canvas", (0.48,0.50,0.52), row=0.46)
            tangent = copy.deepcopy(authored(first)[-1])
            assert tangent["path"]["alignment"] == {"type":"tangent_plane"}
            assert tangent["brush"]["radius"] == expected_radius and "view" not in tangent["path"]
            alignment("fixed")
            assert tool(first)["settings"]["brush"]["radius"] == expected_radius
            paint(first, "asset-mesh-canvas", (0.48,0.50,0.52))
            fixed = copy.deepcopy(authored(first)[-1])
            assert fixed["path"]["alignment"]["type"] == "fixed_plane"
            assert_panel_fixed_frame(fixed["path"]["alignment"]["frame"])
            assert "view" not in fixed["path"]
            alignment("camera")
            canvas = region("asset-mesh-canvas")
            captured_camera = copy.deepcopy(client.view()["asset"]["view"]["camera"])
            paint(first, "asset-mesh-canvas", (0.48,0.50,0.52), row=0.54)
            camera = copy.deepcopy(authored(first)[-1])
            assert camera["path"]["alignment"] == {"type":"camera_plane"}
            assert camera["path"]["view"]["camera"] == captured_camera
            assert camera["path"]["view"]["viewport"] == [max(1,math.floor(canvas[2]-canvas[0]+0.5)),max(1,math.floor(canvas[3]-canvas[1]+0.5))]
            assert all(item["evaluator_version"] == 2 and item["path"]["space"] == "surface_brush_frame"
                       for item in authored(first)[1:])
            completed = copy.deepcopy(authored(first))
            client.undo()
            assert authored(first) == completed[:-1]
            client.redo()
            assert authored(first) == completed
            capture("01-three-native-plane-modes.png")
            evidence["native_plane_strokes"] = copy.deepcopy(authored(first))

            # Navigate the presentation using actual secondary-pointer input.
            before_navigation = copy.deepcopy(authored(first))
            revision = client.project()["revision"]
            left, top, right, bottom = region("asset-mesh-canvas")
            x, y = (left+right)/2, (top+bottom)/2
            pointer(x,y,True,button="secondary")
            client.send_input([{"type":"move","x":x+28,"y":y+8}])
            input_consumed()
            pointer(x+28,y+8,False,button="secondary")
            wait_until(lambda: client.view()["asset"]["view"]["camera"] != captured_camera)
            assert authored(first) == before_navigation and client.project()["revision"] == revision

            # Prepare a portable precision fixture through guarded public API setup.
            alpha_path = output / "asymmetric-alpha16.png"
            shutil.copy2(Path(__file__).parent / "fixtures/brush_preset_v1/alpha16.png", alpha_path)
            imported = client.import_asset_image(alpha_path)
            settings = copy.deepcopy(tool(first)["settings"])
            settings["brush"]["radius"] = 0.001
            settings["brush"]["alpha"] = imported["resource"]
            portable = client.save_brush_preset(1, first, "Frame precision", settings,
                                               expected_revision=client.project()["revision"])
            assert json.loads((Path(portable["path"])/"preset.json").read_text(encoding="utf-8"))["version"] == 2
            client.undo()  # Remove setup import; native apply must recover its embedded alpha.
            second = add_paint()
            assert "alignment" not in tool(second)["settings"]
            choose(portable["id"])
            before_apply = client.project()["revision"]
            click("asset-brush-preset-apply")
            idle()
            precise = tool(second)
            assert abs(precise["settings"]["brush"]["radius"] - 0.001) < 1e-9
            assert precise["settings"]["alignment"] == {"type":"camera_plane"} and precise["ready"]
            assert precise["revision"] == before_apply + 1
            region("asset-brush-radius")
            capture("02-precise-object-preset.png")
            for _ in range(4):
                assert tool(second) == precise
            alignment("legacy")
            assert tool(second)["settings"]["brush"]["radius"] == 16
            alignment("fixed")
            assert tool(second)["settings"]["brush"]["radius"] == precise["settings"]["brush"]["radius"]
            assert tool(first)["settings"]["brush"]["radius"] == expected_radius

            # Drawing and polygon apply remain blocked until a deliberate Legacy choice.
            click("asset-view-uv")
            revision = client.project()["revision"]
            retained = tool(second)
            raw_drag("asset-uv-canvas")
            assert authored(second) == [] and client.project()["revision"] == revision
            assert tool(second) == retained
            wait_until(lambda: "Choose Legacy tangent disc" in client.view()["asset"]["input"]["notice"])
            capture("03-uv-object-recovery.png")
            alignment("legacy")
            round_settings = copy.deepcopy(tool(second)["settings"])
            round_settings["brush"]["alpha"] = None
            round_preset = client.save_brush_preset(
                1, second, "Round Legacy recovery", round_settings,
                expected_revision=client.project()["revision"])
            choose(round_preset["id"])
            round_revision = client.project()["revision"]
            click("asset-brush-preset-apply")
            idle()
            round_tool = tool(second)
            assert round_tool["ready"] and round_tool["settings"] == round_settings
            assert client.project()["revision"] == round_revision and authored(second) == []
            paint(second, "asset-uv-canvas", (0.2, 0.23, 0.26), row=0.7)
            assert authored(second)[0]["path"]["space"] == "uv"
            client.undo()
            assert authored(second) == []
            click("asset-paint-tool")
            click("asset-polygon-tool-option")
            polygon_points()
            alignment("fixed")
            retained = tool(second)
            revision = client.project()["revision"]
            click("asset-polygon-apply")
            assert authored(second) == [] and client.project()["revision"] == revision
            assert tool(second) == retained
            capture("04-polygon-object-recovery.png")
            alignment("legacy")
            click("asset-polygon-apply")
            wait_until(lambda: len(authored(second)) == 1)
            assert authored(second)[0]["path"]["space"] == "uv_polygon"
            client.undo()
            assert authored(second) == []
            client.redo()
            assert len(authored(second)) == 1
            click("asset-paint-tool")
            click("asset-brush-tool-option")
            # Native v2 reapply restores alpha and precise object draft, then Reset resets units.
            choose(portable["id"])
            click("asset-brush-preset-apply")
            idle()
            reapplied = tool(second)
            assert reapplied["ready"] and reapplied["settings"] == precise["settings"]
            reset_revision = client.project()["revision"]
            reset_strokes = copy.deepcopy(authored(second))
            click("asset-brush-footprint-reset")
            reset = tool(second)
            assert "alignment" not in reset["settings"] and reset["settings"]["brush"]["radius"] == 16
            alignment("camera")
            assert tool(second)["settings"]["brush"]["radius"] == expected_radius
            assert client.project()["revision"] == reset_revision and authored(second) == reset_strokes
            click("asset-view-mesh")
            paint(second,"asset-mesh-canvas",(0.48,0.50,0.52))
            assert authored(second)[-1]["brush"]["alpha"] == imported["resource"]
            click("asset-paint-mask")
            paint(second,"asset-mesh-canvas",(0.48,0.50,0.52),mask=True)
            click("asset-paint-mask")
            capture("05-native-frame-alpha-and-mask.png")
            unit_presets = []
            remembered = {}
            visual_radius_adjustments = {}
            alignment("tangent")
            for unit, radius in (("viewport", 19.25), ("texture", 11.5)):
                units(unit)
                assert tool(second)["settings"]["brush"]["radius"] == 16
                # A native sentinel gives the later Undo probe a known authored
                # entry, without requiring a test-only history observation.
                paint(second, "asset-mesh-canvas", (0.49, 0.51), row=0.52)
                prior_strokes = copy.deepcopy(authored(second))
                prior_layers = client.material_layers(1)["layers"]
                prior_tool = tool(second)
                prior_revision = client.project()["revision"]
                left, top, right, bottom = region("asset-brush-radius", fraction=0.15)
                start = (left + (right-left)*0.10, (top+bottom)/2)
                end = (left + (right-left)*0.15, (top+bottom)/2)
                pointer(*start, True)
                client.send_input([{"type": "move", "x": end[0], "y": end[1]}])
                input_consumed()
                pointer(*end, False)
                wait_until(lambda: tool(second)["tool_generation"] > prior_tool["tool_generation"])
                adjusted = tool(second)
                adjusted_radius = adjusted["settings"]["brush"]["radius"]
                assert 0.01 <= adjusted_radius <= 8192 and adjusted_radius != 16
                assert adjusted["settings"]["sizing"] == {"units": unit}
                assert client.project()["revision"] == prior_revision
                assert client.material_layers(1)["layers"] == prior_layers
                assert authored(second) == prior_strokes
                # One Undo must reach the known prior stroke. A spurious slider
                # history entry would leave that stroke in place and fail here.
                client.undo()
                assert authored(second) == prior_strokes[:-1]
                client.redo()
                assert authored(second) == prior_strokes
                assert tool(second)["settings"] == adjusted["settings"]
                paint(second, "asset-mesh-canvas", (0.49, 0.51), row=0.52)
                assert authored(second)[-1]["brush"]["radius"] == adjusted_radius
                assert authored(second)[-1]["path"]["sizing"] == {"units": unit}
                visual_radius_adjustments[unit] = {
                    "before": 16, "after": adjusted_radius,
                    "generation_advanced": True, "revision_unchanged": True,
                    "history_probe_passed": True, "captured_radius": adjusted_radius,
                }
                capture(f"07-{unit}-native-radius-adjustment.png")
                unit_settings = copy.deepcopy(tool(second)["settings"])
                unit_settings["brush"]["radius"] = radius
                preset = client.save_brush_preset(
                    1, second, f"Precise {unit} radius", unit_settings,
                    expected_revision=client.project()["revision"])
                unit_presets.append(preset)
                choose(preset["id"])
                click("asset-brush-preset-apply")
                idle()
                remembered[unit] = copy.deepcopy(tool(second)["settings"])
                assert remembered[unit]["brush"]["radius"] == radius
                region("asset-brush-radius")
                assert tool(second)["settings"] == remembered[unit]
                paint(second, "asset-mesh-canvas", (0.48, 0.50, 0.52), row=0.48)
                stroke = authored(second)[-1]
                assert stroke["path"]["sizing"] == {"units": unit}
                assert stroke["reference_resolution"] == [128, 128]
                assert stroke["path"]["alignment"] == {"type": "tangent_plane"}
                assert ("view" in stroke["path"]) == (unit == "viewport")
                if unit == "viewport":
                    assert stroke["path"]["view"]["camera"] == client.view()["asset"]["view"]["camera"]
                alignment("fixed")
                assert tool(second)["settings"]["brush"]["radius"] == radius
                assert tool(second)["settings"]["sizing"] == {"units": unit}
                alignment("tangent")
            units("object")
            assert tool(second)["settings"]["brush"]["radius"] == expected_radius
            for unit in ("viewport", "texture"):
                units(unit)
                assert tool(second)["settings"] == remembered[unit]
            reset_revision = client.project()["revision"]
            click("asset-brush-footprint-reset")
            alignment("tangent")
            assert tool(second)["settings"]["brush"]["radius"] == expected_radius
            for unit in ("viewport", "texture"):
                units(unit)
                assert tool(second)["settings"]["brush"]["radius"] == 16
            assert client.project()["revision"] == reset_revision
            capture("07-native-viewport-texture-units.png")
            project = output / "brush-frames.twproj"
            client.save_asset_project(project)
            with zipfile.ZipFile(project) as archive:
                stored = json.loads(archive.read("manifest.json"))
                layers = stored["document"]["asset"]["texture_sets"][0]["layers"]
                saved_first = next(item for item in layers if item["id"] == first)
                saved_second = next(item for item in layers if item["id"] == second)
                assert saved_first["operation"]["strokes"] == before_navigation
                mask_stroke = saved_second["mask"]["strokes"][0]
                assert mask_stroke["path"]["space"] == "surface_brush_frame"
                assert mask_stroke["path"]["alignment"]["type"] == "camera_plane"
                assert mask_stroke["brush"]["radius"] == expected_radius
            withheld = withhold_preset_packs(output, [portable["path"], round_preset["path"]]
                                            + [preset["path"] for preset in unit_presets])
            evidence["withheld_packs"] = [str(path) for path in withheld]
            saved_strokes = {str(first):authored(first),str(second):authored(second)}
            client.open_asset_project(project)
            assert authored(first) == saved_strokes[str(first)] and authored(second) == saved_strokes[str(second)]
            assert tool(second)["ready"]
            capture("06-pack-independent-reopen.png")
            client.wait_for_render(timeout=120)
            untouched = client.sample_material(1,[0.02,0.02])["channels"]["base_color"]
            assert max(abs(a-b) for a,b in zip(untouched,background)) < 1e-4
            # The native centre marks must contrast with the untouched material.
            centre = client.sample_material(1,[0.5,0.5])["channels"]["base_color"]
            assert max(abs(a-b) for a,b in zip(centre[:3],untouched[:3])) > 0.1
            evidence["localized_samples"] = {"centre":centre,"untouched":untouched}
            export = client.export_asset(output/"export",resolution=(128,128))
            client.wait_for_job(export["job_id"],timeout=120)
            # The XY geometry is pickable while its authored +X shading normal
            # makes tangent-plane projection of its UV derivatives rank one.
            rank_one = output / "rank-one-texture.obj"
            rank_one.write_text("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n"
                                "vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn 1 0 0\n"
                                "f 1/1/1 2/2/1 3/3/1\nf 1/1/1 3/3/1 4/4/1\n", encoding="ascii")
            client.import_asset(rank_one, resolution=(128, 128))
            invalid_layer = add_paint()
            hit = client.pick_surface([0.5, 0.5, 2], [0, 0, -1])
            assert hit["hit"]["normal"] == [1, 0, 0]
            alignment("tangent")
            units("texture")
            client.wait_for_render(timeout=120)
            revision = client.project()["revision"]
            retained = tool(invalid_layer)
            raw_drag("asset-mesh-canvas")
            assert authored(invalid_layer) == [] and client.project()["revision"] == revision
            assert tool(invalid_layer) == retained
            assert "Object" in client.view()["asset"]["input"]["notice"]
            capture("08-native-invalid-texture-metric.png")
            units("object")
            paint(invalid_layer, "asset-mesh-canvas", (0.48, 0.50, 0.52))
            assert authored(invalid_layer)[0]["path"]["sizing"] == {"units": "object"}
            capture("09-native-object-recovery.png")
            evidence.update(advanced_closed=True,default_legacy_preserved=True,first_conversion_metres=expected_radius,
                            visual_radius_adjustments=visual_radius_adjustments,
                            all_three_units=True,per_unit_radius_memory=True,unit_reset=True,
                            captured_viewport_context=True,reference_resolution=True,invalid_texture_object_recovery=True,
                            three_native_plane_modes=True,captured_camera_and_frame=True,presentation_navigation_inert=True,
                            v2_native_apply=True,precise_radius_preserved=True,per_layer_radius_memory=True,
                            reset_footprint=True,uv_legacy_recovery=True,polygon_legacy_recovery=True,
                            native_mask_frame=True,one_undo_per_stroke=True,mixed_archive=True,pack_independent_replay=True)
            (output/"evidence.json").write_text(json.dumps(evidence,indent=2),encoding="utf-8")
        except Exception:
            (output / "failure.txt").write_text(traceback.format_exc(), encoding="utf-8")
            if client is not None and process.poll() is None:
                try:
                    (output / "failure-state.json").write_text(json.dumps(client.view(), indent=2), encoding="utf-8")
                    client.capture(output / "failure.png")
                    wait_until((output / "failure.png").exists, timeout=20)
                except Exception:
                    pass
            raise
        finally:
            close_window(process)

    headless_session = output / "headless-session.json"
    with (output / "headless.log").open("w", encoding="utf-8") as log:
        process = subprocess.Popen(
            [str(executable), "serve", "--headless", "--workspace", str(output),
             "--session", str(headless_session), "--project", str(project)],
            env=environment, stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(headless_session.exists)
            client = Client(headless_session)
            client.wait_for_render(timeout=120)
            export = client.export_asset(output / "headless-export", resolution=(128, 128))
            client.wait_for_job(export["job_id"], timeout=120)
            native_maps = {path.name: path for path in (output / "export/set_1").glob("*.png")}
            headless_maps = {path.name: path for path in (output / "headless-export/set_1").glob("*.png")}
            assert len(native_maps) == 9, sorted(native_maps)
            assert native_maps.keys() == headless_maps.keys()
            for name, path in native_maps.items():
                assert path.read_bytes() == headless_maps[name].read_bytes(), name
            evidence["native_headless_maps_equal"] = sorted(native_maps)
            client.call("session.close", expected_revision=client.project()["revision"])
            process.wait(timeout=20)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
    (output / "evidence.json").write_text(json.dumps(evidence, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
