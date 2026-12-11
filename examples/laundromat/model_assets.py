"""Build UV-ready reference assets. Run with Blender in background mode."""
import bpy
import json
import math
from mathutils import Matrix, Vector
from pathlib import Path
import sys


def select(objects):
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objects:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]


def material(name, color):
    result = bpy.data.materials.new(name)
    result.diffuse_color = (*color, 1)
    return result


def finish(obj, name, surface, bevel=0):
    obj.name = name
    obj.data.materials.clear()
    obj.data.materials.append(surface)
    select([obj])
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    if bevel:
        modifier = obj.modifiers.new("Soft manufactured edges", "BEVEL")
        modifier.width = bevel
        modifier.segments = 3
        bpy.ops.object.modifier_apply(modifier=modifier.name)
    return obj


def box(name, location, size, surface, bevel=0.008):
    bpy.ops.mesh.primitive_cube_add(size=1, location=location)
    obj = bpy.context.object
    obj.dimensions = size
    return finish(obj, name, surface, bevel)


def cylinder(name, location, radius, depth, surface, vertices=48):
    bpy.ops.mesh.primitive_cylinder_add(vertices=vertices, radius=radius, depth=depth,
                                      location=location, rotation=(math.pi/2,0,0))
    return finish(bpy.context.object, name, surface, min(0.002,depth/5))


def torus(name, location, radius, thickness, surface):
    bpy.ops.mesh.primitive_torus_add(major_segments=64, minor_segments=12,
                                   major_radius=radius, minor_radius=thickness,
                                   location=location, rotation=(math.pi/2,0,0))
    obj = finish(bpy.context.object, name, surface)
    for polygon in obj.data.polygons:
        polygon.use_smooth = True
    return obj


def label(name, text, location, size, surface):
    bpy.ops.object.text_add(location=location, rotation=(math.pi/2,0,0))
    obj = bpy.context.object
    obj.data.body = text
    obj.data.size = size
    obj.data.extrude = 0.0005
    obj.data.align_x = "CENTER"
    bpy.ops.object.convert(target="MESH")
    return finish(bpy.context.object, name, surface)


def join_parts(name, objects):
    select(objects)
    bpy.ops.object.join()
    result = bpy.context.object
    result.name = name
    return result


def unwrap(objects):
    surfaces = {obj.data.materials[0] for obj in objects}
    for surface in surfaces:
        selected = [obj for obj in objects if obj.data.materials[0] == surface]
        select(selected)
        bpy.ops.object.mode_set(mode="EDIT")
        bpy.ops.mesh.select_all(action="SELECT")
        bpy.ops.uv.smart_project(angle_limit=math.radians(70), island_margin=0.007,
                                 area_weight=0.15, correct_aspect=True, scale_to_bounds=True)
        bpy.ops.object.mode_set(mode="OBJECT")


def export(objects, output, name):
    unwrap(objects)
    select(objects)
    bpy.ops.wm.obj_export(filepath=str(output / (name+".obj")), export_selected_objects=True,
                          forward_axis="NEGATIVE_Z", up_axis="Y", apply_modifiers=True,
                          export_uv=True, export_normals=True, export_materials=True,
                          export_triangulated_mesh=True, export_object_groups=True)
    data = {"parts":[],"triangles":0}
    for obj in objects:
        obj.data.calc_loop_triangles()
        data["triangles"] += len(obj.data.loop_triangles)
        data["parts"].append({"name":obj.name,"material":obj.data.materials[0].name})
    (output / (name+"-geometry.json")).write_text(json.dumps(data,indent=2),encoding="utf-8")


def washer(paint, metal):
    parts = []
    parts.append(box("Cabinet_Left",(-0.431,0,0.52),(0.038,0.76,1.02),paint))
    parts.append(box("Cabinet_Right",(0.431,0,0.52),(0.038,0.76,1.02),paint))
    parts.append(box("Cabinet_Top",(0,0,1.022),(0.85,0.76,0.04),paint))
    parts.append(box("Cabinet_Base",(0,0,0.025),(0.85,0.76,0.05),paint))
    parts.append(box("Cabinet_Back",(0,0.369,0.52),(0.84,0.028,0.98),paint))
    # The square annulus leaves a real circular opening into the drum.
    vertices, faces = [], []
    count = 96
    for radius in (0.304, None):
        for index in range(count):
            angle = 2*math.pi*index/count
            x,z = math.cos(angle),math.sin(angle)
            distance = radius if radius is not None else 0.424/max(abs(x),abs(z))
            vertices.append((x*distance,-0.386,0.49+z*distance))
    for index in range(count):
        following=(index+1)%count
        faces.append((index,following,following+count,index+count))
    mesh=bpy.data.meshes.new("Front aperture")
    mesh.from_pydata(vertices,[],faces)
    obj=bpy.data.objects.new("Front_Porcelain",mesh)
    bpy.context.collection.objects.link(obj)
    parts.append(finish(obj,"Front_Porcelain",paint))
    solid=obj.modifiers.new("Panel thickness","SOLIDIFY")
    solid.thickness=0.016
    select([obj])
    bpy.ops.object.modifier_apply(modifier=solid.name)
    parts.append(box("Control_RedBand",(0,-0.391,0.936),(0.856,0.04,0.157),paint,0.006))
    parts.append(box("Control_UpperStripe",(0,-0.416,1.003),(0.835,0.005,0.012),metal,0.001))
    parts.append(box("Control_LowerStripe",(0,-0.416,0.867),(0.835,0.005,0.012),metal,0.001))
    parts.append(box("Control_DisplayFrame",(-0.12,-0.423,0.943),(0.19,0.018,0.063),metal,0.004))
    parts.append(box("Control_Display",(-0.12,-0.435,0.943),(0.162,0.003,0.042),paint,0.001))
    parts.append(label("Control_DisplayDigits","36",(-0.12,-0.438,0.926),0.039,paint))
    parts.append(cylinder("Control_ChromeDial",(0.075,-0.435,0.945),0.032,0.037,metal))
    parts.append(box("Control_DialPointer",(0.075,-0.456,0.958),(0.004,0.003,0.019),paint,0.001))
    parts.append(box("Control_CoinPlate",(0.291,-0.42,0.944),(0.11,0.014,0.097),metal,0.003))
    parts.append(box("Control_CoinSlot",(0.291,-0.43,0.955),(0.007,0.006,0.051),metal,0.001))
    parts.append(label("Control_Brand","WASHCO",(-0.303,-0.416,0.938),0.028,paint))
    parts.append(label("Control_Number","07",(-0.303,-0.416,0.895),0.026,paint))
    parts.append(torus("Door_OuterChrome",(0,-0.409,0.49),0.311,0.019,metal))
    parts.append(torus("Door_PorcelainLip",(0,-0.426,0.49),0.288,0.018,paint))
    parts.append(torus("Door_RubberSeal",(0,-0.433,0.49),0.268,0.014,metal))
    bpy.ops.mesh.primitive_cylinder_add(vertices=64, radius=0.264, depth=0.25, end_fill_type="NOTHING",
                                      location=(0,-0.215,0.49), rotation=(math.pi/2,0,0))
    parts.append(finish(bpy.context.object,"Drum_Steel",metal))
    parts.append(cylinder("Drum_Back",(0,-0.089,0.49),0.262,0.009,metal,64))
    holes=[]
    for ring in range(1,7):
        radius=ring*0.036
        for index in range(ring*9):
            angle=index*2*math.pi/(ring*9)+ring*0.17
            holes.append(cylinder("Perforation",(radius*math.cos(angle),-0.096,0.49+radius*math.sin(angle)),0.0045,0.002,metal,8))
    parts.append(join_parts("Drum_Perforations",holes))
    for angle in (0,2*math.pi/3,4*math.pi/3):
        part=box("Drum_Paddle",(0.233*math.sin(angle),-0.21,0.49+0.233*math.cos(angle)),(0.04,0.21,0.025),metal,0.008)
        part.rotation_euler[1]=angle
        parts.append(part)
    bpy.ops.mesh.primitive_uv_sphere_add(segments=48, ring_count=20, location=(0,-0.442,0.49))
    glass=bpy.context.object
    glass.scale=(0.253,0.035,0.253)
    parts.append(finish(glass,"Door_Glass",metal))
    for polygon in glass.data.polygons:
        polygon.use_smooth=True
    parts.append(box("Door_Handle",(0.28,-0.467,0.49),(0.038,0.041,0.17),metal,0.015))
    parts.append(box("Door_Hinge",(-0.30,-0.418,0.49),(0.041,0.04,0.13),metal,0.008))
    bolts=[]
    for x in (-0.394,0.394):
        for z in (0.092,0.817):
            bolts.append(cylinder("Bolt",(x,-0.403,z),0.010,0.008,metal,12))
    parts.append(join_parts("Panel_Bolts",bolts))
    parts.append(box("Base_Kickplate",(0,-0.391,0.041),(0.79,0.025,0.037),metal,0.004))
    return parts


def room(paint, metal):
    parts=[box("Room_Floor",(0,-2.3,-0.075),(11,7,0.12),paint,0.01),
           box("Room_BackWall",(0,0.98,2.2),(11,0.15,4.5),paint,0.01),
           box("Room_LeftWall",(-5.45,-2.3,2.2),(0.15,7,4.5),paint,0.01)]
    for x in (-4.65,-3.3):
        parts.append(box("Door_Jamb",(x,0.858,1.2),(0.075,0.08,2.4),paint,0.01))
    parts.append(box("Door_Header",(-3.975,0.858,2.39),(1.43,0.08,0.08),paint,0.01))
    parts.append(box("Door_Leaf",(-3.975,0.88,1.15),(1.25,0.06,2.28),paint,0.008))
    parts.append(box("Door_Window",(-3.975,0.836,1.61),(0.97,0.018,0.52),metal,0.005))
    parts.append(box("Door_Kickplate",(-3.975,0.831,0.25),(1.08,0.018,0.3),metal,0.003))
    parts.append(box("Room_Ceiling",(0,-2.3,3.24),(11,7,0.12),paint,0.01))
    parts.append(box("Wall_LowerBand",(0,0.885,0.33),(10.9,0.025,0.62),paint,0.002))
    for index, y in enumerate((-0.15,-0.35,-0.58)):
        parts.append(pipe_between("Ceiling_Pipe",(-5.1,y,3.04-index*0.045),(5.2,y,3.04-index*0.045),0.034,metal))
        for x in (-4.8,-2.6,0,2.6,4.8):
            parts.append(pipe_between("Pipe_Collar",(x-0.035,y,3.04-index*0.045),(x+0.035,y,3.04-index*0.045),0.044,metal))
    parts.append(pipe_between("Wall_Conduit",(-4.95,0.77,0.2),(-4.95,0.77,2.88),0.016,metal))
    parts.append(box("Wall_Outlet",(-4.95,0.74,0.65),(0.09,0.05,0.12),paint,0.007))
    parts.append(box("Vent_Frame",(-4.0,0.77,2.75),(1.42,0.13,0.32),paint,0.012))
    for z in (2.65,2.69,2.73,2.77,2.81,2.85):
        parts.append(box("Vent_Slat",(-4.0,0.69,z),(1.24,0.025,0.012),metal,0.003))
    basket=[]
    for index in range(16):
        z=0.06+index*0.024
        bpy.ops.mesh.primitive_torus_add(major_segments=48,minor_segments=6,major_radius=0.30+z*0.14,
                                       minor_radius=0.007,location=(-2.96,-0.82,z))
        ring=bpy.context.object
        ring.scale=(1.35,0.84,1)
        basket.append(finish(ring,"Basket_Wicker",paint))
    for index in range(32):
        angle=index*math.tau/32
        start=(-2.96+math.cos(angle)*0.302*1.35,-0.82+math.sin(angle)*0.302*0.84,0.05)
        end=(-2.96+math.cos(angle)*0.356*1.35,-0.82+math.sin(angle)*0.356*0.84,0.43)
        basket.append(pipe_between("Basket_Wicker",start,end,0.008,paint))
    parts.append(join_parts("Basket_Wicker",basket))
    parts.append(box("Basket_Base",(-2.96,-0.82,0.04),(0.70,0.40,0.045),paint,0.02))
    for name,center,width,phase in (("Laundry_Cream",(-3.05,-0.82,0.45),0.55,0.2),
                                   ("Laundry_Red",(-2.85,-0.77,0.48),0.45,1.8)):
        vertices=[]
        faces=[]
        count=18
        for j in range(count):
            for i in range(count):
                u=i/(count-1)-0.5
                v=j/(count-1)-0.5
                z=0.055*math.sin(u*14+phase)*math.cos(v*8)+0.10*math.cos(u*4)*math.cos(v*4)
                vertices.append((center[0]+u*width,center[1]+v*width,center[2]+z))
        for j in range(count-1):
            for i in range(count-1):
                a=j*count+i
                faces.append((a,a+1,a+count+1,a+count))
        mesh=bpy.data.meshes.new(name)
        mesh.from_pydata(vertices,[],faces)
        obj=bpy.data.objects.new(name,mesh)
        bpy.context.scene.collection.objects.link(obj)
        parts.append(finish(obj,name,paint))
        for polygon in obj.data.polygons:
            polygon.use_smooth=True
    door_origin=Vector((-3.975,0.88,0))
    rotation=Matrix.Rotation(math.pi/2,3,"Z")
    for obj in parts:
        if obj.name.startswith(("Door_","Vent_")):
            obj.location=rotation@(obj.location-door_origin)+Vector((-5.33,-1.0,0))
            obj.rotation_euler=(rotation@obj.rotation_euler.to_matrix()).to_euler()
    return parts


def pipe_between(name,start,end,radius,surface):
    delta=Vector(end)-Vector(start)
    bpy.ops.mesh.primitive_cylinder_add(vertices=16,radius=radius,depth=delta.length,
                                      location=(Vector(start)+Vector(end))*0.5)
    obj=bpy.context.object
    obj.rotation_euler=delta.to_track_quat("Z","Y").to_euler()
    result=finish(obj,name,surface)
    for polygon in result.data.polygons:
        polygon.use_smooth=True
    return result


def main():
    output=Path(sys.argv[sys.argv.index("--")+1]).resolve()
    output.mkdir(parents=True,exist_ok=True)
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    paint=material("Painted surfaces",(0.62,0.58,0.45))
    metal=material("Hardware",(0.22,0.25,0.27))
    washer_parts=washer(paint,metal)
    export(washer_parts,output,"washer")
    washer_collection=bpy.data.collections.new("Washer asset")
    bpy.context.scene.collection.children.link(washer_collection)
    for obj in washer_parts:
        for collection in list(obj.users_collection):
            collection.objects.unlink(obj)
        washer_collection.objects.link(obj)
    room_paint=material("Room surfaces",(0.38,0.36,0.26))
    room_metal=material("Room hardware",(0.16,0.19,0.18))
    room_parts=room(room_paint,room_metal)
    export(room_parts,output,"room")
    bpy.ops.wm.save_as_mainfile(filepath=str(output / "reference-assets.blend"))
    print("Created UV-ready washer and room assets",flush=True)


if __name__=="__main__":
    main()
