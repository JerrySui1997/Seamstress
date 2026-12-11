"""Author editable reference materials entirely through Texture Workshop's CLI."""
import argparse
import json
import os
from pathlib import Path
import random
import shutil
import subprocess
import time


class AgentSession:
    def __init__(self, executable, workspace):
        self.workspace = workspace
        self.executable = executable
        self.session = workspace / "session.json"
        self.sequence = 0
        self.revision = 0
        self.session_id = None
        self.records = workspace / "commands"
        self.records.mkdir()
        self.log = (workspace / "host.log").open("w", encoding="utf-8")
        environment = os.environ.copy()
        environment["APPDATA"] = str(workspace / "profile/roaming")
        environment["LOCALAPPDATA"] = str(workspace / "profile/local")
        self.process = subprocess.Popen(
            [str(executable), "serve", "--headless", "--workspace", str(workspace),
             "--session", str(self.session)], env=environment, stdout=self.log, stderr=self.log)
        deadline = time.monotonic() + 60
        while not self.session.exists():
            if self.process.poll() is not None or time.monotonic() > deadline:
                raise RuntimeError("Unattended host failed to start. Inspect host.log.")
            time.sleep(0.1)
        self.call("project.get")

    def call(self, method, edit=False, **params):
        self.sequence += 1
        if edit:
            params.update(expected_revision=self.revision, session_id=self.session_id,
                          request_id=f"laundromat-{self.sequence}")
        path = self.records / f"{self.sequence:04d}-{method}.json"
        path.write_text(json.dumps(params, indent=2), encoding="utf-8")
        result = subprocess.run(
            [str(self.executable), "agent", "--session", str(self.session), "call", method,
             "--params-file", str(path)], capture_output=True, text=True, encoding="utf-8",
            timeout=180)
        if not result.stdout.strip():
            raise RuntimeError(f"{method} returned no JSON. {result.stderr}")
        response = json.loads(result.stdout)
        path.with_suffix(".result.json").write_text(json.dumps(response, indent=2), encoding="utf-8")
        if result.returncode or not response["ok"]:
            raise RuntimeError(f"{method} failed. {response}")
        value = response["result"]
        self.revision = value.get("revision", self.revision)
        self.session_id = value.get("session_id", self.session_id)
        return value

    def ready(self, timeout=600):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            status = self.call("render.status")
            if status.get("error"):
                raise RuntimeError(status["error"])
            if status["ready"]:
                return
            time.sleep(0.5)
        raise TimeoutError("Material evaluation did not complete")

    def job(self, method, **params):
        job = self.call(method, edit=True, **params)
        deadline = time.monotonic() + 1200
        while time.monotonic() < deadline:
            status = self.call("job.status", id=job["job_id"])
            if status["state"] == "complete":
                return status
            if status["state"] in ("error", "cancelled"):
                raise RuntimeError(str(status))
            time.sleep(0.5)
        self.call("job.cancel", edit=True, id=job["job_id"])
        raise TimeoutError(f"{method} did not complete")

    def close(self):
        try:
            if self.process.poll() is None:
                self.call("session.close", edit=True)
                self.process.wait(timeout=30)
        finally:
            if self.process.poll() is None:
                self.process.terminate()
                self.process.wait(timeout=15)
            self.log.close()


def channels(color, roughness=0.65, metallic=0.0, opacity=1.0, emission=(0, 0, 0)):
    return {"base_color": [*color, 1], "roughness": [roughness]*3+[1],
            "metallic": [metallic]*3+[1], "opacity": [opacity]*3+[1],
            "emission": [*emission, 1]}


class MaterialAuthor:
    def __init__(self, client, mesh_name):
        self.client = client
        project = client.call("asset.import", edit=True, path=f"{mesh_name}.obj", resolution=[2048, 2048])
        self.mesh = client.call("asset.mesh")
        self.sets = {item["name"]: item["id"] for item in project["asset"]["texture_sets"]}
        self.material_sets = {item["material"]: item["id"] for item in project["asset"]["texture_sets"]}
        self.layers = []

    def fill(self, set_id, name, values, prefixes=()):
        layer = self.client.call("asset.layer.add", edit=True, texture_set_id=set_id,
                                 name=name, channels=values, operation={"type": "fill"})["selected_layer"]
        self.layers.append(layer)
        if prefixes:
            targets = [i for i, part in enumerate(self.mesh["parts"]) if part.startswith(prefixes)]
            if not targets:
                raise ValueError(f"No mesh parts match {prefixes}")
            selection = self.client.call("selection.create", edit=True, name=name,
                                         mesh_hash=self.mesh["mesh_hash"], kind="part", targets=targets)
            self.client.call("asset.layer.update", edit=True, texture_set_id=set_id, layer_id=layer,
                             mask={"selection": selection["selection_id"], "image": None,
                                   "inverted": False, "strokes": []})
        return layer

    def paint_layer(self, set_id, name, values):
        layer = self.client.call("asset.layer.add", edit=True, texture_set_id=set_id, name=name,
                                 channels=values, operation={"type": "paint"})["selected_layer"]
        self.layers.append(layer)
        return layer

    def project_image(self, set_id, name, path, prefixes):
        resource = self.client.call("asset.image.import", edit=True, path=path,
            provenance="Generated with built-in imagegen for this reference exercise. Source and prompt accompany the example.")
        layer = self.fill(set_id, name, {"base_color": [1, 1, 1, 1]}, prefixes)
        self.client.call("asset.layer.update", edit=True, texture_set_id=set_id, layer_id=layer,
            operation={"type": "projection", "images": {"base_color": resource["resource"]},
                       "offset": [0, 0], "scale": [0.25, 0.25], "rotation": 0, "repeat": True})
        return layer

    def surface_stroke(self, set_id, layer, positions, values, radius, seed):
        points = []
        for x, y, pressure in positions:
            hit = self.client.call("asset.pick", origin=[x, y, 1.2], direction=[0, 0, -1])["hit"]
            if hit is None or self.material_sets[hit["material"]] != set_id:
                continue
            points.append({"triangle": hit["triangle"], "barycentric": hit["barycentric"],
                           "pressure": pressure})
        if not points:
            return False
        stroke = {
            "evaluator_version": 1, "reference_resolution": [2048, 2048], "mode": "paint",
            "brush": {"radius": radius*2048, "hardness": 0.65, "opacity": 0.8, "flow": 0.85,
                      "spacing": 0.3, "angle": 0, "size_jitter": 0.3, "angle_jitter": 0,
                      "seed": seed, "alpha": None, "channels": values},
            "path": {"space": "surface", "mesh_hash": self.mesh["mesh_hash"],
                     "points": points, "radius_world": radius}}
        self.client.call("paint.stroke", edit=True, texture_set_id=set_id, layer_id=layer, stroke=stroke)
        return True


def washer(author):
    paint = author.sets["Painted_surfaces"]
    hardware = author.sets["Hardware"]
    author.fill(paint, "Aged ivory enamel", channels((0.69, 0.66, 0.54), 0.46, 0.02))
    author.fill(paint, "Oxblood control fascia", channels((0.34, 0.052, 0.035), 0.4), ("Control_RedBand",))
    author.fill(paint, "Display glass", channels((0.018, 0.045, 0.033), 0.17), ("Control_Display_",))
    author.fill(paint, "Warm display numerals", channels((0.76, 0.63, 0.36), 0.4, emission=(0.36, 0.16, 0.03)), ("Control_DisplayDigits",))
    author.fill(paint, "Screen printed brand", channels((0.82, 0.73, 0.49), 0.55), ("Control_Brand", "Control_Number"))
    author.fill(paint, "Dial index", channels((0.77, 0.72, 0.57), 0.45), ("Control_DialPointer",))
    author.fill(paint, "Door enamel lip", channels((0.79, 0.75, 0.62), 0.35), ("Door_PorcelainLip",))
    author.fill(hardware, "Brushed stainless steel", channels((0.49, 0.53, 0.53), 0.28, 0.93))
    author.fill(hardware, "Polished door rim", channels((0.65, 0.67, 0.65), 0.16, 0.97), ("Door_OuterChrome", "Door_Handle"))
    author.fill(hardware, "Dark aged trim", channels((0.19, 0.21, 0.19), 0.4, 0.8), ("Control_UpperStripe", "Control_LowerStripe", "Base_Kickplate"))
    author.fill(hardware, "Rubber and recessed openings", channels((0.018, 0.022, 0.019), 0.84), ("Door_RubberSeal", "Control_CoinSlot", "Drum_Perforations"))
    author.fill(hardware, "Tinted door glass", channels((0.075, 0.105, 0.11), 0.12, 0.02, opacity=0.28), ("Door_Glass",))
    author.fill(hardware, "Coin mechanism patina", channels((0.38, 0.32, 0.20), 0.43, 0.8), ("Control_CoinPlate", "Panel_Bolts"))
    author.fill(hardware, "Brushed drum", channels((0.35, 0.40, 0.39), 0.42, 0.85), ("Drum_Steel", "Drum_Back", "Drum_Paddle"))
    wear_values = {"base_color": [0.27, 0.26, 0.21, 1], "roughness": [0.82, 0.82, 0.82, 1]}
    wear = author.paint_layer(paint, "Localized edge chips", wear_values)
    randomizer = random.Random(703)
    painted = 0
    for index in range(22):
        x = randomizer.choice((-0.385, 0.385)) + randomizer.uniform(-0.006, 0.006)
        y = randomizer.uniform(0.15, 0.78)
        positions = [(x, y, 0.4), (x+randomizer.uniform(-0.008, 0.008), y+0.012, 1),
                     (x+randomizer.uniform(-0.009, 0.009), y+0.025, 0.35)]
        painted += author.surface_stroke(paint, wear, positions, wear_values, 0.003, index+1)
    grime_values = {"base_color": [0.24, 0.19, 0.12, 1], "roughness": [0.9, 0.9, 0.9, 1]}
    grime = author.paint_layer(paint, "Soft runoff below controls", grime_values)
    for index, x in enumerate((-0.34, -0.23, 0.24, 0.35)):
        painted += author.surface_stroke(paint, grime,
            [(x, 0.81, 0.3), (x+0.004, 0.78, 0.6), (x+0.009, 0.75, 0.15)], grime_values, 0.006, 80+index)
    return {"authored_layers": len(author.layers), "surface_strokes": painted}


def room(author):
    paint = author.sets["Room_surfaces"]
    hardware = author.sets["Room_hardware"]
    author.fill(paint, "Olive painted plaster", channels((0.39, 0.37, 0.22), 0.88))
    author.fill(paint, "Warm concrete floor", channels((0.36, 0.30, 0.21), 0.38), ("Room_Floor",))
    author.project_image(paint, "Concrete albedo image", "concrete-albedo.png", ("Room_Floor",))
    author.fill(paint, "Faded door paint", channels((0.31, 0.26, 0.17), 0.73), ("Door_Leaf",))
    author.fill(paint, "Cream door casing", channels((0.63, 0.56, 0.38), 0.66), ("Door_Jamb", "Door_Header"))
    author.fill(hardware, "Door hardware", channels((0.20, 0.23, 0.21), 0.35, 0.82))
    author.fill(hardware, "Dark window", channels((0.045, 0.06, 0.035), 0.15, 0.02), ("Door_Window",))
    author.fill(paint, "Dark ceiling", channels((0.105, 0.12, 0.085), 0.82), ("Room_Ceiling",))
    author.fill(paint, "Old burgundy wall band", channels((0.26, 0.065, 0.032), 0.76), ("Wall_LowerBand",))
    author.fill(paint, "Vent and outlet enamel", channels((0.58, 0.55, 0.40), 0.61), ("Vent_Frame", "Wall_Outlet"))
    author.fill(hardware, "Oxidized ceiling pipes", channels((0.12, 0.15, 0.10), 0.5, 0.42), ("Ceiling_Pipe", "Pipe_Collar", "Wall_Conduit", "Vent_Slat"))
    author.fill(paint, "Woven laundry basket", channels((0.34, 0.18, 0.09), 0.82), ("Basket_",))
    author.fill(paint, "Cream cotton laundry", channels((0.63, 0.58, 0.44), 0.96), ("Laundry_Cream",))
    author.fill(paint, "Rust red cotton laundry", channels((0.36, 0.055, 0.025), 0.94), ("Laundry_Red",))
    return {"authored_layers": len(author.layers)}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("geometry", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--executable", type=Path, default=Path("target/debug/texture-workshop.exe"))
    parser.add_argument("--export-size", type=int, default=2048)
    parser.add_argument("--assets", nargs="+", choices=("washer", "room"), default=["washer", "room"])
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    executable = output / "texture-workshop.exe"
    shutil.copy2(args.executable.resolve(), executable)
    for name in ("washer", "room"):
        shutil.copy2(args.geometry / f"{name}.obj", output / f"{name}.obj")
    shutil.copy2(Path(__file__).parent / "resources/concrete-albedo.png", output / "concrete-albedo.png")
    client = AgentSession(executable, output)
    evidence = {}
    try:
        for name, authoring in (("washer", washer), ("room", room)):
            if name not in args.assets:
                continue
            print(f"Authoring {name}", flush=True)
            author = MaterialAuthor(client, name)
            evidence[name] = authoring(author)
            client.ready()
            evidence[name]["diagnostics"] = client.call("asset.diagnostics")
            client.call("project.save", edit=True, path=f"{name}.twproj")
            if name == "washer":
                client.job("asset.capture", path="washer-observation", size=[1024, 1024])
            client.job("asset.export", path=f"{name}-export", preset="unity_urp_lit",
                       resolution=[args.export_size, args.export_size])
            evidence[name]["revision"] = client.revision
            print(f"Saved and exported {name}", flush=True)
        (output / "evidence.json").write_text(json.dumps(evidence, indent=2), encoding="utf-8")
    finally:
        client.close()


if __name__ == "__main__":
    main()
