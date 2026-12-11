"""Measure real native layer toggles on an isolated copy of an asset project."""
import argparse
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

sys.dont_write_bytecode = True
from native_asset_workflow import Client, REPO, close_window, wait_until


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--executable", type=Path, default=REPO/"target/release/texture-workshop.exe")
    parser.add_argument("--iterations", type=int, default=100)
    parser.add_argument("--warmup", type=int, default=10)
    parser.add_argument("--layer-name")
    parser.add_argument("--max-preview-seconds", type=float, default=.3)
    parser.add_argument("--p95-seconds", type=float, default=.1)
    parser.add_argument("--p99-seconds", type=float, default=.2)
    args = parser.parse_args()
    if args.iterations < 2 or args.iterations % 2 or args.warmup < 0 or args.warmup % 2:
        parser.error("iterations must be even and >= 2; warmup must be even")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    shutil.copy2(args.executable, output/"texture-workshop.exe")
    shutil.copy2(args.project, output/"source.twproj")
    environment = os.environ.copy()
    environment.update(APPDATA=str(output/"profile/roaming"),
                       LOCALAPPDATA=str(output/"profile/local"),
                       WGPU_BACKEND="dx12", TEXTURE_WORKSHOP_PERF_TRACE="1")
    session = output/"session.json"
    log = (output/"native.log").open("w", encoding="utf8")
    process = subprocess.Popen([str(output/"texture-workshop.exe"), "--workspace", str(output),
                                "--session", str(session)], env=environment, stdout=log, stderr=log)
    measurements = []
    client = None
    try:
        wait_until(session.exists)
        client = Client(session)
        start = time.monotonic()
        project = client.open_asset_project(output/"source.twproj")
        client.wait_for_render(timeout=300)
        wait_until(lambda: client.view()["asset"]["display_ready"], timeout=300)
        initial_seconds = time.monotonic()-start
        view = client.view()
        metadata = {"gpu_device": view["gpu_device"], "requested_backend": "dx12",
                    "viewport_logical_rect": view["regions"].get("asset-mesh-canvas"),
                    "warmup_toggles": args.warmup, "measured_toggles": args.iterations}
        for name, path in (("project", output/"source.twproj"),
                           ("executable", output/"texture-workshop.exe")):
            with path.open("rb") as data:
                metadata[name+"_sha256"] = hashlib.file_digest(data, "sha256").hexdigest()
        texture_set = project["asset"]["texture_sets"][0]
        set_id = texture_set["id"]
        layers = client.material_layers(set_id)["layers"]
        group = next(layer for layer in layers if layer["name"] == args.layer_name) if args.layer_name \
            else next(layer for layer in layers if layer["operation"]["type"] == "group")
        assert group["enabled"] is True, "benchmark target must initially be enabled"
        lid = group["id"]
        initial = client.sample_material(set_id, [.5, .55])
        client.capture(output/"before.png")
        wait_until((output/"before.png").exists)

        def click_checkbox():
            regions = client.view()["regions"]
            box = regions.get(f"asset-layer-enabled-{lid}")
            if box:
                left, top, right, bottom = box
                x, y = (left+right)/2, (top+bottom)/2
            else:
                left, top, _, bottom = regions[f"asset-layer-{lid}"]
                x, y = left-18, (top+bottom)/2
            for pressed in (True, False):
                client.send_input([{"type": "move", "x": x, "y": y},
                                   {"type": "button", "x": x, "y": y,
                                    "button": "primary", "pressed": pressed}])
                if pressed:
                    time.sleep(.04)

        for iteration in range(args.warmup+args.iterations):
            enabled = iteration % 2 == 1
            pre_edit_revision = client.call("render.status")["revision"]
            started = time.monotonic()
            click_checkbox()
            accepted = material = displayed = None
            target_revision = None
            maximum_roundtrip = 0
            samples = []
            deadline = started+180
            while time.monotonic() < deadline:
                query = time.monotonic()
                status = client.call("render.status")
                view = client.view()["asset"]
                maximum_roundtrip = max(maximum_roundtrip, time.monotonic()-query)
                now = time.monotonic()-started
                if accepted is None:
                    current = next(l for l in client.material_layers(set_id)["layers"] if l["id"] == lid)
                    if current["enabled"] == enabled:
                        accepted = now
                        target_revision = client.call("render.status")["revision"]
                        assert target_revision > pre_edit_revision, "checkbox state must belong to a new revision"
                if status.get("error"):
                    raise AssertionError(status["error"])
                if status["ready"] and accepted is not None and status["revision"] == target_revision \
                        and status["rendered_revision"] == target_revision:
                    material = material or now
                    if view["display_ready"]:
                        displayed = now
                        break
                samples.append({"seconds": now, "revision": status["revision"],
                                "rendered_revision": status.get("rendered_revision"),
                                "display_ready": view["display_ready"]})
                time.sleep(.04)
            assert displayed is not None, "toggle did not reach a displayed revision"
            result = {"enabled": enabled, "input_seconds": accepted,
                      "warmup": iteration < args.warmup,
                      "material_seconds": material, "display_seconds": displayed,
                      "max_roundtrip_seconds": maximum_roundtrip,
                      "status": status, "samples": samples}
            measurements.append(result)
            if iteration < 2 or (iteration+1) % 10 == 0:
                print(json.dumps({key: value for key, value in result.items() if key != "samples"}), flush=True)
            if iteration < 2:
                client.capture(output/("enabled.png" if enabled else "disabled.png"))
                wait_until((output/("enabled.png" if enabled else "disabled.png")).exists)
        final = client.sample_material(set_id, [.5, .55])
        assert initial["channels"] == final["channels"], \
            "off/on changed material values instead of restoring the initial result"
        # Several clicks can supersede evaluation; the final requested state
        # must win without delayed older results changing the restored image.
        for _ in range(6):
            click_checkbox()
        client.wait_for_render(timeout=60)
        wait_until(lambda: client.view()["asset"]["display_ready"], timeout=60)
        restored = next(l for l in client.material_layers(set_id)["layers"] if l["id"] == lid)
        assert restored["enabled"] is True
        assert client.sample_material(set_id, [.5, .55])["channels"] == initial["channels"]
        evidence = {"project": str(args.project.resolve()), "initial_open_seconds": initial_seconds,
                    "metadata": metadata,
                    "resolution": texture_set["resolution"], "layer_id": lid,
                    "native_checkbox": True, "measurements": measurements,
                    "off_on_restores_sample": True}
        evidence["rapid_toggles_restore_latest_state"] = True
        events = [json.loads(line.split("TW_PERF ", 1)[1])
                  for line in (output/"native.log").read_text(encoding="utf8").splitlines()
                  if line.startswith("TW_PERF ")]
        ready = {e["revision"]: e["milliseconds"]/1000 for e in events if e["stage"] == "native_edit_ready"}
        measured = [m for m in measurements if not m["warmup"]]
        assert len({m["status"]["revision"] for m in measured}) == args.iterations, \
            "each measured toggle must have its own evaluated revision"
        def percentiles(values):
            ordered = sorted(values)
            return {"count": len(values), **{f"p{p}": ordered[math.ceil(len(ordered)*p/100)-1]
                    for p in (50, 95, 99)}, "max": max(ordered)}
        for m in measured:
            m["process_edit_to_ready_seconds"] = ready.get(m["status"]["revision"])
        assert all(m["process_edit_to_ready_seconds"] is not None for m in measured), \
            "missing process-local native timing; rebuild with timing support"
        local = percentiles([m["process_edit_to_ready_seconds"] for m in measured])
        evidence["process_edit_to_ready_seconds"] = local
        evidence["external_input_to_ready_seconds"] = percentiles([m["display_seconds"] for m in measured])
        evidence["performance_events"] = events
        evidence["layer_name"] = group["name"]
        evidence["gate_passed"] = local["p95"] <= args.p95_seconds and local["p99"] <= args.p99_seconds \
            and local["max"] <= args.max_preview_seconds
        (output/"evidence.json").write_text(json.dumps(evidence, indent=2), encoding="utf8")
        print(json.dumps({"native_ready": local, "gate_passed": evidence["gate_passed"]}), flush=True)
        assert evidence["gate_passed"], "Native layer preview misses percentile/maximum gates"
    except Exception:
        (output/"failure.txt").write_text(traceback.format_exc(), encoding="utf8")
        (output/"partial-measurements.json").write_text(json.dumps(measurements, indent=2), encoding="utf8")
        raise
    finally:
        close_window(process)
        log.close()
        session.unlink(missing_ok=True)


if __name__ == "__main__":
    main()
