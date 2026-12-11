"""Native Reconstruction UX acceptance, using the optimized main executable.

Usage: .tools/venv/Scripts/python.exe tests/reconstruction_ux_live.py EXE NEW_OUT
No image processing is implemented here: numpy/Pillow only create a fixture,
decode exported maps, and measure screenshots produced by the native editor.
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

from reconstruction_live import ROOT, NativeRun, wait, digest
from surface_stack_live import (NativeControls, assert_json_close,
                                expect_revision_rejection, physical_normal_check)
from functools import partial
from cli_transport import call


MAPS = ("colour.png", "height.png", "normal.png", "lines.png", "ink.png",
        "confidence.png", "repair_mask.png", "labels.bin")
BASIC = ("surface-relief-amount", "surface-roundness", "surface-edge-softness",
         "surface-reset", "surface-apply", "surface-revert", "surface-clay-preview",
         "surface-material-preview", "surface-compare-saved", "surface-compare-draft")


def map_hashes(directory):
    return {name: digest(Path(directory) / name) for name in MAPS}


def saved_layers(path):
    """Inspect accepted operations without including embedded data in reports."""
    return json.loads(Path(path).read_text(encoding="utf8"))["layers"]


class UxControls(NativeControls):
    def preview(self):
        return self.c.view()["reconstruction"]["live_preview"]

    def ready(self):
        value = wait(lambda: (v if (v := self.preview())["state"] == "ready" else None),
                     timeout=60, description="bounded real CPU draft preview")
        assert value.get("error") is None, value
        assert value["size"] and max(value["size"]) <= 1024, value
        assert value["layer_id"] == self.c.view()["reconstruction"]["layer_id"], value
        assert value["request_id"] is not None, value
        return value

    def capture(self, name, channel="clay", preview=False, compare_saved=False, select_channel=True):
        # Check actual displayed channel/maps immediately before capture. A
        # screenshot's filename alone does not establish what the app rendered.
        if select_channel:
            self.channel(channel)
        live_display = preview and not compare_saved
        state = wait(lambda: (v if ((r := (v := self.c.view())["reconstruction"])["display_ready"]
                                    and r["display_is_live"] == live_display) else None),
                     description="native Reconstruction map display")
        reconstruction = state["reconstruction"]
        assert reconstruction["channel"] == channel
        live = reconstruction["live_preview"]
        assert bool(live["compare_saved"]) == compare_saved, live
        if preview:
            assert live["state"] == "ready" and live["size"]
        if live_display:
            assert reconstruction["display_size"] == live["size"]
        summary = self.c.reconstruction(reconstruction["layer_id"])
        assert summary["size"] and summary["metrics"], summary
        self.evidence.setdefault("capture_readback", {})[name] = {
            "channel": channel, "accepted_size": summary["size"],
            "display_size": reconstruction["display_size"], "live_preview": live,
            "display_is_live": reconstruction["display_is_live"],
            "surface_dirty": reconstruction["surface"]["dirty"],
            "advanced_open": reconstruction["surface"]["advanced_open"],
            "material_canvas": state["regions"].get("material-canvas"),
            "window_size": state["settings"]["viewport_size"],
        }
        super().capture(name)
        captured = np.asarray(Image.open(self.out / (name + ".png")).convert("RGB"))
        self.evidence["capture_readback"][name]["png_size"] = [captured.shape[1], captured.shape[0]]
        return captured

    def small_window(self):
        """Check actual logical window size before any inspector scrolling."""
        self.c.set_view(window_size=[1280, 768])
        wait(lambda: self.c.view()["settings"]["viewport_size"] == [1280., 768.],
             description="1280x768 logical native viewport")
        time.sleep(.35)
        state = self.c.view()
        regions = state["regions"]
        panel = regions["inspector"]

        def contained(rect, outer):
            return (rect[0] >= outer[0] - .5 and rect[1] >= outer[1] - .5 and
                    rect[2] <= outer[2] + .5 and rect[3] <= outer[3] + .5)

        def overlap(a, b):
            return (min(a[2], b[2]) > max(a[0], b[0]) + .5 and
                    min(a[3], b[3]) > max(a[1], b[1]) + .5)

        required = ("surface-relief-amount", "surface-roundness", "surface-edge-softness",
                    "surface-apply", "surface-revert")
        controls = {key: regions[key] for key in required}
        for key, rect in controls.items():
            assert contained(rect, panel), ("Basic control clipped at initial scroll", key, rect, panel)
            for other in ("material-canvas", "texture-canvas", "stack"):
                assert not overlap(rect, regions[other]), ("Control overlaps " + other, key)
        for index, key in enumerate(required):
            for other in required[index + 1:]:
                assert not overlap(controls[key], controls[other]), (key, other)
        assert all("inspector-tab-" + str(index) in regions for index in range(3))
        assert "inspector-tab-3" not in regions
        advanced_visible = contained(regions["reconstruction-advanced"], panel)
        self.evidence["small_window"] = {
            "logical_size": state["settings"]["viewport_size"],
            "basic_controls_visible_at_initial_scroll": True,
            "controls": controls, "inspector": panel,
            "material_canvas": regions["material-canvas"], "stack": regions["stack"],
            "advanced_visible_at_initial_scroll": advanced_visible,
            "advanced_required_scroll": not advanced_visible,
        }
        self.capture("00a-small-window-default", select_channel=False)
        self.advanced()
        self.rect("surface-representative")
        self.capture("00b-small-window-advanced", select_channel=False)
        self.advanced(False)
        self.evidence["checks"]["actual_1280x768_window_basic_layout_advanced_reachable"] = True
        self.c.set_view(window_size=[1700, 1200])
        wait(lambda: self.c.view()["settings"]["viewport_size"] == [1700., 1200.],
             description="restore detailed native viewport")
        self.rect("surface-relief-amount")

    def clay_delta(self, a, b, capture_name):
        info = self.evidence["capture_readback"][capture_name]
        rect = info["material_canvas"]
        assert rect, "Material canvas region missing"
        window = info["window_size"]
        # Native input uses logical points; captures may use scaled pixels.
        sx, sy = b.shape[1] / window[0], b.shape[0] / window[1]
        x0, y0, x1, y1 = [round(v * (sx if i % 2 == 0 else sy))
                          for i, v in enumerate(rect)]
        assert a.shape == b.shape
        delta = float(np.abs(a[y0:y1, x0:x1].astype(float) -
                             b[y0:y1, x0:x1].astype(float)).mean())
        assert delta > .05, ("Draft did not visibly change the material canvas", delta)
        return delta

    def retained_inspector_preview(self, compare_saved=False):
        """Native tabs change controls while retaining the selected output frame."""
        before = copy.deepcopy(self.surface()["draft"])
        revision = self.c.project()["revision"]
        self.click("inspector-tab-1")
        wait(lambda: self.c.view()["reconstruction"]["display_ready"],
             description="Material preview retains displayed reconstruction")
        assert "reconstruction-canvas" not in self.c.view()["regions"], "ID painting active in Material preview"
        prefix = "05b-saved" if compare_saved else "04b-live"
        before_light = self.capture(prefix + "-lighting-controls", preview=True,
                                    compare_saved=compare_saved, select_channel=False)
        # view.set controls the same persisted viewing field as the native light
        # slider; the inspector switch itself is actual native pointer input.
        self.c.set_view(light_angle=1.1)
        after_light = self.capture(prefix + "-rotated-light", preview=True,
                                   compare_saved=compare_saved, select_channel=False)
        self.evidence[prefix + "_lighting_mean_pixel_delta"] = self.clay_delta(
            before_light, after_light, prefix + "-rotated-light")
        self.click("inspector-tab-2")
        self.capture(prefix + "-image-issues", preview=True,
                     compare_saved=compare_saved, select_channel=False)
        assert "reconstruction-canvas" not in self.c.view()["regions"], "ID painting active in Image issues"
        self.c.set_view(light_angle=-.65)
        self.click("inspector-tab-0")
        assert self.surface()["draft"] == before
        assert self.c.project()["revision"] == revision


def main(exe, out, small_window_only=False):
    out = Path(out).resolve()
    out.mkdir(parents=True, exist_ok=False)
    own_exe = out / "native-reconstruction-ux.exe"
    shutil.copy2(Path(exe).resolve(), own_exe)
    evidence = {"success": False, "checks": {}, "screenshots": [],
                "executable_sha256": digest(own_exe), "limitations": [
                    "Native CPU/GPU behavior on this machine only; no 8 GB or 4K performance claim.",
                    "Roof reconstruction remains an editable assumption, not recovered ground truth.",
                    "Visual acceptance requires inspecting the retained native captures.",
                    "Pillow/numpy are test dependencies only; native Rust computes all reconstruction maps."]}
    previous_environment = {key: os.environ.get(key) for key in ("APPDATA", "LOCALAPPDATA")}
    for key, leaf in (("APPDATA", "roaming"), ("LOCALAPPDATA", "local")):
        directory = out / "app-environment" / leaf
        directory.mkdir(parents=True, exist_ok=True)
        os.environ[key] = str(directory)
    evidence["app_environment"] = {key: os.environ[key] for key in previous_environment}
    native = None
    try:
        # Large enough to exercise the preview bound, with a non-square aspect.
        pixels = np.empty((768, 1280, 3), dtype=np.uint8)
        pixels[:, :640] = [75, 85, 95]
        pixels[:, 640:] = [195, 150, 95]
        Image.fromarray(pixels).save(out / "fixture.png")
        source_hash = digest(out / "fixture.png")
        roof_source = ROOT / "assets/kit/Roof.png"
        roof_hash = digest(roof_source)
        shutil.copy2(roof_source, out / "Roof.png")
        native = NativeRun(own_exe, out, "first")
        c = native.client
        ui = UxControls(c, out, evidence)
        assert c.view()["gpu_available"] and c.view()["gpu_error"] is None
        evidence["gpu_device"] = c.view()["gpu_device"]
        c.import_source("fixture.png")
        for layer in c.project()["layers"]:
            c.remove_layer(layer["id"])
        c.wait_for_render()
        c.set_view(window_size=[1700, 1200], browser=True, category=1, inspector=0,
                   mode="split", target="layer", shape="relief", lighting=0,
                   light_angle=-.65, yaw=.65, pitch=.38, normal_strength=1,
                   height_strength=.015, tiling=1, repeat=1)
        wait(lambda: "add-effect-8" in c.view()["regions"], description="single effect browser")
        assert "add-effect-9" not in c.view()["regions"], "Duplicate Reconstruction effect exposed"
        ui.click("add-effect-8")
        first = wait(lambda: c.project()["reconstruction"].get("layer_id"),
                     description="native Reconstruction creation")
        c.wait_for_material(layer_id=first)
        wait(lambda: ui.surface()["basic_ready"], description="ordinary Reconstruction controls")
        assert not ui.surface()["advanced_open"]
        regions = c.view()["regions"]
        assert all(key in regions for key in BASIC), sorted(regions)
        assert "surface-mode-legacy" not in regions
        assert "surface-representative" not in regions
        assert "surface-profile" not in regions
        assert "surface-control-1-1" not in regions
        # Native creation defaults to the shape-visible neutral clay view.
        assert c.view()["reconstruction"]["channel"] == "clay"
        ui.capture("01-default-simple-non-square")
        ui.small_window()
        if small_window_only:
            evidence["success"] = True
            return
        ui.advanced()
        assert "surface-representative" in c.view()["regions"]
        ui.capture("02-advanced-non-square")
        ui.advanced(False)
        evidence["checks"]["single_native_effect_layer_properties_default_simple_advanced"] = True

        settings = copy.deepcopy(c.reconstruction(first)["settings"])
        settings["analysis"].update(family="masonry", periodic=False, min_region_area=1,
            seeds=[{"x": 320, "y": 384, "id": 1}, {"x": 960, "y": 384, "id": 2}])
        settings["relief_scale"] = .08
        c.analyze_material(settings, first)
        initial = c.wait_for_material(layer_id=first)
        assert initial["region_count"] == 2
        accepted = copy.deepcopy(initial["settings"])
        graph = copy.deepcopy(initial["regions"])
        c.export_material("accepted-before")
        baseline_maps = map_hashes(out / "accepted-before")
        c.save_project("accepted-before.json")
        baseline_layers = saved_layers(out / "accepted-before.json")
        revision = c.project()["revision"]
        baseline_clay = ui.capture("03-saved-neutral-clay-non-square")
        for key in ("surface-relief-amount", "surface-roundness", "surface-edge-softness"):
            before = copy.deepcopy(ui.surface()["draft"])
            ui.drag(key, dx=28., fx=.25)
            assert ui.surface()["draft"] != before, key
            assert c.project()["revision"] == revision
            assert c.reconstruction(first)["settings"] == accepted
        preview = ui.ready()
        assert preview["size"][0] < initial["size"][0], preview
        assert abs(preview["size"][1] / preview["size"][0] - 768 / 1280) < .003
        drafted = copy.deepcopy(ui.surface()["draft"])
        assert drafted["prototype"] is not None
        tweaked = ui.capture("04-tweaked-neutral-clay-non-square", preview=True)
        evidence["non_square_clay_mean_pixel_delta"] = ui.clay_delta(
            baseline_clay, tweaked, "04-tweaked-neutral-clay-non-square")
        c.export_material("draft-unapplied")
        assert map_hashes(out / "draft-unapplied") == baseline_maps
        c.save_project("draft-unapplied.json")
        assert saved_layers(out / "draft-unapplied.json") == baseline_layers
        assert c.project()["revision"] == revision
        evidence["checks"]["real_bounded_draft_preview_without_document_revision_save_export_mutation"] = True
        ui.retained_inspector_preview()
        c.export_material("draft-lighting-unapplied")
        assert map_hashes(out / "draft-lighting-unapplied") == baseline_maps

        ui.click("surface-compare-saved")
        wait(lambda: ui.preview()["compare_saved"], description="saved comparison")
        ui.capture("05-saved-comparison-non-square", preview=True, compare_saved=True)
        ui.retained_inspector_preview(compare_saved=True)
        evidence["checks"]["live_saved_preview_retained_through_lighting_diagnostics_tabs"] = True
        assert ui.surface()["draft"] == drafted
        ui.click("surface-compare-draft")
        wait(lambda: not ui.preview()["compare_saved"], description="draft comparison")
        ui.ready()
        ui.click("surface-revert")
        wait(lambda: not ui.surface()["dirty"] and ui.preview()["state"] == "idle",
             description="Revert clears draft preview")
        assert_json_close(ui.surface()["draft"], accepted["surface"])
        assert c.project()["revision"] == revision
        evidence["checks"]["saved_comparison_and_revert_leave_accepted_unchanged"] = True

        ui.drag("surface-roundness", dx=35., fx=.3)
        ui.ready()
        authored_draft = copy.deepcopy(ui.surface()["draft"])
        ui.click("surface-apply")
        c.wait_for_material(layer_id=first)
        authored = copy.deepcopy(c.reconstruction(first)["settings"])
        assert_json_close(authored["surface"], authored_draft)
        assert c.reconstruction(first)["regions"] == graph
        wait(lambda: ui.preview()["state"] == "idle", description="Apply clears draft preview")
        c.export_material("accepted-authored")
        assert digest(out / "accepted-authored/height.png") != baseline_maps["height.png"]
        ui.click("action-undo")
        c.wait_for_render()
        assert c.reconstruction(first)["settings"] == accepted
        ui.click("action-redo")
        c.wait_for_material(layer_id=first)
        assert c.reconstruction(first)["settings"] == authored
        ui.click("surface-reset")
        assert ui.surface()["draft"].get("prototype") is None
        assert c.reconstruction(first)["settings"] == authored
        ui.click("surface-apply")
        c.wait_for_material(layer_id=first)
        c.export_material("accepted-reset")
        assert digest(out / "accepted-reset/height.png") == baseline_maps["height.png"]
        evidence["checks"]["apply_one_undo_redo_and_reset_shape_draft_then_apply"] = True

        # Layer switching and upstream invalidation must hide the old draft.
        c.set_reconstruction(authored, first)
        c.wait_for_material(layer_id=first)
        second_settings = copy.deepcopy(authored)
        second_settings["surface"]["representative_id"] = 2
        second_settings["surface"]["prototype"]["depth_gain"] = .57
        second = c.add_surface_reconstruction(second_settings, "Independent Reconstruction")["selected_layer"]
        c.wait_for_material(layer_id=second)
        second_accepted = copy.deepcopy(c.reconstruction(second)["settings"])
        c.select_reconstruction(first)
        ui.drag("surface-roundness", dx=24., fx=.25)
        ui.ready()
        c.select_reconstruction(second)
        wait(lambda: ui.preview()["state"] == "idle", description="layer switch clears preview")
        assert not ui.surface()["dirty"]
        assert c.reconstruction(first)["settings"] == authored
        assert c.reconstruction(second)["settings"] == second_accepted
        ui.drag("surface-edge-softness", dx=30., fx=.2)
        ui.ready()
        crop = c.add_layer("Upstream invalidation", {"type": "crop", "rect": [0, 0, 1200, 700]})["selected_layer"]
        c.move_layer(crop, 0)
        c.wait_for_render()
        wait(lambda: c.reconstruction(first)["stale"] and c.reconstruction(second)["stale"],
             description="both inputs become stale")
        assert ui.preview()["state"] != "ready"
        assert c.reconstruction(first)["settings"] == authored
        assert c.reconstruction(first)["regions"] == graph
        assert c.reconstruction(second)["settings"] == second_accepted
        c.remove_layer(crop)
        c.wait_for_render()
        c.wait_for_material(layer_id=second)
        c.select_reconstruction(second)
        ui.click("surface-revert")
        evidence["checks"]["independent_layers_and_upstream_stale_preview_guard"] = True

        old_revision = c.project()["revision"]
        changed = copy.deepcopy(second_accepted)
        changed["surface"]["prototype"]["thickness"] = .065
        c.set_reconstruction(changed, second)
        c.wait_for_material(layer_id=second)
        stored = copy.deepcopy(c.reconstruction(second)["settings"])
        assert abs(stored["surface"]["prototype"]["thickness"] - .065) < 1e-6
        evidence["sdk_stale_error"] = expect_revision_rejection(lambda: c.call(
            "reconstruction.settings", expected_revision=old_revision, layer_id=second, settings=second_accepted))
        cli = partial(call, own_exe, native.session)
        evidence["cli_stale_error"] = expect_revision_rejection(lambda: cli("reconstruction.settings", expected_revision=old_revision, layer_id=second, settings=second_accepted))
        assert_json_close(cli("reconstruction.get", layer_id=second)["settings"], stored)
        evidence["checks"]["sdk_cli_targeted_revision_guards_and_f32_readback"] = True

        c.export_material("portable-before")
        evidence["physical_normals_non_square"] = physical_normal_check(out / "portable-before")
        c.save_project("portable.json")
        assert digest(out / "fixture.png") == source_hash
        native.close(); native = None
        (out / "fixture.png").rename(out / "fixture.original.png")
        native = NativeRun(own_exe, out, "reopened")
        c = native.client
        ui = UxControls(c, out, evidence)
        c.open_project("portable.json")
        c.wait_for_render(); c.wait_for_material(layer_id=second)
        c.export_material("portable-after")
        for name in MAPS:
            if name != "normal.png":
                assert digest(out / "portable-before" / name) == digest(out / "portable-after" / name), name
        before = np.asarray(Image.open(out / "portable-before/normal.png"), dtype=np.int16)
        after = np.asarray(Image.open(out / "portable-after/normal.png"), dtype=np.int16)
        evidence["reload_normal_max_rgb8_delta"] = int(np.abs(before - after).max())
        assert evidence["reload_normal_max_rgb8_delta"] <= 1
        evidence["physical_normals_reloaded"] = physical_normal_check(out / "portable-after")
        assert c.reconstruction(first)["settings"] == authored
        assert c.reconstruction(second)["settings"] == stored
        evidence["checks"]["portable_accepted_maps_without_source_and_physical_normals"] = True

        for layer in c.project()["layers"]:
            c.remove_layer(layer["id"])
        c.import_source("Roof.png")
        c.wait_for_render()
        c.set_view(window_size=[1700, 1200], browser=True, category=1, inspector=0)
        ui.click("add-effect-8")
        roof = wait(lambda: c.project()["reconstruction"].get("layer_id"), description="Roof native effect")
        c.wait_for_material(layer_id=roof)
        settings = copy.deepcopy(c.reconstruction(roof)["settings"])
        settings["analysis"].update(family="roof", periodic=True)
        settings["relief_scale"] = .08
        c.analyze_material(settings, roof)
        roof_summary = c.wait_for_material(layer_id=roof)
        evidence["roof"] = {"size": roof_summary["size"], "region_count": roof_summary["region_count"],
                            "surface": roof_summary["metrics"]["surface"]}
        c.set_view(browser=False, mode="split", target="layer", inspector=0, shape="relief", lighting=0,
                   light_angle=-.65, yaw=.65, pitch=.4, normal_strength=1, height_strength=.015,
                   tiling=1, repeat=1)
        ui.advanced(False)
        roof_base = ui.capture("06-roof-default-simple-clay")
        ui.advanced()
        ui.capture("07-roof-advanced")
        ui.advanced(False)
        ui.drag("surface-roundness", dx=34., fx=.3)
        ui.drag("surface-relief-amount", dx=30., fx=.25)
        ui.ready()
        roof_tweaked = ui.capture("08-roof-tweaked-neutral-clay", preview=True)
        evidence["roof_clay_mean_pixel_delta"] = ui.clay_delta(
            roof_base, roof_tweaked, "08-roof-tweaked-neutral-clay")
        ui.click("surface-compare-saved")
        wait(lambda: ui.preview()["compare_saved"], description="Roof saved comparison")
        ui.capture("09-roof-saved-comparison", preview=True, compare_saved=True)
        c.export_material("roof-accepted")
        evidence["physical_normals_roof"] = physical_normal_check(out / "roof-accepted")
        assert digest(roof_source) == roof_hash and digest(out / "Roof.png") == roof_hash
        evidence["checks"]["real_roof_default_advanced_draft_saved_comparison_immutable_source"] = True
        evidence["success"] = True
    except Exception:
        evidence["error"] = traceback.format_exc()
        raise
    finally:
        if native is not None:
            native.close()
        for key, value in previous_environment.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        own_exe.unlink(missing_ok=True)
        (out / "verification.json").write_text(json.dumps(evidence, indent=2), encoding="utf8")
    print(json.dumps(evidence, indent=2))


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2], "--small-window-only" in sys.argv[3:])
