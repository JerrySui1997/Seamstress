"""Run the actual native app, drive its documented APIs, and capture its own viewport."""
from pathlib import Path
import json
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "python"))
from texture_workshop import Client, WorkshopError
from cli_transport import discover, request

def main():
    executable = Path(sys.argv[1]).resolve()
    output = Path(sys.argv[2]).resolve()
    output.mkdir(parents=True, exist_ok=False)
    session = output / "session.json"
    startup = subprocess.STARTUPINFO()
    startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = 0
    with (output / "native.log").open("w", encoding="utf8") as log:
        app = subprocess.Popen([str(executable), "--workspace", str(output), "--session", str(session), "--close-after-capture"], stdout=log, stderr=log, startupinfo=startup)
        try:
            deadline = time.monotonic() + 15
            while not session.exists():
                if app.poll() is not None:
                    raise RuntimeError("Native app exited before opening its bridge")
                if time.monotonic() > deadline:
                    raise TimeoutError("Native session did not open")
                time.sleep(0.05)
            client = Client(session)
            initial = client.project()
            client.wait_for_render()
            import shutil
            shutil.copyfile(ROOT/"assets/kit/Roof.png",output/"source.png")
            client.import_source("source.png");client.wait_for_render()
            client.import_source("source.png");assert client.wait_for_render()["size"]==[619,619]
            client.apply_preset("painted")
            rendered = client.wait_for_render()
            client.add_layer("SDK crop", {"type": "crop", "rect": [0, 0, 96, 96]})
            client.wait_for_render()
            current = client.project()
            try:
                client.call("layer.remove", expected_revision=initial["revision"], id=current["layers"][-1]["id"])
                raise AssertionError("A stale revision must be rejected")
            except WorkshopError as error:
                assert "revision" in str(error)
            assert discover(executable, session, "find", "layer.add")["matches"][0]["method"] == "layer.add"
            response = request(executable, session, "layer.add", dict(
                expected_revision=current["revision"], name="CLI colour correction",
                operation={"type": "periodic_smooth"}), timeout=20)
            assert response["ok"], response
            final = client.wait_for_render()
            assert final["size"] == [96, 96]
            client.export("final.png")
            client.save_project("editable-project.json")
            assert client.project()["layers"][-1]["name"] == "CLI colour correction"
            # Reopening the identical saved document must schedule a valid render.
            client.open_project("editable-project.json")
            assert client.wait_for_render()["size"] == [96,96]
            from PIL import Image
            Image.new("RGB", (619, 619), (128, 128, 255)).save(output / "normal-source.png")
            try:
                client.replay_companion("normal-source.png", "unsupported-normal.png", "Normal")
                raise AssertionError("Colour correction must not silently run on normals")
            except WorkshopError as error:
                assert "colour" in str(error)
            last_layer = client.project()["layers"][-1]["id"]
            client.update_layer(last_layer, enabled=False)
            client.wait_for_render()
            client.export_recipe("resolved-recipe.json")
            client.replay_companion("normal-source.png", "normal-tile.png", "Normal", gutter=4)
            with Image.open(output / "normal-tile.png") as normal:
                assert normal.size == (104, 104)
            client.set_view(mip=2, repeat=5, grayscale=True)
            capture = output / "native-live-stack.png"
            client.capture(capture)
            app.wait(timeout=15)
            assert capture.is_file()
            result = {"native_exit_code": app.returncode, "python_sdk_live_edit": True, "cli_live_edit": True, "stale_revision_rejected": True, "companion_replay_and_gutter": True, "colour_only_map_rejected": True, "mip_view": 2, "identical_project_reload": True, "preset_real_roof_size": rendered["size"], "final_size": final["size"], "capture": str(capture), "artistic_acceptance": False}
            (output / "verification.json").write_text(json.dumps(result, indent=2), encoding="utf8")
            (output / "cli-receipt.json").write_text(json.dumps(response, indent=2), encoding="utf8")
            print(json.dumps(result, indent=2))
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)

if __name__ == "__main__":
    main()
