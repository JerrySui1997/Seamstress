"""Live native reconstruction acceptance through the SDK, CLI, and editor input API.

Usage: python tests/reconstruction_live.py target/debug/texture-workshop.exe NEW_OUTPUT_DIR
The executable is copied before launch so builds can continue. Only generated fixtures
and a local loopback editor session are used. numpy/Pillow are test dependencies;
production reconstruction runs inside Rust without Python or a model runtime.
"""
from pathlib import Path
import copy
import hashlib
import json
import shutil
import subprocess
import sys
import time
import traceback

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "python"))
from texture_workshop import Client, WorkshopError
from functools import partial
from cli_transport import call, discover


def wait(test, timeout=25, description="condition"):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = test()
        if result:
            return result
        time.sleep(.04)
    raise TimeoutError(description)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class NativeRun:
    def __init__(self, exe, out, suffix):
        self.session = out / ("session-" + suffix + ".json")
        self.log = (out / ("native-" + suffix + ".log")).open("w", encoding="utf8")
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = 0
        self.app = subprocess.Popen(
            [str(exe), "--workspace", str(out), "--session", str(self.session)],
            cwd=ROOT, stdout=self.log, stderr=self.log, startupinfo=startup,
        )
        wait(lambda: self.session.exists() or self.app.poll() is not None, description="native startup")
        if self.app.poll() is not None:
            raise RuntimeError("Native editor exited; inspect " + str(self.log.name))
        self.client = Client(self.session)
        self.client.wait_for_render()

    def close(self):
        if self.app.poll() is None:
            self.app.terminate()
            self.app.wait(timeout=10)
        self.log.close()
        self.session.unlink(missing_ok=True)


def main():
    exe = Path(sys.argv[1]).resolve()
    out = Path(sys.argv[2]).resolve()
    out.mkdir(parents=True, exist_ok=False)
    own_exe = out / "native-validation.exe"
    shutil.copyfile(exe, own_exe)
    evidence = {"screenshots": [], "checks": {}, "limitations": [
        "Live GPU: this machine only; 8 GB hardware was not tested.",
        "GPU texture bytes are static allocation estimates, not measured driver VRAM.",
        "Artist acceptance and all-kit benchmarking are separate checks.",
    ]}
    native = None
    try:
        w, h = 96, 64
        y, x = np.mgrid[0:h, 0:w]
        source = np.stack([np.where(x < w // 2, 70, 195)] * 3, axis=-1).astype(np.uint8)
        Image.fromarray(source).save(out / "fixture.png")
        imported_height = .5 + .25 * np.sin(x / 4) * np.cos(y / 5)
        Image.fromarray(np.uint8(imported_height * 255)).save(out / "imported-height.png")
        n = np.stack([.5 * np.cos(x / 4), .4 * np.sin(y / 5), np.ones_like(x)], axis=-1)
        n /= np.linalg.norm(n, axis=-1, keepdims=True)
        Image.fromarray(np.uint8((n * .5 + .5) * 255)).save(out / "imported-normal.png")
        fixture_hash = digest(out / "fixture.png")
        settings = {"analysis": {"family": "masonry", "periodic": False, "min_region_area": 1,
                    "seeds": [{"x": 24, "y": 32, "id": 1}, {"x": 72, "y": 32, "id": 2}]},
                    "modifier": {"profile": "rounded", "elevation": .2, "amplitude": .6, "bevel": 2},
                    "relief_scale": .08}
        native = NativeRun(own_exe, out, "first")
        c = native.client
        view = c.view()
        assert view["gpu_available"] and view["gpu_error"] is None, view
        evidence["gpu_device"] = view["gpu_device"]
        c.import_source("fixture.png")
        c.apply_preset("diagnosis")
        c.wait_for_render()
        c.import_preview_map("normal", "imported-normal.png")
        c.import_preview_map("height", "imported-height.png")
        c.wait_for_render()
        c.set_view(browser=False, inspector=3, mode="split", target="final", shape="plane", tiling=1,
                   yaw=.75, pitch=.25, normal_strength=1, height_strength=.015, lighting=0)

        def current():
            state = c.view()
            evidence["peak_observed_cpu_display_bytes"] = max(evidence.get("peak_observed_cpu_display_bytes", 0), state["reconstruction"]["display_bytes"])
            return state

        def wait_material():
            summary = c.wait_for_material(timeout=40)
            c.wait_for_render()
            wait(lambda: current()["reconstruction"]["display_ready"], description="bounded display preparation")
            return summary

        def events(values):
            c.send_input(values)
            time.sleep(.07)

        def click_point(px, py):
            events([{"type": "move", "x": px, "y": py}, {"type": "button", "button": "primary", "pressed": True, "x": px, "y": py}])
            events([{"type": "button", "button": "primary", "pressed": False, "x": px, "y": py}])

        def click(key):
            if key == "reconstruction-preview-toggle":
                # Inspectors can retain scroll after a long pieces/repair panel.
                # A reported layout rect can be above the ScrollArea clip.
                panel = current()["regions"]["inspector"]
                events([{"type": "move", "x": (panel[0] + panel[2]) / 2, "y": panel[3] - 20},
                        {"type": "scroll", "delta": 500}])
            rect = current()["regions"][key]
            click_point((rect[0] + rect[2]) / 2, (rect[1] + rect[3]) / 2)

        def drag(p, q, button="primary"):
            events([{"type": "move", "x": p[0], "y": p[1]}, {"type": "button", "button": button, "pressed": True, "x": p[0], "y": p[1]}])
            events([{"type": "move", "x": q[0], "y": q[1]}])
            events([{"type": "button", "button": button, "pressed": False, "x": q[0], "y": q[1]}])

        def image_point(px, py):
            r = current()["regions"]["reconstruction-image"]
            return (r[0] + (px + .5) / w * (r[2] - r[0]), r[1] + (py + .5) / h * (r[3] - r[1]))

        def capture(name):
            path = out / (name + ".png")
            c.capture(path)
            wait(lambda: path.exists(), description="native screenshot " + name)
            evidence["screenshots"].append(str(path))
            return np.array(Image.open(path).convert("RGB"))

        imported_before = capture("01-imported-preview")
        imported_assets = c.view()["maps"]
        job = c.analyze_material(settings)
        c.wait_for_material(job_id=job["job_id"])
        summary = wait_material()
        assert summary["region_count"] == 2, summary
        assert summary["settings"]["modifier"]["profile"] == "rounded"
        evidence["checks"]["sdk_analysis"] = True
        (out / "initial-summary.json").write_text(json.dumps(summary, indent=2), encoding="utf8")

        # Stale expected revisions reject the entire edit; invalid settings preserve the branch.
        old_revision = c.project()["revision"]
        c.edit_region({"type": "region", "id": 1, "name": "Left authored piece"})
        wait_material()
        try:
            c.call("reconstruction.edit", expected_revision=old_revision,
                   action={"type": "region", "id": 1, "name": "MUST NOT APPLY"})
            raise AssertionError("Old revision was accepted")
        except WorkshopError as error:
            evidence["revision_conflict"] = str(error)
        assert c.reconstruction()["regions"][0]["name"] == "Left authored piece"
        valid = c.reconstruction()["settings"]
        invalid = copy.deepcopy(valid)
        invalid["modifier"]["amplitude"] = 9
        try:
            c.set_reconstruction(invalid)
            raise AssertionError("Invalid amplitude was accepted")
        except WorkshopError:
            pass
        assert c.reconstruction()["settings"] == valid
        evidence["checks"]["sdk_atomic_validation_and_revision_conflict"] = True

        cli = partial(call, own_exe, native.session)
        for method in ("reconstruction.get", "reconstruction.analyze", "reconstruction.edit",
                       "reconstruction.settings", "reconstruction.repair", "reconstruction.export"):
            assert discover(own_exe, native.session, "find", method)["matches"][0]["method"] == method
        cli("reconstruction.edit", expected_revision=c.project()["revision"], action={"type": "region", "id": 2, "name": "CLI right piece"})
        wait_material()
        modified = c.reconstruction()["settings"]
        modified["lines"]["width"] = 2.5
        cli("reconstruction.settings", expected_revision=c.project()["revision"], settings=modified)
        wait_material()
        assert cli("reconstruction.get")["settings"]["lines"]["width"] == 2.5
        assert c.reconstruction()["regions"][1]["name"] == "CLI right piece"
        evidence["checks"]["separate_cli_discovery_edit_settings_summary"] = True

        # Real native image transformation, pick, and split; pointer events are logical points.
        c.set_view(mode="texture", target="layer", inspector=3)
        click("reconstruction-channel-ids")
        r = current()["regions"]["reconstruction-canvas"]
        center = ((r[0] + r[2]) / 2, (r[1] + r[3]) / 2)
        events([{"type": "move", "x": center[0], "y": center[1]}, {"type": "scroll", "delta": 70}])
        drag(center, (center[0] + 18, center[1] + 9), "secondary")
        click_point(*image_point(16, 32))
        assert current()["reconstruction"]["selected_id"] == 1, current()["reconstruction"]
        capture("02-native-picked-ids")
        click("reconstruction-tool-split")
        p, q = image_point(16, 22), image_point(16, 34)
        count = c.reconstruction()["region_count"]
        events([{"type": "move", "x": p[0], "y": p[1]}, {"type": "button", "button": "primary", "pressed": True, "x": p[0], "y": p[1]}])
        events([{"type": "move", "x": q[0], "y": q[1]}])
        assert c.reconstruction()["region_count"] == count, "Drag must not expose a partial graph"
        assert current()["reconstruction"]["stroke_points"] > 0
        events([{"type": "button", "button": "primary", "pressed": False, "x": q[0], "y": q[1]}])
        wait_material()
        assert c.reconstruction()["region_count"] == count + 1
        click("action-undo")
        wait_material()
        assert c.reconstruction()["region_count"] == count, "One native undo must revert one stroke"
        click("action-redo")
        wait_material()
        assert c.reconstruction()["region_count"] == count + 1
        evidence["checks"]["native_zoom_pan_pick_transactional_split_undo_redo"] = True
        click("reconstruction-channel-normal")
        capture("03-generated-normal")
        c.set_view(mode="split", shape="relief", lighting=2, light_angle=-.7)
        click("reconstruction-channel-clay")
        clay_a = capture("04-generated-clay-relief")
        c.set_view(light_angle=1.1)
        clay_b = capture("04b-moved-raking-light")
        r = current()["regions"]["material-canvas"]
        scale = clay_b.shape[1] / 1560
        x0, y0, x1, y1 = [round(v * scale) for v in r]
        light_delta = np.abs(clay_b[y0:y1, x0:x1].astype(float) - clay_a[y0:y1, x0:x1]).mean()
        assert light_delta > 1, light_delta
        evidence["clay_moving_raking_light_pixel_delta"] = float(light_delta)
        c.export_material("before-repair")
        height = np.array(Image.open(out / "before-repair/height.png"))
        normal = np.array(Image.open(out / "before-repair/normal.png"))
        assert height.max() - height.min() > 1000
        assert normal[:, :, 0].max() - normal[:, :, 0].min() > 30
        evidence["height16_min_max"] = [int(height.min()), int(height.max())]
        evidence["normal_red_min_max"] = [int(normal[:, :, 0].min()), int(normal[:, :, 0].max())]

        # Source-patch repair carries colour and categorical IDs together, only in its footprint.
        c.repair_material([60, 20, 76, 36], [-48, 0])
        wait_material()
        c.export_material("after-repair")
        before = np.array(Image.open(out / "before-repair/colour.png"))
        after = np.array(Image.open(out / "after-repair/colour.png"))
        mask = np.array(Image.open(out / "after-repair/repair_mask.png"))
        outside = np.ones((h, w), dtype=bool)
        outside[20:36, 60:76] = False
        assert np.array_equal(before[outside], after[outside])
        assert np.array_equal(after[20:36, 60:76], before[20:36, 12:28])
        assert np.count_nonzero(mask) == 16 * 16
        old_labels = np.fromfile(out / "before-repair/labels.bin", dtype="<u4").reshape(h, w)
        labels = np.fromfile(out / "after-repair/labels.bin", dtype="<u4").reshape(h, w)
        assert np.array_equal(labels[outside], old_labels[outside])
        assert np.array_equal(labels[20:36, 60:76], old_labels[20:36, 12:28])
        evidence["checks"]["repair_colour_ids_exact_footprint"] = True
        click("reconstruction-channel-repairmask")
        capture("05-repair-mask")
        click("reconstruction-channel-colour")
        click("reconstruction-compare")
        capture("06-original-candidate-comparison")
        click("reconstruction-edit-result")

        # Imported geometry changes extracted lines; generated canonical H/N stay paired.
        s = c.reconstruction()["settings"]
        s["lines"].update(boundaries=0, height=1, normal=0, convex=0, concave=0, painted=0, threshold=.03, width=1)
        s["imported_geometry"] = False
        c.set_reconstruction(s)
        wait_material()
        c.export_material("generated-geometry-lines")
        s["imported_geometry"] = True
        c.set_reconstruction(s)
        wait_material()
        c.export_material("imported-geometry-lines")
        a = np.array(Image.open(out / "generated-geometry-lines/lines.png"))
        b = np.array(Image.open(out / "imported-geometry-lines/lines.png"))
        changed = int(np.count_nonzero(a != b))
        assert changed > 20, changed
        evidence["imported_geometry_line_changed_pixels"] = changed
        evidence["checks"]["imported_height_geometry_line_mode"] = True

        # Returning to imported maps must not silently replace authored companion assets.
        c.set_view(mode="split", target="final", shape="plane", lighting=0, light_angle=-.65,
                   yaw=.75, pitch=.25, tiling=1)
        click("reconstruction-preview-toggle")
        time.sleep(.25)
        restored = capture("07-restored-imported-preview")
        assert current()["maps"] == imported_assets
        r = current()["regions"]["material-canvas"]
        scale = restored.shape[1] / 1560
        x0, y0, x1, y1 = [round(v * scale) for v in r]
        # Repairs are now part of stack colour even with generated preview hidden.
        # Compare against an independent native renderer using repaired colour and
        # the untouched imported geometry, rather than the pre-repair source.
        reference = NativeRun(own_exe, out, "imported-reference")
        try:
            ref = reference.client
            ref.import_source("after-repair/colour.png")
            ref.apply_preset("diagnosis")
            ref.wait_for_render()
            ref.import_preview_map("normal", "imported-normal.png")
            ref.import_preview_map("height", "imported-height.png")
            ref.set_view(browser=False, inspector=3, mode="split", target="final", shape="plane", lighting=0,
                         light_angle=-.65, yaw=.75, pitch=.25, tiling=1, normal_strength=1, height_strength=.015)
            ref.capture("07-reference-imported-preview.png")
            wait(lambda: (out / "07-reference-imported-preview.png").exists())
            expected = np.array(Image.open(out / "07-reference-imported-preview.png").convert("RGB"))
        finally:
            reference.close()
        delta = np.abs(restored[y0:y1, x0:x1].astype(float) - expected[y0:y1, x0:x1]).mean()
        assert delta < .05, delta
        evidence["imported_preview_restore_mean_pixel_delta"] = float(delta)
        evidence["checks"]["imported_maps_preserved_and_renderer_restored"] = True
        click("reconstruction-preview-toggle")
        wait(lambda: current()["reconstruction"]["display_ready"], description="regenerated display after preview toggle")
        view = current()
        # Eight channel textures, an old/new channel-cache transition, and six
        # renderer textures with full mip chains. Driver allocation is unmeasured.
        allocated = 16 * 2048 * 2048 * 4 + 6 * 2048 * 2048 * 4 * 4 // 3
        assert allocated < 512 * 1024 * 1024
        assert max(view["reconstruction"]["display_size"]) <= 2048
        evidence["static_new_texture_upper_bound_bytes"] = allocated
        evidence["gpu_error"] = view["gpu_error"]
        assert view["gpu_error"] is None

        # Save an embedded result, close the native process, hide original files, reopen offline.
        c.save_project("portable.twproj.json")
        c.export_material("portable-before-close")
        assert digest(out / "fixture.png") == fixture_hash
        native.close()
        native = None
        for name in ("fixture.png", "imported-height.png", "imported-normal.png"):
            (out / name).rename(out / (name + ".original"))
        native = NativeRun(own_exe, out, "reopened")
        c = native.client
        c.open_project("portable.twproj.json")
        c.wait_for_render()
        wait_material()
        c.export_material("portable-after-open")
        paired = ["colour.png", "height.png", "normal.png", "lines.png", "ink.png", "repair_mask.png", "confidence.png", "labels.bin"]
        for name in paired:
            assert (out / "portable-before-close" / name).read_bytes() == (out / "portable-after-open" / name).read_bytes(), "Portable map differs: " + name
        metadata = json.loads((out / "portable-after-open/metadata.json").read_text())
        assert metadata["normal"]["derived_from"] == "height"
        evidence["checks"]["fresh_native_process_portable_offline_roundtrip"] = True
        evidence["portable_map_hashes"] = {name: digest(out / "portable-after-open" / name) for name in paired}

        # Explicit cancellation, superseded analysis, stale colour input and recovery.
        generating = c.generate_material()
        try:
            c.call("reconstruction.cancel", expected_revision=generating["revision"])
        except WorkshopError as error:
            # A tiny fixture can finish between requests. Reconcile only that explicit
            # revision conflict; validation failures must never be retried silently.
            if "revision conflict" not in str(error).lower():
                raise
            evidence["cancel_completion_race_reconciled"] = str(error)
            c.cancel_reconstruction()
        assert c.call("reconstruction.status")["status"]["state"] == "cancelled"
        a_settings = c.reconstruction()["settings"]
        a_settings["imported_geometry"] = False
        a_settings["seed"] = 901
        a_job = c.analyze_material(a_settings)
        b_settings = copy.deepcopy(a_settings)
        b_settings["seed"] = 902
        try:
            b_job = c.analyze_material(b_settings)
        except WorkshopError as error:
            # On this tiny fixture A may be accepted during B's revision read.
            # Reconcile that known candidate explicitly; SDK mutations do not retry.
            if "revision conflict" not in str(error).lower() and "Wait for the colour stack" not in str(error):
                raise
            c.wait_for_render()
            assert c.reconstruction()["settings"]["seed"] == 901
            evidence["supersede_completion_race_reconciled"] = str(error)
            b_job = c.analyze_material(b_settings)
        assert b_job["job_id"] > a_job["job_id"]
        c.wait_for_material(job_id=b_job["job_id"])
        assert c.reconstruction()["settings"]["seed"] == 902
        crop = c.add_layer("Invalidate reconstruction with crop", {"type": "crop", "rect": [0, 0, 80, 56]})["selected_layer"]
        c.move_layer(crop, 0)
        c.select_reconstruction(c.reconstruction()["layer_id"])
        c.wait_for_render()
        wait(lambda: c.reconstruction()["status"]["state"] == "stale", description="stale source rejection")
        wait(lambda: not current()["reconstruction"]["display_ready"], description="stale thumbnails removed")
        try:
            c._edit("reconstruction.export", path="must-not-export-stale")
            raise AssertionError("Stale export was accepted")
        except WorkshopError:
            pass
        assert not (out / "must-not-export-stale").exists()
        c.analyze_material(b_settings)
        wait_material()
        c.export_material("recovered-cropped")
        assert Image.open(out / "recovered-cropped/height.png").size == (80, 56)
        evidence["checks"]["cancel_supersede_stale_reject_and_reanalyze"] = True

        # Actual coarse geometry, then full-resolution accepted maps remain available
        # after cancellation. This phase uses a modest 2K fixture rather than claiming
        # that a 4K or 8 GB compatibility target was measured here.
        size = 2048
        large = np.empty((size, size, 3), dtype=np.uint8)
        large[:, :size//2] = 70
        large[:, size//2:] = 195
        Image.fromarray(large).save(out / "draft-fixture.png")
        del large
        c.import_source("draft-fixture.png")
        c.apply_preset("diagnosis")
        c.wait_for_render()
        large_settings = copy.deepcopy(settings)
        large_settings["analysis"]["seeds"] = [{"x":512,"y":1024,"id":1},{"x":1536,"y":1024,"id":2}]
        c.analyze_material(large_settings)
        c.wait_for_material(timeout=90)
        c.wait_for_render()
        wait(lambda: current()["reconstruction"]["display_size"] == [size,size], timeout=30, description="2K accepted thumbnail")
        c.save_project("accepted-2k.twproj.json")
        accepted_document = json.loads((out / "accepted-2k.twproj.json").read_text(encoding="utf8"))
        accepted_height_hash = next(l["operation"]["state"] for l in accepted_document["layers"] if l["operation"]["type"] == "reconstruction")["bundle"]["maps"]["height"]["sha256"]
        c.set_view(mode="split",target="layer",inspector=3,shape="relief",lighting=2,light_angle=-.7)
        click("reconstruction-channel-clay")
        started = time.monotonic()
        c.generate_material()
        def draft_ready():
            state = current()["reconstruction"]
            return state["preview_active"] and state["display_ready"] and state["display_size"] == [1024,1024]
        wait(draft_ready, timeout=45, description="real 1024 geometry draft before full refinement")
        evidence["draft_geometry_display_ms"] = round((time.monotonic()-started)*1000)
        capture("08-live-1024-geometry-draft")
        c.cancel_reconstruction()
        assert c.call("reconstruction.status")["status"]["state"] == "cancelled"
        wait(lambda: not current()["reconstruction"]["preview_active"] and current()["reconstruction"]["display_size"] == [size,size], timeout=30, description="accepted 2K restored after draft cancellation")
        export_job = c._edit("reconstruction.export",path="accepted-after-draft-cancel")
        c.wait_for_job(export_job["job_id"],timeout=90)
        assert digest(out/"accepted-after-draft-cancel/height.png") == accepted_height_hash
        assert Image.open(out/"accepted-after-draft-cancel/height.png").size == (size,size)
        c.save_project("after-draft-cancel.twproj.json")
        after_document = json.loads((out/"after-draft-cancel.twproj.json").read_text(encoding="utf8"))
        assert [l for l in after_document["layers"] if l["operation"]["type"] == "reconstruction"] == [l for l in accepted_document["layers"] if l["operation"]["type"] == "reconstruction"]
        evidence["checks"]["actual_1024_draft_cancel_restores_accepted_2k_export"] = True
        evidence["success"] = True
        print(json.dumps({"output": str(out), **evidence}, indent=2))
    except Exception:
        evidence["success"] = False
        evidence["error"] = traceback.format_exc()
        raise
    finally:
        if native is not None:
            native.close()
        own_exe.unlink(missing_ok=True)
        (out / "verification.json").write_text(json.dumps(evidence, indent=2), encoding="utf8")


if __name__ == "__main__":
    main()
