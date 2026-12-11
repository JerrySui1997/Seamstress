"""Test Seamstress-first pairing with native input and an installed Blender add-on."""
import json
from pathlib import Path
import subprocess
import sys
import time

import bpy


def wait(test, label, timeout=45):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = test()
        if value:
            return value
        time.sleep(.008)
    raise TimeoutError(label)


def main():
    package, output, editor = map(Path, sys.argv[sys.argv.index("--") + 1:])
    sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "python"))
    from texture_workshop import Client
    bpy.ops.preferences.addon_install(filepath=str(package))
    bpy.ops.preferences.addon_enable(module="seamstress_live_link")
    import seamstress_live_link as addon
    session = output / "session.json"
    mesh = output / "dual.obj"
    mesh.write_text("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n"
                    "vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n"
                    "usemtl Enamel\nf 1/1 2/2 3/3\nusemtl Glass\nf 1/1 3/3 4/4\n", encoding="utf-8")
    process = subprocess.Popen([str(editor), "--workspace", str(output), "--session", str(session)], cwd=output)
    try:
        wait(session.is_file, "Native editor session")
        client = Client(session)
        client._edit("asset.import", path=mesh.name, resolution=[64,64])
        desc = client.call("live_link.describe")
        a, b = desc["sets"]
        def fill(row, value):
            return client._edit("asset.layer.add", name="Painted roughness", texture_set_id=row["id"],
                                channels={"roughness": [value,value,value,1.]}, operation={"type": "fill"})
        first = fill(a, .25)["selected_layer"]
        fill(b, .8)
        def asset_toolbar():
            regions = client.view()["regions"]
            return regions.get("asset-export-menu") and regions.get("blender-live-link")
        def invitation():
            addon.tick()
            return addon.runtime.invitation
        # Import switches the editor from its tile toolbar to the asset editor.
        # Both have a Link button, and its region moves as the new layout settles.
        info = None
        for _ in range(3):
            rect = wait(asset_toolbar, "Native asset toolbar")
            x, y = (rect[0]+rect[2])/2, (rect[1]+rect[3])/2
            client.send_input([dict(type="move", x=x, y=y)])
            time.sleep(.1)
            for pressed in [True,False]:
                client.send_input([dict(type="button", x=x, y=y, button="primary", pressed=pressed)])
                time.sleep(.1)
            try:
                info = wait(invitation, "Seamstress-first invitation", 3)
                break
            except TimeoutError:
                continue
        assert info, f"No invitation after clicking native toolbar region {rect}"
        assert info["document"] == desc["document"]
        assert bpy.ops.seamstress.connect(filepath=info["session_file"], document=info["document"], mode="import") == {'FINISHED'}
        def settled():
            addon.tick()
            s = addon.runtime
            if s.phase == "idle":
                raise RuntimeError(s.status)
            return s if "· full ·" in s.status else None
        state = wait(settled, "Initial two material frame")
        obj = state.object
        assert len(obj.material_slots) == 2
        def read_outputs():
            result = {}
            for slot in obj.material_slots:
                shader = slot.material.node_tree.nodes.get("Principled BSDF")
                node = shader.inputs["Roughness"].links[0].from_node
                result[node[addon.materials.TAG].split("/")[-2]] = node.image.pixels[0]
            return result
        initial = read_outputs()
        assert abs(initial[str(a["id"])]-.25)<.005 and abs(initial[str(b["id"])]-.8)<.005, initial
        edit = client._edit("asset.layer.update", texture_set_id=a["id"], layer_id=first,
                            channels={"roughness": [.6,.6,.6,1.]})
        def settled_revision(revision):
            return lambda: settled() and state.status.endswith(f"revision {revision}")
        wait(settled_revision(edit["revision"]), "Updated roughness")
        changed = read_outputs()
        assert abs(changed[str(a["id"])]-.6)<.005 and changed[str(b["id"])] == initial[str(b["id"])], changed
        undo = client.undo()
        wait(settled_revision(undo["revision"]), "Undo restored roughness")
        assert read_outputs() == initial
        bpy.ops.seamstress.disconnect()
        assert bpy.ops.seamstress.connect(filepath=str(session), mode="resume") == {'FINISHED'}
        wait(settled, "Reconnected")
        assert read_outputs() == initial
        bpy.ops.wm.save_as_mainfile(filepath=str(output / "linked-materials.blend"))
        result = dict(blender=bpy.app.version_string, native_button=True, invitation_matched=True,
                      imported_slots=len(obj.material_slots), before=initial, after=changed, undo=True, reconnected=True)
        (output / "mesh-roundtrip.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        print(json.dumps(result))
    finally:
        process.terminate()
        process.wait(timeout=15)
        session.unlink(missing_ok=True)


if __name__ == "__main__":
    main()
