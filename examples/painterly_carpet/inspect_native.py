"""Open the saved material study in the native editor and capture its UV view."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

sys.dont_write_bytecode = True
REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "tests"))
from native_asset_workflow import Client, close_window, wait_until


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("project", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--select-layer", help="Select the first layer whose name contains this text.")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    executable = output / "texture-workshop.exe"
    project_path = output / "carpet.twproj"
    shutil.copy2(REPO / "target/release/texture-workshop.exe", executable)
    shutil.copy2(args.project, project_path)
    environment = os.environ.copy()
    environment["APPDATA"] = str(output / "profile/roaming")
    environment["LOCALAPPDATA"] = str(output / "profile/local")
    environment["WGPU_BACKEND"] = "dx12"
    session = output / "session.json"
    with (output / "native.log").open("w", encoding="utf-8") as log:
        process = subprocess.Popen(
            [str(executable), "--workspace", str(output), "--session", str(session)],
            env=environment, stdout=log, stderr=log)
        try:
            wait_until(session.exists)
            client = Client(session)
            project = client.open_asset_project(project_path)
            client.wait_for_render(timeout=180)

            def click_region(name, fraction=0.5):
                rectangle = wait_until(lambda: client.view()["regions"].get(name))
                x = rectangle[0] + (rectangle[2] - rectangle[0]) * fraction
                y = (rectangle[1] + rectangle[3]) / 2
                for pressed in (True, False):
                    client.send_input([
                        {"type": "move", "x": x, "y": y},
                        {"type": "button", "button": "primary", "x": x,
                         "y": y, "pressed": pressed},
                    ])
                    time.sleep(0.1)

            click_region("asset-view-uv")
            texture_set = project["asset"]["texture_sets"][0]
            if args.select_layer:
                top_layer = next(layer["id"] for layer in texture_set["layers"]
                                 if args.select_layer in layer["name"])
            else:
                top_layer = texture_set["layers"][-1]["id"]
            click_region(f"asset-layer-{top_layer}")
            wait_until(lambda: client.view()["asset"]["display_ready"], timeout=180)
            capture = output / "native-uv-view.png"
            client.capture(capture)
            wait_until(capture.exists)

            # Exercise a real Layer Properties control on the reopened stack.
            # Restore its authored value before saving the inspection copy.
            set_id = texture_set["id"]
            original_layers = client.material_layers(set_id)["layers"]
            original = next(layer for layer in original_layers if layer["id"] == top_layer)
            click_region("asset-layer-opacity", 0.2)

            def changed_layers():
                layers = client.material_layers(set_id)["layers"]
                selected = next(layer for layer in layers if layer["id"] == top_layer)
                return layers if selected["opacity"] != original["opacity"] else None

            edited_layers = wait_until(changed_layers)
            assert [layer["id"] for layer in edited_layers] == [layer["id"] for layer in original_layers]
            for layer in edited_layers:
                if layer["id"] != top_layer:
                    assert layer == next(item for item in original_layers if item["id"] == layer["id"])
            client.wait_for_render(timeout=180)
            wait_until(lambda: client.view()["asset"]["display_ready"], timeout=180)
            client.capture(output / "native-opacity-edit.png")
            wait_until((output / "native-opacity-edit.png").exists)
            client.undo()
            assert client.material_layers(set_id)["layers"] == original_layers
            client.wait_for_render(timeout=180)
            continued = output / "native-continued.twproj"
            client.save_asset_project(continued)
            reopened = client.open_asset_project(continued)
            assert reopened["asset"]["texture_sets"][0]["layers"] == texture_set["layers"]
            client.wait_for_render(timeout=180)
            wait_until(lambda: client.view()["asset"]["display_ready"], timeout=180)
            state = client.view()
            (output / "view-state.json").write_text(json.dumps(state, indent=2), encoding="utf-8")
            evidence = {
                "opened_project": str(args.project.resolve()),
                "layer_count": len(texture_set["layers"]),
                "texture_set_count": len(project["asset"]["texture_sets"]),
                "source_sha256": hashlib.sha256(args.project.read_bytes()).hexdigest(),
                "opened_copy_matches_source": project_path.read_bytes() == args.project.read_bytes(),
                "selected_layer": state["asset"]["selected_layer"],
                "display_ready": state["asset"]["display_ready"],
                "revision": client.project()["revision"],
                "native_opacity_edit": True,
                "other_layers_unchanged": True,
                "sdk_undo_restored_layers": True,
                "save_reopen_preserved_layers": True,
            }
            (output / "evidence.json").write_text(json.dumps(evidence, indent=2), encoding="utf-8")
            print(json.dumps(evidence), flush=True)
        finally:
            close_window(process)


if __name__ == "__main__":
    main()
