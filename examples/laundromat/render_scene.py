"""Render the modeled reference scene using materials exported by Texture Workshop."""
import argparse
import bpy
import json
import math
from mathutils import Matrix, Vector
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from reference_details import add_reference_details


def image_node(nodes, directory, name, color=False):
    node = nodes.new("ShaderNodeTexImage")
    node.image = bpy.data.images.load(str(directory / (name + ".png")), check_existing=True)
    node.image.colorspace_settings.name = "sRGB" if color else "Non-Color"
    node.interpolation = "Linear"
    return node


def import_materials(directory):
    manifest = json.loads((directory / "texture-workshop.json").read_text(encoding="utf-8"))
    result = {}
    for entry in manifest["materials"]:
        material = bpy.data.materials.new("Workshop " + entry["name"])
        material.use_nodes = True
        nodes = material.node_tree.nodes
        links = material.node_tree.links
        shader = nodes.get("Principled BSDF")
        maps = directory / entry["directory"]
        base = image_node(nodes, maps, "base_color", color=True)
        links.new(base.outputs["Color"], shader.inputs["Base Color"])
        links.new(base.outputs["Alpha"], shader.inputs["Alpha"])
        for name, socket in (("roughness", "Roughness"), ("metallic", "Metallic")):
            node = image_node(nodes, maps, name)
            links.new(node.outputs["Color"], shader.inputs[socket])
        normal = image_node(nodes, maps, "normal")
        normal_map = nodes.new("ShaderNodeNormalMap")
        normal_map.space = "TANGENT"
        links.new(normal.outputs["Color"], normal_map.inputs["Color"])
        links.new(normal_map.outputs["Normal"], shader.inputs["Normal"])
        emission = image_node(nodes, maps, "emission", color=True)
        links.new(emission.outputs["Color"], shader.inputs["Emission Color"])
        shader.inputs["Emission Strength"].default_value = 1
        result[entry["name"]] = material
        result[entry["mesh_material"]] = material
    return result


def bind(objects, materials):
    for obj in objects:
        for slot in obj.material_slots:
            name = slot.material.name.replace(" ", "_")
            base, separator, suffix = name.rpartition(".")
            if separator and suffix.isdigit() and base in materials:
                name = base
            slot.material = materials[name]


def import_exported_asset(directory, split_groups=False):
    bpy.ops.wm.obj_import(filepath=str(directory / "asset.obj"), forward_axis="NEGATIVE_Z",
                          up_axis="Y", use_split_groups=split_groups)
    return list(bpy.context.selected_objects)


def resize_wall_panel(obj, width, height=1):
    vertices = obj.data.vertices
    # OBJ import rotates local Y into world Z and local Z into wall width.
    middle_y = (min(v.co.y for v in vertices) + max(v.co.y for v in vertices)) / 2
    middle_z = (min(v.co.z for v in vertices) + max(v.co.z for v in vertices)) / 2
    for vertex in vertices:
        vertex.co.y = middle_y + (vertex.co.y - middle_y) * height
        vertex.co.z = middle_z + (vertex.co.z - middle_z) * width


def area(name, position, target, color, power, size, size_y=None):
    data = bpy.data.lights.new(name, "AREA")
    data.energy = power
    data.color = color
    data.shape = "RECTANGLE"
    data.size = size
    data.size_y = size_y or size
    obj = bpy.data.objects.new(name, data)
    bpy.context.scene.collection.objects.link(obj)
    obj.location = position
    obj.rotation_euler = (Vector(target)-obj.location).to_track_quat("-Z", "Y").to_euler()
    return obj


def emissive(name, color, strength):
    material = bpy.data.materials.new(name)
    material.use_nodes = True
    shader = material.node_tree.nodes.get("Principled BSDF")
    shader.inputs["Base Color"].default_value = (*color, 1)
    shader.inputs["Emission Color"].default_value = (*color, 1)
    shader.inputs["Emission Strength"].default_value = strength
    return material


def tube(name, start, end, radius, material):
    center = (Vector(start)+Vector(end))*0.5
    delta = Vector(end)-Vector(start)
    bpy.ops.mesh.primitive_cylinder_add(vertices=24, radius=radius, depth=delta.length, location=center)
    obj = bpy.context.object
    obj.name = name
    obj.rotation_euler = delta.to_track_quat("Z", "Y").to_euler()
    obj.data.materials.append(material)
    for face in obj.data.polygons:
        face.use_smooth = True
    return obj


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("geometry", type=Path)
    parser.add_argument("textures", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--samples", type=int, default=64)
    parser.add_argument("--width", type=int, default=1920)
    parser.add_argument("--washer-export", type=Path)
    parser.add_argument("--washer-variants", nargs="*", type=Path, default=[])
    parser.add_argument("--camera", nargs=3, type=float, default=(3.888, -1.939, 0.291))
    parser.add_argument("--target", nargs=3, type=float, default=(-3.87, 2.33, 1.91))
    parser.add_argument("--lens", type=float, default=27.43)
    parser.add_argument("--upper-offset", type=float, default=1.075)
    args = parser.parse_args(sys.argv[sys.argv.index("--")+1:])
    args.output.mkdir(parents=True, exist_ok=False)
    bpy.ops.wm.open_mainfile(filepath=str(args.geometry.resolve() / "reference-assets.blend"))
    # Reimport the delivered geometry so final UVs match the portable export.
    for obj in list(bpy.context.scene.objects):
        if obj.type == "MESH":
            bpy.data.objects.remove(obj, do_unlink=True)
    washer_export = (args.washer_export or args.textures / "washer-export").resolve()
    room_export = args.textures.resolve() / "room-export"
    washer = import_exported_asset(washer_export, split_groups=True)
    washer_materials = import_materials(washer_export)
    bind(washer, washer_materials)
    reference_manifest = json.loads((washer_export / "texture-workshop.json").read_text(encoding="utf-8"))
    variants = [washer_materials]
    for directory in args.washer_variants:
        manifest = json.loads((directory / "texture-workshop.json").read_text(encoding="utf-8"))
        if manifest["mesh_hash"] != reference_manifest["mesh_hash"]:
            raise ValueError(f"Washer variant has incompatible mesh identity: {directory}")
        variants.append(import_materials(directory.resolve()))
    for source in washer:
        source["asset_part"] = source.name
        source.name = "Washer source " + source.name
    room = import_exported_asset(room_export, split_groups=True)
    room_materials = import_materials(room_export)
    bind(room, room_materials)
    window_glow = emissive("Red doorway window", (1, 0.015, 0.003), 0.8)
    dark_pipe = bpy.data.materials.new("Dark ceiling pipe")
    dark_pipe.diffuse_color = (0.035, 0.028, 0.024, 1)
    dark_pipe.use_nodes = True
    dark_pipe.node_tree.nodes.get("Principled BSDF").inputs["Base Color"].default_value = (0.035, 0.028, 0.024, 1)
    dark_pipe.node_tree.nodes.get("Principled BSDF").inputs["Roughness"].default_value = 0.76
    for part in room:
        if part.name in {f"part_{index}" for index in range(3, 9)}:
            part.location.y -= 0.85
        if part.name == "part_7":
            resize_wall_panel(part, 0.62, 0.68)
            part.data.materials.clear()
            part.data.materials.append(window_glow)
        if part.name in {f"part_{index}" for index in range(31, 38)}:
            resize_wall_panel(part, 0.65)
            part.location.y += 0.65
            part.location.z += 0.18
            if part.name != "part_31":
                part.hide_render = True
        if part.name in {f"part_{index}" for index in range(11, 29)}:
            part.data.materials.clear()
            part.data.materials.append(dark_pipe)
        if part.name in {f"part_{index}" for index in range(38, 42)}:
            pivot = Vector((-2.96, -0.82, 0))
            scale = Matrix.Diagonal((1.2, 1.2, 1, 1))
            part.matrix_world = (Matrix.Translation((0.35, 0.3, 0))
                                 @ Matrix.Translation(pivot) @ scale
                                 @ Matrix.Translation(-pivot) @ part.matrix_world)
    add_reference_details(room_materials)
    moving_door = {"part_18", "part_19", "part_20", "part_27", "part_28"}
    hinge = Vector((-0.30, -0.418, 0.49))
    open_doors = {(0, 1): -65, (4, 0): -58}
    for column in range(9):
        for row in range(2):
            for source in washer:
                copy = source.copy()
                copy.data = source.data
                copy.name = f"Washer {column+1}-{row+1} {source.name}"
                variant = variants[(column*2+row) % len(variants)]
                for index, source_slot in enumerate(source.material_slots):
                    for key in ("Painted_surfaces", "Hardware"):
                        if source_slot.material == washer_materials[key]:
                            copy.material_slots[index].link = "OBJECT"
                            copy.material_slots[index].material = variant[key]
                            break
                if source["asset_part"] in {"part_11", "part_16", "part_17"}:
                    copy.hide_render = True
                offset = Vector((-3.18+column*0.93, 0.38, row*args.upper_offset))
                angle = open_doors.get((column, row))
                if angle is not None and source["asset_part"] in moving_door:
                    copy.matrix_world = (Matrix.Translation(offset) @ Matrix.Translation(hinge)
                                         @ Matrix.Rotation(math.radians(angle), 4, "Z")
                                         @ Matrix.Translation(-hinge) @ source.matrix_world)
                else:
                    copy.location += offset
                bpy.context.scene.collection.objects.link(copy)
    for source in washer:
        source.hide_render = True
        source.hide_viewport = True
    # Physical luminaire geometry emits the same red and warm light as the fixtures.
    red = emissive("Red fluorescent phosphor", (1, 0.035, 0.007), 7)
    warm = emissive("Warm incandescent filament", (1, 0.07, 0.012), 20)
    for offset in (0, 0.09):
        tube("Red fluorescent tube", (0, -2.0 + offset, 3.1),
             (-4.1, -1.3 + offset, 3.1), 0.017, red)
    bpy.ops.mesh.primitive_uv_sphere_add(segments=24, ring_count=12, radius=0.13,
                                       location=(-5.05, -2.35, 3.12))
    bpy.context.object.name = "Wall lamp diffuser"
    bpy.context.object.data.materials.append(warm)
    area("Red overhead wash", (-3.8, -0.8, 3.05), (-2, 0, 0.8), (1, 0.006, 0.003), 1200, 1.8, 0.3)
    area("Warm doorway lamp", (-5.0, -2.3, 2.9), (-3.2, -0.7, 0.8), (1, 0.025, 0.008), 360, 0.5)
    area("Muted green wall", (-4.0, -0.4, 2.1), (-5.33, -0.1, 1.4), (0.22, 0.46, 0.13), 42, 1.3)
    area("Cool strip reflection", (2.2, -1.6, 2.95), (1.1, 0.4, 1.1), (0.32, 0.64, 0.47), 48, 4.5, 0.18)
    area("Soft camera fill", (4.8, -5.5, 2.7), (1, 0, 1), (0.28, 0.37, 0.48), 12, 4)
    area("Red floor bounce", (-4, -3.8, 0.6), (-1, 0, 0.8), (1, 0.015, 0.003), 120, 1.5)
    camera_data = bpy.data.cameras.new("Reference view")
    camera = bpy.data.objects.new("Reference view", camera_data)
    bpy.context.scene.collection.objects.link(camera)
    camera.location = args.camera
    target = Vector(args.target)
    camera.rotation_euler = (target-camera.location).to_track_quat("-Z", "Y").to_euler()
    camera_data.lens = args.lens
    scene = bpy.context.scene
    scene.camera = camera
    scene.render.engine = "CYCLES"
    scene.cycles.samples = args.samples
    scene.cycles.use_denoising = True
    preferences = bpy.context.preferences.addons["cycles"].preferences
    preferences.compute_device_type = "OPTIX"
    preferences.get_devices()
    for device in preferences.devices:
        device.use = device.type == "OPTIX"
    scene.cycles.device = "GPU"
    scene.cycles.transparent_max_bounces = 16
    scene.world.use_nodes = True
    background = scene.world.node_tree.nodes.get("Background")
    background.inputs["Color"].default_value = (0.035, 0.045, 0.052, 1)
    background.inputs["Strength"].default_value = 0.075
    scene.render.resolution_x = args.width
    scene.render.resolution_y = round(args.width/1.93)
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"
    scene.view_settings.view_transform = "AgX"
    scene.view_settings.exposure = -1.15
    scene.render.filepath = str(args.output.resolve() / "laundromat.png")
    bpy.ops.file.pack_all()
    bpy.ops.wm.save_as_mainfile(filepath=str(args.output.resolve() / "laundromat.blend"))
    bpy.ops.render.render(write_still=True)
    evidence = {"blender": bpy.app.version_string, "engine": "Cycles", "device": "OPTIX",
                "samples": args.samples, "size": [scene.render.resolution_x, scene.render.resolution_y],
                "camera": {"position": list(camera.location), "target": list(target),
                           "lens_mm": camera_data.lens},
                "washer_columns": 9, "washer_rows": 2,
                "open_doors": [{"column": column+1, "row": row+1, "angle_degrees": angle}
                               for (column, row), angle in open_doors.items()],
                "material_manifests": [str(washer_export / "texture-workshop.json"),
                                       *[str(path.resolve() / "texture-workshop.json")
                                         for path in args.washer_variants],
                                       str(room_export / "texture-workshop.json")]}
    (args.output / "render-evidence.json").write_text(json.dumps(evidence, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
