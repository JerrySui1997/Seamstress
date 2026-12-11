"""Actual native editor/SDK/CLI acceptance for independent Reconstruction layers.

Run with the built exe and a fresh output directory. Test dependencies: Pillow/numpy
through reconstruction_live; production processing remains native Rust on the CPU.
"""
from pathlib import Path
import copy
import json
import shutil
import sys
import time
import traceback
from PIL import Image
import numpy as np

from reconstruction_live import NativeRun, wait, digest
from functools import partial
from cli_transport import call, discover


def main(exe, out):
    out = Path(out).resolve()
    out.mkdir(parents=True, exist_ok=False)
    own_exe = out / "native-stack-test.exe"
    shutil.copy2(Path(exe).resolve(), own_exe)
    evidence = {"success": False, "checks": {}, "screenshots": []}
    native = None
    try:
        pixels = np.full((96, 128, 3), 75, dtype=np.uint8)
        pixels[:, 64:] = [195, 150, 95]
        Image.fromarray(pixels).save(out / "fixture.png")
        original_hash = digest(out / "fixture.png")
        settings = {"analysis": {"family": "masonry", "periodic": True,
                    "seeds": [{"x": 24, "y": 48, "id": 1}, {"x": 104, "y": 48, "id": 2}]},
                    "modifier": {"profile": "rounded", "amplitude": .4},
                    "lines": {"retain_features": True}}
        native = NativeRun(own_exe, out, "first")
        c = native.client
        c.import_source("fixture.png")
        for layer in c.project()["layers"]:
            c.remove_layer(layer["id"])
        c.wait_for_render()
        first = c.add_reconstruction(settings, "Foundation relief")["selected_layer"]
        a = c.wait_for_material(layer_id=first)
        assert a["region_count"] == 2
        c.edit_region({"type": "region", "id": 1, "name": "Foundation left"}, first)
        c.wait_for_material(layer_id=first)
        c.export_material("foundation")
        c.save_project("one-layer.json")
        first_graph = c.reconstruction(first)["regions"]
        s2 = copy.deepcopy(settings)
        s2["relief_scale"] = .07
        second = c.add_reconstruction(s2, "Second relief")["selected_layer"]
        c.wait_for_material(layer_id=second)
        assert c.reconstruction(first)["regions"] == first_graph
        assert c.reconstruction(second)["settings"]["relief_scale"] > .06
        evidence["checks"]["sdk_independent_creation_ids_settings"] = True

        cli = partial(call, own_exe, native.session)
        fields = discover(own_exe, native.session, "explain", "reconstruction.edit", "--field", "layer_id")
        assert "layer_id" in fields["routes"][0]["fields"]
        cli("reconstruction.edit", expected_revision=c.project()["revision"], layer_id=second,
                 action={"type": "region", "id": 2, "name": "CLI upper right"})
        c.wait_for_material(layer_id=second)
        assert cli("reconstruction.get", layer_id=second)["regions"][1]["name"] == "CLI upper right"
        assert c.reconstruction(first)["regions"] == first_graph
        evidence["checks"]["separate_cli_targeted_edit_isolation"] = True

        c.select_reconstruction(first)
        revision = c.project()["revision"]
        c.select_reconstruction(second)
        assert c.project()["revision"] == revision
        changed = c.reconstruction(first)["settings"]
        changed["relief_scale"] = .04
        changed["lines"]["opacity"] = .5
        c.set_reconstruction(changed, first)
        c.wait_for_material(layer_id=first)
        assert not c.reconstruction(second)["stale"]
        assert c.reconstruction(second)["regions"][1]["name"] == "CLI upper right"
        evidence["checks"]["view_selection_and_upstream_geometry_preserve_downstream_ids"] = True

        crop = c.add_layer("Final crop", {"type": "crop", "rect": [8, 4, 112, 84]})["selected_layer"]
        c.wait_for_render()
        c.export_material("final-cropped")
        c.export("final-colour.png")
        for name in ("colour", "height", "normal", "ink", "lines", "confidence", "repair_mask"):
            assert Image.open(out / "final-cropped" / (name + ".png")).size == (104, 80)
        assert Image.open(out / "final-colour.png").size == (104, 80)
        assert (out / "final-cropped/labels.bin").stat().st_size == 104 * 80 * 4
        assert (out / "final-colour.png").read_bytes() == (out / "final-cropped/colour.png").read_bytes()
        evidence["checks"]["final_crop_transforms_all_maps_integer_ids_and_colour_export"] = True

        def capture(name):
            c.capture(name + ".png")
            wait(lambda: (out / (name + ".png")).exists())
            evidence["screenshots"].append(name + ".png")
        c.select_reconstruction(first)
        c.set_view(mode="split", target="layer", inspector=3, shape="relief")
        wait(lambda: c.view()["reconstruction"]["display_size"] == [128, 96], description="authoring frame")
        capture("01-independent-authoring")
        c.set_view(target="final")
        wait(lambda: c.view()["reconstruction"]["display_size"] == [104, 80], description="final frame")
        capture("02-final-cropped")
        evidence["checks"]["native_authoring_and_final_frames"] = True
        c.enable_reconstruction(False, second)
        c.wait_for_render()
        assert c.call("render.status")["material_layer"] == first
        c.export_material("bypassed-second")
        c.enable_reconstruction(True, second)
        c.wait_for_material(layer_id=second)
        assert c.call("render.status")["material_layer"] == second
        evidence["checks"]["bypass_restores_previous_material"] = True

        # Swapping two colour-preserving nodes retains both authored graphs.
        c.move_layer(second, 0)
        c.wait_for_render()
        assert c.reconstruction(first)["stale"] and c.reconstruction(second)["stale"]
        c.move_layer(first, 0)
        c.wait_for_material(layer_id=second)
        assert c.reconstruction(first)["regions"] == first_graph
        assert c.reconstruction(second)["regions"][1]["name"] == "CLI upper right"
        evidence["checks"]["reorder_stales_without_reassigning_ids_and_restores_on_return"] = True
        c.save_project("portable-stack.json")
        project = json.loads((out / "portable-stack.json").read_text(encoding="utf8"))
        assert project["version"] == 3 and "reconstruction" not in project
        assert sum(l["operation"]["type"] == "reconstruction" for l in project["layers"]) == 2
        assert "encoded_base64" not in json.dumps(c.project())
        native.close(); native = None
        (out / "fixture.png").rename(out / "fixture.original.png")
        native = NativeRun(own_exe, out, "reopened"); c = native.client
        c.open_project("portable-stack.json")
        c.wait_for_render(); c.wait_for_material(layer_id=second)
        c.export_material("reopened-final")
        for name in ("colour.png", "height.png", "normal.png", "lines.png", "ink.png", "labels.bin"):
            assert (out / "final-cropped" / name).read_bytes() == (out / "reopened-final" / name).read_bytes(), name
        assert c.reconstruction(first)["regions"] == first_graph
        evidence["checks"]["fresh_native_offline_two_layer_roundtrip"] = True

        old = json.loads((out / "one-layer.json").read_text(encoding="utf8"))
        old["version"] = 2
        old["reconstruction"] = old["layers"].pop()["operation"]["state"]
        (out / "legacy-v2.json").write_text(json.dumps(old), encoding="utf8")
        c.open_project("legacy-v2.json"); c.wait_for_render(); c.wait_for_material()
        migrated = c.project()["layers"]
        assert len(migrated) == 1 and migrated[0]["operation"]["type"] == "reconstruction"
        assert c.reconstruction()["regions"] == first_graph
        c.export_material("legacy-migrated")
        for name in ("height.png", "normal.png", "labels.bin"):
            assert (out / "foundation" / name).read_bytes() == (out / "legacy-migrated" / name).read_bytes()
        assert digest(out / "fixture.original.png") == original_hash
        evidence["checks"]["legacy_global_branch_migration_and_immutable_source"] = True
        evidence["success"] = True
    except Exception:
        evidence["error"] = traceback.format_exc()
        raise
    finally:
        if native is not None: native.close()
        own_exe.unlink(missing_ok=True)
        (out / "verification.json").write_text(json.dumps(evidence, indent=2), encoding="utf8")
    print(json.dumps(evidence, indent=2))


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
