"""Prove portable brush presets through a real correlated CLI stream.

Usage: python tests/agent_brush_presets.py <built-executable> <fresh-output>
The caller owns serialized GPU acceptance. Every host/profile/file is test-owned.
"""
import copy
import hashlib
import json
import os
from pathlib import Path
import queue
import shutil
import struct
import subprocess
import sys
import threading
import time
import traceback
import zipfile
import zlib

COMMANDS = ("paint.tool.get", "paint.preset.list", "paint.preset.get",
            "paint.preset.save", "paint.preset.apply")


def fixture_path(value):
    """Compare canonical test-owned paths in one Windows namespace spelling."""
    text = str(Path(value).resolve())
    if text.startswith("\\\\?\\UNC\\"):
        text = "\\\\" + text[8:]
    elif text.startswith("\\\\?\\"):
        text = text[4:]
    return Path(text)


def alpha_png():
    """Small asymmetric integer16 test input, not an alternative paint engine."""
    def chunk(kind, data):
        return (struct.pack(">I", len(data)) + kind + data
                + struct.pack(">I", zlib.crc32(kind + data)))
    rows = b"".join(b"\0" + b"".join(struct.pack(">H", (x * 3571 + y * 1193
                    + (65535 if x % 4 == 0 else 0)) % 65536)
                    for x in range(16)) for y in range(24))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 16, 24, 16, 0, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


class Host:
    def __init__(self, executable, workspace, environment):
        self.executable, self.workspace = executable, workspace
        self.environment = environment
        self.session = workspace / "session.json"
        self.sequence = 0
        self.receipts = []
        self.responses = queue.Queue(maxsize=4)
        self.log = (workspace / "host.log").open("w", encoding="utf-8")
        self.host = self.stream = None
        try:
            self.host = subprocess.Popen([str(executable), "serve", "--headless", "--workspace",
                str(workspace), "--session", str(self.session)], env=environment,
                stdout=self.log, stderr=self.log, creationflags=subprocess.CREATE_NO_WINDOW)
            deadline = time.monotonic() + 60
            while not self.session.exists():
                if self.host.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("Host startup failed; inspect its host.log")
                time.sleep(.05)
            self.stream = subprocess.Popen([str(executable), "agent", "--session", str(self.session),
                "stream"], env=environment, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                stderr=self.log, text=True, encoding="utf-8", creationflags=subprocess.CREATE_NO_WINDOW)
            threading.Thread(target=self._read, daemon=True).start()
        except Exception:
            self.stop()
            raise

    def _read(self):
        try:
            for line in self.stream.stdout:
                self.responses.put(json.loads(line))
        except Exception as error:
            self.responses.put(error)
        finally:
            self.responses.put(None)

    def call(self, method, expect_error=False, **params):
        self.sequence += 1
        self.stream.stdin.write(json.dumps(dict(id=self.sequence, method=method, params=params)) + "\n")
        self.stream.stdin.flush()
        response = self.responses.get(timeout=60)
        assert isinstance(response, dict), "CLI stream ended without a response"
        assert response["id"] == self.sequence
        assert response["ok"] is (not expect_error), (method, response)
        self.receipts.append(dict(id=self.sequence, method=method, ok=response["ok"]))
        return response["result"] if response["ok"] else response

    def revision(self):
        return self.call("project.get")["revision"]

    def target(self):
        self.call("asset.import", expected_revision=self.revision(), path="plane.obj", resolution=[64, 32])
        state = self.call("project.get")
        set_id = state["asset"]["texture_sets"][0]["id"]
        layer = self.call("asset.layer.add", expected_revision=state["revision"], texture_set_id=set_id,
                          name="Preset marks", operation={"type": "paint"})["selected_layer"]
        return dict(texture_set_id=set_id, layer_id=layer)

    def export(self, name):
        revision = self.revision()
        receipt = self.call("asset.export", expected_revision=revision, path=name, bit_depth=16)
        waited = subprocess.run([str(self.executable), "agent", "--session", str(self.session), "wait",
            "--job", str(receipt["job_id"]), "--timeout-ms", "180000"], env=self.environment,
            capture_output=True, text=True, encoding="utf-8", timeout=190,
            creationflags=subprocess.CREATE_NO_WINDOW)
        status = json.loads(waited.stdout)
        assert waited.returncode == 0 and status["ok"], status
        assert status["result"]["state"] == "complete"
        assert status["result"]["source_revision"] == revision
        maps = sorted((self.workspace / name / "set_1").glob("*.png"))
        assert len(maps) == 9
        for path in maps:
            data = path.read_bytes()
            assert data[24] == 16 and struct.unpack(">II", data[16:24]) == (64, 32), path.name
        return {path.name: path.read_bytes() for path in maps}

    def close(self):
        self.call("session.close", expected_revision=self.revision())
        self.stream.stdin.close()
        self.stream.wait(timeout=10)
        self.host.wait(timeout=20)
        assert self.stream.returncode == 0 and self.host.returncode == 0

    def stop(self):
        for process in (self.stream, self.host):
            if process is not None and process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
        self.log.close()


def main():
    executable, output = (Path(value).resolve() for value in sys.argv[1:3])
    output.mkdir(parents=True, exist_ok=False)
    copied = output / "texture-workshop.exe"
    shutil.copy2(executable, copied)
    environment = dict(os.environ, APPDATA=str(output / "profile/roaming"),
                       LOCALAPPDATA=str(output / "profile/local"), WGPU_BACKEND="dx12")
    result, host = {}, None
    try:
        schemas = {}
        for command in COMMANDS:
            checked = subprocess.run([str(copied), "agent", "schema", command], env=environment,
                capture_output=True, text=True, encoding="utf-8", timeout=20,
                creationflags=subprocess.CREATE_NO_WINDOW)
            body = json.loads(checked.stdout)
            assert checked.returncode == 0 and body["ok"] and body["source"] == "local_binary"
            assert body["result"]["method"] == command
            schemas[command] = body["result"]
        (output / "offline-schemas.json").write_text(json.dumps(schemas, indent=2), encoding="utf-8")
        result["offline_schemas"] = list(schemas)

        first, second, control = output / "first", output / "second", output / "control"
        mesh = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n"
        for workspace in (first, second, control):
            workspace.mkdir()
            (workspace / "plane.obj").write_text(mesh, encoding="ascii")
        alpha = alpha_png()
        alpha_hash = hashlib.sha256(alpha).hexdigest()
        (first / "alpha16.png").write_bytes(alpha)

        host = Host(copied, first, environment)
        target = host.target()
        initial = host.call("paint.tool.get", **target)
        imported = host.call("asset.image.import", expected_revision=host.revision(), path="alpha16.png")
        assert imported["resource"] == alpha_hash
        settings = copy.deepcopy(initial["settings"])
        settings["brush"].update(radius=3, flow=.5, hardness=1, spacing=.25, seed=73, alpha=alpha_hash,
                                 channels={"base_color": [1, .25, 0, 1]})
        settings["brush"]["dynamics"] = dict(size_pressure=dict(enabled=True, minimum=.25, exponent=2),
            flow_pressure=dict(enabled=False, minimum=0, exponent=1), follow_direction=True,
            flow_jitter=.25, position_jitter=.125)
        settings["surface_reach"] = dict(same_component=False, normal_min_dot=-1, depth_radius=1)
        revision = host.revision()
        save = dict(expected_revision=revision, **target, name="Agent rake", tags=["rake", "agent"], settings=settings)
        saved = host.call("paint.preset.save", **save)
        result["source_preset"] = saved
        assert saved["source_revision"] == saved["revision"] == revision
        again = host.call("paint.preset.save", **save)
        assert again["reused"] and again["id"] == saved["id"]
        assert again["preset_sha256"] == saved["preset_sha256"]
        assert host.revision() == revision
        assert host.call("paint.tool.get", **target) == {**initial, "revision": revision}
        listed = host.call("paint.preset.list", query="Agent rake", offset=0, limit=20)
        assert listed["complete"] and any(item["id"] == saved["id"] for item in listed["assets"])
        portable = host.call("paint.preset.get", id=saved["id"])
        assert portable["available"] and not portable["verified"]
        assert portable["preset_sha256"] == saved["preset_sha256"]
        assert portable["settings"]["brush"]["alpha"] is None
        assert portable["alpha"]["sha256"] == alpha_hash
        host.call("project.save", expected_revision=revision, path="original.twproj")
        with zipfile.ZipFile(first / "original.twproj") as archive:
            assert json.loads(archive.read("manifest.json"))["version"] == 4
        first_receipts = list(host.receipts)
        host.close()
        host.stop()
        host = None

        source_pack = fixture_path(saved["path"])
        assert source_pack.is_relative_to(first.resolve()) and source_pack.is_dir()
        assert not source_pack.is_symlink() and not source_pack.is_junction()
        payload = source_pack / "resources" / f"{alpha_hash}.img"
        assert payload.resolve().is_relative_to(source_pack) and payload.read_bytes() == alpha
        preset_root = second / "presets"
        preset_root.mkdir()
        copied_pack = preset_root / "portable"
        shutil.copytree(source_pack, copied_pack, symlinks=True)
        # Preserve evidence while making every original input path unavailable.
        for source, destination in ((source_pack, first / "withheld-pack"),
                                    (first / "alpha16.png", first / "alpha16.withheld"),
                                    (first / "original.twproj", first / "original.withheld")):
            assert source.resolve().is_relative_to(first.resolve())
            assert destination.resolve().is_relative_to(first.resolve()) and not destination.exists()
            source.rename(destination)
        assert not source_pack.exists() and not (first / "alpha16.png").exists()

        host = Host(copied, second, environment)
        target = host.target()
        before = host.call("paint.tool.get", **target)
        preset = host.call("paint.preset.get", id=saved["id"], root="presets")
        revision = host.revision()
        apply = dict(expected_revision=revision, **target, id=saved["id"], root="presets",
                     preset_sha256=preset["preset_sha256"], expected_tool_generation=before["tool_generation"])
        bad = dict(apply, preset_sha256="0" * 64)
        host.call("paint.preset.apply", expect_error=True, **bad)
        host.call("paint.preset.apply", expect_error=True,
                  **dict(apply, expected_tool_generation=before["tool_generation"] + 1))
        host.call("paint.preset.apply", expect_error=True,
                  **dict(apply, expected_revision=revision - 1))
        assert host.revision() == revision and host.call("paint.tool.get", **target) == before
        applied = host.call("paint.preset.apply", **apply)
        assert applied["resource_imported"] and applied["resource"] == alpha_hash and applied["ready"]
        assert applied["revision"] == revision + 1
        runtime = copy.deepcopy(preset["settings"])
        runtime["brush"]["alpha"] = alpha_hash
        assert applied["settings"] == runtime
        host.call("history.undo", expected_revision=host.revision())
        unavailable = host.call("paint.tool.get", **target)
        assert not unavailable["ready"] and unavailable["settings"] == runtime
        host.call("history.redo", expected_revision=host.revision())
        restored = host.call("paint.tool.get", **target)
        assert restored["ready"] and restored["settings"] == runtime
        reapplied = host.call("paint.preset.apply", **dict(apply, expected_revision=host.revision(),
                             expected_tool_generation=restored["tool_generation"]))
        assert not reapplied["resource_imported"]
        assert reapplied["revision"] == restored["revision"]
        assert reapplied["tool_generation"] == restored["tool_generation"]
        host.call("project.save", expected_revision=host.revision(), path="draft.twproj")
        with zipfile.ZipFile(second / "draft.twproj") as archive:
            assert json.loads(archive.read("manifest.json"))["version"] == 4
            assert any(archive.read(name) == alpha for name in archive.namelist() if name != "manifest.json")
        stroke = dict(evaluator_version=2, reference_resolution=[64, 32], mode="paint", clone_offset=[0, 0],
                      brush=runtime["brush"], path=dict(space="uv", points=[[.2, .5, .25], [.8, .5, .75]]))
        host.call("paint.stroke", expected_revision=host.revision(), **target, stroke=stroke)
        surface = dict(evaluator_version=2, reference_resolution=[64, 32], mode="paint", clone_offset=[0, 0],
            brush=runtime["brush"], path=dict(space="surface_brush",
            mesh_hash=host.call("asset.mesh")["mesh_hash"], radius_world=.125,
            points=[dict(triangle=0, barycentric=[.25, .25, .5], pressure=.75)],
            reach=runtime["surface_reach"]))
        mask_stroke = copy.deepcopy(stroke)
        mask_stroke["path"]["points"] = [[.2, .5, .5], [.8, .5, 1]]
        host.call("paint.stroke", expected_revision=host.revision(), **target, stroke=surface)
        masked = host.call("paint.stroke", expected_revision=host.revision(), **target, stroke=mask_stroke, mask=True)
        assert masked["stroke_count"] == 1
        assert host.call("paint.strokes", **target)["total"] == 2
        host.call("project.save", expected_revision=host.revision(), path="marks.twproj")
        with zipfile.ZipFile(second / "marks.twproj") as archive:
            assert json.loads(archive.read("manifest.json"))["version"] == 5
        maps = host.export("maps-a")
        assert copied_pack.resolve().is_relative_to(second.resolve())
        copied_pack.rename(second / "withheld-portable-pack")
        host.call("project.open", expected_revision=host.revision(), path="marks.twproj")
        assert host.call("paint.strokes", **target)["total"] == 2
        reopened_layers = host.call("asset.layers", texture_set_id=target["texture_set_id"])["layers"]
        assert next(layer for layer in reopened_layers if layer["id"] == target["layer_id"])["mask"]["stroke_count"] == 1
        assert host.export("maps-b") == maps
        second_receipts = list(host.receipts)
        host.close()
        host.stop()
        host = None
        # Independent control: import the original alpha and author the fixture's
        # explicit settings directly, without discovering or applying any preset.
        (control / "alpha16.png").write_bytes(alpha)
        host = Host(copied, control, environment)
        control_target = host.target()
        control_draft = host.call("paint.tool.get", **control_target)
        imported = host.call("asset.image.import", expected_revision=host.revision(), path="alpha16.png")
        assert imported["resource"] == alpha_hash
        for fixture, is_mask in ((stroke, False), (surface, False), (mask_stroke, True)):
            explicit = copy.deepcopy(fixture)
            explicit["brush"] = copy.deepcopy(settings["brush"])
            if explicit["path"]["space"] == "surface_brush":
                explicit["path"]["reach"] = copy.deepcopy(settings["surface_reach"])
                explicit["path"]["mesh_hash"] = host.call("asset.mesh")["mesh_hash"]
            host.call("paint.stroke", expected_revision=host.revision(), **control_target,
                      stroke=explicit, mask=is_mask)
        assert host.export("maps-control") == maps
        control_after = host.call("paint.tool.get", **control_target)
        assert control_after["settings"] == control_draft["settings"]
        assert control_after["tool_generation"] == control_draft["tool_generation"]
        control_receipts = list(host.receipts)
        assert not any(item["method"].startswith("paint.preset.") for item in control_receipts)
        host.close()
        host.stop()
        host = None
        result.update(passed=True, correlated_stream=True, portable_alpha=True, alpha_sha256=alpha_hash,
            original_paths_unavailable=True, guarded_rejections_atomic=True,
            alpha_import_undo_redo_readiness=True, identical_apply_no_revision=True,
            draft_archive_version=4, painted_archive_version=5, replay_without_pack=True,
            exported_maps=9, bit_depth=16, explicit_control_without_preset=True,
            surface_and_mask_roundtrip=True, first_requests=first_receipts,
            second_requests=second_receipts, control_requests=control_receipts)
        (output / "result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        print(json.dumps({key: value for key, value in result.items()
                          if key not in ("first_requests", "second_requests", "control_requests")}))
    except Exception:
        (output / "failure.txt").write_text(traceback.format_exc(), encoding="utf-8")
        (output / "partial-result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        raise
    finally:
        if host is not None:
            host.stop()


if __name__ == "__main__":
    main()
