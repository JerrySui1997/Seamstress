"""Artist task-workspace acceptance in the actual optimized main application.

Usage: .tools/venv/Scripts/python.exe tests/reconstruction_artist_live.py EXE NEW_OUT
Native pointer/wheel events perform the authored journeys. SDK calls set up known
fixtures and independently inspect/export accepted data; they are labelled below.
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
from reconstruction_ux_live import UxControls, map_hashes


TASKS = ("shape", "pieces", "ink", "repair", "export")


class ArtistControls(UxControls):
    def events(self, values):
        super().events(values)
        counts = self.evidence.setdefault("native_input", {"batches": 0, "events": 0, "types": {}})
        counts["batches"] += 1
        counts["events"] += len(values)
        for value in values:
            kind = value["type"]
            counts["types"][kind] = counts["types"].get(kind, 0) + 1

    def rect(self, key):
        pinned = key in ("reconstruction-advanced", "surface-apply", "surface-revert",
                         "surface-reset", "surface-clay-preview", "surface-material-preview",
                         "surface-compare-draft", "surface-compare-saved") or key.startswith("reconstruction-task-")
        popup = ("-option-" in key or key.startswith("surface-representative-")
                 or (key.startswith("reconstruction-piece-group-") and key.rsplit("-", 1)[-1].isdigit()))
        if pinned or popup:
            return wait(lambda: self.c.view()["regions"].get(key), description="native pinned/popup " + key)
        if key.startswith(("action-", "layer-", "add-effect-", "inspector-tab-")):
            return super().rect(key)
        for attempt in range(24):
            state = self.c.view()
            region = state["regions"].get(key)
            panel = list(state["regions"]["inspector"])
            if state["reconstruction"]["surface"]["advanced_open"]:
                # A layout rectangle behind the pinned header is not clickable.
                body = state["regions"].get("reconstruction-task-body")
                panel[1] = body[1] if body else max(state["regions"][name][3] for name in
                    ("surface-compare-draft", "surface-compare-saved")) + 7
            if region and panel[1] + 3 <= (region[1] + region[3]) / 2 <= panel[3] - 6:
                time.sleep(.12)
                fresh = self.c.view()["regions"].get(key)
                if fresh and max(abs(a-b) for a, b in zip(region, fresh)) < .15:
                    return fresh
                continue
            delta = max(-160, min(160, (panel[1] + panel[3]) / 2 - (region[1] + region[3]) / 2)) if region else (600 if attempt == 0 else -100)
            # Wheel over the scrollbar, where it cannot change a hovered slider.
            self.events([{"type": "move", "x": panel[2] - 3, "y": panel[3] - 22},
                         {"type": "scroll", "delta": delta}])
            time.sleep(.35)
        self.native_capture("unreachable-" + key)
        raise AssertionError("Native scrolled control unreachable below pinned header: " + key)

    def task(self, name):
        self.click("reconstruction-task-" + name)
        wait(lambda: self.c.view()["reconstruction"].get("artist_task") == name,
             description="native selected task " + name)
        time.sleep(.25)
        state = self.c.view()
        regions = state["regions"]
        if name == "shape":
            assert state["mode"] == "split" and state["reconstruction"]["channel"] == "clay", (
                "Shape task must reveal the geometry being edited", state["mode"],
                state["reconstruction"]["channel"])
        focused_controls = {"shape": "surface-profile", "pieces": "reconstruction-piece-picker",
                            "ink": "reconstruction-ink-width", "repair": "reconstruction-repair-area",
                            "export": "reconstruction-export-maps"}
        for task, control in focused_controls.items():
            if task != name:
                assert control not in regions, (name, "Unselected task remains visible", control)

    def drag_points(self, start, end):
        x, y = start
        self.events([{"type": "move", "x": x, "y": y},
                     {"type": "button", "button": "primary", "pressed": True, "x": x, "y": y}])
        for fraction in (.25, .5, .75, 1.):
            self.events([{"type": "move", "x": x + (end[0] - x) * fraction,
                          "y": y + (end[1] - y) * fraction}])
        self.events([{"type": "button", "button": "primary", "pressed": False,
                      "x": end[0], "y": end[1]}])

    def image_point(self, x, y):
        state = self.c.view()
        r = state["regions"]["reconstruction-image"]
        w, h = self.c.reconstruction()["size"]
        point = (r[0] + (x + .25) / w * (r[2] - r[0]),
                 r[1] + (y + .25) / h * (r[3] - r[1]))
        canvas = state["regions"]["reconstruction-canvas"]
        assert canvas[0] < point[0] < canvas[2] and canvas[1] < point[1] < canvas[3], point
        return point

    def box(self, control, rect):
        self.click(control)
        wait(lambda: "reconstruction-image" in self.c.view()["regions"],
             description="native full-resolution image for box authoring")
        time.sleep(.35)
        self.drag_points(self.image_point(rect[0], rect[1]), self.image_point(rect[2]-1, rect[3]-1))

    def native_capture(self, name):
        # Preserve the contextual channel selected by the actual task UI.
        state = self.c.view()["reconstruction"]
        live = state["live_preview"]
        return self.capture(name, channel=state["channel"], preview=live["state"] == "ready",
                            compare_saved=bool(live["compare_saved"]), select_channel=False)

    def pinned(self):
        state = self.c.view()
        outer = state["regions"]["inspector"]
        found = {name: state["regions"]["reconstruction-task-" + name] for name in TASKS}
        for name, rect in found.items():
            assert rect[0] >= outer[0] and rect[2] <= outer[2] + .5, (name, rect, outer)
            assert rect[1] >= outer[1] and rect[3] <= outer[3], (name, rect, outer)
        return found


def main(exe, output):
    out = Path(output).resolve()
    out.mkdir(parents=True, exist_ok=False)
    owned_exe = out / "native-reconstruction-artist.exe"
    shutil.copy2(Path(exe).resolve(), owned_exe)
    evidence = {"success": False, "checks": {}, "screenshots": [],
                "executable_sha256": digest(owned_exe), "limitations": [
                    "Native CPU/GPU behavior on this machine; no 8 GB or 4K performance claim.",
                    "Native pointers/wheel exercise controls; SDK sets up fixtures and inspects/exports accepted data.",
                    "Export pane is inspected natively; system folder picker completion is not counted.",
                    "Captures establish current appearance and interaction, not artist approval or reconstruction accuracy."]}
    saved_env = {key: os.environ.get(key) for key in ("APPDATA", "LOCALAPPDATA")}
    for key, leaf in (("APPDATA", "roaming"), ("LOCALAPPDATA", "local")):
        directory = out / "app-environment" / leaf
        directory.mkdir(parents=True, exist_ok=True)
        os.environ[key] = str(directory)
    evidence["app_environment"] = {key: os.environ[key] for key in saved_env}
    native = None
    try:
        # Small controlled input, separate from the real native window dimensions.
        w, h = 128, 96
        pixels = np.empty((h, w, 3), dtype=np.uint8)
        pixels[:, :64] = [75, 85, 95]
        pixels[:, 64:] = [195, 150, 95]
        Image.fromarray(pixels).save(out / "fixture.png")
        source_hash = digest(out / "fixture.png")
        native = NativeRun(owned_exe, out, "artist")
        c = native.client
        ui = ArtistControls(c, out, evidence)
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
        wait(lambda: "add-effect-8" in c.view()["regions"], description="native effect browser")
        ui.click("add-effect-8")
        first = wait(lambda: c.project()["reconstruction"].get("layer_id"))
        c.wait_for_material(layer_id=first)
        settings = copy.deepcopy(c.reconstruction(first)["settings"])
        settings["analysis"].update(family="masonry", periodic=False, min_region_area=1,
            seeds=[{"x": 24, "y": 48, "id": 1}, {"x": 104, "y": 48, "id": 2}])
        c.analyze_material(settings, first)
        assert c.wait_for_material(layer_id=first)["region_count"] == 2
        for number, name in ((1, "Left slate"), (2, "Right slate")):
            c.edit_region({"type": "region", "id": number, "name": name}, layer_id=first)
            c.wait_for_material(layer_id=first)
        c.set_view(window_size=[1280, 768], browser=False)
        wait(lambda: c.view()["settings"]["viewport_size"] == [1280., 768.])
        time.sleep(.4)
        ui.native_capture("01-basic-1280x768")
        assert not ui.surface()["advanced_open"]
        ui.advanced()
        revision = c.project()["revision"]
        accepted = copy.deepcopy(c.reconstruction(first)["settings"])
        ui.pinned()
        layout = c.view()["regions"]
        header, body = layout["reconstruction-pinned-header"], layout["reconstruction-task-body"]
        assert header[3] - header[1] <= 105, ("Pinned header uses excessive height", header)
        # The task region starts after the layer name/enabled row inside the
        # scroll area; measure the complete scrolling area separately.
        scroll_height = layout["inspector"][3] - header[3]
        assert scroll_height >= 170, ("Scrolling area too small at1280x768", scroll_height)
        evidence["small_layout"] = {"pinned_header": header, "task_after_layer_row": body,
                                    "full_scroll_area_height": scroll_height}
        assert "surface-control-1-1" not in c.view()["regions"]
        assert "surface-evidence-body" not in c.view()["regions"]
        ui.native_capture("02-shape-focused-small")
        # Navigation and inspector scrolling are viewing operations.
        for task in TASKS:
            ui.task(task)
            ui.pinned()
            evidence.setdefault("navigation_readback", {})[task] = {
                "surface": ui.surface(), "line_settings": c.view()["reconstruction"].get("line_settings"),
                "relief_scale": c.view()["reconstruction"].get("relief_scale")}
            assert not ui.surface()["dirty"], ("Task navigation changed an unapplied draft", task)
            assert c.project()["revision"] == revision, task
            assert c.reconstruction(first)["settings"] == accepted, task
        ui.task("shape")
        panel = c.view()["regions"]["inspector"]
        pinned_before = ui.pinned()
        ui.events([{"type": "move", "x": panel[2] - 3, "y": panel[3] - 35},
                   {"type": "scroll", "delta": -1000}])
        time.sleep(.5)
        pinned_after = ui.pinned()
        assert pinned_before == pinned_after, (pinned_before, pinned_after)
        assert not ui.surface()["dirty"], "Inspector scrolling changed a draft setting"
        ui.native_capture("03-pinned-after-scroll-small")
        evidence["small_window"] = {"logical_size": [1280, 768], "source_size": [w, h],
                                     "pinned_after_scroll": pinned_after}
        evidence["checks"]["native_1280x768_pinned_navigation_focused_tasks_nondirty"] = True

        # Use names in the guide dropdown, then edit the visible profile directly.
        ui.click("surface-representative")
        ui.click("surface-representative-2")
        assert ui.surface()["draft"]["representative_id"] == 2
        # A new guide needs an accepted fit before its profile can be edited.
        # This guard prevents copying the previous guide's automatic patch.
        ui.click("surface-apply")
        c.wait_for_material(layer_id=first)
        wait(lambda: ui.surface()["basic_ready"], description="accepted named guide fit")
        accepted = copy.deepcopy(c.reconstruction(first)["settings"])
        revision = c.project()["revision"]
        guide_clay = ui.native_capture("03b-guide-fit-before-profile")
        before = copy.deepcopy(ui.surface()["draft"])
        ui.drag("surface-profile", dx=0, dy=-20, fx=.33, fy=.5)
        assert ui.surface()["draft"] != before
        ui.ready()
        profile_clay = ui.native_capture("04-guide-profile-draft")
        evidence["profile_clay_mean_pixel_delta"] = ui.clay_delta(
            guide_clay, profile_clay, "04-guide-profile-draft")
        assert c.project()["revision"] == revision
        c.export_material("profile-draft-accepted")
        before_maps = map_hashes(out / "profile-draft-accepted")
        ui.click("surface-apply")
        c.wait_for_material(layer_id=first)
        authored = copy.deepcopy(c.reconstruction(first)["settings"])
        assert authored["surface"]["representative_id"] == 2
        assert authored["surface"]["prototype"] is not None
        c.export_material("profile-applied")
        assert map_hashes(out / "profile-applied")["height.png"] != before_maps["height.png"]
        ui.click("action-undo")
        c.wait_for_material(layer_id=first)
        assert c.reconstruction(first)["settings"] == accepted
        ui.click("action-redo")
        c.wait_for_material(layer_id=first)
        assert c.reconstruction(first)["settings"] == authored
        ui.task("shape")
        ui.click("surface-exact-control-points")
        ui.rect("surface-control-1-1")
        ui.native_capture("05-exact-controls-opt-in")
        evidence["checks"]["native_named_guide_profile_draft_apply_undo_redo_exact_disclosure"] = True

        # Detailed tasks retain the same selected layer at a larger inspection size.
        c.set_view(window_size=[1700, 1200], browser=False)
        wait(lambda: c.view()["settings"]["viewport_size"] == [1700., 1200.])
        ui.task("pieces")
        ui.native_capture("06-named-pieces")
        # Remaining authored task journeys are deliberately below this setup so
        # a failure preserves all earlier independent evidence.
        run_piece_ink_repair_export(ui, c, first, out, evidence)
        assert digest(out / "fixture.png") == source_hash
        evidence["checks"]["fixture_source_immutable"] = True
        evidence["success"] = True
    except Exception:
        evidence["error"] = traceback.format_exc()
        if native is not None:
            try:
                native.client.capture("failure.png")
                wait(lambda: (out / "failure.png").exists())
                evidence["screenshots"].append("failure.png")
            except Exception:
                pass
        raise
    finally:
        if native is not None:
            native.close()
        for key, value in saved_env.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        owned_exe.unlink(missing_ok=True)
        (out / "verification.json").write_text(json.dumps(evidence, indent=2), encoding="utf8")
    print(json.dumps({"output": str(out), "success": evidence["success"],
                      "checks": evidence["checks"], "capture_count": len(evidence["screenshots"])}, indent=2))


def run_piece_ink_repair_export(ui, c, first, out, evidence):
    """Detailed task journeys; stable native widget identifiers are intentional."""
    ui.click("reconstruction-tool-pick")
    wait(lambda: "reconstruction-image" in c.view()["regions"])
    ui.click_point(*ui.image_point(20, 40))
    assert c.view()["reconstruction"]["selected_id"] == 1
    ui.click("reconstruction-piece-picker")
    ui.click("reconstruction-piece-option-2")
    assert c.view()["reconstruction"]["selected_id"] == 2
    ui.click("reconstruction-manage-groups")
    ui.click("reconstruction-group-save")
    c.wait_for_material(layer_id=first)
    group = next(g for g in c.reconstruction(first)["groups"] if g["name"] == "New group")
    ui.click("action-undo")
    c.wait_for_material(layer_id=first)
    assert not c.reconstruction(first)["groups"]
    revision = c.project()["revision"]
    ui.click("reconstruction-group-save")
    c.wait_for_material(layer_id=first)
    assert c.project()["revision"] > revision, "Native Save did not recover after Undo removed its group"
    group = next(g for g in c.reconstruction(first)["groups"] if g["name"] == "New group")
    c.edit_region({"type": "group", "id": group["id"], "name": "Refreshed group"}, layer_id=first)
    c.wait_for_material(layer_id=first)
    ui.click("reconstruction-group-save")
    c.wait_for_material(layer_id=first)
    group = next(g for g in c.reconstruction(first)["groups"] if g["id"] == group["id"])
    assert group["name"] == "Refreshed group", "Native Save overwrote an external accepted group rename"
    evidence["checks"]["native_group_save_recovers_after_undo_and_external_revision"] = True
    ui.click("reconstruction-piece-group")
    ui.click("reconstruction-piece-group-" + str(group["id"]))
    ui.click("reconstruction-apply-piece")
    c.wait_for_material(layer_id=first)
    assert next(r for r in c.reconstruction(first)["regions"] if r["id"] == 2)["group"] == group["id"]
    ui.native_capture("07-named-group-assigned")
    evidence["checks"]["native_canvas_pick_named_dropdown_create_assign_group"] = True

    ui.task("ink")
    accepted = copy.deepcopy(c.reconstruction(first)["settings"])
    revision = c.project()["revision"]
    c.export_material("ink-before")
    maps_before = map_hashes(out / "ink-before")
    ui.click("reconstruction-view-ink")
    ui.drag("reconstruction-ink-width", dx=40, fx=.2)
    ui.drag("reconstruction-ink-opacity", dx=-25, fx=.75)
    ui.ready()
    assert c.view()["reconstruction"]["line_settings"] != accepted["lines"]
    assert c.reconstruction(first)["settings"] == accepted
    assert c.project()["revision"] == revision
    ui.native_capture("08-ink-live-draft")
    c.export_material("ink-unapplied")
    assert map_hashes(out / "ink-unapplied") == maps_before
    ui.click("reconstruction-apply-settings")
    c.wait_for_material(layer_id=first)
    assert c.reconstruction(first)["settings"]["lines"] != accepted["lines"]
    c.export_material("ink-applied")
    assert digest(out / "ink-applied/ink.png") != maps_before["ink.png"]
    ui.native_capture("09-ink-accepted")
    ui.click("action-undo")
    c.wait_for_material(layer_id=first)
    assert c.reconstruction(first)["settings"] == accepted
    evidence["checks"]["native_ink_draft_preview_apply_changes_maps_undo_accepted_export_separation"] = True

    ui.task("repair")
    c.export_material("repair-before")
    revision = c.project()["revision"]
    target = [68, 20, 84, 36]
    ui.box("reconstruction-repair-area", target)
    state = c.view()["reconstruction"]
    assert state["repair_target_ready"] and state["repair_target"] == target, state
    ui.click("reconstruction-repair-source")
    # A 16x16 donor is selected by its centre, not its top-left corner.
    ui.click_point(*ui.image_point(20, 28))
    state = c.view()["reconstruction"]
    assert state["repair_source_ready"] and state["repair_offset"] == [-56, 0], state
    assert c.project()["revision"] == revision
    ui.native_capture("10-repair-target-donor")
    ui.click("reconstruction-repair-apply")
    summary = c.wait_for_material(layer_id=first)
    assert summary["repairs"][-1]["rect"] == target
    assert summary["repairs"][-1]["offset"] == [-56, 0]
    c.export_material("repair-after")
    before = np.asarray(Image.open(out / "repair-before/colour.png"))
    after = np.asarray(Image.open(out / "repair-after/colour.png"))
    mask = np.asarray(Image.open(out / "repair-after/repair_mask.png"))
    outside = np.ones((96, 128), dtype=bool)
    outside[20:36, 68:84] = False
    assert np.array_equal(before[outside], after[outside])
    assert np.array_equal(after[20:36, 68:84], before[20:36, 12:28])
    assert not np.array_equal(before[20:36, 68:84], after[20:36, 68:84])
    assert np.count_nonzero(mask) == 256
    old_labels = np.fromfile(out / "repair-before/labels.bin", dtype="<u4").reshape(96, 128)
    labels = np.fromfile(out / "repair-after/labels.bin", dtype="<u4").reshape(96, 128)
    assert np.array_equal(labels[outside], old_labels[outside])
    assert np.array_equal(labels[20:36, 68:84], old_labels[20:36, 12:28])
    ui.native_capture("11-repair-applied")
    ui.click("action-undo")
    c.wait_for_material(layer_id=first)
    c.export_material("repair-undone")
    assert map_hashes(out / "repair-undone") == map_hashes(out / "repair-before")
    evidence["repair"] = {"target": target, "donor": [12, 20, 28, 36],
                            "mask_pixels": 256, "outside_colour_labels_exact": True}
    evidence["checks"]["native_box_donor_repair_exact_colour_labels_mask_undo"] = True

    # Deliberately choose the same named piece twice, reject, then recover.
    ui.click("reconstruction-overlap-front")
    ui.click("reconstruction-overlap-front-option-1")
    ui.click("reconstruction-overlap-back")
    ui.click("reconstruction-overlap-back-option-1")
    ui.box("reconstruction-overlap-area", [56, 35, 72, 55])
    revision = c.project()["revision"]
    overlaps = copy.deepcopy(c.reconstruction(first)["overlaps"])
    ui.click("reconstruction-overlap-apply")
    time.sleep(.3)
    assert c.project()["revision"] == revision
    assert c.reconstruction(first)["overlaps"] == overlaps
    ui.native_capture("12-crossing-invalid-recovery")
    ui.click("reconstruction-overlap-back")
    ui.click("reconstruction-overlap-back-option-2")
    ui.click("reconstruction-overlap-apply")
    summary = c.wait_for_material(layer_id=first)
    assert len(summary["overlaps"]) == len(overlaps) + 1
    assert summary["overlaps"][-1]["upper"] == 1 and summary["overlaps"][-1]["lower"] == 2
    ui.native_capture("13-crossing-named-valid")
    ui.click("action-undo")
    c.wait_for_material(layer_id=first)
    assert c.reconstruction(first)["overlaps"] == overlaps
    evidence["checks"]["native_named_crossing_box_invalid_unchanged_valid_recovery_undo"] = True

    ui.task("export")
    ui.rect("reconstruction-export-maps")
    ui.native_capture("14-export-task")
    c.export_material("accepted-before-export-draft")
    accepted_maps = map_hashes(out / "accepted-before-export-draft")
    ui.task("shape")
    revision = c.project()["revision"]
    ui.drag("surface-roundness", dx=28, fx=.25)
    ui.ready()
    ui.task("export")
    ui.native_capture("15-export-with-unapplied-draft")
    c.export_material("export-during-draft")
    assert c.project()["revision"] == revision
    assert map_hashes(out / "export-during-draft") == accepted_maps
    ui.click("surface-revert")
    evidence["checks"]["native_export_task_and_sdk_accepted_only_during_draft"] = True

    first_settings = copy.deepcopy(c.reconstruction(first)["settings"])
    second_settings = copy.deepcopy(first_settings)
    second_settings["surface"]["representative_id"] = 1
    second = c.add_surface_reconstruction(second_settings, "Independent artist layer")["selected_layer"]
    c.wait_for_material(layer_id=second)
    c.select_reconstruction(second)
    ui.advanced()
    ui.task("ink")
    stored_second = copy.deepcopy(c.reconstruction(second)["settings"])
    revision = c.project()["revision"]
    ui.drag("reconstruction-ink-width", dx=20, fx=.25)
    ui.ready()
    c.select_reconstruction(first)
    wait(lambda: ui.preview()["state"] == "idle")
    ui.advanced()
    assert c.reconstruction(first)["settings"] == first_settings
    assert c.reconstruction(second)["settings"] == stored_second
    for name in TASKS:
        ui.task(name)
    assert c.project()["revision"] == revision
    ui.native_capture("16-independent-layer-navigation")
    evidence["checks"]["independent_layers_draft_binding_view_navigation_nondirty"] = True

    # A genuine authored texture gives the controls meaningful visual context.
    for layer in c.project()["layers"]:
        c.remove_layer(layer["id"])
    roof_source = ROOT / "assets/kit/Roof.png"
    roof_hash = digest(roof_source)
    shutil.copy2(roof_source, out / "Roof.png")
    c.import_source("Roof.png")
    c.wait_for_render()
    c.set_view(browser=True, category=1, inspector=0, mode="split", target="layer")
    wait(lambda: "add-effect-8" in c.view()["regions"])
    ui.click("add-effect-8")
    roof = wait(lambda: c.project()["reconstruction"].get("layer_id"))
    c.wait_for_material(layer_id=roof)
    settings = copy.deepcopy(c.reconstruction(roof)["settings"])
    settings["analysis"].update(family="roof", periodic=True)
    c.analyze_material(settings, roof)
    summary = c.wait_for_material(layer_id=roof)
    c.set_view(browser=False, mode="split", target="layer", shape="relief")
    ui.advanced()
    ui.task("shape")
    ui.native_capture("17-roof-shape-task")
    ui.drag("surface-roundness", dx=20, fx=.3)
    ui.ready()
    ui.native_capture("17b-roof-shape-adjusted-draft")
    ui.click("surface-revert")
    ui.task("pieces")
    ui.native_capture("18-roof-pieces-task")
    ui.task("repair")
    ui.native_capture("19-roof-repair-task")
    assert digest(roof_source) == roof_hash and digest(out / "Roof.png") == roof_hash
    evidence["roof"] = {"size": summary["size"], "region_count": summary["region_count"],
                         "source_unchanged": True}
    evidence["checks"]["real_roof_native_artist_tasks_source_immutable"] = True


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
