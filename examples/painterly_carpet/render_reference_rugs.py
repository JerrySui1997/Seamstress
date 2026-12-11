"""Present exported Texture Workshop rugs without repainting their maps."""
import argparse
import json
from pathlib import Path
import sys

import bpy
from mathutils import Vector

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "laundromat"))
from render_scene import area, bind, import_exported_asset, import_materials


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("textures", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--samples", type=int, default=64)
    parser.add_argument("--width", type=int, default=1600)
    parser.add_argument("--unlit", action="store_true")
    parser.add_argument("--name", choices=["rugs", "carpet"], default="rugs")
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
    args.output.mkdir(parents=True, exist_ok=False)
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    objects = import_exported_asset(args.textures.resolve(), split_groups=True)
    materials = import_materials(args.textures.resolve())
    bind(objects, materials)
    if args.unlit:
        for material in set(materials.values()):
            nodes, links = material.node_tree.nodes, material.node_tree.links
            shader = nodes.get("Principled BSDF")
            base = shader.inputs["Base Color"].links[0].from_socket
            emission = nodes.new("ShaderNodeEmission")
            links.new(base, emission.inputs["Color"])
            links.new(emission.outputs[0], nodes.get("Material Output").inputs["Surface"])

    bpy.ops.mesh.primitive_plane_add(size=200)
    floor = bpy.context.object
    floor.name = "Plain matte display support"
    material = bpy.data.materials.new("Matte brown neutral")
    material.use_nodes = True
    shader = material.node_tree.nodes.get("Principled BSDF")
    shader.inputs["Base Color"].default_value = (.060, .049, .038, 1)
    shader.inputs["Roughness"].default_value = 1
    floor.data.materials.append(material)
    area("Broad neutral window", (-3.5, -1.5, 5), (0, 0, 0), (1, .95, .86), 380, 5)
    area("Soft fill", (3, 2, 4), (0, 0, 0), (.84, .9, 1), 110, 6)

    scene = bpy.context.scene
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
    background.inputs["Color"].default_value = (.22, .20, .16, 1)
    background.inputs["Strength"].default_value = .42
    scene.view_settings.view_transform = "Standard"
    scene.view_settings.exposure = 0
    scene.render.resolution_x = args.width
    scene.render.resolution_y = round(args.width * .72)
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"
    data = bpy.data.cameras.new("Rug inspection camera")
    camera = bpy.data.objects.new("Rug inspection camera", data)
    scene.collection.objects.link(camera)
    scene.camera = camera
    data.type = "ORTHO"
    data.ortho_scale = 4.7
    views = [(f"{args.name}-oblique", (.7, -6, 4.4), (0, .02, 0)),
             (f"{args.name}-top", (0, 0, 7), (0, 0, 0))]
    metadata = []
    for name, eye, target in views:
        camera.location = eye
        direction = Vector(target) - camera.location
        camera.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
        scene.render.filepath = str(args.output.resolve() / f"{name}.png")
        bpy.ops.render.render(write_still=True)
        metadata.append({"name": name, "eye": eye, "target": target})
    # Open the delivered scene at the same view as the primary comparison image.
    name, eye, target = views[0]
    camera.location = eye
    camera.rotation_euler = (Vector(target)-camera.location).to_track_quat("-Z", "Y").to_euler()
    scene.render.filepath = str(args.output.resolve() / f"{name}.png")
    bpy.ops.file.pack_all()
    bpy.ops.wm.save_as_mainfile(filepath=str(args.output.resolve() / f"textured-{args.name}.blend"))
    evidence = {"surface_color_source": "Only Texture Workshop exported PNG maps",
                "material_manifest": str(args.textures.resolve()/"texture-workshop.json"),
                "view_transform": "Standard", "unlit": args.unlit,
                "views": metadata, "blender": bpy.app.version_string}
    (args.output/"evidence.json").write_text(json.dumps(evidence, indent=2), encoding="utf8")


if __name__ == "__main__":
    main()
