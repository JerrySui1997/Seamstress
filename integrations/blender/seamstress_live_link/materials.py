"""Bind mapped channels to artist-selected Blender targets."""
import itertools
import struct
import zlib
from functools import lru_cache

import bpy
import numpy as np


TAG = "seamstress_live_output"
SOCKETS = {"base_color": "Base Color", "roughness": "Roughness", "metallic": "Metallic",
           "emission": "Emission Color", "normal": "Normal"}
CHANNELS = (*SOCKETS, "height", "occlusion", "opacity")


class BindingChanges:
    """Roll back setup if the first committed frame never arrives."""
    def __init__(self):
        self.undos = []

    def discard(self):
        self.undos.clear()

    def restore(self):
        for action in reversed(self.undos):
            try:
                action()
            except (ReferenceError, RuntimeError, KeyError):
                pass  # A user can remove a target while the editor is working.
        self.discard()

    def tag(self, node, target):
        old_tag, old_image = node.get(TAG), node.image
        def undo():
            if node.get(TAG) == target:
                if not node.image or node.image.get(TAG) == target:
                    node.image = old_image
                if old_tag is None:
                    node.pop(TAG, None)
                else:
                    node[TAG] = old_tag
        self.undos.append(undo)
        node[TAG] = target

    def node(self, tree, kind):
        node = tree.nodes.new(kind)
        self.undos.append(lambda: tree.nodes.remove(node))
        return node

    def connect(self, tree, source, destination):
        link = tree.links.new(source, destination)
        self.undos.append(lambda: tree.links.remove(link))


def key(link, set_id, channel):
    return f"{link}/{set_id}/{channel}"


def texture_node(context):
    tree = getattr(context.space_data, "edit_tree", None)
    if tree is None:
        material = context.object and context.object.active_material
        tree = material and material.node_tree
    node = tree and tree.nodes.active
    return node if node and node.type == 'TEX_IMAGE' else None


def selected_image(context):
    if context.area and context.area.type == 'IMAGE_EDITOR':
        return context.space_data.image
    node = texture_node(context)
    return node and node.image


def node_trees():
    owners = itertools.chain(bpy.data.materials, bpy.data.worlds, bpy.data.lights)
    return itertools.chain((item.node_tree for item in owners if item.node_tree),
                           (tree for tree in bpy.data.node_groups if tree.type == 'SHADER'))


def material_for(slot, original, imported):
    if slot.material is None:
        return False
    name = slot.material.name
    return name == original or (imported and name.rsplit(".", 1)[0] == original)


def bind_mesh(obj, description, link, changes, imported=False):
    if not obj or obj.type != 'MESH':
        raise ValueError("Select a UV-mapped mesh, or choose Import Linked Mesh")
    slots = list(obj.material_slots)
    rows = description["sets"]
    if not slots and len(rows) == 1:
        new_mat = bpy.data.materials.new(rows[0]["material"])
        obj.data.materials.append(new_mat)
        changes.undos.append(lambda: obj.data.materials.pop(index=0) if obj.data.materials[0] == new_mat else None)
        slots = list(obj.material_slots)
    unresolved = []
    for row in rows:
        name = row["mesh_material"] if imported else row["material"]
        candidates = [slot for slot in slots if material_for(slot, name, imported)]
        if not candidates and len(slots) == len(rows) == 1:
            candidates = slots
        if not candidates:
            unresolved.append(row["name"])
            continue
        for slot in candidates:
            if not slot.material:
                slot.material = bpy.data.materials.new(name)
                changes.undos.append(lambda slot=slot: setattr(slot, "material", None))
            mat = slot.material
            if mat.library or mat.users > 1:
                old, old_link = mat, slot.link
                mat = mat.copy()
                slot.link = 'OBJECT'
                slot.material = mat
                def restore_slot(slot=slot, old=old, old_link=old_link, mat=mat):
                    if slot.material == mat:
                        slot.material = old
                        slot.link = old_link
                changes.undos.append(restore_slot)
            configure_material(mat, link, row, unresolved, changes)
    return unresolved


def configure_material(mat, link, row, unresolved, changes):
    mat.use_nodes = True
    tree = mat.node_tree
    output = next((n for n in tree.nodes if n.type == 'OUTPUT_MATERIAL' and n.is_active_output), None)
    surface = output and output.inputs.get("Surface")
    bsdf = surface.links[0].from_node if surface and surface.is_linked else None
    if not bsdf or bsdf.type != 'BSDF_PRINCIPLED':
        unresolved.append(mat.name)
        return
    assigned = {}
    for idx, (channel, socket_name) in enumerate(SOCKETS.items()):
        socket = bsdf.inputs[socket_name]
        if channel == "normal":
            normal = socket.links[0].from_node if socket.is_linked else None
            if normal is None:
                normal = changes.node(tree, "ShaderNodeNormalMap")
                normal.location = (bsdf.location.x - 230, bsdf.location.y - idx * 250)
                changes.connect(tree, normal.outputs["Normal"], socket)
            if normal.type != 'NORMAL_MAP' or normal.space != 'TANGENT':
                unresolved.append(f"{mat.name} / Normal")
                continue
            if any(edge.to_socket != socket for edge in normal.outputs["Normal"].links):
                unresolved.append(f"{mat.name} / Normal")
                continue
            socket = normal.inputs["Color"]
        node = socket.links[0].from_node if socket.is_linked else None
        if node is None:
            node = changes.node(tree, "ShaderNodeTexImage")
            node.location = (bsdf.location.x - 550, bsdf.location.y - idx * 250)
            node.label = "Seamstress " + socket_name
            changes.connect(tree, node.outputs["Color"], socket)
        if node.type != 'TEX_IMAGE' or node in assigned:
            unresolved.append(f"{mat.name} / {socket_name}")
            continue
        # Replacing a node's image affects every outgoing link. Match only the
        # direct color input and the optional base-color coverage connection.
        allowed = [(node.outputs["Color"], socket)]
        if channel == "base_color":
            allowed.append((node.outputs["Alpha"], bsdf.inputs["Alpha"]))
        if any((edge.from_socket, edge.to_socket) not in allowed
               for output in node.outputs for edge in output.links):
            unresolved.append(f"{mat.name} / {socket_name}")
            continue
        assigned[node] = channel
        changes.tag(node, key(link, row["id"], channel))
        if channel == "base_color" and not bsdf.inputs["Alpha"].is_linked:
            changes.connect(tree, node.outputs["Alpha"], bsdf.inputs["Alpha"])
        if channel == "emission" and not bsdf.inputs["Emission Strength"].is_linked and bsdf.inputs["Emission Strength"].default_value == 0:
            bsdf.inputs["Emission Strength"].default_value = 1
            changes.undos.append(lambda: setattr(bsdf.inputs["Emission Strength"], "default_value", 0)
                                 if bsdf.inputs["Emission Strength"].default_value == 1 else None)


def targets(link):
    prefix = link + "/"
    return {n.get(TAG) for tree in node_trees() for n in tree.nodes
            if n.type == 'TEX_IMAGE' and str(n.get(TAG, "")).startswith(prefix)}


def show(scene, images, image_area=None):
    for tree in node_trees():
        if not tree.library:
            for node in tree.nodes:
                image = images.get(node.get(TAG))
                if image is not None and node.type == 'TEX_IMAGE' and node.image != image:
                    node.image = image
    standalone = images.get(scene.get("seamstress_image_view"))
    for screen in bpy.data.screens:
        for area in screen.areas:
            if area.type == 'IMAGE_EDITOR' and standalone is not None:
                current = area.spaces.active.image
                if area.as_pointer() == image_area or (current and current.get(TAG) == standalone.get(TAG)):
                    area.spaces.active.image = standalone
            if area.type in {'IMAGE_EDITOR', 'VIEW_3D', 'NODE_EDITOR'}:
                area.tag_redraw()


def decode(buffer, item):
    w, h = item["width"], item["height"]
    formats = {"rgba8_data": "u1", "rgba8_srgb": "u1",
               "rgba16le_data": "<u2", "rgba16le_srgb": "<u2"}
    dtype = np.dtype(formats[item["encoding"]])
    if min(w, h) < 1 or item["offset"] < 0 or item["length"] != w * h * 4 * dtype.itemsize:
        raise ValueError("Invalid shared map dimensions")
    src = np.frombuffer(buffer, dtype=dtype, offset=item["offset"], count=w*h*4).reshape(h, w, 4)
    values = np.ascontiguousarray(src[::-1], dtype=np.float32)
    values *= 1 / np.iinfo(dtype).max
    if item["encoding"].endswith("_srgb"):
        rgb = values[:, :, :3]
        # Use a bounded lookup table, avoiding full-resolution temporary float arrays.
        rgb[:] = linear_lut(dtype.itemsize)[src[::-1, :, :3]]
    return values


@lru_cache(maxsize=2)
def linear_lut(size):
    x = np.linspace(0, 1, 1 << (8 * size), dtype=np.float32)
    return np.where(x <= 0.04045, x / 12.92, ((x + 0.055) / 1.055) ** 2.4)


def write_image(cache, target, quality, label, item, values):
    entry = (target, quality)
    image = cache.get(entry)
    if image is None:
        image = next((i for i in bpy.data.images if i.get(TAG) == target and i.get("seamstress_quality") == quality), None)
    w, h = item["width"], item["height"]
    if image is None:
        image = bpy.data.images.new(f"{label} · {item['channel']} ({quality})",
                                    width=w, height=h, alpha=True, float_buffer=True)
        image[TAG] = target
        image["seamstress_quality"] = quality
        image.use_fake_user = quality == "full"
    cache[entry] = image
    if item.get("height_range_metres") is not None:
        image["seamstress_height_range_metres"] = item["height_range_metres"]
    color = item["encoding"].endswith("_srgb")
    image.colorspace_settings.name = "Linear Rec.709" if color else "Non-Color"
    # Texture RGB and coverage are independent, including at zero opacity.
    # Blender's straight-alpha EXR packing would premultiply these samples.
    image.alpha_mode = 'CHANNEL_PACKED'
    if tuple(image.size) != (w, h):
        image.scale(w, h)
    image.pixels.foreach_set(values.ravel())
    image.update()
    return image


def snapshot_image(image, path):
    """Write a 16-bit PNG copy of the current pixels, including unsaved painting."""
    if image.source not in {'FILE', 'GENERATED'} or not image.has_data:
        raise ValueError("Choose a loaded single image")
    w, h = image.size
    values = np.empty(w*h*4, dtype=np.float32)
    image.pixels.foreach_get(values)
    values = values.reshape(h, w, 4)
    if not image.colorspace_settings.is_data:
        rgb = values[:, :, :3]
        if image.alpha_mode == 'PREMUL':
            alpha = values[:, :, 3:]
            np.divide(rgb, alpha, where=alpha > 0, out=rgb)
        # Blender exposes ordinary byte images in their storage encoding.
        # Float RGB buffers are in scene-linear space.
        if image.is_float or image.colorspace_settings.name == "Linear Rec.709":
            rgb[:] = np.where(rgb <= 0.0031308, rgb * 12.92,
                              1.055 * np.maximum(rgb, 0) ** (1/2.4) - 0.055)
    rows = np.rint(values[::-1].clip(0, 1) * 65535).astype(">u2")
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    with path.open("xb") as file:
        file.write(b"\x89PNG\r\n\x1a\n")
        file.write(chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 16, 6, 0, 0, 0)))
        compressor = zlib.compressobj(1)
        for row in rows:
            data = compressor.compress(b"\0" + row.tobytes())
            if data:
                file.write(chunk(b"IDAT", data))
        file.write(chunk(b"IDAT", compressor.flush()))
        file.write(chunk(b"IEND", b""))
