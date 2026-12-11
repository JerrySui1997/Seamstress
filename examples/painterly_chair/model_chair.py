import bpy, math, json, os
from mathutils import Vector
OUT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', 'outputs', 'painterly-chair-geometry-20261114-03'))
os.makedirs(OUT, exist_ok=True)
bpy.ops.object.select_all(action='SELECT'); bpy.ops.object.delete(use_global=False)
def material(name, color):
    m=bpy.data.materials.new(name); m.diffuse_color=(*color,1); return m
up=material('Upholstery',(0.42,0.06,0.045)); throwmat=material('Throw',(0.19,0.29,0.08))
def block(name, loc, scale, bevel, rot=(0,0,0)):
    bpy.ops.mesh.primitive_cube_add(size=1, location=loc); o=bpy.context.object; o.name=name
    o.dimensions=scale; bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    o.rotation_euler=rot; o.data.materials.append(up)
    b=o.modifiers.new('Broad upholstered edges','BEVEL'); b.width=bevel; b.segments=3
    bpy.context.view_layer.objects.active=o; bpy.ops.object.modifier_apply(modifier=b.name)
    for p in o.data.polygons: p.use_smooth=True
    n=o.modifiers.new('Weighted corner normals','WEIGHTED_NORMAL'); n.keep_sharp=True
    bpy.ops.object.modifier_apply(modifier=n.name)
    return o
block('Chair_Base', (0,0,0.26),(2.05,1.62,0.38),0.12)
block('Chair_BackShell',(0,0.61,1.10),(2.00,0.43,1.63),0.18,(-0.12,0,0))
block('Chair_BackCushion',(0,0.31,1.15),(1.40,0.32,1.25),0.145,(-0.12,0,0))
block('Chair_SeatCushion',(0,-0.13,0.58),(1.45,1.30,0.32),0.13)
for side,x in [('Left',-0.88),('Right',0.88)]:
    block('Chair_ArmBody_'+side,(x,-0.05,0.69),(0.43,1.60,0.82),0.16)
    block('Chair_ArmRoll_'+side,(x,-0.20,1.04),(0.48,1.42,0.34),0.16,(0.06,0,0))
for x in [-0.78,0.78]:
    for y in [-0.61,0.59]: block('Chair_Foot_%s_%s' % (x,y),(x,y,0.08),(0.25,0.28,0.16),0.035)
# Unwrap all chair pieces together into a shared non-overlapping atlas.
bpy.ops.object.select_all(action='DESELECT')
chair=list(bpy.context.scene.objects)
for o in chair: o.select_set(True)
bpy.context.view_layer.objects.active=chair[0]
bpy.ops.object.mode_set(mode='EDIT'); bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.uv.smart_project(island_margin=0.015)
bpy.ops.object.mode_set(mode='OBJECT')
# Draped sheet: row profile begins at low front and proceeds upward over the back.
profile=[(-0.32,0.81),(-0.15,0.82),(0.02,0.84),(0.08,0.95),(0.09,1.12),(0.115,1.34),(0.145,1.56),(0.18,1.78),(0.26,1.94),(0.42,2.02),(0.66,2.02),(0.86,1.72)]
cols=12; verts=[]
for j,(y,z) in enumerate(profile):
    for i in range(cols+1):
        u=i/cols; x=-0.62+1.02*u + 0.035*math.sin(j*.7)
        wave=0.035*math.sin(u*math.pi*6+j*.38)+0.012*math.sin(u*math.pi*11-j*.3)
        verts.append((x,y-0.012*math.cos(u*math.pi*5),z+wave))
faces=[]
for j in range(len(profile)-1):
    for i in range(cols):
        a=j*(cols+1)+i; faces.append((a,a+1,a+cols+2,a+cols+1))
mesh=bpy.data.meshes.new('Throw_DrapeMesh'); mesh.from_pydata(verts,[],faces); mesh.update()
o=bpy.data.objects.new('Throw_DrapedCloth',mesh); bpy.context.collection.objects.link(o); o.data.materials.append(throwmat)
uv=mesh.uv_layers.new(name='ClothUV')
for p in mesh.polygons:
    for li in p.loop_indices:
        idx=mesh.loops[li].vertex_index; j=idx//(cols+1); i=idx%(cols+1)
        uv.data[li].uv=(0.04+0.92*i/cols,0.04+0.92*j/(len(profile)-1))
for p in mesh.polygons: p.use_smooth=True
bpy.ops.object.select_all(action='SELECT')
bpy.context.view_layer.objects.active=o
bpy.ops.wm.save_as_mainfile(filepath=os.path.join(OUT,'painterly_chair.blend'))
bpy.ops.wm.obj_export(filepath=os.path.join(OUT,'painterly_chair.obj'),export_selected_objects=True,export_triangulated_mesh=True,export_materials=True,forward_axis='NEGATIVE_Z',up_axis='Y')
parts=[]
for ob in bpy.context.selected_objects:
    if ob.type=='MESH':
        ob.data.calc_loop_triangles()
        parts.append({'name':ob.name,'material':ob.data.materials[0].name,'triangles':len(ob.data.loop_triangles),'uv_layers':len(ob.data.uv_layers)})
coords=[ob.matrix_world@Vector(c) for ob in bpy.context.selected_objects if ob.type=='MESH' for c in ob.bound_box]
info={'coordinate_system':'Blender X horizontal, Y depth (front negative), Z up; OBJ exported with Y up', 'bounds_min':[min(v[i] for v in coords) for i in range(3)],'bounds_max':[max(v[i] for v in coords) for i in range(3)],'throw_uv':'U left to right; V increases from seat end over back toward rear end', 'parts':parts}
with open(os.path.join(OUT,'geometry.json'),'w') as f: json.dump(info,f,indent=2)


