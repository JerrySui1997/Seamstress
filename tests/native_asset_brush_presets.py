"""Main-app B15 acceptance through native controls with Advanced closed.

Run with a fresh output directory and an explicitly built executable.
The root integrator owns serialized GPU/native execution.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import time
import traceback
import zipfile

from native_asset_workflow import Client, close_window, wait_until


def normal_path_spelling(path):
    text = str(path)
    if text.startswith("\\\\?\\UNC\\"):
        text = "\\\\" + text[8:]
    elif text.startswith("\\\\?\\"):
        text = text[4:]
    return Path(text)


def owned_directory(path):
    lexical = normal_path_spelling(Path(os.path.abspath(path)))
    resolved = normal_path_spelling(Path(path).resolve(strict=True))
    if lexical != resolved:
        raise ValueError(f"Directory alias rejected: {path}")
    metadata = resolved.lstat()
    if not resolved.is_dir() or resolved.is_symlink() or getattr(metadata, "st_file_attributes", 0) & 0x400:
        raise ValueError(f"Expected plain owned directory: {path}")
    return resolved


def withhold_preset_packs(output, packs):
    root = owned_directory(output)
    storage = owned_directory(root / ".texture-workshop")
    managed = owned_directory(storage / "brush-presets")
    sources = []
    identities = []
    for path in packs:
        source = owned_directory(path)
        relative = source.relative_to(managed)
        if len(relative.parts) != 1 or len(source.name) != 64 or any(c not in "0123456789abcdef" for c in source.name):
            raise ValueError(f"Expected immediate managed preset hash directory: {source}")
        if source not in sources:
            sources.append(source)
            metadata = source.stat()
            identities.append((metadata.st_dev, metadata.st_ino))
    held = root / "withheld-brush-presets"
    held.mkdir()  # Fresh-name ownership, preserving every existing collision.
    held = owned_directory(held)
    targets = []
    for source, identity in zip(sources, identities):
        owned_directory(root)
        owned_directory(storage)
        owned_directory(managed)
        owned_directory(held)
        source = owned_directory(source)
        metadata = source.stat()
        if (metadata.st_dev, metadata.st_ino) != identity:
            raise ValueError(f"Owned pack identity changed: {source}")
        target = held / source.name
        target.relative_to(root)
        if target.exists() or target.is_symlink():
            raise FileExistsError(target)
        source.rename(target)
        if source.exists() or source.is_symlink():
            raise AssertionError(f"Original pack remains available: {source}")
        target = owned_directory(target)
        metadata = target.stat()
        if (metadata.st_dev, metadata.st_ino) != identity:
            raise AssertionError(f"Withheld pack identity differs: {target}")
        targets.append(target)
    return targets


def scroll_for_region(name, rect, viewport, properties, fraction=0.5):
    x = rect[0] + (rect[2] - rect[0]) * fraction
    y = (rect[1] + rect[3]) / 2
    property_control = (name.startswith("asset-brush-")
                        and not name.startswith("asset-brush-preset-option-")) or name == "asset-paint-mask"
    if property_control:
        if properties is None:
            raise ValueError("Missing actual properties viewport")
        left, top, right, bottom = properties
        if not left <= x < right:
            raise ValueError(f"Property clickpoint outside horizontal clip: {name}")
        if not top <= y < bottom:
            return ((left + right) / 2, (top + bottom) / 2, 400 if y < top else -400)
    if not (0 <= x < viewport[0] and 0 <= y < viewport[1]):
        raise ValueError(f"Clickpoint outside viewport: {name}")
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
    evidence = {"artist_approval": "open", "physical_pen_acceptance": "open"}
    client = None
    with (output / "native.log").open("w", encoding="utf-8") as log:
        process = subprocess.Popen([str(executable), "--workspace", str(output), "--session", str(session)],
                                   env=environment, stdout=log, stderr=log)
        try:
            wait_until(session.exists)
            client = Client(session)
            client.set_view(window_size=[1400, 1000])
            client.import_asset(mesh, resolution=(64, 64))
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
                    scroll = scroll_for_region(name, rect, view["settings"]["viewport_size"],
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

            def pointer(x, y, pressed):
                client.send_input([{"type": "move", "x": x, "y": y},
                                   {"type": "button", "x": x, "y": y, "button": "primary", "pressed": pressed}])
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

            def paint(layer, canvas, fractions, mask=False):
                client.wait_for_render(timeout=120)
                wait_until(lambda: client.view()["asset"]["display_ready"])
                def stroke_count():
                    if mask:
                        return next(item for item in client.material_layers(1)["layers"]
                                    if item["id"] == layer)["mask"]["stroke_count"]
                    return client.paint_strokes(1, layer)["total"]

                count = stroke_count()
                left, top, right, bottom = region(canvas)
                points = [(left + (right-left)*fraction, (top+bottom)/2) for fraction in fractions]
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

            click("asset-view-uv")
            first = add_paint()
            initial = client.brush_tool(1, first)
            click("asset-brush-radius", 0.15)
            def changed_tool():
                value = client.brush_tool(1, first)
                return value if value["settings"] != initial["settings"] else None

            configured = wait_until(changed_tool)
            radius = configured["settings"]["brush"]["radius"]
            assert 0.5 <= radius <= 8, f"Expected localized brush radius, received {radius}"
            evidence["configured_radius"] = radius
            revision = client.project()["revision"]
            click("asset-brush-preset-name")
            client.send_input([{"type": "text", "text": "Native round"}])
            input_consumed()
            click("asset-brush-preset-save")
            idle()
            saved = wait_until(lambda: next((p for p in client.brush_presets()["assets"] if p["name"] == "Native round"), None))
            assert client.project()["revision"] == revision
            second = add_paint()
            second_before = client.brush_tool(1, second)
            choose(saved["id"])
            assert client.brush_tool(1, second) == second_before
            click("asset-brush-preset-apply")
            idle()
            applied = client.brush_tool(1, second)
            assert applied["settings"] == configured["settings"]
            assert client.brush_tool(1, first)["settings"] == configured["settings"]
            assert applied["revision"] == second_before["revision"]
            paint(second, "asset-uv-canvas", (0.25, 0.4, 0.6, 0.75))
            client.undo()
            assert client.paint_strokes(1, second)["total"] == 0
            client.redo()
            assert client.paint_strokes(1, second)["total"] == 1
            client.wait_for_render(timeout=120)
            on_stroke = client.sample_material(1, [0.5, 0.5])["channels"]["base_color"]
            untouched = client.sample_material(1, [0.05, 0.05])["channels"]["base_color"]
            assert max(abs(a - b) for a, b in zip(on_stroke[:3], untouched[:3])) > 0.15
            assert max(abs(a - b) for a, b in zip(untouched, background)) < 0.0001
            evidence["localized_uv_samples"] = {"on_stroke": on_stroke, "untouched": untouched}
            capture("01-native-preset-uv.png")
            click("asset-view-mesh")
            paint(second, "asset-mesh-canvas", (0.48, 0.51, 0.54))
            capture("02-native-preset-surface.png")
            evidence.update(native_save=True, native_choose_apply=True, selection_only_inert=True,
                            independent_drafts=True, uv_surface_strokes=True, stroke_undo_redo=True)

            # Prepare portable input through the public API, then exercise native alpha apply/recovery.
            from PIL import Image
            alpha_path = output / "directional-alpha.png"
            alpha = Image.new("L", (16, 24))
            alpha.putdata([255 if x < 4 + y//3 else 0 for y in range(24) for x in range(16)])
            alpha.save(alpha_path)
            imported = client.import_asset_image(alpha_path)
            settings = client.brush_tool(1, second)["settings"]
            settings["brush"]["alpha"] = imported["resource"]
            portable = client.save_brush_preset(1, second, "Portable alpha", settings,
                                               expected_revision=client.project()["revision"])
            client.undo()
            before_alpha = client.project()["revision"]
            choose(portable["id"])
            click("asset-brush-preset-apply")
            idle()
            tool = client.brush_tool(1, second)
            assert tool["ready"] and tool["revision"] == before_alpha + 1
            assert tool["settings"]["brush"]["alpha"] == imported["resource"]
            client.undo()
            assert not client.brush_tool(1, second)["ready"]
            client.redo()
            assert client.brush_tool(1, second)["ready"]
            client.undo()
            assert not client.brush_tool(1, second)["ready"]
            capture("03-alpha-unavailable.png")
            click("asset-brush-clear-alpha")
            assert client.brush_tool(1, second)["ready"]
            assert client.brush_tool(1, second)["settings"]["brush"]["alpha"] is None
            click("asset-brush-preset-apply")
            idle()
            save_revision = client.project()["revision"]
            click("asset-brush-preset-save")
            idle()
            native_alpha = wait_until(lambda: next((p for p in client.brush_presets()["assets"]
                                                    if p["name"] == "Native round" and p["id"] != saved["id"]), None))
            assert client.project()["revision"] == save_revision
            assert client.brush_preset(native_alpha["id"])["alpha"]["sha256"] == imported["resource"]
            click("asset-view-uv")
            paint(second, "asset-uv-canvas", (0.3, 0.45, 0.6))
            click("asset-paint-mask")
            click("asset-brush-preset-apply")
            idle()
            mask_tool = client.brush_tool(1, second)
            paint(second, "asset-uv-canvas", (0.35, 0.5, 0.65), mask=True)
            assert client.paint_strokes(1, second)["total"] == 3
            click("asset-paint-mask")
            project = output / "brush-presets.twproj"
            client.save_asset_project(project)
            with zipfile.ZipFile(project) as archive:
                stored = json.loads(archive.read("manifest.json"))
                layer = next(item for item in stored["document"]["asset"]["texture_sets"][0]["layers"]
                             if item["id"] == second)
                assert len(layer["mask"]["strokes"]) == 1
                assert layer["mask"]["strokes"][0]["brush"] == mask_tool["settings"]["brush"]
            withheld = withhold_preset_packs(output, [portable["path"], Path(native_alpha["manifest"]).parent])
            evidence["withheld_packs"] = [str(path) for path in withheld]
            client.open_asset_project(project)
            assert client.paint_strokes(1, second)["total"] == 3
            assert client.brush_tool(1, second)["settings"]["brush"]["alpha"] == imported["resource"]
            assert client.brush_tool(1, second)["ready"]
            capture("04-reopened-portable-alpha.png")
            export = client.export_asset(output / "export", resolution=(64, 64))
            client.wait_for_job(export["job_id"], timeout=120)
            evidence.update(alpha_import_one_revision=True, alpha_undo_unavailable=True,
                            alpha_redo_ready=True, native_save_with_alpha=True,
                            native_clear_reapply=True, embedded_alpha_survives_pack_removal=True,
                            archive_roundtrip=True, exported=True, native_mask_mark=True,
                            preset_apply_preserves_mask_target=True)
            (output / "evidence.json").write_text(json.dumps(evidence, indent=2), encoding="utf-8")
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
            export = client.export_asset(output / "headless-export", resolution=(64, 64))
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
