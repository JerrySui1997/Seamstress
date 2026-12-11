"""Exercise native Ask Codex against a disposable, already seeded local chat."""

import argparse
import ctypes
import json
import os
from pathlib import Path
import subprocess
import sys
import time

sys.dont_write_bytecode = True

from native_asset_workflow import Client, REPO, close_window, wait_until


def press_undo_in_focused_editor(process):
    user32 = ctypes.windll.user32
    user32.GetForegroundWindow.restype = ctypes.c_void_p
    window = user32.GetForegroundWindow()
    owner = ctypes.c_ulong()
    user32.GetWindowThreadProcessId(ctypes.c_void_p(window), ctypes.byref(owner))
    if owner.value != process.pid:
        return False
    # Use Windows input so egui receives the command modifier and key event.
    user32.keybd_event(0x11, 0, 0, 0)
    user32.keybd_event(0x5A, 0, 0, 0)
    user32.keybd_event(0x5A, 0, 2, 0)
    user32.keybd_event(0x11, 0, 2, 0)
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("link_file", type=Path, help="File containing the authorized disposable chat's link")
    parser.add_argument("--executable", type=Path, default=REPO / "target/debug/texture-workshop.exe")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    link = args.link_file.read_text(encoding="utf-8-sig").strip()
    assert link.startswith("codex://threads/")
    environment = dict(os.environ, APPDATA=str(output / "profile/roaming"),
                       LOCALAPPDATA=str(output / "profile/local"), WGPU_BACKEND="dx12")
    session = output / "native-session.json"
    mesh = output / "fabric-panel.obj"
    mesh.write_text(
        "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n"
        "vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
        encoding="ascii",
    )
    evidence = {}
    with (output / "native.log").open("w", encoding="utf-8") as log:
        editor = subprocess.Popen(
            [str(args.executable.resolve()), "--workspace", str(output), "--session", str(session)],
            env=environment, stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW,
        )
        try:
            wait_until(session.exists)
            client = Client(session)
            client.set_view(window_size=[1460, 920])
            client.import_asset(mesh, resolution=(64, 64))
            mesh_id = client.mesh()["mesh_hash"]
            first = client.create_selection("Sleeve", mesh_id, triangles=[0])["selection_id"]
            second = client.create_selection("Sleeve", mesh_id, triangles=[1])["selection_id"]
            client.add_material_layer(1, "Fabric", {"type": "fill"})
            paint = client.add_material_layer(1, "Fabric", {"type": "paint"})["selected_layer"]
            client.update_material_layer_mask(1, paint, selection=first,
                                              expected_revision=client.project()["revision"])
            client.update_material_layer(1, paint, opacity=0.8)
            original = client.project()
            client.wait_for_render()

            def regions():
                return client.view()["regions"]

            def consumed():
                wait_until(lambda: not client.view()["asset"]["input"]["events_pending"])

            def pointer(x, y, pressed):
                client.send_input([{"type": "move", "x": x, "y": y}, {
                    "type": "button", "x": x, "y": y, "button": "primary", "pressed": pressed,
                }])
                consumed()
                time.sleep(0.08)

            def click(name):
                last_rect = None

                def stable_region():
                    nonlocal last_rect
                    rect = regions().get(name)
                    stable = rect is not None and rect == last_rect
                    last_rect = rect
                    return rect if stable else None

                left, top, right, bottom = wait_until(stable_region, timeout=25)
                point = ((left + right) / 2, (top + bottom) / 2)
                client.send_input([{"type": "move", "x": point[0], "y": point[1]}])
                consumed()
                time.sleep(0.08)
                pointer(*point, True)
                pointer(*point, False)

            def type_text(text):
                assert len(text) <= 128
                client.send_input([{"type": "text", "text": text}])
                consumed()

            def screenshot(name):
                path = output / name
                client.capture(path)
                wait_until(path.exists)

            def replies():
                return sum(name.startswith("codex-chat-reply-") for name in regions())

            wait_until(lambda: client.view()["asset"]["display_ready"])
            screenshot("00-before-chat.png")
            click("asset-ask-codex")
            click("codex-chat-link")
            type_text(link)
            click("codex-chat-connect")
            wait_until(lambda: regions().get("codex-chat-draft"), timeout=30)
            previous_replies = replies()
            assert previous_replies >= 1, "The disposable chat should have a saved seed reply"
            evidence["verified_link_and_loaded_seed_reply"] = True
            click("asset-view-polygroups")
            click(f"polygroup-focus-{second}")
            click("codex-chat-draft")
            type_text("Reply exactly SEAMSTRESS_NATIVE_CHAT_OK and use no tools.")
            if press_undo_in_focused_editor(editor):
                # Text edit Undo may remove the inserted text, so restore a final draft
                # with a separate text event before sending.
                time.sleep(0.2)
                evidence["native_ctrl_z_did_not_undo_artwork"] = client.project() == original
                assert evidence["native_ctrl_z_did_not_undo_artwork"]
                type_text("Reply exactly SEAMSTRESS_NATIVE_CHAT_OK and use no tools.")
            else:
                evidence["native_ctrl_z_did_not_undo_artwork"] = "editor was not foreground"
            screenshot("01-focused-polygroup.png")
            click("codex-chat-send")
            wait_until(lambda: "codex-chat-sending" not in regions())
            assert client.project() == original, "Chat must leave the project revision and authored state unchanged"
            evidence["chat_created_no_authored_change"] = True

            click("asset-view-uv")
            left, top, right, bottom = wait_until(lambda: regions().get("asset-uv-canvas"))
            evidence["reply_still_pending_at_paint_start"] = replies() == previous_replies
            y = (top + bottom) / 2
            start, end = left + (right - left) * 0.4, left + (right - left) * 0.57
            pointer(start, y, True)
            client.send_input([{"type": "move", "x": end, "y": y}])
            consumed()
            pointer(end, y, False)
            wait_until(lambda: client.paint_strokes(1, paint)["total"] == 1, timeout=40)
            evidence["painted_with_chat_open"] = True
            client.undo()
            assert client.paint_strokes(1, paint)["total"] == 0
            client.undo()
            layer = next(layer for layer in client.material_layers(1)["layers"] if layer["id"] == paint)
            assert layer["opacity"] == 1.0, "The next undo should restore the pre-chat opacity"
            evidence["undo_skipped_chat_and_restored_artwork"] = True

            if "codex-chat-needs-open" in regions():
                screenshot("02-queued-open-codex.png")
                click("codex-chat-open")
                evidence["used_open_in_codex_for_queued_message"] = True
            wait_until(lambda: replies() > previous_replies, timeout=120)
            screenshot("03-saved-reply.png")
            evidence["new_saved_reply_rendered_in_editor"] = True
            click("codex-chat-disconnect")
            wait_until(lambda: "codex-chat-link" in regions())
            assert replies() == 0
            evidence["disconnect_cleared_transcript"] = True
        except Exception:
            if session.exists():
                try:
                    client.capture(output / "failure.png")
                    wait_until((output / "failure.png").exists, timeout=3)
                except Exception:
                    pass
            raise
        finally:
            close_window(editor)
            session.unlink(missing_ok=True)
            (output / "evidence.json").write_text(json.dumps(evidence, indent=2), encoding="utf-8")
            print(json.dumps(evidence), flush=True)


if __name__ == "__main__":
    main()
