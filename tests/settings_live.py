"""Exercise the real native settings window through ordinary pointer input."""
from pathlib import Path
import json, os, subprocess, sys, time

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "python"))
from texture_workshop import Client


def main():
    exe, out = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
    out.mkdir(parents=True, exist_ok=False)
    env = os.environ.copy()
    env["APPDATA"] = str(out / "roaming")
    env["LOCALAPPDATA"] = str(out / "local")
    settings_file = Path(env["APPDATA"]) / "TextureWorkshop/settings.json"
    settings_file.parent.mkdir(parents=True)
    settings_file.write_text(json.dumps({"preview_max_side": 512, "cache_dir": str(out / "chosen-cache")}), encoding="utf8")
    session = out / "session.json"
    startup = subprocess.STARTUPINFO()
    startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = 0
    evidence = {"sections": [], "screenshots": []}
    with (out / "native.log").open("w", encoding="utf8") as log:
        app = subprocess.Popen([str(exe), "--workspace", str(out), "--session", str(session)], env=env, cwd=out, stdout=log, stderr=log, startupinfo=startup)
        try:
            deadline = time.monotonic() + 30
            while not session.exists():
                if app.poll() is not None:
                    raise RuntimeError((out / "native.log").read_text(encoding="utf8"))
                if time.monotonic() > deadline:
                    raise TimeoutError("Native bridge")
                time.sleep(.05)
            c = Client(session)
            c.wait_for_render(timeout=60)

            def state():
                return c.view()

            def click(key):
                rect = state()["regions"][key]
                x, y = (rect[0] + rect[2]) / 2, (rect[1] + rect[3]) / 2
                c.send_input([{"type": "move", "x": x, "y": y}]); time.sleep(.08)
                for pressed in (True, False):
                    c.send_input([{"type": "button", "button": "primary", "pressed": pressed, "x": x, "y": y}]); time.sleep(.08)

            def capture(name):
                c.wait_for_render(timeout=60)
                path = out / (name + ".png")
                c.capture(path)
                limit = time.monotonic() + 30
                while not path.exists():
                    if time.monotonic() > limit:
                        raise TimeoutError(name)
                    time.sleep(.05)
                evidence["screenshots"].append(str(path))

            def assert_window_fits():
                v = state(); width, height = v["settings"]["viewport_size"]
                rect = v["regions"]["settings-window"]
                assert rect[0] >= -2 and rect[1] >= -2 and rect[2] <= width + 3 and rect[3] <= height + 3, (rect, width, height)
                apply = v["regions"]["settings-apply"]
                assert apply[3] <= height + 3, (apply, height)

            c.save_project("initial.twproj.json")
            c.export("before.png")
            revision = c.project()["revision"]
            click("action-settings")
            assert state()["settings"]["open"]
            for index in range(7):
                click(f"settings-section-{index}")
                assert state()["settings"]["section"] == index
                capture(f"0{index}-settings")
                evidence["sections"].append(index)
            click("settings-section-0")
            click("settings-appearance"); click("settings-theme-light")
            capture("07-light-draft")
            click("settings-cancel")
            assert not state()["settings"]["open"]
            assert c.project()["revision"] == revision
            assert json.loads(settings_file.read_text())["theme"] == "dark"
            evidence["cancel_keeps_committed_preferences"] = True
            click("action-settings"); click("settings-section-0")
            click("settings-appearance"); click("settings-theme-light"); click("settings-apply")
            assert json.loads(settings_file.read_text())["theme"] == "light"
            capture("08-light-applied")
            click("settings-scale"); click("settings-scale-200"); time.sleep(.2)
            capture("09-large-ui")
            assert_window_fits()
            click("settings-apply")
            c.set_view(window_size=[1150,760]); time.sleep(.4)
            capture("10-minimum-window-large-ui")
            assert_window_fits()
            logical_size=state()["settings"]["viewport_size"]
            assert logical_size[0] <= 576 and logical_size[1] <= 381, logical_size
            click("settings-cancel")
            c.export("after.png")
            assert (out / "before.png").read_bytes() == (out / "after.png").read_bytes()
            from PIL import Image
            assert Image.open(out / "after.png").size == (619,619)
            assert c.call("render.status")["display_limit"] == 512
            assert c.project()["revision"] == revision
            assert (out / "chosen-cache").is_dir()
            evidence.update({"preview_limit":512,"native_export_dimensions":[619,619],"preview_export_parity":True,"preferences_do_not_change_revision":True,"minimum_window_at_200_percent":True,"gpu":state().get("gpu_device"),"gpu_error":state().get("gpu_error")})
            assert evidence["gpu_error"] is None
            (out / "verification.json").write_text(json.dumps(evidence,indent=2),encoding="utf8")
            print(json.dumps(evidence,indent=2))
        finally:
            if app.poll() is None:
                app.terminate(); app.wait(timeout=10)


if __name__ == "__main__":
    main()
