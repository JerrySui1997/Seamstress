"""Real main-app representative-surface acceptance through native input/SDK/CLI.

Usage: .tools/venv/Scripts/python.exe tests/surface_stack_live.py RELEASE_EXE NEW_OUT
Only this harness uses Pillow/numpy. Reconstruction, analysis, maps and rendering
run in the main Rust executable; no lab executable or Python processing is used.
The supplied executable is copied, launched hidden by NativeRun, and only that
owned editor process is closed.
"""
from pathlib import Path
import copy
import json
import os
import shutil
import sys
import time
import traceback

import numpy as np
from PIL import Image

from reconstruction_live import ROOT, NativeRun, WorkshopError, wait, digest
from functools import partial
from cli_transport import call, discover


def physical_normal_check(directory):
    """Independently decode affine height and finite differences in physical UVs.

    Rust computes normals before PNG quantization; allow that one quantization
    difference, while rejecting the width/height aspect or relief-scale mistakes
    that this integration can introduce. This is verification, not processing.
    """
    directory = Path(directory)
    meta = json.loads((directory / "metadata.json").read_text(encoding="utf8"))
    encoded = np.asarray(Image.open(directory / "height.png"), dtype=np.float64) / 65535.
    actual = np.asarray(Image.open(directory / "normal.png").convert("RGB"), dtype=np.float64) / 255.
    h, w = encoded.shape
    assert meta["normal"]["derived_from"] == "height"
    assert meta["normal"]["y"] == "positive"
    assert meta["height"]["physical_width"] == 1.
    assert abs(meta["height"]["physical_height"] - h / w) < 1e-6
    scale = meta["height"]["effective_relief_scale"]
    assert scale > 0
    periodic = meta["settings"]["analysis"]["periodic"]
    if periodic:
        dx = (np.roll(encoded, -1, 1) - np.roll(encoded, 1, 1)) * .5
        dy = (np.roll(encoded, -1, 0) - np.roll(encoded, 1, 0)) * .5
    else:
        dy, dx = np.gradient(encoded)
    vector = np.stack([-dx * w * scale, dy * w * scale, np.ones((h, w))], axis=-1)
    vector /= np.linalg.norm(vector, axis=-1, keepdims=True)
    expected = vector * .5 + .5
    error = np.abs(actual - expected)
    # RGB8 rounding plus height16 finite-difference quantization error.
    tolerance = 1. / 255. + w * scale / 65535.
    assert float(error.max()) <= tolerance + 1e-5, (directory, float(error.max()), tolerance)
    assert float(np.ptp(encoded)) > .01, "Height must contain actual geometry"
    assert float(np.ptp(actual[:, :, :2])) > .02, "Normals must contain actual slope"
    return {"size": [w, h], "max_normal_channel_error": float(error.max()),
            "tolerance": tolerance, "effective_relief_scale": scale,
            "height_offset": meta["height"]["offset"], "height_range": meta["height"]["range"]}


def expect_revision_rejection(action):
    try:
        action()
    except WorkshopError as error:
        assert "revision" in str(error).lower(), str(error)
        return str(error)
    raise AssertionError("Stale revision accepted")


def assert_json_close(actual, expected, path="settings"):
    """CLI reparses bridge JSON; tolerate decimal float round trips only."""
    if isinstance(expected, dict):
        assert actual.keys() == expected.keys(), path
        return max((assert_json_close(actual[key], value, path + "." + key)
                    for key, value in expected.items()), default=0.)
    if isinstance(expected, list):
        assert len(actual) == len(expected), path
        return max((assert_json_close(a, b, path + "[]") for a, b in zip(actual, expected)), default=0.)
    if isinstance(expected, float):
        error = abs(actual - expected)
        assert error < 1e-6, (path, actual, expected)
        return error
    assert actual == expected, (path, actual, expected)
    return 0.


class NativeControls:
    def __init__(self, client, out, evidence):
        self.c, self.out, self.evidence = client, out, evidence

    def events(self, values):
        self.c.send_input(values)
        time.sleep(.09)

    def surface(self):
        return self.c.view()["reconstruction"]["surface"]

    def rect(self, key):
        """Scroll the appropriate native panel until the actual hit target is visible."""
        if key.startswith(("action-", "layer-")):
            return self.c.view()["regions"][key]
        panel_key = "browser" if key.startswith("add-effect-") else "inspector"
        trace = []
        for attempt in range(18):
            state = self.c.view()
            rect = state["regions"].get(key)
            panel = state["regions"].get(panel_key)
            trace.append({"attempt": attempt, "rect": rect, "panel": panel})
            if rect and (not panel or panel[1] + 5 <= (rect[1] + rect[3]) / 2 <= panel[3] - 8):
                # Scrolling can keep moving after input.send returns. Require
                # several stable native rectangles before pressing a button.
                for _ in range(4):
                    time.sleep(.1)
                    fresh = self.c.view()["regions"].get(key)
                    if not fresh or max(abs(a - b) for a, b in zip(rect, fresh)) > .15:
                        break
                    rect = fresh
                else:
                    return rect
                continue
            assert panel, (key, sorted(state["regions"]))
            # On a clipped region, its layout rect tells us the direction. If it
            # has not been laid out yet, begin at the top then sweep down.
            delta = 650 if (rect and rect[1] < panel[1]) or attempt == 0 else -280
            # ScrollArea can shrink to its content width. The panel's empty
            # right half is not necessarily an interactive scrolling surface.
            self.events([{"type": "move", "x": panel[0] + min(40., (panel[2] - panel[0]) / 2),
                          "y": panel[3] - 35}, {"type": "scroll", "delta": delta}])
            # egui smooth scroll continues after the event is acknowledged.
            # Re-read hit rectangles only once it has settled.
            time.sleep(.3)
        self.evidence.setdefault("unreachable_controls", {})[key] = trace
        name = "unreachable-" + key + ".png"
        self.c.capture(name)
        wait(lambda: (self.out / name).exists(), description="unreachable control capture")
        self.evidence["screenshots"].append(name)
        raise AssertionError("Native control cannot be reached: " + key)

    def advanced(self, opened=True):
        if bool(self.surface()["advanced_open"]) != opened:
            self.click("reconstruction-advanced")
        wait(lambda: bool(self.surface()["advanced_open"]) == opened,
             description="native Advanced disclosure")

    def click_point(self, x, y):
        self.events([{"type": "move", "x": x, "y": y},
                     {"type": "button", "button": "primary", "pressed": True, "x": x, "y": y}])
        self.events([{"type": "button", "button": "primary", "pressed": False, "x": x, "y": y}])

    def click(self, key):
        r = self.rect(key)
        self.click_point((r[0] + r[2]) / 2, (r[1] + r[3]) / 2)

    def drag(self, key, dx=18., dy=0., fx=.5, fy=.5):
        r = self.rect(key)
        x, y = r[0] + (r[2] - r[0]) * fx, r[1] + (r[3] - r[1]) * fy
        self.events([{"type": "move", "x": x, "y": y},
                     {"type": "button", "button": "primary", "pressed": True, "x": x, "y": y}])
        self.events([{"type": "move", "x": x + dx / 2, "y": y + dy / 2}])
        self.events([{"type": "move", "x": x + dx, "y": y + dy}])
        self.events([{"type": "button", "button": "primary", "pressed": False,
                      "x": x + dx, "y": y + dy}])

    def capture(self, name):
        self.c.capture(name + ".png")
        path = self.out / (name + ".png")
        wait(lambda: path.exists(), description="native capture " + name)
        self.evidence["screenshots"].append(name + ".png")

    def channel(self, channel):
        key = "surface-clay-preview" if channel == "clay" else "reconstruction-channel-" + channel
        for _ in range(3):
            self.click(key)
            time.sleep(.2)
            if self.c.view()["reconstruction"]["channel"] == channel:
                return
        raise AssertionError("Native channel click did not select " + channel)


def main(exe, out):
    out = Path(out).resolve()
    out.mkdir(parents=True, exist_ok=False)
    own_exe = out / "native-surface-stack-test.exe"
    shutil.copy2(Path(exe).resolve(), own_exe)
    evidence = {"success": False, "checks": {}, "screenshots": [],
                "executable_sha256": digest(own_exe), "limitations": [
                    "Integration acceptance does not establish improved artistic geometry.",
                    "Roof segmentation and height/crown/front/back interpretation remain assumptions.",
                    "This machine only; no 8 GB compatibility or measured 4K budget claim.",
                    "Python/numpy/Pillow are acceptance dependencies only; processing is native Rust CPU."]}
    # Scope configuration/cache to this harness and its children. NativeRun and
    # McpRun inherit these variables; neither the user's environment nor global
    # preferences are changed. Restore the process values even on failure.
    saved_environment = {key: os.environ.get(key) for key in ("APPDATA", "LOCALAPPDATA")}
    isolated_environment = {"APPDATA": out / "app-environment/roaming",
                            "LOCALAPPDATA": out / "app-environment/local"}
    for key, directory in isolated_environment.items():
        directory.mkdir(parents=True, exist_ok=True)
        os.environ[key] = str(directory)
    evidence["app_environment"] = {"scope": "harness process and its child processes only",
                                    "fresh_preferences": True,
                                    **{key: str(value) for key, value in isolated_environment.items()}}
    native = None
    try:
        pixels = np.empty((96, 128, 3), dtype=np.uint8)
        pixels[:, :64] = [75, 85, 95]
        pixels[:, 64:] = [195, 150, 95]
        Image.fromarray(pixels).save(out / "fixture.png")
        source_hash = digest(out / "fixture.png")
        roof_source = ROOT / "assets/kit/Roof.png"
        assert roof_source.exists()
        roof_hash = digest(roof_source)
        shutil.copy2(roof_source, out / "Roof.png")
        native = NativeRun(own_exe, out, "first")
        c = native.client
        ui = NativeControls(c, out, evidence)
        c.import_source("fixture.png")
        for layer in c.project()["layers"]:
            c.remove_layer(layer["id"])
        c.wait_for_render()
        c.set_view(window_size=[1700, 1200], browser=True, category=1, inspector=0,
                   mode="split", target="layer", shape="relief", lighting=0,
                   yaw=.65, pitch=.38, normal_strength=1, height_strength=.015, tiling=1, repeat=1)
        # Creation is through the actual main native Add Effect control.
        ui.click("add-effect-8")
        first = wait(lambda: c.project()["reconstruction"].get("layer_id"), description="native surface layer")
        initial_surface = copy.deepcopy(c.reconstruction(first)["settings"]["surface"])
        assert initial_surface is not None
        assert initial_surface.get("representative_id") is None and initial_surface.get("prototype") is None
        wait(lambda: ui.surface()["mode"] == "representative", description="surface inspector")
        c.wait_for_material(layer_id=first)
        settings = copy.deepcopy(c.reconstruction(first)["settings"])
        settings["analysis"].update(family="masonry", periodic=False, min_region_area=1,
                                     seeds=[{"x": 24, "y": 48, "id": 1}, {"x": 104, "y": 48, "id": 2}])
        settings["relief_scale"] = .08
        c.analyze_material(settings, first)
        first_summary = c.wait_for_material(layer_id=first)
        assert first_summary["region_count"] == 2, first_summary
        assert first_summary["metrics"]["surface"]["representative_id"] in (1, 2)
        first_graph = copy.deepcopy(first_summary["regions"])
        initial_settings = copy.deepcopy(first_summary["settings"])
        evidence["checks"]["native_add_effect_automatic_cpu_maps"] = True

        # The representative selector changes only a layer draft until Apply.
        ui.advanced()
        ui.click("surface-representative")
        ui.click("surface-representative-2")
        assert ui.surface()["draft"]["representative_id"] == 2
        assert c.reconstruction(first)["settings"] == initial_settings
        ui.click("surface-apply")
        c.wait_for_material(layer_id=first)
        assert c.reconstruction(first)["metrics"]["surface"]["representative_id"] == 2
        accepted_auto = copy.deepcopy(c.reconstruction(first)["settings"])
        c.export_material("auto-first")
        accepted_height = digest(out / "auto-first/height.png")
        baseline_revision = c.project()["revision"]

        controls = [("surface-profile", {"dx": 0., "dy": -22., "fx": .33, "fy": .5}),
                    ("surface-control-1-1", {"dx": 23.}),
                    ("surface-depth-gain", {"dx": 20., "fx": .22}),
                    ("surface-edge-width", {"dx": 12., "fx": .22}),
                    ("surface-thickness", {"dx": 12., "fx": .22}),
                    ("surface-front-rise", {"dx": 15., "fx": .22})]
        ui.advanced()
        for key, motion in controls:
            before = copy.deepcopy(ui.surface()["draft"])
            ui.drag(key, **motion)
            after = ui.surface()["draft"]
            assert before != after, "Native control did not change its draft: " + key
            assert c.reconstruction(first)["settings"] == accepted_auto, key
        assert ui.surface()["dirty"]
        assert c.project()["revision"] == baseline_revision, "Unsaved controls changed document revision"
        c.export_material("draft-unapplied")
        assert digest(out / "draft-unapplied/height.png") == accepted_height
        ui.capture("01-native-unapplied-patch")
        ui.click("surface-apply")
        c.wait_for_material(layer_id=first)
        authored = copy.deepcopy(c.reconstruction(first)["settings"])
        assert authored["surface"]["prototype"] is not None
        assert c.reconstruction(first)["regions"] == first_graph
        assert c.reconstruction(first)["metrics"]["surface"]["automatic"] != authored["surface"]["prototype"]
        c.export_material("manual-first")
        assert digest(out / "manual-first/height.png") != accepted_height
        evidence["checks"]["native_representative_profile_patch_scalars_draft_apply_ids"] = True

        # One native Undo reverts one Apply; Redo restores the complete patch.
        ui.click("action-undo")
        c.wait_for_render()
        assert c.reconstruction(first)["settings"] == accepted_auto
        ui.click("action-redo")
        c.wait_for_material(layer_id=first)
        assert c.reconstruction(first)["settings"] == authored
        # Reset is also a draft until explicitly applied.
        ui.click("surface-reset")
        assert ui.surface()["draft"].get("prototype") is None
        assert c.reconstruction(first)["settings"] == authored
        ui.click("surface-apply")
        c.wait_for_material(layer_id=first)
        assert c.reconstruction(first)["settings"]["surface"].get("prototype") is None
        c.export_material("reset-first")
        assert digest(out / "reset-first/height.png") == accepted_height
        evidence["checks"]["native_undo_redo_reset_auto_maps"] = True

        # Independent second layer authored through the regular SDK helper.
        c.set_reconstruction(authored, first)
        c.wait_for_material(layer_id=first)
        second_settings = copy.deepcopy(authored)
        second_settings["surface"]["representative_id"] = 1
        second_settings["surface"]["prototype"]["depth_gain"] = .57
        second_settings["surface"]["prototype"]["control"][0][1] += .08
        second = c.add_surface_reconstruction(second_settings, "Second representative surface")["selected_layer"]
        c.wait_for_material(layer_id=second)
        assert first != second
        assert c.reconstruction(first)["settings"] == authored
        assert c.reconstruction(first)["regions"] == first_graph
        assert c.reconstruction(second)["settings"]["surface"] != authored["surface"]
        c.edit_region({"type": "region", "id": 1, "name": "Second independent piece"}, second)
        c.wait_for_material(layer_id=second)
        assert c.reconstruction(first)["regions"] == first_graph
        second_graph = copy.deepcopy(c.reconstruction(second)["regions"])
        evidence["checks"]["sdk_two_independent_layers_patch_settings_and_ids"] = True

        # Both the SDK and one-shot CLI enforce revision-guarded settings.
        old_revision = c.project()["revision"]
        changed = copy.deepcopy(c.reconstruction(second)["settings"])
        changed["surface"]["prototype"]["depth_gain"] = .81
        c.set_reconstruction(changed, second)
        c.wait_for_material(layer_id=second)
        changed = copy.deepcopy(c.reconstruction(second)["settings"])
        evidence["sdk_stored_depth_gain"] = changed["surface"]["prototype"]["depth_gain"]
        assert abs(evidence["sdk_stored_depth_gain"] - .81) < 1e-6
        evidence["sdk_stale_error"] = expect_revision_rejection(lambda: c.call(
            "reconstruction.settings", expected_revision=old_revision, layer_id=second, settings=second_settings))
        assert c.reconstruction(second)["settings"] == changed
        cli = partial(call, own_exe, native.session)
        fields = discover(own_exe, native.session, "explain", "reconstruction.settings", "--field", "layer_id")
        assert "layer_id" in fields["routes"][0]["fields"]
        cli_settings = copy.deepcopy(changed)
        cli_settings["surface"]["prototype"]["thickness"] = .065
        cli("reconstruction.settings", expected_revision=c.project()["revision"],
                 layer_id=second, settings=cli_settings)
        c.wait_for_material(layer_id=second)
        cli_settings = copy.deepcopy(c.reconstruction(second)["settings"])
        evidence["cli_stored_thickness"] = cli_settings["surface"]["prototype"]["thickness"]
        assert abs(evidence["cli_stored_thickness"] - .065) < 1e-6
        evidence["cli_stale_error"] = expect_revision_rejection(lambda: cli("reconstruction.settings", expected_revision=old_revision, layer_id=second, settings=changed))
        evidence["cli_sdk_settings_max_numeric_delta"] = assert_json_close(
            cli("reconstruction.get", layer_id=second)["settings"], cli_settings)
        assert c.reconstruction(first)["settings"] == authored
        assert c.reconstruction(first)["regions"] == first_graph
        assert c.reconstruction(second)["regions"] == second_graph
        evidence["checks"]["sdk_cli_atomic_stale_revision_targeted_settings"] = True

        # The SDK accepts wider values than native comfort ranges. Merely
        # opening the inspector must preserve those settings and its clean draft.
        c.set_view(inspector=1)
        broad = copy.deepcopy(cli_settings)
        broad["surface"]["prototype"].update(depth_gain=4., edge_width=.4, thickness=.4)
        broad["surface"]["prototype"]["control"][0] = [-1.1] * 4
        broad["surface"]["prototype"]["control"][3] = [1.2] * 4
        c.set_reconstruction(broad, second)
        c.wait_for_material(layer_id=second)
        broad_accepted = copy.deepcopy(c.reconstruction(second)["settings"])
        c.set_view(inspector=0)
        time.sleep(.6)
        assert not ui.surface()["dirty"], "Opening inspector clamped valid broad SDK patch"
        assert c.reconstruction(second)["settings"] == broad_accepted
        assert_json_close(ui.surface()["draft"], broad_accepted["surface"])
        evidence["checks"]["broad_valid_sdk_patch_inspector_has_no_passive_clamping"] = True
        c.set_reconstruction(cli_settings, second)
        c.wait_for_material(layer_id=second)

        # Changing upstream geometry makes the accepted branch stale without
        # silently discarding its patch or reassigning IDs.
        crop = c.add_layer("Temporary upstream crop", {"type": "crop", "rect": [0, 0, 112, 80]})["selected_layer"]
        c.move_layer(crop, 0)
        c.wait_for_render()
        wait(lambda: c.reconstruction(first)["stale"] and c.reconstruction(second)["stale"],
             description="both independent inputs stale")
        for layer, settings_expected, graph_expected in ((first, authored, first_graph),
                                                         (second, cli_settings, second_graph)):
            assert c.reconstruction(layer)["settings"] == settings_expected
            assert c.reconstruction(layer)["regions"] == graph_expected
        c.remove_layer(crop)
        c.wait_for_render(); c.wait_for_material(layer_id=second)
        assert not c.reconstruction(first)["stale"] and not c.reconstruction(second)["stale"]
        evidence["checks"]["source_staleness_preserves_patches_and_ids"] = True

        c.select_reconstruction(second)
        c.set_view(browser=False, mode="split", target="layer", inspector=0, shape="relief", lighting=0)
        ui.channel("clay")
        ui.capture("02-native-independent-surface")
        c.add_layer("Downstream physical-map crop", {"type": "crop", "rect": [8, 8, 120, 86]})
        c.wait_for_render()
        c.export_material("portable-before")
        evidence["physical_normals_non_square"] = physical_normal_check(out / "portable-before")
        assert evidence["physical_normals_non_square"]["size"] == [112, 78]
        evidence["checks"]["downstream_crop_preserves_physical_height_normal_agreement"] = True
        c.save_project("portable-surfaces.json")
        portable = json.loads((out / "portable-surfaces.json").read_text(encoding="utf8"))
        assert portable["version"] == 3
        nodes = [l for l in portable["layers"] if l["operation"]["type"] == "reconstruction"]
        assert len(nodes) == 2
        assert all(l["operation"]["settings"]["surface"]["prototype"] for l in nodes)
        assert digest(out / "fixture.png") == source_hash
        native.close(); native = None
        (out / "fixture.png").rename(out / "fixture.original.png")
        native = NativeRun(own_exe, out, "reopened")
        c = native.client
        ui = NativeControls(c, out, evidence)
        c.open_project("portable-surfaces.json")
        c.wait_for_render(); c.wait_for_material(layer_id=second)
        c.export_material("portable-after")
        paired = ("colour.png", "height.png", "lines.png", "ink.png", "confidence.png", "repair_mask.png", "labels.bin")
        for name in paired:
            assert (out / "portable-before" / name).read_bytes() == (out / "portable-after" / name).read_bytes(), name
        # Reload derives normals from quantized height, so exact RGB8 bytes may
        # differ by one; verify the common physical field rather than requiring
        # accidental pre-quantization byte equality.
        a = np.asarray(Image.open(out / "portable-before/normal.png"), dtype=np.int16)
        b = np.asarray(Image.open(out / "portable-after/normal.png"), dtype=np.int16)
        evidence["reload_normal_max_rgb8_delta"] = int(np.abs(a - b).max())
        assert evidence["reload_normal_max_rgb8_delta"] <= 1
        evidence["physical_normals_after_reload"] = physical_normal_check(out / "portable-after")
        assert c.reconstruction(first)["settings"] == authored
        assert c.reconstruction(second)["settings"] == cli_settings
        assert c.reconstruction(first)["regions"] == first_graph
        assert c.reconstruction(second)["regions"] == second_graph
        evidence["checks"]["fresh_process_offline_portable_patches_maps_physical_normals"] = True

        # Real kit Roof uses actual main app analysis, not supplied labels/truth.
        for layer in c.project()["layers"]:
            c.remove_layer(layer["id"])
        c.import_source("Roof.png"); c.wait_for_render()
        roof = c.add_surface_reconstruction({"analysis": {"family": "roof", "periodic": True},
                                              "relief_scale": .08}, "Roof representative surface")["selected_layer"]
        roof_summary = c.wait_for_material(timeout=120, layer_id=roof)
        assert roof_summary["metrics"]["surface"]["evidence"]
        evidence["roof"] = {"size": roof_summary["size"], "region_count": roof_summary["region_count"],
                            "surface": roof_summary["metrics"]["surface"]}
        c.set_view(window_size=[1700, 1200], browser=False, mode="split", target="layer", inspector=0,
                   shape="relief", lighting=0, light_angle=-.65, yaw=.65, pitch=.4,
                   normal_strength=1, height_strength=.015, tiling=1, repeat=1)
        wait(lambda: c.view()["reconstruction"]["display_ready"], description="Roof native display")
        ui.channel("clay")
        ui.capture("03-roof-native-neutral-clay")
        ui.channel("ids")
        ui.capture("04-roof-native-piece-ids")
        ui.channel("normal")
        ui.capture("05-roof-native-normals")
        c.export_material("roof-material")
        evidence["physical_normals_roof"] = physical_normal_check(out / "roof-material")
        c.save_project("Roof-surface.json")
        assert digest(roof_source) == roof_hash and digest(out / "Roof.png") == roof_hash
        evidence["checks"]["real_roof_main_app_neutral_clay_ids_normal_export_immutable_source"] = True
        evidence["success"] = True
    except Exception:
        evidence["error"] = traceback.format_exc()
        raise
    finally:
        if native is not None:
            native.close()
        for key, value in saved_environment.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        own_exe.unlink(missing_ok=True)
        (out / "verification.json").write_text(json.dumps(evidence, indent=2), encoding="utf8")
    print(json.dumps(evidence, indent=2))


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
