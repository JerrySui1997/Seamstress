"""Editable supplemental dressing for the laundromat reference scene."""
import math
import bpy
from mathutils import Vector


def _material(name, color, roughness=0.7, metallic=0.0):
    mat = bpy.data.materials.new(name)
    mat.diffuse_color = (*color, 1)
    mat.use_nodes = True
    shader = mat.node_tree.nodes.get('Principled BSDF')
    shader.inputs['Base Color'].default_value = (*color, 1)
    shader.inputs['Roughness'].default_value = roughness
    shader.inputs['Metallic'].default_value = metallic
    return mat


def _box(name, location, size, mat, bevel=0.01):
    bpy.ops.mesh.primitive_cube_add(size=1, location=location)
    obj = bpy.context.object
    obj.name = name
    obj.dimensions = size
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    obj.data.materials.append(mat)
    if bevel:
        mod = obj.modifiers.new('Rounded edges', 'BEVEL')
        mod.width = bevel
        mod.segments = 3
    return obj


def _tube(name, points, radius, mat):
    curve = bpy.data.curves.new(name, 'CURVE')
    curve.dimensions = '3D'
    curve.resolution_u = 16
    curve.bevel_depth = radius
    curve.bevel_resolution = 3
    spline = curve.splines.new('BEZIER')
    spline.bezier_points.add(len(points)-1)
    for point, position in zip(spline.bezier_points, points):
        point.co = position
        point.handle_left_type = point.handle_right_type = 'AUTO'
    obj = bpy.data.objects.new(name, curve)
    bpy.context.scene.collection.objects.link(obj)
    obj.data.materials.append(mat)
    return obj


def _cloth(name, center, width, height, mat, phase=0):
    vertices, faces = [], []
    nx, nz = 24, 28
    for j in range(nz):
        v = j/(nz-1)
        for i in range(nx):
            u = i/(nx-1)-0.5
            x = center[0] + width*u*(1-0.12*v) + 0.035*math.sin(v*4+phase)
            y = center[1] + 0.035*math.sin(u*20+phase)*(0.4+v) + 0.025*math.sin(v*9+u*8)
            z = center[2] - height*v + 0.025*math.cos(u*12+phase)*v
            vertices.append((x,y,z))
    for j in range(nz-1):
        for i in range(nx-1):
            a=j*nx+i
            faces.append((a,a+1,a+nx+1,a+nx))
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    mesh.materials.append(mat)
    for face in mesh.polygons:
        face.use_smooth = True
    solid = obj.modifiers.new('Fabric thickness', 'SOLIDIFY')
    solid.thickness = 0.006
    return obj


def add_reference_details(materials):
    """Add loose props after room and washer imports; return the created objects.

    `materials` is the flat dictionary returned by import_materials. Workshop
    hardware is reused when available; garment and fixture colors are local.
    """
    before = set(bpy.context.scene.objects)
    dark = _material('Reference cable rubber', (0.025, 0.022, 0.022))
    red = _material('Reference extinguisher red', (0.48, 0.018, 0.012), 0.32)
    pale = _material('Reference pale fabric', (0.62, 0.59, 0.49), 0.95)
    pile = _material('Reference dark fabric', (0.055, 0.038, 0.045), 0.95)
    paper = _material('Reference notice paper', (0.68, 0.62, 0.46), 0.9)
    frame = _material('Reference board frame', (0.12, 0.105, 0.075))
    plastic = _material('Reference detergent plastic', (0.72, 0.69, 0.59), 0.4)
    cap = _material('Reference detergent cap', (0.14, 0.20, 0.30), 0.45)
    board = _material('Doorway lower panels', (0.28, 0.19, 0.12), 0.92)
    streak = _material('Fluorescent reflection', (0.85, 0.86, 0.79), 0.4)
    streak_shader = streak.node_tree.nodes.get('Principled BSDF')
    streak_shader.inputs['Emission Color'].default_value = (0.85, 0.86, 0.79, 1)
    streak_shader.inputs['Emission Strength'].default_value = 2
    green_streak = _material('Green reflected light', (0.31, 0.65, 0.38), 0.5)
    green_shader = green_streak.node_tree.nodes.get('Principled BSDF')
    green_shader.inputs['Emission Color'].default_value = (0.31, 0.65, 0.38, 1)
    green_shader.inputs['Emission Strength'].default_value = 1.6
    metal = materials.get('Room_Hardware') or materials.get('Room hardware') or _material('Reference fixture metal', (0.23, 0.24, 0.22), 0.4, 0.6)
    # Wall faces inward along +X, between the doorway and the back wall.
    _box('Notice board frame', (-5.34, -0.05, 1.55), (0.045, 0.88, 0.82), frame)
    _box('Notice board paper', (-5.305, -0.05, 1.55), (0.015, 0.80, 0.73), paper, 0.002)
    _box('Wall electrical box', (-5.30, -0.53, 0.90), (0.09, 0.17, 0.19), metal)
    _tube('Wall box conduit', [(-5.29,-0.53,0.99),(-5.29,-0.53,2.85),(-5.1,-0.53,3.01)], 0.012, metal)
    for i in range(4):
        _box('Door window bar %d' % (i+1), (-5.25,-2.09+i*0.15,2.0),
             (0.016,0.012,0.43), dark, 0.001)
    _box('Door window crossbar', (-5.25,-1.86,1.79), (0.016,0.61,0.018), dark, 0.001)
    for i in range(3):
        _box('Doorway lower panel %d' % (i+1), (-5.25,-1.85,0.27+i*0.34),
             (0.018,1.03,0.33), board, 0.002)
    for i in range(5):
        x = -4.8 + i*0.09
        _tube('Ceiling loose cable %d' % (i+1), [(x,-3.2,3.18), (x,-2.0,3.14-i*0.004),
              (x,-0.8,3.17), (x,0.35,3.15)], 0.009, dark)
    _tube('Upper enamel fluorescent streak', [(0.2,-0.01,2.10),(0.65,-0.01,2.05),
          (1.1,-0.01,2.0)], 0.009, streak)
    _tube('Upper enamel green streak', [(0.15,-0.011,1.98),(0.62,-0.011,1.93),
          (1.05,-0.011,1.88)], 0.012, green_streak)
    # Cylinder standing just outside the doorway, partly cropped by the view.
    bpy.ops.mesh.primitive_cylinder_add(vertices=32, radius=0.105, depth=0.48, location=(-5.14,-2.25,0.28))
    obj=bpy.context.object
    obj.name='Fire extinguisher body'
    obj.data.materials.append(red)
    _box('Extinguisher valve', (-5.14,-2.25,0.55), (0.07,0.07,0.08), metal)
    _tube('Extinguisher hose', [(-5.14,-2.25,0.56),(-5.02,-2.23,0.54),(-5.00,-2.24,0.38)], 0.012, dark)
    _box('Detergent bottle', (-3.34,-0.95,0.18), (0.16,0.11,0.32), plastic, 0.025)
    _box('Detergent cap', (-3.34,-0.95,0.365), (0.075,0.07,0.05), cap, 0.008)
    _cloth('Distant pale laundry', (-3.47,-0.13,1.45), 0.32, 0.34, pale, 1.1)
    _cloth('Foreground hanging cloth', (2.4,-0.18,0.80), 0.11, 0.60, pale, 0.5)
    for i in range(3):
        pivot = Vector((2.38+i*0.18, -0.24-i*0.05, 0.12+i*0.025))
        obj=_cloth('Foreground dark laundry %d' % (i+1), pivot, 0.58, 0.36, pile, i*1.5)
        for vertex in obj.data.vertices:
            offset = vertex.co - pivot
            vertex.co = pivot + Vector((offset.x, -offset.z * 0.9, offset.y * 0.6 + offset.z * 0.2))

    # Cloth strips seen through one lower door and perforations on the closest drum.
    cloth_red = _material('Red cloth inside drum', (0.19, 0.013, 0.012), 0.95)
    for index, shift in enumerate((-0.06, 0.0, 0.06)):
        _tube('Drum cloth stripe %d' % (index+1),
              [(1.47-0.18, -0.102, 0.49-0.10+shift),
               (1.47, -0.102, 0.49+shift),
               (1.47+0.18, -0.102, 0.49+0.10+shift)],
              0.012, cloth_red)
    dots = _material('Dark drum perforations', (0.07, 0.035, 0.028), 0.8)
    vertices, faces = [], []
    for row in range(-9, 10):
        for column in range(-9, 10):
            x, z = column*0.024, row*0.024
            if x*x + z*z > 0.225**2:
                continue
            start = len(vertices)
            for segment in range(8):
                angle = 2*math.pi*segment/8
                vertices.append((2.40+x+0.0017*math.cos(angle), -0.102,
                                 0.49+z+0.0017*math.sin(angle)))
            faces.append(tuple(start+segment for segment in range(8)))
    mesh = bpy.data.meshes.new('Drum perforation pattern')
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    mesh.materials.append(dots)
    obj = bpy.data.objects.new('Foreground drum perforations', mesh)
    bpy.context.scene.collection.objects.link(obj)
    return [obj for obj in bpy.context.scene.objects if obj not in before]

