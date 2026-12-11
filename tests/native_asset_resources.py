"""L15 completed-batch acceptance; reuse the normal app, never copy executables."""
import argparse
import copy
import hashlib
import itertools
import json
import os
from pathlib import Path
import subprocess
import traceback

from PIL import Image
from native_asset_workflow import Client, close_window, wait_until
from native_asset_stabilization import NativeControls
from native_asset_export import maps, transport


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    parser.add_argument("--executable", type=Path, required=True)
    args = parser.parse_args()
    output, exe = args.output.resolve(), args.executable.resolve()
    output.mkdir(parents=True, exist_ok=False)
    env = dict(os.environ, APPDATA=str(output/"profile/roaming"),
               LOCALAPPDATA=str(output/"profile/local"), WGPU_BACKEND="dx12")
    evidence = dict(state="in_progress", binary_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
                    artist_approval="open", native_os_file_dialog="unverified")

    def record():
        (output/"evidence.json").write_text(json.dumps(evidence, indent=2), encoding="utf-8")

    record()
    mesh = output/"panel.obj"
    mesh.write_text("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n"
                    "vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n"
                    "f 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", encoding="ascii")
    original = output/"original.png"
    Image.new("RGBA", (8, 8), (50, 100, 180, 255)).save(original)
    source = output/"source.png"
    saved = output/"updated.twproj"
    session = output/"native-session.json"
    with (output/"native.log").open("w", encoding="utf-8") as log:
        process = subprocess.Popen([str(exe), "--workspace", str(output), "--session", str(session)],
                                  env=env, stdout=log, stderr=log,
                                  creationflags=subprocess.CREATE_NO_WINDOW)
        client = None
        try:
            wait_until(session.exists)
            client = Client(session)
            client.set_view(window_size=[1400, 1000])
            client.import_asset(mesh, resolution=(32, 16))
            revision = lambda: client.project()["revision"]
            request_numbers = itertools.count()
            def identity():
                return dict(session_id=client.project()["session_id"],
                            request_id=f"native-resource-read-{next(request_numbers)}")
            old = client.import_asset_image(original, expected_revision=revision())["resource"]
            for name in ("Independent lower", "Selected upper"):
                added = client.add_material_layer(1, name, dict(type="projection",
                    images=dict(base_color=old, roughness=old), offset=[0, 0],
                    scale=[1, 1], rotation=0, repeat=False), expected_revision=revision())
                client.update_material_layer_mask(1, added["selected_layer"], image=old,
                                                  expected_revision=revision())
            layers = lambda: client.material_layers(1)["layers"]
            original_layers = copy.deepcopy(layers())
            controls = NativeControls(client, output)
            ready = lambda: client.wait_for_render(timeout=120)
            draft = lambda: client.view()["asset"]["input"]["resources"]

            def inspect():
                if "asset-resource-inspect" not in client.view()["regions"]:
                    controls.click("asset-resource-section")
                controls.click("asset-resource-inspect")
                controls.idle()
                wait_until(lambda: draft()["image_total"] == 1)

            def check(state):
                controls.click("asset-resource-check")
                controls.idle()
                wait_until(lambda: draft()["source_states"] == [state])

            ready()
            inspect()
            controls.click("asset-resource-uses")
            controls.idle()
            assert draft()["use_count"] == 6, draft()
            controls.click("asset-resource-source-path")
            client.send_input([dict(type="text", text="source.png")])
            controls.consumed()
            before = revision()
            controls.click("asset-resource-track")
            controls.idle()
            assert revision() == before and layers() == original_layers
            assert client.view()["asset"]["input"]["notice"]
            source.write_bytes(original.read_bytes())
            controls.click("asset-resource-track")
            controls.idle()
            assert revision() == before + 1 and layers() == original_layers
            inspect()
            check("unchanged")
            controls.capture("01-tracked-source.png")
            Image.new("RGBA", (8, 8), (200, 70, 30, 255)).save(source)
            check("changed")
            controls.capture("02-changed-source.png")
            before = revision()
            controls.click("asset-resource-update")
            controls.idle()
            assert revision() == before + 1
            new = hashlib.sha256(source.read_bytes()).hexdigest()
            assert client.image_uses(old, expected_revision=revision(), limit=0, **identity())["total_uses"] == 0
            assert client.image_uses(new, expected_revision=revision(), limit=0, **identity())["total_uses"] == 6
            updated_layers = copy.deepcopy(layers())
            client.undo(expected_revision=revision())
            assert layers() == original_layers
            client.redo(expected_revision=revision())
            assert layers() == updated_layers
            ready()
            inspect()
            source.unlink()
            before = revision()
            check("missing")
            assert revision() == before
            controls.capture("03-missing-source-artwork-preserved.png")
            controls.click("asset-resource-replacements")
            controls.idle()
            controls.click("asset-resource-replace")
            controls.idle()
            assert layers() == original_layers
            client.undo(expected_revision=revision())
            assert layers() == updated_layers
            evidence["native_source_recovery_check_update_replace_and_one_undo"] = True
            for kind in ("cli", "call"):
                before = revision()
                arguments = dict(resource=new, replacement=old, expected_revision=before,
                                 session_id=client.project()["session_id"], request_id="resource-"+kind)
                result = transport(exe, session, env, kind, arguments, method="asset.resource.replace")
                assert result["replaced_uses"] == 6
                transport(exe, session, env, kind, arguments, method="asset.resource.replace")
                assert revision() == before + 1 and layers() == original_layers
                transport(exe, session, env, kind,
                    dict(arguments, request_id="stale-"+kind, expected_revision=before-1),
                    succeeds=False, method="asset.resource.replace")
                client.undo(expected_revision=revision())
                assert layers() == updated_layers
            evidence["cli_stream_call_replacement_receipts_stale_guards"] = True
            client.save_asset_project(saved, expected_revision=revision())
            job = client.export_asset(output/"native-export", bit_depth=16, preset="standard",
                                      expected_revision=revision())
            client.wait_for_job(job["job_id"], timeout=120)
            expected = maps(output/"native-export")[1]
            assert len(expected) == 9
            record()
            # A bounded image with trailing PNG data gives the ordinary source
            # checker enough real work to cancel, without a helper/test binary.
            # Hardlinks keep the sixteen source descriptions to one payload.
            slow = output/"cancel-source.png"
            with slow.open("wb") as stream:
                stream.write(original.read_bytes())
                stream.truncate(16 * 1024 * 1024)
            aliases = [slow] + [output/f"cancel-source-{index}.png" for index in range(1,16)]
            try:
                for alias in aliases[1:]:
                    os.link(slow, alias)
                large = client.import_asset_image(slow, expected_revision=revision())["resource"]
                for alias in aliases:
                    client.track_image_source(large, dict(kind="workspace",path=alias.name),
                        expected_revision=revision(), **identity())
                client.add_material_layer(1,"Cancellation probe",dict(type="projection",
                    images=dict(base_color=large),offset=[0,0],scale=[1,1],rotation=0,
                    repeat=False),expected_revision=revision())
                ready()
                inspect()
                before = revision()
                before_layers = copy.deepcopy(layers())
                controls.click("asset-resource-check")
                controls.click("asset-resource-cancel")
                controls.idle()
                assert revision() == before and layers() == before_layers
                assert draft()["source_states"] == []
                assert "cancel" in client.view()["asset"]["input"]["notice"].lower()
                evidence["native_source_check_cancel_without_commit"] = True
                record()
            finally:
                for alias in reversed(aliases):
                    alias.unlink(missing_ok=True)
        except Exception:
            (output/"failure.txt").write_text(traceback.format_exc(), encoding="utf-8")
            if client:
                (output/"failure-state.json").write_text(json.dumps(client.view(), indent=2), encoding="utf-8")
            raise
        finally:
            record()
            close_window(process)
    session = output/"headless-session.json"
    with (output/"headless.log").open("w", encoding="utf-8") as log:
        process = subprocess.Popen([str(exe), "serve", "--headless", "--project", str(saved),
                                   "--workspace", str(output), "--session", str(session)],
                                  env=env, stdout=log, stderr=log,
                                  creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            revision = client.project()["revision"]
            assert client.material_layers(1)["layers"] == updated_layers
            checked = client.check_image_sources(new, expected_revision=revision,
                session_id=client.project()["session_id"],request_id="reopen-source-check")
            assert checked["sources"][0]["state"] == "missing"
            job = client.export_asset(output/"reopened-export", bit_depth=16, preset="standard",
                                      expected_revision=revision)
            client.wait_for_job(job["job_id"], timeout=120)
            assert maps(output/"reopened-export")[1] == expected
            evidence.update(state="passed", missing_source_reopen=True, png16_maps_equal=9)
            record()
            client.call("session.close", expected_revision=client.project()["revision"])
            process.wait(timeout=20)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)


if __name__ == "__main__":
    main()
