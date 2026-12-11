"""Run via Blender --background --factory-startup --python-exit-code 1 --python ... -- ZIP OUTPUT."""
import json
import hashlib
import mmap
from pathlib import Path
import struct
import sys
import zlib
from unittest.mock import patch
from uuid import uuid4

import bpy
import numpy as np


def main():
    package, output = map(Path, sys.argv[sys.argv.index("--") + 1:])
    bpy.ops.preferences.addon_install(filepath=str(package))
    bpy.ops.preferences.addon_enable(module="seamstress_live_link")
    import seamstress_live_link as addon
    mats = addon.materials
    assert bpy.app.timers.is_registered(addon.tick)
    shared = bpy.data.materials.new("Shared image")
    shared.use_nodes = True
    tree = shared.node_tree
    shader = tree.nodes.get("Principled BSDF")
    texture = tree.nodes.new("ShaderNodeTexImage")
    ramp = tree.nodes.new("ShaderNodeValToRGB")
    tree.links.new(texture.outputs["Color"], shader.inputs["Base Color"])
    tree.links.new(texture.outputs["Color"], ramp.inputs["Fac"])
    scalar = tree.nodes.new("ShaderNodeTexImage")
    tree.links.new(scalar.outputs["Alpha"], shader.inputs["Metallic"])
    unresolved = []
    changes = mats.BindingChanges()
    mats.configure_material(shared, "test", {"id": 1}, unresolved, changes)
    assert "Shared image / Base Color" in unresolved and mats.TAG not in texture
    assert "Shared image / Metallic" in unresolved and mats.TAG not in scalar
    assert ramp.inputs["Fac"].links[0].from_node == texture
    changes.restore()
    # An ordinary loaded byte PNG already exposes sRGB pixel values.
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    source_path = output / "byte-source.png"
    source_path.write_bytes(b"\x89PNG\r\n\x1a\n" +
                            chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 6, 0, 0, 0)) +
                            chunk(b"IDAT", zlib.compress(bytes([0, 128, 96, 32, 255]))) + chunk(b"IEND", b""))
    source_image = bpy.data.images.load(str(source_path))
    assert not source_image.is_float
    byte_snapshot = output / "byte-copy.png"
    mats.snapshot_image(source_image, byte_snapshot)
    snapshot_data = byte_snapshot.read_bytes()
    samples = b""
    offset = 8
    while offset < len(snapshot_data):
        length, kind = struct.unpack_from(">I4s", snapshot_data, offset)
        if kind == b"IDAT":
            samples += snapshot_data[offset+8:offset+8+length]
        offset += 12 + length
    assert struct.unpack(">B4H", zlib.decompress(samples)) == (0, 128*257, 96*257, 32*257, 65535)

    bpy.ops.mesh.primitive_cube_add()
    obj = bpy.context.object
    mat = bpy.data.materials.new("Enamel")
    mat.use_nodes = True
    obj.data.materials.append(mat)
    glass = bpy.data.materials.new("Glass")
    glass.use_nodes = True
    obj.data.materials.append(glass)
    obj.data.polygons[0].material_index = 1
    principled = mat.node_tree.nodes.get("Principled BSDF")
    procedural = mat.node_tree.nodes.new("ShaderNodeTexNoise")
    mat.node_tree.links.new(procedural.outputs["Fac"], principled.inputs["Roughness"])
    original_node = mat.node_tree.nodes.new("ShaderNodeTexImage")
    original_img = bpy.data.images.new("Existing link", width=1, height=1)
    original_node.image = original_img
    original_node[mats.TAG] = "earlier-session/9/base_color"
    mat.node_tree.links.new(original_node.outputs["Color"], principled.inputs["Base Color"])
    original_nodes = set(mat.node_tree.nodes.keys())
    desc = {"kind": "asset", "document": "test", "revision": 3, "name": "Washer", "mesh_hash": "mesh",
            "sets": [{"id": 1, "name": "Body", "material": "Enamel", "mesh_material": "material_1"},
                     {"id": 2, "name": "Window", "material": "Glass", "mesh_material": "material_2"}]}
    addon.prepare(bpy.context)
    state = addon.runtime
    state.session = "same-local-session"
    # Choosing a new target must work even if this scene previously linked the same source.
    state.scene["seamstress_session"] = state.session
    state.scene["seamstress_identity"] = "mesh"
    state.scene["seamstress_binding"] = "earlier-session"
    state.phase = "describe"
    state.handle(desc)
    assert state.unmapped == "Enamel / Roughness", state.unmapped
    assert principled.inputs["Roughness"].links[0].from_node == procedural
    # Feed a real named mapping and verify orientation, transfer function, alpha and set isolation.
    item = {"set_id": 1, "channel": "base_color", "width": 2, "height": 2, "offset": 0,
            "length": 16, "encoding": "rgba8_srgb"}
    raw = bytes([255, 0, 0, 255, 0, 255, 0, 255, 128, 128, 128, 127, 0, 0, 255, 255])
    def apply(sequence, quality, data):
        item["content_hash"] = hashlib.sha256(data).hexdigest()
        name = "Local\\seamstress-test-" + uuid4().hex
        with mmap.mmap(-1, len(data), tagname=name) as segment:
            segment.write(data)
            state.phase = "receive"
            state.handle({"document": desc["document"], "sequence": sequence,
                          "frame": {"revision": 3, "mapping": name, "byte_length": len(data),
                                    "quality": quality, "maps": [item]}})
            assert state.phase == "apply"
            while state.phase == "apply":
                state.advance()
    apply(1, "preview", bytes(16))
    assert original_node.image != original_img and original_node[mats.TAG] != "earlier-session/9/base_color"
    initial_save = output / "before-first-full.blend"
    bpy.ops.wm.save_as_mainfile(filepath=str(initial_save))
    assert state.phase == "poll" and state.initial_binding and original_node.image == original_img
    state.stop("Cancelled before first committed frame")
    assert original_node.image == original_img and original_node[mats.TAG] == "earlier-session/9/base_color"
    assert set(mat.node_tree.nodes.keys()) == original_nodes
    addon.prepare(bpy.context)
    state.phase = "describe"
    state.handle(desc)
    apply(1, "full", raw)
    node = principled.inputs["Base Color"].links[0].from_node
    live_image = node.image
    assert live_image is not None
    assert np.allclose(live_image.pixels[:4], [0.21586]*3+[127/255], atol=.00002), list(live_image.pixels[:4])
    assert live_image.pixels[8:12] == (1., 0., 0., 1.) or list(live_image.pixels[8:12]) == [1.,0.,0.,1.]
    with patch.object(mats, "decode", side_effect=AssertionError("Identical map was decoded again")):
        apply(2, "preview", raw)
        assert node.image == live_image
    assert addon.after_undo in bpy.app.handlers.undo_post
    assert addon.after_undo in bpy.app.handlers.redo_post
    # Undo restoration can reallocate the image. Its cached content signature
    # cannot be reused even if the replacement happened to take the same address.
    live_image.pixels[0] = 1.0
    addon.after_undo(bpy.context.scene)
    assert state.phase == "poll" and state.sequence == 0
    apply(2, "full", raw)
    live_image = node.image
    assert abs(live_image.pixels[0] - .21586) < .00002
    normal = principled.inputs["Normal"].links[0].from_node
    assert normal.type == "NORMAL_MAP" and normal.space == 'TANGENT'
    assert glass.node_tree.nodes.get("Principled BSDF").inputs["Base Color"].links[0].from_node.image is None
    apply(3, "preview", bytes(16))
    assert node.image != live_image
    visible_preview = node.image
    bpy.ops.wm.save_as_mainfile(filepath=str(output / "during-preview.blend"))
    assert node.image == visible_preview
    addon.runtime.stop("Disconnected")
    assert node.image == live_image
    # Test persistence with a scene containing both generated and custom nodes.
    path = output / "persist.blend"
    bpy.ops.wm.save_as_mainfile(filepath=str(path))
    bpy.ops.wm.open_mainfile(filepath=str(path))
    loaded = bpy.data.materials["Enamel"].node_tree.nodes.get("Principled BSDF")
    image = loaded.inputs["Base Color"].links[0].from_node.image
    assert image.packed_file and np.allclose(image.pixels[:4], [0.21586]*3+[127/255], atol=.001), list(image.pixels[:4])
    assert loaded.inputs["Roughness"].links[0].from_node.type == 'TEX_NOISE'
    # A crop and a scalar role retain their dimensions and linear data interpretation.
    coded = dict(item, width=1, height=1, length=8, encoding="rgba16le_data")
    decoded = mats.decode(bytes.fromhex("008000000000ffff"), coded)
    assert decoded.shape == (1, 1, 4) and abs(decoded[0, 0, 0] - 32768/65535) < .00001
    mats.snapshot_image(image, output / "snapshot.png")
    assert (output / "snapshot.png").stat().st_size > 16
    # Normal Edit Mesh entry point, with only process launch intercepted.
    # The GLB must contain only the active object and retain both material assignments.
    bpy.context.preferences.addons["seamstress_live_link"].preferences.executable = bpy.app.binary_path
    obj = next(o for o in bpy.context.scene.objects if any(s.material and s.material.name == "Enamel" for s in o.material_slots))
    bpy.context.view_layer.objects.active = obj
    other = next(o for o in bpy.context.scene.objects if o != obj and o.type == 'MESH')
    other.select_set(True)
    with patch.object(addon.subprocess, "Popen") as launch:
        assert bpy.ops.seamstress.edit(kind="asset") == {'FINISHED'}
        args = launch.call_args.args[0]
        root = Path(args[args.index("--workspace") + 1])
        glb = (root / "mesh.glb").read_bytes()
        length = struct.unpack_from("<I", glb, 12)[0]
        document = json.loads(glb[20:20+length])
        assert len(document["meshes"]) == 1 and len(document["meshes"][0]["primitives"]) == 2
        assert {m["name"] for m in document["materials"]} == {"Enamel", "Glass"}
        assert other.select_get()
    addon.runtime.stop("Test completed")
    bpy.ops.wm.open_mainfile(filepath=str(initial_save))
    loaded_tree = bpy.data.materials["Enamel"].node_tree
    restored_node = loaded_tree.nodes.get("Principled BSDF").inputs["Base Color"].links[0].from_node
    assert restored_node.image.name == "Existing link" and restored_node[mats.TAG] == "earlier-session/9/base_color"
    assert set(loaded_tree.nodes.keys()) == original_nodes
    result = dict(blender=bpy.app.version_string, installed=True, mapping=True, offline_reopen=True,
                  custom_nodes_preserved=True, two_sets=True, glb_exported_active_mesh_only=True,
                  precommit_disconnect_and_save_preserved_original=True, identical_map_reused=True,
                  shared_image_nodes_preserved=True, byte_srgb_snapshot=True,
                  undo_refreshes_cached_images=True, preview_remains_visible_after_save=True)
    (output / "addon-checks.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
