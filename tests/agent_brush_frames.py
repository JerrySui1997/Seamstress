"""Captured brush frames through CLI stream/call and the SDK.

Usage: python tests/agent_brush_frames.py <built-executable> <fresh-output>
The caller serializes GPU use. All workspaces/processes/profile files are owned.
"""
import copy
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import traceback
import zipfile

from agent_brush_presets import Host, fixture_path
from native_asset_brush_presets import withhold_preset_packs
from texture_workshop import Client, WorkshopError
from cli_transport import request


MESH = """v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 0 0 1.5
v 1 0 1.5
v 1 1 1.5
v 0 1 1.5
vt 0 0
vt 0.5 0
vt 0.5 1
vt 0 1
vt 0.5 0
vt 1 0
vt 1 1
vt 0.5 1
g front
f 1/1 2/2 3/3
f 1/1 3/3 4/4
g back
f 5/5 6/6 7/7
f 5/5 7/7 8/8
"""
CAMERA = dict(eye=[0.5, 0.5, 3], target=[0.5, 0.5, 0], up=[0, 1, 0],
              vertical_fov_degrees=60, near=0.01, far=10)
FRAME = dict(tangent=[1, 0, 0], bitangent=[0, 1, 0], normal=[0, 0, 1])


def assert_metric_footprint(path, axes, source_sheet=0, resolution=(64, 32)):
    """Known unit-square geometry; axes are independent analytic world radii.

    RGB decode verifies binary support only, not color precision. The oracle
    never evaluates a production camera/Jacobian/brush planner.
    """
    from PIL import Image

    width, height = resolution
    with Image.open(path) as image:
        assert image.size == tuple(resolution), image.size
        pixels = image.convert("RGB")
    margin, white = math.inf, [0, 0]
    for y in range(height):
        dy = 0.5 - (y + 0.5) / height
        for x in range(width):
            sheet = x // (width // 2)
            dx = (x % (width // 2) + 0.5) / (width // 2) - 0.5
            distance = math.hypot(dx / axes[0], dy / axes[1])
            margin = min(margin, abs(distance - 1))
            inside = sheet == source_sheet and distance < 1
            expected = (255, 255, 255) if inside else (0, 0, 0)
            actual = pixels.getpixel((x, y))
            assert actual == expected, (str(path), (x, y), distance, expected, actual)
            white[sheet] += int(inside)
    assert margin > 1e-5, margin
    return dict(checked_texels=width*height, world_semiaxes=list(axes),
                source_sheet=source_sheet, white_texels_per_sheet=white,
                minimum_normalized_boundary_margin=margin)


def export_metric_maps(host, name, resolution):
    """Same bounded nine-map PNG16 proof at a deliberately changed resolution."""
    revision = host.revision()
    receipt = host.call("asset.export", expected_revision=revision, path=name, bit_depth=16)
    status = terminal_job(host, receipt["job_id"])
    assert status["state"] == "complete" and status["source_revision"] == revision
    maps = sorted((host.workspace / name / "set_1").glob("*.png"))
    assert len(maps) == 9
    for path in maps:
        data = path.read_bytes()
        assert data[:8] == b"\x89PNG\r\n\x1a\n" and data[24] == 16
        assert tuple(int.from_bytes(data[i:i+4], "big") for i in (16,20)) == tuple(resolution)


def resolved_discovery_schema(schema):
    """Check compact, self-contained discovery, then expand refs for inspection.

    This is an oracle reader, not a general JSON Schema validator. Discovery's
    frozen reference vocabulary is local #/$defs/name. Unused definitions and
    dangling/external references must fail even if the inspected branch is valid.
    """
    assert schema.get("$schema") == "https://json-schema.org/draft/2020-12/schema"
    definitions = schema.get("$defs", {})
    reachable = set()

    def target(reference):
        assert isinstance(reference, str) and reference.startswith("#/$defs/"), reference
        name = reference[len("#/$defs/"):]
        assert name and "/" not in name and name in definitions, reference
        return name

    def visit(node):
        if isinstance(node, dict):
            if "$ref" in node:
                name = target(node["$ref"])
                if name not in reachable:
                    reachable.add(name)
                    visit(definitions[name])
            for key, child in node.items():
                if key != "$defs":
                    visit(child)
        elif isinstance(node, list):
            for child in node:
                visit(child)
    visit(schema)
    assert reachable == set(definitions), (reachable, set(definitions))

    def expand(node, active=()):
        if isinstance(node, dict):
            if "$ref" in node:
                name = target(node["$ref"])
                assert name not in active, ("recursive oracle reference", name)
                # Discovery currently emits reference-only nodes. Do not silently
                # discard siblings and therefore miss a constraint.
                assert set(node) == {"$ref"}, node
                return expand(definitions[name], active + (name,))
            return {k: expand(v, active) for k, v in node.items() if k != "$defs"}
        if isinstance(node, list):
            return [expand(v, active) for v in node]
        return node
    return expand(schema)


def assert_metric_schema(host):
    schema = resolved_discovery_schema(
        host.call("capabilities.schema", command="paint.stroke")["input_schema"])
    branches = schema["properties"]["stroke"]["oneOf"]
    units = {"object": "metres", "viewport": "logical_viewport_pixels",
             "texture": "reference_texels"}
    modes = {"tangent_plane", "fixed_plane", "camera_plane"}

    def radius_for(branch, unit):
        radius = branch["properties"]["brush"]["properties"]["radius"]
        assert radius["x-unit"] == units[unit], (unit, radius)
        if unit == "object":
            assert radius.get("exclusiveMinimum") == 0
            assert "minimum" not in radius and "maximum" not in radius
        else:
            assert radius["minimum"] == .01 and radius["maximum"] == 8192
            assert "exclusiveMinimum" not in radius

    def view_for(path, needed):
        assert ("view" in path["required"]) == needed
        assert ("view" in path["properties"]) == needed
        if needed:
            view = path["properties"]["view"]
            assert {"camera", "viewport"} <= set(view["required"])
            assert {"camera", "viewport"} <= set(view["properties"])

    def geometry(path):
        p = path["properties"]
        assert {"alignment", "sizing", "reach"} <= set(path["required"])
        alignment, sizing = p["alignment"], p["sizing"]
        assert "type" in alignment["required"] and "units" in sizing["required"]
        unit, mode = sizing["properties"]["units"]["const"], alignment["properties"]["type"]["const"]
        assert unit in units and mode in modes
        fixed = mode == "fixed_plane"
        assert ("frame" in alignment["required"]) == fixed
        assert ("frame" in alignment["properties"]) == fixed
        if fixed:
            assert set(alignment["properties"]["frame"]["required"]) == {"tangent", "bitangent", "normal"}
        return unit, mode

    seen = set()
    def unique(key):
        assert key not in seen, ("duplicate discovery branch", key)
        seen.add(key)

    assert len(branches) == 15
    for branch in branches:
        path = branch["properties"]["path"]
        paths = path.get("oneOf", [path])
        tags = [p["properties"]["space"]["const"] for p in paths]
        if tags[0] in {"uv_polygon", "uv", "surface", "surface_brush"}:
            assert len(tags) == 4 and set(tags) == {"uv_polygon", "uv", "surface", "surface_brush"}
            assert branch["properties"]["evaluator_version"]["enum"] == [1, 2]
            radius_for(branch, "texture")
            for old in paths:
                view_for(old, False)
                if old["properties"]["space"]["const"] in {"surface", "surface_brush"}:
                    assert "radius_world" in old["required"]
                    assert old["properties"]["radius_world"]["exclusiveMinimum"] == 0
            unique(("legacy",))
        elif tags[0] == "surface_brush_frame":
            assert tags == ["surface_brush_frame"] * 3
            assert branch["properties"]["evaluator_version"]["const"] == 2
            pairs = [geometry(p) for p in paths]
            unit = pairs[0][0]
            assert set(pairs) == {(unit, mode) for mode in modes}
            radius_for(branch, unit)
            for p, (_, mode) in zip(paths, pairs):
                view_for(p, mode == "camera_plane" or unit == "viewport")
            unique(("frame", unit))
        else:
            assert len(paths) == 1
            assert branch["properties"]["evaluator_version"]["const"] == 2
            assert {"space", "settings", "input", "dabs"} <= set(path["required"])
            if tags == ["uv_stabilized"]:
                radius_for(branch, "texture")
                view_for(path, False)
                unique(("uv_stabilized",))
            else:
                assert tags == ["surface_stabilized"]
                view_for(path, True)
                assert {"footprint", "spacing_pixels"} <= set(path["required"])
                footprint = path["properties"]["footprint"]
                kind = footprint["properties"]["type"]["const"]
                assert "type" in footprint["required"]
                if kind == "legacy":
                    radius_for(branch, "texture")
                    assert "radius_world" in footprint["required"]
                    assert footprint["properties"]["radius_world"]["exclusiveMinimum"] == 0
                    unique(("surface_stabilized", "legacy"))
                else:
                    assert kind == "explicit"
                    unit, mode = geometry(footprint)
                    radius_for(branch, unit)
                    unique(("surface_stabilized", unit, mode))
    expected = {("legacy",), ("uv_stabilized",), ("surface_stabilized", "legacy")}
    expected |= {("frame", u) for u in units}
    expected |= {("surface_stabilized", u, m) for u in units for m in modes}
    assert seen == expected, (seen, expected)

    portable = resolved_discovery_schema(
        host.call("capabilities.schema", command="paint.preset.save")["input_schema"])
    settings = portable["properties"]["settings"]["oneOf"]
    assert len(settings) == 8
    seen = set()
    for branch in settings:
        p = branch["properties"]
        assert not {"view", "frame", "reference_resolution", "radius_memory"} & set(p)
        enabled = "stabilization" in p
        assert ("stabilization" in branch["required"]) == enabled
        if enabled:
            intent = p["stabilization"]
            assert intent["additionalProperties"] is False
            fields = {"algorithm", "uv_distance", "screen_distance", "finish"}
            assert set(intent["required"]) == fields and set(intent["properties"]) == fields
            ip = intent["properties"]
            assert ip["algorithm"]["const"] == "lazy_mouse_v1"
            assert set(ip["finish"]["enum"]) == {"stop", "cursor"}
            for key in ("uv_distance", "screen_distance"):
                assert ip[key]["minimum"] == .25 and ip[key]["maximum"] == 512
        if "sizing" in p:
            assert {"sizing", "alignment"} <= set(branch["required"])
            unit = p["sizing"]["properties"]["units"]["const"]
            assert unit in units
            alignment = p["alignment"]
            assert set(alignment["properties"]) == {"type"}
            assert set(alignment["properties"]["type"]["enum"]) == modes
            radius_for(branch, unit)
        else:
            unit = "legacy"
            assert "alignment" not in p
            radius_for(branch, "texture")
        unique((enabled, unit))
    assert seen == {(enabled, unit) for enabled in (False, True)
                    for unit in ("legacy", "object", "viewport", "texture")}
    return units


def metric_cases(prototype):
    """Explicit expected axes come from the analytic acceptance brief."""
    camera = dict(eye=[.5,.5,3], target=[.5,.5,0], up=[0,1,0],
                  vertical_fov_degrees=90, near=.125, far=10)
    off_axis = dict(camera, eye=[-.5,.5,1], target=[-.5,.5,0])
    specs = [
        ("viewport-front", "cli", "viewport", "tangent_plane", 0, camera, [800,400], (.24,.24)),
        ("viewport-back", "sdk", "viewport", "fixed_plane", 1, camera, [800,400], (.12,.12)),
        ("viewport-off-axis", "call", "viewport", "camera_plane", 0, off_axis, [800,400], (.08,.08)),
        ("viewport-tall", "file", "viewport", "tangent_plane", 0, camera, [400,800], (.12,.12)),
        ("texture-fixed", "cli", "texture", "fixed_plane", 0, camera, [800,400], (.2,.1)),
        ("texture-tangent", "sdk", "texture", "tangent_plane", 0, camera, [800,400], (.2,.1)),
        ("texture-camera", "call", "texture", "camera_plane", 0, camera, [800,400], (.2,.1)),
        ("texture-resized", "file", "texture", "fixed_plane", 0, camera, [800,400], (.2,.1)),
    ]
    cases = []
    for name, transport, unit, mode, sheet, view, viewport, axes in specs:
        value = copy.deepcopy(prototype)
        value["reference_resolution"] = [100,100]
        value["brush"]["radius"] = 16 if unit == "viewport" else 10
        path = value["path"]
        path["sizing"] = dict(units=unit)
        path["reach"]["depth_radius"] = .25
        path["points"][0]["triangle"] = 2*sheet
        path["alignment"] = dict(type=mode)
        if mode == "fixed_plane":
            path["alignment"]["frame"] = copy.deepcopy(FRAME)
        path.pop("view", None)
        if unit == "viewport" or mode == "camera_plane":
            path["view"] = dict(camera=view, viewport=viewport)
        cases.append(dict(name=name, transport=transport, stroke=value, axes=axes, sheet=sheet,
                          resolution=[128,64] if name == "texture-resized" else [64,32]))
    return cases


def portable_metric_intents(host, target, object_settings, legacy_settings):
    """Portable intent contains no captured geometry; apply remains draft-only."""
    packs, results = [], {}
    for unit in ("legacy", "object", "viewport", "texture"):
        settings = copy.deepcopy(legacy_settings if unit == "legacy" else object_settings)
        if unit in ("viewport", "texture"):
            settings["sizing"] = dict(units=unit)
            settings["brush"]["radius"] = 16 if unit == "viewport" else 10
        before = host.call("paint.tool.get", **target)
        saved = host.call("paint.preset.save", expected_revision=host.revision(), **target,
                          name="Compatibility " + unit, settings=settings)
        pack = fixture_path(saved["path"])
        assert pack.is_relative_to(host.workspace.resolve())
        packs.append(pack)
        encoded = json.loads((pack / "preset.json").read_text(encoding="utf-8"))
        assert encoded["version"] == (1 if unit == "legacy" else 2)
        assert set(encoded["settings"]) == ({"brush", "surface_reach"} if unit == "legacy"
                                                else {"brush", "surface_reach", "alignment", "sizing"})
        if unit != "legacy":
            assert encoded["settings"]["alignment"] == {"type":"camera_plane"}
            assert encoded["settings"]["sizing"] == {"units":unit}
        assert host.call("paint.tool.get", **target) == before
        receipt = host.call("paint.preset.apply", expected_revision=host.revision(), **target,
                            id=saved["id"], preset_sha256=saved["preset_sha256"],
                            expected_tool_generation=before["tool_generation"])
        assert receipt["settings"] == settings
        assert not receipt["resource_imported"] and receipt["revision"] == before["revision"]
        results[unit] = dict(version=encoded["version"], draft_only=True)
    before = host.call("paint.tool.get", **target)
    for unit in ("viewport", "texture"):
        for invalid_kind in ("small_radius", "unknown_member", "saved_view", "saved_resolution"):
            settings = copy.deepcopy(object_settings)
            settings["sizing"] = dict(units=unit)
            settings["brush"]["radius"] = 16
            if invalid_kind == "small_radius": settings["brush"]["radius"] = .001
            elif invalid_kind == "unknown_member": settings["sizing"]["extra"] = 1
            elif invalid_kind == "saved_view": settings["view"] = dict(camera=CAMERA, viewport=[320,240])
            else: settings["reference_resolution"] = [100,100]
            host.call("paint.preset.save", expect_error=True, expected_revision=host.revision(),
                      **target, name="Must reject", settings=settings)
            assert host.call("paint.tool.get", **target) == before
    return packs, results


def assert_world_circle(path):
    """Independent f64 known-geometry oracle, not a brush planner replay.

    Each UV island spans a unit square in XY, at Z=0 or Z=1.5. Both
    must receive the same radius-0.2 circle about (0.5,0.5). With eye Z=3,
    perspective projection would instead shrink the back radius to 0.1.
    Pillow's RGB decode is used only for this exact black/white silhouette;
    Host.export independently checks PNG16 headers and nine-map byte replay.
    """
    from PIL import Image

    with Image.open(path) as image:
        assert image.size == (64, 32), image.size
        pixels = image.convert("RGB")
    white_counts = [0, 0]
    minimum_margin = math.inf
    for y in range(32):
        world_y = 1.0 - (y + 0.5) / 32.0
        for x in range(64):
            world_x = (x % 32 + 0.5) / 32.0
            distance = math.hypot(world_x - 0.5, world_y - 0.5)
            minimum_margin = min(minimum_margin, abs(distance - 0.2))
            inside = distance < 0.2
            expected = (255, 255, 255) if inside else (0, 0, 0)
            actual = pixels.getpixel((x, y))
            assert actual == expected, (str(path), (x, y), distance, expected, actual)
            white_counts[x // 32] += int(inside)
    # No sample is close enough to the boundary for f32 rounding to change it.
    assert minimum_margin > 0.001, minimum_margin
    return dict(checked_texels=64 * 32, white_texels_per_sheet=white_counts,
                minimum_boundary_margin_object=minimum_margin,
                radius_object=0.2, sheet_depths_object=[0, 1.5])


def ready(host):
    deadline = time.monotonic() + 120
    while time.monotonic() < deadline:
        status = host.call("render.status")
        assert not status["error"], status["error"]
        if status["ready"] and status["rendered_revision"] == host.revision():
            return
        time.sleep(0.05)
    raise TimeoutError("Current frame material did not become ready")


def archive_version(workspace, name):
    with zipfile.ZipFile(workspace / name) as archive:
        return json.loads(archive.read("manifest.json"))["version"]


def cli_stroke(executable, host, environment, target, stroke):
    params = dict(expected_revision=host.revision(), **target, stroke=stroke)
    response = request(executable, host.session, "paint.stroke", params, env=environment, timeout=60)
    assert response["ok"], response
    return response["result"]


def terminal_job(host, job_id):
    deadline = time.monotonic() + 120
    while time.monotonic() < deadline:
        status = host.call("job.status", id=job_id)
        if status["state"] in ("complete", "error", "cancelled"):
            return status
        time.sleep(0.05)
    raise TimeoutError("Frame fixture job did not terminate")


def worker_precision_failure(host, sdk, target, prototype, expected_maps):
    """Entry-valid anchors can still expose an unrepresentable interpolation."""
    ready(host)
    bad = copy.deepcopy(prototype)
    bad["brush"].update(radius=1e-30, spacing=1)
    bad["brush"]["dynamics"] = dict(size_pressure=dict(enabled=True, minimum=0, exponent=8),
        flow_pressure=dict(enabled=False, minimum=0, exponent=1), follow_direction=False,
        flow_jitter=0, position_jitter=0)
    # The large valid triangle retains its geometry. Barycentrics place two
    # anchors near its origin without allocating a huge path or malformed mesh.
    bad["path"]["points"] = [dict(triangle=0, barycentric=[1, 0, 0], pressure=0),
                               dict(triangle=0, barycentric=[1, 1e-28, 0], pressure=1)]
    host.call("paint.stroke", expected_revision=host.revision(), **target, stroke=bad)
    failed_revision = host.revision()
    deadline = time.monotonic() + 120
    while time.monotonic() < deadline:
        status = host.call("render.status")
        if status["error"]:
            break
        time.sleep(0.05)
    else:
        raise TimeoutError("Unrepresentable positive intermediate did not report an error")
    assert not status["ready"] and status["rendered_revision"] != failed_revision
    host.call("asset.sample", expect_error=True, texture_set_id=target["texture_set_id"], uv=[0.25, 0.5])
    exported = host.call("asset.export", expected_revision=failed_revision,
                         path="must-not-export-stale", bit_depth=16)
    export_status = terminal_job(host, exported["job_id"])
    assert export_status["state"] == "error"
    assert export_status["source_revision"] == failed_revision
    assert not (host.workspace / "must-not-export-stale").exists()
    try:
        captured = sdk.capture_asset(host.workspace / "must-not-capture-stale",
                                    size=(64, 64), expected_revision=failed_revision)
    except WorkshopError:
        pass
    else:
        assert terminal_job(host, captured["job_id"])["state"] == "error"
    assert not (host.workspace / "must-not-capture-stale").exists()
    assert host.revision() == failed_revision
    host.call("history.undo", expected_revision=failed_revision)
    ready(host)
    assert host.export("maps-recovered") == expected_maps
    return dict(current_error=status["error"], stale_observation_rejected=True,
                stale_export_rejected=True, stale_capture_rejected=True, undo_pixels_restored=True)


def main():
    executable, output = (Path(value).resolve() for value in sys.argv[1:3])
    output.mkdir(parents=True, exist_ok=False)
    copied = output / "texture-workshop.exe"
    shutil.copy2(executable, copied)
    environment = dict(os.environ, APPDATA=str(output / "profile/roaming"),
                       LOCALAPPDATA=str(output / "profile/local"), WGPU_BACKEND="dx12")
    workspace = output / "workspace"
    workspace.mkdir()
    (workspace / "plane.obj").write_text(MESH, encoding="ascii")
    host, result = None, {}
    try:
        host = Host(copied, workspace, environment)
        sdk = Client(host.session)
        capabilities = host.call("capabilities.get")
        assert {1, 2} <= set(capabilities["stroke_evaluator_versions"])
        assert {1, 2} <= set(capabilities["brush_preset_versions"])
        assert {"legacy", "tangent_plane", "fixed_plane", "camera_plane"} <= set(
            capabilities["brush_alignment_modes"])
        assert set(capabilities["explicit_brush_size_units"]) == {"object", "viewport", "texture"}
        schema_units = assert_metric_schema(host)
        host.call("asset.import", expected_revision=host.revision(), path="plane.obj", resolution=[64, 32])
        set_id = host.call("project.get")["asset"]["texture_sets"][0]["id"]
        host.call("asset.layer.add", expected_revision=host.revision(), texture_set_id=set_id,
                  name="Black ground", operation=dict(type="fill"), channels=dict(base_color=[0, 0, 0, 1]))
        layer = host.call("asset.layer.add", expected_revision=host.revision(), texture_set_id=set_id,
                          name="Frame marks", operation=dict(type="paint"))["selected_layer"]
        target = dict(texture_set_id=set_id, layer_id=layer)
        tool = host.call("paint.tool.get", **target)
        settings = copy.deepcopy(tool["settings"])
        settings.update(alignment=dict(type="camera_plane"), sizing=dict(units="object"))
        settings["brush"].update(radius=0.2, hardness=1, flow=1, opacity=1, spacing=0.25,
                                  seed=73, alpha=None, channels=dict(base_color=[1, 1, 1, 1]))
        # Radius * depth = 1.6 covers the second sheet at Z=1.5.
        settings["surface_reach"] = dict(same_component=False, normal_min_dot=0.1, depth_radius=8)
        saved = host.call("paint.preset.save", expected_revision=host.revision(), **target,
                          name="World circle", settings=settings)
        pack = fixture_path(saved["path"])
        assert pack.is_relative_to(workspace.resolve())
        portable = json.loads((pack / "preset.json").read_text(encoding="utf-8"))
        assert portable["version"] == 2
        assert hashlib.sha256((pack / "preset.json").read_bytes()).hexdigest() == (
            "8efc8d114b8c1ce19a5e5f95ea9055bc46f471c398277bfa88d9037223252d5a")
        assert "view" not in portable["settings"] and "frame" not in portable["settings"]["alignment"]
        reviewed = host.call("paint.preset.get", id=saved["id"])
        applied = host.call("paint.preset.apply", expected_revision=host.revision(), **target,
            id=saved["id"], preset_sha256=reviewed["preset_sha256"],
            expected_tool_generation=tool["tool_generation"])
        assert not applied["resource_imported"] and applied["revision"] == tool["revision"]
        host.call("project.save", expected_revision=host.revision(), path="draft.twproj")
        assert archive_version(workspace, "draft.twproj") == 4

        brush = applied["settings"]["brush"]
        def stroke(mode):
            alignment = dict(type=mode)
            if mode == "fixed_plane":
                alignment["frame"] = FRAME
            path = dict(space="surface_brush_frame", mesh_hash=host.call("asset.mesh")["mesh_hash"],
                        points=[dict(triangle=0, barycentric=[0.5, 0, 0.5], pressure=1)],
                        reach=applied["settings"]["surface_reach"], alignment=alignment,
                        sizing=dict(units="object"))
            if mode == "camera_plane":
                path["view"] = dict(camera=CAMERA, viewport=[320, 240])
            return dict(evaluator_version=2, reference_resolution=[64, 32], mode="paint",
                        clone_offset=[0, 0], brush=copy.deepcopy(brush), path=path)

        variants = [stroke(mode) for mode in ("tangent_plane", "fixed_plane", "camera_plane")]
        cases = metric_cases(variants[0])
        revision = host.revision()
        validated = host.call("transaction.validate", expected_revision=revision,
            commands=[dict(method="paint.stroke", params=dict(**target, stroke=value)) for value in variants])
        assert validated["valid"] and validated["provisional"] and host.revision() == revision
        invalid = []
        value = copy.deepcopy(variants[2]); value["path"].pop("view"); invalid.append(value)
        value = copy.deepcopy(variants[0]); value["path"]["view"] = dict(camera=CAMERA, viewport=[320, 240]); invalid.append(value)
        value = copy.deepcopy(variants[1]); value["path"]["alignment"]["frame"]["bitangent"] = [0, -1, 0]; invalid.append(value)
        value = copy.deepcopy(variants[0]); value["path"]["sizing"]["units"] = "viewport"; invalid.append(value)
        value = copy.deepcopy(variants[0]); value["evaluator_version"] = 1; invalid.append(value)
        value = copy.deepcopy(variants[0]); value["brush"]["radius"] = 0.001; value["path"] = dict(space="uv", points=[[0.5, 0.5, 1]]); invalid.append(value)
        for unit in ("viewport", "texture"):
            base = copy.deepcopy(next(c["stroke"] for c in cases if c["stroke"]["path"]["sizing"]["units"] == unit))
            value = copy.deepcopy(base); value["brush"]["radius"] = .001; invalid.append(value)
            value = copy.deepcopy(base); value["path"]["sizing"]["extra"] = 1; invalid.append(value)
            value = copy.deepcopy(base); value["path"]["extra"] = 1; invalid.append(value)
            value = copy.deepcopy(base)
            if unit == "viewport": value["path"].pop("view")
            else: value["path"]["view"] = dict(camera=CAMERA, viewport=[320,240])
            invalid.append(value)
        value = copy.deepcopy(variants[0]); value["path"]["sizing"]["units"] = "unknown"; invalid.append(value)
        value = copy.deepcopy(cases[0]["stroke"]); value["path"]["view"] = None; invalid.append(value)
        value = copy.deepcopy(cases[6]["stroke"]); value["path"].pop("view"); invalid.append(value)
        for value in invalid:
            host.call("paint.stroke", expect_error=True, expected_revision=revision, **target, stroke=value)
        assert host.revision() == revision and host.call("paint.strokes", **target)["total"] == 0
        # Sub-.01 Object remains valid even as the other two units reject it.
        tiny = copy.deepcopy(variants[0]); tiny["brush"]["radius"] = .001
        checked = host.call("transaction.validate", expected_revision=revision,
            commands=[dict(method="paint.stroke", params=dict(**target, stroke=tiny))])
        assert checked["valid"] and host.revision() == revision
        checked = host.call("transaction.validate", expected_revision=revision,
            commands=[dict(method="paint.stroke", params=dict(**target, stroke=c["stroke"])) for c in cases])
        assert checked["valid"] and checked["provisional"] and host.revision() == revision

        # Prove every mode/transport's pixels alone. Earlier opaque paint must
        # never supply the expected footprint for a broken later transport.
        (workspace / "frame-stroke.json").write_text(json.dumps(variants[2]), encoding="utf-8")
        isolated = {}
        for label, commit in [
            ("cli-tangent", lambda: host.call("paint.stroke", expected_revision=host.revision(),
                                             **target, stroke=variants[0])),
            ("sdk-fixed", lambda: sdk.paint_stroke(set_id, layer, variants[1],
                                                  expected_revision=host.revision())),
            ("call-camera", lambda: cli_stroke(copied, host, environment, target, variants[2])),
            ("file-camera", lambda: host.call("paint.stroke_file", expected_revision=host.revision(),
                                              **target, path="frame-stroke.json")),
        ]:
            assert host.call("paint.strokes", **target)["total"] == 0
            before = host.revision()
            commit()
            assert host.revision() == before + 1
            assert host.call("paint.strokes", **target)["total"] == 1
            ready(host)
            host.export("isolated-" + label)
            isolated[label] = assert_world_circle(
                workspace / ("isolated-" + label) / "set_1/base_color.png")
            host.call("history.undo", expected_revision=host.revision())
            ready(host)
            assert host.call("paint.strokes", **target)["total"] == 0

        metric_results = {}
        for case in cases:
            assert host.call("paint.strokes", **target)["total"] == 0
            resized = case["resolution"] != [64,32]
            value = case["stroke"]
            before = host.revision()
            if case["transport"] == "cli":
                host.call("paint.stroke", expected_revision=before, **target, stroke=value)
            elif case["transport"] == "sdk":
                sdk.paint_stroke(set_id, layer, value, expected_revision=before)
            elif case["transport"] == "call":
                cli_stroke(copied, host, environment, target, value)
            else:
                (workspace / "metric-stroke.json").write_text(json.dumps(value), encoding="utf-8")
                host.call("paint.stroke_file", expected_revision=before, **target, path="metric-stroke.json")
            assert host.revision() == before + 1
            authored = host.call("paint.strokes", **target)
            assert authored["total"] == 1 and authored["strokes"] == [value]
            ready(host)
            export_name = "isolated-" + case["name"]
            if resized:
                host.export(export_name + "-before-resize")
                metric_results[case["name"] + "-before-resize"] = assert_metric_footprint(
                    workspace / (export_name + "-before-resize") / "set_1/base_color.png",
                    case["axes"], case["sheet"])
                host.call("asset.resolution", expected_revision=host.revision(),
                          texture_set_id=set_id, resolution=case["resolution"])
                ready(host)
                assert host.call("paint.strokes", **target)["strokes"] == [value]
            export_metric_maps(host, export_name, case["resolution"])
            metric_results[case["name"]] = assert_metric_footprint(
                workspace / export_name / "set_1/base_color.png", case["axes"],
                case["sheet"], case["resolution"])
            if resized:
                host.call("history.undo", expected_revision=host.revision())
                ready(host)
                assert host.call("project.get")["asset"]["texture_sets"][0]["resolution"] == [64,32]
                assert host.call("paint.strokes", **target)["strokes"] == [value]
            host.call("history.undo", expected_revision=host.revision())
            ready(host)
            assert host.call("paint.strokes", **target)["total"] == 0

        # Separately author mixed content for context/persistence/mask replay.
        host.call("paint.stroke", expected_revision=host.revision(), **target, stroke=variants[0])
        sdk.paint_stroke(set_id, layer, variants[1], expected_revision=host.revision())
        cli_stroke(copied, host, environment, target, variants[2])
        host.call("paint.stroke_file", expected_revision=host.revision(), **target, path="frame-stroke.json")
        for case in cases:
            host.call("paint.stroke", expected_revision=host.revision(), **target, stroke=case["stroke"])
        ready(host)
        captured = host.call("paint.strokes", **target)["strokes"]
        assert len(captured) == 4 + len(cases)
        assert [value["path"]["alignment"]["type"] for value in captured[:4]] == [
            "tangent_plane", "fixed_plane", "camera_plane", "camera_plane"]
        assert captured[1]["path"]["alignment"]["frame"] == FRAME
        assert captured[2]["path"]["view"]["viewport"] == [320, 240]
        assert captured[2]["path"]["view"]["camera"]["eye"] == CAMERA["eye"]
        current_tool = host.call("paint.tool.get", **target)
        assert current_tool["settings"] == applied["settings"]
        assert current_tool["tool_generation"] == applied["tool_generation"]
        assert captured[4:] == [case["stroke"] for case in cases]
        metric_packs, portable_intents = portable_metric_intents(host, target, applied["settings"], tool["settings"])

        mask = copy.deepcopy(variants[2])
        mask["brush"]["radius"] = 0.1
        mask["brush"]["channels"] = dict(base_color=[0, 0, 0, 1])
        masked = host.call("paint.stroke", expected_revision=host.revision(), **target, stroke=mask, mask=True)
        assert masked["stroke_count"] == 1
        host.call("project.save", expected_revision=host.revision(), path="frames.twproj")
        assert archive_version(workspace, "frames.twproj") == 5
        maps = host.export("maps-before")
        withheld = withhold_preset_packs(workspace, [pack] + metric_packs)
        (workspace / "frame-stroke.json").rename(workspace / "frame-stroke.withheld")
        (workspace / "metric-stroke.json").rename(workspace / "metric-stroke.withheld")
        host.call("project.open", expected_revision=host.revision(), path="frames.twproj")
        assert host.call("paint.strokes", **target)["strokes"] == captured
        assert host.export("maps-reopened") == maps
        layers = host.call("asset.layers", texture_set_id=set_id)["layers"]
        assert next(item for item in layers if item["id"] == layer)["mask"]["stroke_count"] == 1
        failure_recovery = worker_precision_failure(host, sdk, target, variants[1], maps)
        host.close(); host.stop(); host = None
        result.update(passed=True, cli_sdk_call_and_file=True, preflight=True,
            strict_rejections_atomic=len(invalid), portable_preset_version=2,
            draft_archive_version=4, painted_archive_version=5,
            isolated_world_circle_oracles=isolated, saved_capture_context=True,
            metric_footprint_oracles=metric_results, contextual_schema_units=schema_units,
            portable_metric_intents=portable_intents, object_v2_golden_bytes=True,
            live_frame_capabilities=True,
            mask_roundtrip=True, maps_equal_after_pack_removal=9,
            png_bit_depth=16, map_resolution=[64, 32], withheld_packs=[str(path) for path in withheld],
            worker_failure_recovery=failure_recovery)
        (output / "result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        print(json.dumps(result))
    except Exception:
        (output / "failure.txt").write_text(traceback.format_exc(), encoding="utf-8")
        raise
    finally:
        if host is not None:
            host.stop()


if __name__ == "__main__":
    main()
