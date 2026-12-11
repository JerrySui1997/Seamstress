"""Create two shallow cloth surfaces with independent 0-1 texture sets."""
import argparse
import json
import math
from pathlib import Path


def build(output):
    output.mkdir(parents=True, exist_ok=False)
    lines = ["mtllib rugs.mtl"]
    offset = 0
    parts = []

    def emit(name, material, vertices, uvs, faces):
        nonlocal offset
        lines.extend([f"o {name}", f"usemtl {material}"])
        for x, depth, height in vertices:
            lines.append(f"v {x:.7f} {height:.7f} {-depth:.7f}")
        for u, v in uvs:
            lines.append(f"vt {u:.7f} {v:.7f}")
        for face in faces:
            indices = [index + offset + 1 for index in face]
            lines.append("f " + " ".join(f"{index}/{index}" for index in indices))
        offset += len(vertices)
        parts.append({"name": name, "material": material,
                      "vertices": len(vertices), "triangles": len(faces)})

    columns, rows = 40, 32
    vertices, uvs, faces = [], [], []
    for row in range(rows + 1):
        v = row / rows
        for column in range(columns + 1):
            u = column / columns
            left = -1.85 + .018 * math.sin(v * 19) + .008 * math.sin(v * 63)
            right = 1.85 + .013 * math.sin(v * 23 + 1)
            x = left + (right - left) * u
            depth = -1.5 + 3 * v + .012 * math.sin(u * 29) * abs(2*v-1)**8
            edge = max(abs(2*u-1), abs(2*v-1))**9
            height = .016 + edge * (.005 + .005 * math.sin(u*21 + v*17))
            vertices.append((x, depth, height))
            uvs.append((u, v))
    for row in range(rows):
        for column in range(columns):
            a = row * (columns + 1) + column
            b, c, d = a + 1, a + columns + 2, a + columns + 1
            faces.extend([(a, b, c), (a, c, d)])
    emit("Russet_woven_kilim", "Red_Kilim", vertices, uvs, faces)

    segments, rings = 128, 16
    vertices, uvs, faces = [(-.1, .22, .038)], [(.5, .5)], []
    for ring in range(1, rings + 1):
        t = ring / rings
        for segment in range(segments):
            angle = 2 * math.pi * segment / segments
            irregularity = 1 + .004*math.sin(angle*7) + .0025*math.sin(angle*19+1)
            radius = 1.325 * t * irregularity
            x = -.1 + radius * math.cos(angle)
            depth = .22 + radius * math.sin(angle)
            height = .038 + t**8 * (.005 + .004*math.sin(angle*9))
            vertices.append((x, depth, height))
            uvs.append((.5+.48*t*math.cos(angle), .5+.48*t*math.sin(angle)))
    for segment in range(segments):
        faces.append((0, 1+segment, 1+(segment+1)%segments))
    for ring in range(1, rings):
        inner, outer = 1+(ring-1)*segments, 1+ring*segments
        for segment in range(segments):
            nxt = (segment+1)%segments
            faces.extend([(inner+segment, outer+segment, outer+nxt),
                          (inner+segment, outer+nxt, inner+nxt)])
    emit("Ochre_round_woven_rug", "Gold_Round", vertices, uvs, faces)
    (output/"rugs.obj").write_text("\n".join(lines)+"\n", encoding="utf8")
    (output/"rugs.mtl").write_text(
        "newmtl Red_Kilim\nKd .35 .21 .18\n\nnewmtl Gold_Round\nKd .62 .53 .30\n",
        encoding="utf8")
    metadata = {"uv_origin": "lower_left", "obj_up": "Y", "parts": parts,
                "red_extent_metres": [3.7, 3.0], "gold_diameter_metres": 2.65,
                "gold_uv": {"center": [.5, .5], "radius": .48},
                "appearance": "Geometry supplies cloth boundaries only. Texture Workshop authors all surface color."}
    (output/"geometry.json").write_text(json.dumps(metadata, indent=2), encoding="utf8")
    print(json.dumps(metadata), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    build(parser.parse_args().output.resolve())
