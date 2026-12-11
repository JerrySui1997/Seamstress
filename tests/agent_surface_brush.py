"""Exercise strict surface-reach authoring through a real persistent CLI stream.

Run: python tests/agent_surface_brush.py <texture-workshop.exe> <fresh-output>
All processes, project files and native preferences are isolated to the output.
"""
import copy
import json
import os
from pathlib import Path
import queue
import shutil
import subprocess
import sys
import threading
import time
import zipfile


def main():
    executable = Path(sys.argv[1]).resolve()
    output = Path(sys.argv[2]).resolve()
    output.mkdir(parents=True, exist_ok=False)
    copied = output / "texture-workshop.exe"
    shutil.copy2(executable, copied)
    environment = dict(os.environ, APPDATA=str(output / "profile/roaming"),
                       LOCALAPPDATA=str(output / "profile/local"), WGPU_BACKEND="dx12")
    session = output / "session.json"
    (output / "plane.obj").write_text(
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n"
        "vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
        encoding="ascii")
    stream = None
    revision = 0
    sequence = 0
    responses = queue.Queue(maxsize=4)
    with (output / "host.log").open("w", encoding="utf-8") as log:
        host = subprocess.Popen([str(copied), "serve", "--headless", "--workspace", str(output),
                                 "--session", str(session)], env=environment, stdout=log, stderr=log,
                                creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            deadline = time.monotonic() + 60
            while not session.exists():
                if host.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("Host failed to start; inspect host.log")
                time.sleep(0.05)
            stream = subprocess.Popen([str(copied), "agent", "--session", str(session), "stream"],
                                      env=environment, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=log, text=True, encoding="utf-8",
                                      creationflags=subprocess.CREATE_NO_WINDOW)

            def read_responses():
                try:
                    for line in stream.stdout:
                        responses.put(json.loads(line))
                except Exception as error:
                    responses.put(error)
                finally:
                    responses.put(None)

            threading.Thread(target=read_responses, daemon=True).start()

            def call(method, expect_error=False, **params):
                nonlocal sequence
                sequence += 1
                stream.stdin.write(json.dumps(dict(id=sequence, method=method, params=params)) + "\n")
                stream.stdin.flush()
                response = responses.get(timeout=30)
                if not isinstance(response, dict):
                    raise RuntimeError("CLI stream ended without a response")
                assert response["id"] == sequence
                assert response["ok"] != expect_error, (method, response)
                return response.get("result") if response["ok"] else response

            contract = call("capabilities.schema", command="paint.stroke")
            variants = contract["input_schema"]["$defs"]["stroke"]["oneOf"][0]["properties"]["path"]["oneOf"]
            assert any(item["properties"]["space"]["const"] == "surface_brush" for item in variants)
            call("asset.import", expected_revision=revision, path="plane.obj", resolution=[64, 32])
            state = call("project.get")
            revision = state["revision"]
            set_id = state["asset"]["texture_sets"][0]["id"]
            stroke = dict(evaluator_version=2, reference_resolution=[64, 32], mode="paint",
                          clone_offset=[0, 0], brush=dict(radius=8, hardness=1, opacity=1, flow=1,
                          spacing=0.25, angle=0, size_jitter=0, angle_jitter=0, seed=31, alpha=None,
                          channels={"base_color": [1, 0, 0, 1]}),
                          path=dict(space="surface_brush", mesh_hash=state["asset"]["mesh"]["sha256"],
                          radius_world=0.125, points=[dict(triangle=0, barycentric=[0.5, 0, 0.5], pressure=0.5)],
                          reach=dict(same_component=False, normal_min_dot=-1, depth_radius=2)))
            commands = [dict(method="asset.layer.add", params=dict(texture_set_id=set_id,
                        name="Surface reach", operation={"type": "paint"}), **{"as": "paint"}),
                        dict(method="paint.stroke", params=dict(texture_set_id=set_id,
                        layer_id={"$ref": "paint.selected_layer"}, stroke=stroke))]
            preflight = call("transaction.validate", expected_revision=revision, commands=commands)
            assert preflight["valid"] and preflight["revision"] == revision
            assert call("project.get")["revision"] == revision
            applied = call("transaction.apply", expected_revision=revision, commands=commands)
            assert applied["revision"] == revision + 1
            layer = applied["results"][0]["selected_layer"]
            assert layer == preflight["results"][0]["selected_layer"]
            revision = applied["revision"]
            observed = call("paint.strokes", texture_set_id=set_id, layer_id=layer)
            assert observed["total"] == 1 and observed["strokes"][0]["path"] == stroke["path"]
            invalid = copy.deepcopy(stroke)
            invalid["path"]["reach"]["depth_radiuz"] = 2
            rejected = call("paint.stroke", expect_error=True, expected_revision=revision,
                            texture_set_id=set_id, layer_id=layer, stroke=invalid)
            assert rejected.get("error")
            call("paint.stroke", expect_error=True, expected_revision=revision-1,
                 texture_set_id=set_id, layer_id=layer, stroke=stroke)
            assert call("project.get")["revision"] == revision
            assert call("paint.strokes", texture_set_id=set_id, layer_id=layer)["total"] == 1
            call("project.save", expected_revision=revision, path="surface-reach.twproj")
            with zipfile.ZipFile(output / "surface-reach.twproj") as archive:
                assert json.loads(archive.read("manifest.json"))["version"] == 5
            export_revision = revision
            export = call("asset.export", expected_revision=revision, path="maps", bit_depth=16)
            waited = subprocess.run([str(copied), "agent", "--session", str(session), "wait", "--job",
                                    str(export["job_id"]), "--timeout-ms", "180000"], env=environment,
                                   capture_output=True, text=True, timeout=190,
                                   creationflags=subprocess.CREATE_NO_WINDOW)
            status = json.loads(waited.stdout)
            assert waited.returncode == 0 and status["ok"], status
            assert status["result"]["state"] == "complete"
            assert status["result"]["source_revision"] == export_revision
            maps = list((output / "maps/set_1").glob("*.png"))
            assert len(maps) == 9
            assert all(path.read_bytes()[24] == 16 for path in maps)
            call("project.open", expected_revision=revision, path="surface-reach.twproj")
            revision = call("project.get")["revision"]
            assert call("paint.strokes", texture_set_id=set_id, layer_id=layer)["strokes"][0]["path"] == stroke["path"]
            authored_calls = sequence
            call("session.close", expected_revision=revision)
            stream.stdin.close()
            stream.wait(timeout=10)
            host.wait(timeout=20)
            assert stream.returncode == 0 and host.returncode == 0
            result = dict(passed=True, authoring_requests=authored_calls, final_revision=revision,
                          export_source_revision=export_revision,
                          correlated_stream=True, preflight=True, roundtrip_reach=True,
                          invalid_and_stale_rejected_atomically=True, archive_version=5,
                          exported_maps=9, bit_depth=16)
            (output / "result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
            print(json.dumps(result))
        finally:
            for process in (stream, host):
                if process is not None and process.poll() is None:
                    process.terminate()
                    process.wait(timeout=10)


if __name__ == "__main__":
    main()
