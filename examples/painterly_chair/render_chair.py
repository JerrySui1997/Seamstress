"""Render Texture Workshop's authored maps on the chair material study."""
import argparse
import json
from pathlib import Path
import sys

import bpy
from mathutils import Vector

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "laundromat"))
from render_scene import area, bind, import_exported_asset, import_materials


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("textures", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--samples", type=int, default=96)
    parser.add_argument("--width", type=int, default=1200)
    parser.add_argument("--unlit", action="store_true")
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
    args.output.mkdir(parents=True, exist_ok=False)
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    objects = import_exported_asset(args.textures.resolve(), split_groups=True)
    materials = import_materials(args.textures.resolve())
    bind(objects, materials)
    if args.unlit:
        for material in set(materials.values()):
            nodes = material.node_tree.nodes
            links = material.node_tree.links
            shader = nodes.get("Principled BSDF")
            base = shader.inputs["Base Color"].links[0].from_socket
            output = nodes.get("Material Output")
            emission = nodes.new("ShaderNodeEmission")
            emission.inputs["Strength"].default_value = 1
            links.new(base, emission.inputs["Color"])
            links.new(emission.outputs[0], output.inputs["Surface"])

    # The plain support catches a contact shadow without supplying surface detail.
    bpy.ops.mesh.primitive_plane_add(size=200, location=(0, 0, -0.015))
    floor = bpy.context.object
    floor.name = "Neutral studio floor"
    material = bpy.data.materials.new("Neutral matte support")
    material.use_nodes = True
    shader = material.node_tree.nodes.get("Principled BSDF")
    shader.inputs["Base Color"].default_value = (0.055, 0.048, 0.039, 1)
    shader.inputs["Roughness"].default_value = 1
    floor.data.materials.append(material)

    area("Large warm key", (-3.5, -4.0, 5.5), (0, 0, 0.8), (1, 0.85, 0.66), 520, 4)
    area("Soft neutral fill", (4, -1.5, 3.0), (0, 0, 1), (0.73, 0.82, 1), 110, 4)
    area("Back separation", (0, 3, 4), (0, 0, 1.0), (1, 0.78, 0.5), 140, 3)
    camera_data = bpy.data.cameras.new("Material study camera")
    camera = bpy.data.objects.new("Material study camera", camera_data)
    bpy.context.scene.collection.objects.link(camera)
    camera.location = (3.5, -5.5, 3.6)
    camera.rotation_euler = (Vector((0, 0.04, 0.95)) - camera.location).to_track_quat("-Z", "Y").to_euler()
    camera_data.type = "ORTHO"
    camera_data.ortho_scale = 3.5
    scene = bpy.context.scene
    scene.camera = camera
    scene.render.engine = "CYCLES"
    scene.cycles.samples = args.samples
    scene.cycles.use_denoising = True
    settings = bpy.context.preferences.addons["cycles"].preferences
    settings.compute_device_type = "OPTIX"
    settings.get_devices()
    for device in settings.devices:
        device.use = device.type == "OPTIX"
    scene.cycles.device = "GPU"
    scene.world.use_nodes = True
    background = scene.world.node_tree.nodes.get("Background")
    background.inputs["Color"].default_value = (0.13, 0.12, 0.10, 1)
    background.inputs["Strength"].default_value = 0.3
    scene.view_settings.view_transform = "Standard"
    scene.view_settings.exposure = -0.2
    scene.render.resolution_x = args.width
    scene.render.resolution_y = args.width
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"
    scene.render.filepath = str(args.output.resolve() / "chair.png")
    bpy.ops.file.pack_all()
    bpy.ops.wm.save_as_mainfile(filepath=str(args.output.resolve() / "chair.blend"))
    bpy.ops.render.render(write_still=True)
    evidence = {
        "blender": bpy.app.version_string,
        "material_manifest": str(args.textures.resolve() / "texture-workshop.json"),
        "mode": "unlit base color" if args.unlit else "roughness/metallic PBR",
        "samples": args.samples,
        "size": [args.width, args.width],
        "surface_color_source": "Texture Workshop exported maps",
    }
    (args.output / "evidence.json").write_text(json.dumps(evidence, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
