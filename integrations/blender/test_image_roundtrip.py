"""Exercise Blender's Edit Image operator against the actual native editor.

Run in an isolated Blender profile with --python ... -- ZIP OUTPUT EDITOR.
"""
import json
import hashlib
from pathlib import Path
import sys
import time

import bpy
import numpy as np


def drag_crop(client, addon, node, crop, source_size):
    """Move the selected layer's native top-left crop handle with the button held."""
    client.set_view(mode="texture", target="input", inspector=0)
    client.wait_for_render(90)
    deadline = time.monotonic() + 10
    region = None
    while time.monotonic() < deadline and not region:
        region = client.view()["regions"].get("texture-image")
        addon.tick()
    assert region, "Native texture view did not expose the input image"
    l, t, r, b = region
    dx, dy = (r-l)/source_size[0], (b-t)/source_size[1]
    x, y = l+dx*crop[0], t+dy*crop[1]
    def button(x, y, pressed):
        client.send_input([dict(type="button", button="primary", x=x, y=y, pressed=pressed)])
    client.send_input([dict(type="move", x=x, y=y)])
    button(x,y,True)
    px, py = x, y
    updates = []
    started = time.monotonic()
    try:
        for i in range(1, 61):
            px, py = x+dx*i/2, y+dy*i/8
            client.send_input([dict(type="move", x=px, y=py)])
            # Pump the actual add-on between movements. Do not wait for the
            # image worker to complete or give the input a debounce interval.
            until = time.monotonic() + .020
            while time.monotonic() < until:
                addon.tick()
                if addon.runtime.phase == "idle":
                    raise RuntimeError(addon.runtime.status)
                img = node.image
                if img and img.get("seamstress_quality") == "preview":
                    dims = list(img.size)
                    if not updates or updates[-1]["size"] != dims:
                        witness = np.asarray(img.pixels[:], dtype=np.float32).tobytes()
                        updates.append(dict(size=dims, sequence=addon.runtime.sequence,
                                            elapsed_ms=round((time.monotonic() - started) * 1000),
                                            sha256=hashlib.sha256(witness).hexdigest()))
                time.sleep(.002)
    finally:
        button(px,py,False)
    project = client.project()
    final = project["layers"][-1]["operation"]["rect"]
    assert final[0] > crop[0]+10 and final[1] > crop[1], (crop,final)
    assert final[2:] == crop[2:], (crop,final)
    assert len({tuple(update["size"]) for update in updates}) >= 3, updates
    assert len({update["sha256"] for update in updates}) >= 3
    return updates, final, project["revision"]


def main():
    package, output, editor = map(Path, sys.argv[sys.argv.index("--") + 1:])
    repo = Path(__file__).resolve().parents[2]
    sys.path.insert(0, str(repo / "python"))
    from texture_workshop import Client
    bpy.ops.preferences.addon_install(filepath=str(package))
    bpy.ops.preferences.addon_enable(module="seamstress_live_link")
    import seamstress_live_link as addon
    bpy.context.preferences.addons[addon.__package__].preferences.executable = str(editor)
    obj = bpy.context.object
    material = bpy.data.materials.new("Standalone paint")
    material.use_nodes = True
    obj.active_material = material
    tree = material.node_tree
    node = tree.nodes.new("ShaderNodeTexImage")
    source = bpy.data.images.new("Input", width=96, height=48, float_buffer=True)
    grid = np.zeros((48, 96, 4), dtype=np.float32)
    grid[:, :, 0] = np.linspace(0.0, 1.0, 96)
    grid[:, :, 1] = np.linspace(0.0, 1.0, 48)[:, None]
    grid[:, :, 3] = 1.0
    source.pixels.foreach_set(grid.ravel())
    node.image = source
    tree.nodes.active = node
    tree.links.new(node.outputs["Color"], tree.nodes["Principled BSDF"].inputs["Base Color"])
    assert bpy.ops.seamstress.edit(kind="image") == {'FINISHED'}
    process = addon.runtime.process
    assert process is not None, "Blender did not start the native editor"
    session_path = Path(addon.runtime.session)
    def settle(size, revision=None):
        deadline = time.monotonic() + 90
        while time.monotonic() < deadline:
            addon.tick()
            state = addon.runtime
            if state.phase == "idle":
                raise RuntimeError(state.status)
            img = node.image
            if (img and tuple(img.size) == size and img.get("seamstress_quality") == "full" and
                    (revision is None or f"revision {revision}" in state.status)):
                return img
            time.sleep(.005)
        raise TimeoutError(str((addon.runtime.phase, addon.runtime.status)))
    try:
        settle((96, 48))
        client = Client(session_path)
        edit = client.add_layer("Crop for Blender", {"type": "crop", "rect": [8, 8, 80, 40]})
        image = settle((72,32), edit["revision"])
        client.export("comparison.png")
        reference = bpy.data.images.load(str(session_path.parent / "comparison.png"))
        pixels = np.array(image.pixels[:])
        exported = np.array(reference.pixels[:])
        max_error = float(np.abs(pixels - exported).max())
        assert max_error < .002, max_error
        held, final_crop, final_revision = drag_crop(client, addon, node, [8,8,80,40], [96,48])
        final_size = (final_crop[2]-final_crop[0], final_crop[3]-final_crop[1])
        image = settle(final_size, final_revision)
        client.export("after-drag.png")
        reference = bpy.data.images.load(str(session_path.parent / "after-drag.png"))
        pixels = np.array(image.pixels[:])
        drag_error = float(np.abs(pixels - np.array(reference.pixels[:])).max())
        assert drag_error < .002, drag_error
        assert bpy.ops.seamstress.disconnect() == {'FINISHED'}
        scene = output / "image-roundtrip.blend"
        assert bpy.ops.wm.save_as_mainfile(filepath=str(scene)) == {'FINISHED'}
        process.terminate()
        process.wait(timeout=15)
        session_path.unlink(missing_ok=True)
        assert bpy.ops.wm.open_mainfile(filepath=str(scene)) == {'FINISHED'}
        reloaded = bpy.data.materials["Standalone paint"].node_tree.nodes["Principled BSDF"].inputs["Base Color"].links[0].from_node.image
        assert reloaded.packed_file and tuple(reloaded.size) == final_size
        offline_error = float(np.abs(pixels - np.array(reloaded.pixels[:])).max())
        assert offline_error < .001, offline_error
        result = dict(blender=bpy.app.version_string, crop=[8,8,80,40], size=[72,32], revision=edit["revision"],
                      blender_first=True, max_linear_error_against_export=max_error, offline_reopen_error=offline_error,
                      editor_stopped_before_reopen=True)
        result.update(held_native_drag=held, final_drag_rect=final_crop, final_drag_revision=final_revision,
                      final_drag_size=list(final_size), max_drag_error_against_export=drag_error,
                      executable_sha256=hashlib.sha256(editor.read_bytes()).hexdigest(),
                      addon_sha256=hashlib.sha256(package.read_bytes()).hexdigest())
        (output / "image-roundtrip.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        print(json.dumps(result))
    finally:
        if process and process.poll() is None:
            process.terminate()
            process.wait(timeout=15)
        # This isolated session's credentials expire with its process.
        if process and process.poll() is not None:
            session_path.unlink(missing_ok=True)


if __name__ == "__main__":
    main()
