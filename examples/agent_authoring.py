"""Author a small editable asset using the persistent CLI and revision-safe batches.

Run: python examples/agent_authoring.py <texture-workshop.exe> <fresh-output>
The example isolates preferences, never prints credentials, and closes only its
own host. Inspect library previews for artistic fit before adapting it to artwork.
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import time


def main():
    executable = Path(sys.argv[1]).resolve()
    output = Path(sys.argv[2]).resolve()
    output.mkdir(parents=True, exist_ok=False)
    environment = dict(os.environ, APPDATA=str(output / "profile/roaming"),
                       LOCALAPPDATA=str(output / "profile/local"))
    session = output / "session.json"
    (output / "plane.obj").write_text(
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n"
        "vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
        encoding="ascii")
    stream = None
    request_count = 0
    revision = 0
    with (output / "host.log").open("w", encoding="utf-8") as log:
        host = subprocess.Popen([str(executable), "serve", "--headless", "--workspace",
                                 str(output), "--session", session.name],
                                env=environment, stdout=log, stderr=log,
                                creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            deadline = time.monotonic() + 60
            while not session.exists():
                if host.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("Host failed to start; inspect host.log")
                time.sleep(0.05)
            stream = subprocess.Popen([str(executable), "agent", "--session", str(session), "stream"],
                                      env=environment, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=log, text=True, encoding="utf-8",
                                      creationflags=subprocess.CREATE_NO_WINDOW)

            def call(method, **params):
                nonlocal request_count
                request_count += 1
                stream.stdin.write(json.dumps(dict(id=request_count, method=method, params=params)) + "\n")
                stream.stdin.flush()
                response = json.loads(stream.stdout.readline())
                assert response["id"] == request_count
                if not response["ok"]:
                    raise RuntimeError(f"{method}: {response.get('error')}")
                return response["result"]

            capabilities=call("capabilities.get")
            if 2 not in capabilities.get("stroke_evaluator_versions",[]):
                raise RuntimeError("This example requires evaluator-v2 brush dynamics")
            contract = call("capabilities.schema", command="paint.stroke")
            if contract.get("metadata_version") != 1 or contract.get("output_schema_status") != "complete":
                raise RuntimeError("This example requires version-1 agent discovery metadata")
            call("asset.import", expected_revision=revision, path="plane.obj", resolution=[128, 64])
            state = call("project.get")
            revision = state["revision"]
            set_id = state["asset"]["texture_sets"][0]["id"]
            shortlist = call("library.search", query="lichen", kind="brush", limit=1)
            assert shortlist["complete"], shortlist["errors"]
            asset = shortlist["assets"][0]
            resource = call("library.import", expected_revision=revision, id=asset["id"])
            revision = resource["revision"]
            stroke = dict(evaluator_version=2, reference_resolution=[128, 64], mode="paint",
                          clone_offset=[0, 0], brush=dict(radius=12, hardness=0.8, opacity=1,
                          flow=0.7, spacing=0.2, angle=0, size_jitter=0, angle_jitter=0,
                          seed=17, alpha=resource["resource"], channels={"base_color":[0.8,0.13,0.04,1]},
                          dynamics=dict(size_pressure=dict(enabled=True,minimum=0.1,exponent=1.2),
                                        flow_pressure=dict(enabled=False),follow_direction=True,
                                        flow_jitter=0.15,position_jitter=0.1)),
                          path=dict(space="uv", points=[[0.2,0.5,0.2],[0.5,0.5,1],[0.8,0.5,0.2]]))
            commands = [dict(method="asset.layer.add", params=dict(texture_set_id=set_id,
                        name="Ground", operation={"type":"fill"}, channels={"base_color":[0.12,0.2,0.25,1]})),
                        {"as":"paint", "method":"asset.layer.add", "params":dict(texture_set_id=set_id,
                        name="Library mark", operation={"type":"paint"})},
                        dict(method="paint.stroke", params=dict(texture_set_id=set_id,
                        layer_id={"$ref":"paint.selected_layer"}, stroke=stroke))]
            validation = call("transaction.validate", expected_revision=revision, commands=commands)
            assert validation["valid"] and validation["revision"] == revision
            applied = call("transaction.apply", expected_revision=revision, commands=commands)
            assert applied["revision"] == revision + 1
            assert applied["results"][1]["selected_layer"] == validation["results"][1]["selected_layer"]
            revision = applied["revision"]
            call("project.save", expected_revision=revision, path="editable.twproj")
            export = call("asset.export", expected_revision=revision, path="maps", bit_depth=16)
            waited = subprocess.run([str(executable), "agent", "--session", str(session), "wait",
                                    "--job", str(export["job_id"]), "--timeout-ms", "120000"],
                                   env=environment, capture_output=True, text=True, timeout=130,
                                   creationflags=subprocess.CREATE_NO_WINDOW)
            status = json.loads(waited.stdout)
            assert waited.returncode == 0 and status["ok"], status
            result = dict(passed=True, stream_requests=request_count, selected_asset=asset["id"],
                          contract_metadata_version=contract["metadata_version"],
                          revision=revision, atomic_batch_members=len(commands),
                          preflight_reserved_ids=False, exported_job_state=status["result"]["state"])
            (output / "result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
            print(json.dumps(result))
        finally:
            if stream is not None:
                if host.poll() is None and stream.poll() is None:
                    try:
                        stream.stdin.write(json.dumps(dict(id="close", method="session.close",
                                                           params=dict(expected_revision=revision))) + "\n")
                        stream.stdin.flush()
                        stream.stdout.readline()
                    except (OSError, ValueError):
                        pass
                if stream.stdin:
                    stream.stdin.close()
                try:
                    stream.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    stream.terminate()
                    stream.wait(timeout=10)
            if host.poll() is None:
                try:
                    host.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    host.terminate()
                    host.wait(timeout=10)


if __name__ == "__main__":
    main()
