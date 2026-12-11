"""Author one pentagonal carpet, one UV island and one material stack."""
import argparse
import json
import math
from pathlib import Path
import random
import shutil
import sys

sys.dont_write_bytecode = True
from paint_carpet import AgentSession, CarpetPainter, channels


OUTLINE = [[.50, .97], [.025, .69], [.10, .06], [.90, .06], [.975, .69]]
CENTER = [.50, .50]
GOLD_CENTER = [.50, .55]
GOLD_OUTLINE = [[GOLD_CENTER[i] + .73 * (p[i] - CENTER[i]) for i in range(2)]
                for p in OUTLINE]


def write_mesh(output):
    """A connected five-triangle fan; all pigment regions share this surface."""
    points = [CENTER] + OUTLINE
    lines = ["mtllib pentagon-carpet.mtl", "o Pentagon_Carpet", "usemtl Painted_Carpet"]
    for u, v in points:
        lines.append(f"v {(u-.5)*3.8:.7f} .024 {-((v-.5)*3.4):.7f}")
    for u, v in points:
        lines.append(f"vt {u:.7f} {v:.7f}")
    for i in range(5):
        a, b = i + 2, (i + 1) % 5 + 2
        lines.append(f"f 1/1 {a}/{a} {b}/{b}")
    (output / "pentagon-carpet.obj").write_text("\n".join(lines) + "\n", encoding="utf8")
    (output / "pentagon-carpet.mtl").write_text(
        "newmtl Painted_Carpet\nKd .35 .21 .18\n", encoding="utf8")
    geometry = {"mesh_parts": 1, "connected_components": 1, "uv_islands": 1,
                "boundary_corners": 5, "triangles": 5, "material_assignments": 1,
                "outline_uv": OUTLINE, "height_metres": .024,
                "gold_region": "Painted pentagonal field on the same surface; no additional geometry."}
    (output / "geometry.json").write_text(json.dumps(geometry, indent=2), encoding="utf8")


class PentagonPainter(CarpetPainter):
    def __init__(self, client, resolution):
        self.c, self.res = client, resolution
        project = client.call("asset.import", edit=True, path="pentagon-carpet.obj",
                              resolution=[resolution, resolution])
        assert len(project["asset"]["texture_sets"]) == 1
        self.sid = project["asset"]["texture_sets"][0]["id"]
        self.mesh = client.call("asset.mesh")
        assert len(self.mesh["parts"]) == 1
        self.alpha = None
        self.rng = random.Random(18427)
        self.layers, self.count, self.mask_count = [], 0, 0
        self.images = {}
        for name in ("russet-painted-underlay.png", "ochre-painted-underlay.png",
                     "woven-pigment-coverage.png"):
            self.images[name] = client.call(
                "asset.image.import", edit=True, path=name,
                provenance="Original generated pigment input; separate native geometry, masks and ornament.")["resource"]

    def add(self, name, operation, color=None, opacity=1, parent=None, mask=None):
        values = {"base_color": [*color, 1]} if color is not None else {"base_color": [1, 1, 1, 1]}
        lid = self.c.call("asset.layer.add", edit=True, texture_set_id=self.sid,
                          name=name, channels=values, operation=operation)["selected_layer"]
        update = {}
        if opacity != 1:
            update["opacity"] = opacity
        if parent is not None:
            update["parent"] = parent
        if mask is not None:
            update["mask"] = mask
        if update:
            self.c.call("asset.layer.update", edit=True, texture_set_id=self.sid,
                        layer_id=lid, **update)
        record = {"name": name, "id": lid, "strokes": 0, "parent": parent}
        self.layers.append(record)
        return record, color

    def coverage_mask(self):
        return {"selection": None, "image": self.images["woven-pigment-coverage.png"],
                "inverted": False, "strokes": []}

    def polygon_data(self, points, color, opacity=1):
        return {"evaluator_version": 1, "reference_resolution": [self.res, self.res],
                "mode": "paint", "brush": {"radius": 1, "hardness": 1,
                "opacity": opacity, "flow": 1, "spacing": .2, "angle": 0,
                "size_jitter": 0, "angle_jitter": 0, "seed": 18427, "alpha": None,
                "channels": {"base_color": [*color, 1]}},
                "path": {"space": "uv_polygon", "points": points}}

    def projection(self, name, image, opacity=1, parent=None, local=False):
        bounds = [[min(p[i] for p in GOLD_OUTLINE), max(p[i] for p in GOLD_OUTLINE)]
                  for i in range(2)]
        scale = [b[1]-b[0] for b in bounds] if local else [1, 1]
        offset = [(b[0]+b[1])/2-.5 for b in bounds] if local else [0, 0]
        return self.add(name, {"type": "projection", "images": {"base_color": self.images[image]},
                             "offset": offset, "scale": scale, "rotation": 0,
                             "repeat": False}, opacity=opacity, parent=parent)

    def polygon(self, layer, points, opacity=1):
        record, color = layer
        self.c.call("paint.stroke", edit=True, texture_set_id=self.sid, layer_id=record["id"],
                    stroke=self.polygon_data(points, color, opacity))
        record["strokes"] += 1
        self.count += 1

    def border(self, layer, outline, radius, pressure=.8):
        for index, start in enumerate(outline):
            end = outline[(index+1) % len(outline)]
            dx, dy = end[0]-start[0], end[1]-start[1]
            length = math.hypot(dx, dy)
            points = []
            for j in range(9):
                t = j/8
                drift = 0 if j in (0, 8) else self.rng.uniform(-.0015, .0015)
                points.append([start[0]+dx*t-dy/length*drift,
                               start[1]+dy*t+dx/length*drift,
                               self.rng.uniform(.48, .95)])
            self.stroke(layer, points, radius, dry=False, opacity=pressure, hardness=.86)

    @staticmethod
    def inset(outline, scale, center=CENTER):
        return [[center[i]+scale*(p[i]-center[i]) for i in range(2)] for p in outline]

    def capture(self, path):
        settings = {"camera": {"eye": [0, 6.3, 0], "target": [0, 0, 0],
                    "up": [0, 0, -1], "vertical_fov_degrees": 37, "near": .01, "far": 100},
                    "mode": {"type": "unlit"}, "light_direction": [.4, 1, .2],
                    "light_color": [1, 1, 1], "light_intensity": 2, "ambient": .4, "exposure": 0}
        self.c.ready()
        self.c.job("asset.capture", path=path, size=[1200, 1200],
                   views=[{"name": "top-unlit", "settings": settings}])

    def author(self):
        base = self.add("Single carpet ground", {"type": "fill"}, (.35, .21, .18))
        self.c.call("asset.layer.update", edit=True, texture_set_id=self.sid,
                    layer_id=base[0]["id"], channels=channels((.35, .21, .18), .94))
        self.capture("before")
        self.projection("Russet painted field", "russet-painted-underlay.png")
        self.add("Soften russet saturation", {"type": "adjustment", "exposure": 0,
                                              "saturation": .75})
        self.add("Warm brown textile glaze", {"type": "fill"}, (.39, .27, .19), opacity=.15)
        edging = self.add("Five-sided double woven border", {"type": "paint"},
                          (.62, .46, .34), opacity=.70, mask=self.coverage_mask())
        for scale in (.94, .90):
            self.border(edging, self.inset(OUTLINE, scale), .0032)
        diamonds = self.add("Worn diamonds along five edges", {"type": "paint"},
                            (.66, .46, .33), opacity=.66, mask=self.coverage_mask())
        ring = self.inset(OUTLINE, .83)
        number = 0
        for i, start in enumerate(ring):
            end = ring[(i+1) % 5]
            dx, dy = end[0]-start[0], end[1]-start[1]
            length = math.hypot(dx, dy)
            tangent, normal = [dx/length, dy/length], [-dy/length, dx/length]
            total = max(4, int(length/.062))
            for j in range(total):
                t = (j+.5)/total
                cx = start[0]+t*dx+self.rng.uniform(-.002, .002)
                cy = start[1]+t*dy+self.rng.uniform(-.002, .002)
                w, h = self.rng.uniform(.009, .013), self.rng.uniform(.009, .013)
                corners = [(0, -h), (w, 0), (0, h), (-w, 0), (0, -h)]
                if number % 7 == 0:
                    corners = corners[:4]
                points = [[cx+a*tangent[0]+b*normal[0], cy+a*tangent[1]+b*normal[1],
                           self.rng.uniform(.5, .90)] for a, b in corners]
                self.stroke(diamonds, points, .0028, dry=False, opacity=.8, hardness=.85)
                number += 1
        self.projection("Russet wear over ornament", "russet-painted-underlay.png", .17)

        # The gold field is a mask inside the same material stack and UV island.
        region_mask = {"selection": None, "image": None, "inverted": True,
                       "strokes": [self.polygon_data(GOLD_OUTLINE, (0, 0, 0))]}
        group = self.add("Painted gold field — same carpet", {"type": "group"}, mask=region_mask)[0]["id"]
        self.mask_count += 1
        self.add("Gold pigment ground", {"type": "fill"}, (.62, .53, .30), parent=group)
        self.projection("Gold painted field", "ochre-painted-underlay.png", parent=group, local=True)
        self.add("Temper gold pigment", {"type": "adjustment", "exposure": -.25,
                                         "saturation": .85}, parent=group)
        self.add("Muted ochre glaze", {"type": "fill"}, (.616, .557, .4), opacity=.17, parent=group)
        facets = [self.add("Star light facets", {"type": "paint"}, (.76, .65, .43),
                           opacity=.85, parent=group),
                  self.add("Star shadow facets", {"type": "paint"}, (.62, .53, .35),
                           opacity=.85, parent=group)]
        center = [.50, .55]
        vertices = []
        for i in range(16):
            angle = i*math.pi/8
            radius = (.165 if i % 4 == 0 else .127) if i % 2 == 0 else .062
            vertices.append([center[0]+radius*math.cos(angle),
                             center[1]+radius*math.sin(angle)])
        for i in range(16):
            self.polygon(facets[i % 2], [center, vertices[i], vertices[(i+1) % 16]], .85)
        hem = self.add("Painted gold field edging", {"type": "paint"}, (.62, .60, .53),
                       opacity=.60, parent=group, mask=self.coverage_mask())
        self.border(hem, self.inset(GOLD_OUTLINE, .975, GOLD_CENTER), .0045, .65)
        self.projection("Pigment wear across star", "ochre-painted-underlay.png", .22,
                        parent=group, local=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--executable", type=Path, default=Path("target/release/texture-workshop.exe"))
    parser.add_argument("--resolution", type=int, default=1024)
    parser.add_argument("--export-size", type=int, default=2048)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    write_mesh(output)
    resources = Path(__file__).resolve().parent / "resources"
    for name in ("russet-painted-underlay.png", "ochre-painted-underlay.png", "woven-pigment-coverage.png"):
        shutil.copy2(resources / name, output / name)
    executable = output / "texture-workshop.exe"
    shutil.copy2(args.executable.resolve(), executable)
    client = AgentSession(executable, output)
    try:
        painter = PentagonPainter(client, args.resolution)
        painter.author()
        client.ready()
        client.call("project.save", edit=True, path="pentagon-carpet.twproj")
        painter.capture("after")
        client.job("asset.export", path="carpet-export", preset="unity_urp_unlit",
                   resolution=[args.export_size, args.export_size])
        evidence = {"revision": client.revision, "mesh_parts": 1, "texture_sets": 1,
                    "layers": painter.layers, "native_paint_strokes": painter.count,
                    "gold_field": "A painted mask group on the same pentagonal mesh and texture set.",
                    "generated_inputs": "Original painted pigment fields and grayscale coverage; no reference image projection.",
                    "authoring_resolution": args.resolution, "export_resolution": args.export_size,
                    "diagnostics": client.call("asset.diagnostics")}
        (output / "evidence.json").write_text(json.dumps(evidence, indent=2), encoding="utf8")
        print(json.dumps({"output": str(output), "strokes": painter.count,
                          "layers": len(painter.layers)}), flush=True)
    finally:
        client.close()
        (output / "session.json").unlink(missing_ok=True)


if __name__ == "__main__":
    main()
