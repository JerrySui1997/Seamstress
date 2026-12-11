"""Observe injected Seamstress brush input on a real Blender Material Preview viewport.

Windows, interactive desktop. Call with OUTPUT --executable EXE --blender EXE --addon ZIP.
Use --desktop-origin X Y to position the test window in physical desktop pixels.
Retains only the test plane's on-screen pixels. Each run owns both processes and profiles.
"""
import argparse
import ctypes
from ctypes import wintypes
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import time
import threading
import struct

# The center of each future sample lies outside previous dabs. A new red
# screen pixel therefore witnesses this input, even when updates coalesce.
POINTS = [(0.13 + col * 0.065, 0.18 + row * 0.08)
          for row in range(9) for col in (range(12) if row % 2 == 0 else reversed(range(12)))]


def blender_scene():
    import bpy
    from bpy_extras.view3d_utils import location_3d_to_region_2d
    from mathutils import Quaternion, Vector

    output, package = map(Path, sys.argv[sys.argv.index("--") + 1:])
    bpy.ops.preferences.addon_install(filepath=str(package))
    bpy.ops.preferences.addon_enable(module="seamstress_live_link")
    import seamstress_live_link as addon

    bpy.context.preferences.filepaths.temporary_directory = str(output/"profile/temp")
    # Read-only scalar instrumentation on the installed add-on. Sequence applies
    # are separate from the desktop pixel timestamps observed by the driver.
    stage_log = (output/"blender-stages.jsonl").open("w", buffering=1)
    handle = addon.runtime.handle
    advance = addon.runtime.advance

    def observed_handle(result):
        if addon.runtime.phase == "receive" and result.get("frame"):
            frame = result["frame"]
            stage_log.write(json.dumps(dict(received_ns=time.time_ns(), sequence=result["sequence"],
                quality=frame["quality"], revision=frame["revision"])) + "\n")
        return handle(result)

    def observed_advance():
        before = addon.runtime.sequence
        result = advance()
        if addon.runtime.sequence != before:
            stage_log.write(json.dumps(dict(applied_ns=time.time_ns(), sequence=addon.runtime.sequence)) + "\n")
        return result

    addon.runtime.handle = observed_handle
    addon.runtime.advance = observed_advance
    for obj in list(bpy.data.objects):
        bpy.data.objects.remove(obj, do_unlink=True)
    bpy.ops.mesh.primitive_plane_add()
    obj = bpy.context.object
    obj.name = "Visible live-link plane"
    # Explicit UVs make the sampled material points independent of primitive UV winding.
    for loop in obj.data.loops:
        vertex = obj.data.vertices[loop.vertex_index].co
        obj.data.uv_layers.active.data[loop.index].uv = ((vertex.x + 1) / 2, (vertex.y + 1) / 2)
    bpy.context.preferences.view.show_splash = False
    window = bpy.context.window
    area = next(area for area in window.screen.areas if area.type == "VIEW_3D")
    view = area.spaces.active
    view.region_3d.view_rotation = Quaternion((1, 0, 0, 0))
    view.region_3d.view_location = (0, 0, 0)
    view.region_3d.view_distance = 4.5
    view.region_3d.view_perspective = "ORTHO"
    view.overlay.show_overlays = False
    view.show_gizmo = False
    view.shading.type = "MATERIAL"
    stage_log.write(json.dumps(dict(connect_ns=time.time_ns())) + "\n")
    with bpy.context.temp_override(window=window, area=area):
        assert bpy.ops.seamstress.connect(filepath=str(output / "session.json"), mode="target") == {"FINISHED"}

    def report():
        if (output / "close").exists():
            bpy.ops.wm.quit_blender()
            return None
        status = addon.runtime.status
        result = {"status": status, "sequence": addon.runtime.sequence, "blender": bpy.app.version_string}
        if addon.runtime.sequence and view.region_3d:
            region = next(r for r in area.regions if r.type == "WINDOW")

            def project(u, v):
                p = location_3d_to_region_2d(region, view.region_3d, Vector((2*u-1, 2*v-1, 0)))
                return [round(region.x + p.x), round(window.height - region.y - p.y)]

            result.update(points=[project(u, v) for u, v in (*POINTS, (0.50, 0.95))],
                          plane=[project(0.04, 0.9), project(0.96, 0.1)],
                          window=[window.width, window.height])
        tmp = output / "blender-status.tmp"
        tmp.write_text(json.dumps(result), encoding="utf-8")
        tmp.replace(output / "blender-status.json")
        return 0.15

    bpy.app.timers.register(report, first_interval=0.5)


def owned_window(pid):
    user = ctypes.windll.user32
    windows = []
    callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

    @callback
    def collect(window, _):
        process = wintypes.DWORD()
        user.GetWindowThreadProcessId(window, ctypes.byref(process))
        if process.value == pid and user.IsWindowVisible(window):
            rect = wintypes.RECT()
            user.GetClientRect(window, ctypes.byref(rect))
            windows.append((rect.right * rect.bottom, window))
        return True
    user.EnumWindows(collect, 0)
    return max(windows)[1] if windows else None


def exercise(output, executable, blender, addon, *, desktop_origin=None):
    from PIL import Image
    from native_asset_workflow import Client, close_window, wait_until
    from native_asset_stabilization import NativeControls

    ctypes.windll.user32.SetProcessDPIAware()
    output.mkdir(parents=True, exist_ok=False)
    profile = output / "profile"
    (profile/"temp").mkdir(parents=True)
    env = dict(os.environ, TEMP=str(profile/"temp"), TMP=str(profile/"temp"), APPDATA=str(profile/"roaming"), LOCALAPPDATA=str(profile/"local"),
               BLENDER_USER_RESOURCES=str(profile/"blender"), BLENDER_USER_CONFIG=str(profile/"blender/config"),
               BLENDER_USER_SCRIPTS=str(profile/"blender/scripts"), BLENDER_USER_EXTENSIONS=str(profile/"blender/extensions"),
               WGPU_BACKEND="dx12", TEXTURE_WORKSHOP_PERF_TRACE="1")
    plane = output / "plane.obj"
    plane.write_text("o Panel\nv -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", encoding="ascii")
    samples = []
    pictures = []
    host = None
    with (output/"editor.log").open("w") as editor_log, (output/"blender.log").open("w") as blender_log:
        editor = subprocess.Popen([str(executable), "--workspace", str(output), "--session", str(output/"session.json")],
                                  env=env, stdout=editor_log, stderr=subprocess.STDOUT)
        try:
            wait_until((output / "session.json").exists)
            client = Client(output/"session.json")
            client.import_asset(plane, resolution=(1024, 1024))
            client.add_material_layer(1, "Blue foundation", {"type": "fill"},
                                      channels={"base_color": [0.02, 0.04, 0.85, 1]})
            client.wait_for_render(timeout=180)
            controls = NativeControls(client, output)
            controls.click("asset-view-uv")
            added = client.add_material_layer(1, "Live paint", {"type": "paint"})
            layer = added["selected_layer"]
            wait_until(lambda: client.view()["asset"]["selected_layer"] == layer)
            controls.idle()
            tool = client.brush_tool(1, layer)
            settings = tool["settings"]
            settings["brush"].update(radius=22, hardness=1, channels={"base_color": [1, 0.01, 0.01, 1]})
            rev = client.project()["revision"]
            client.set_brush_tool(1, layer, settings, expected_revision=rev, expected_tool_generation=tool["tool_generation"])
            host = subprocess.Popen([str(blender), "--factory-startup", "-p", "50", "60", "1250", "900",
                                    "--python-exit-code", "1", "--python", str(Path(__file__).resolve()),
                                    "--", str(output), str(addon)], env=env, stdout=blender_log, stderr=subprocess.STDOUT)

            def ready():
                if host.poll() is not None:
                    raise RuntimeError("Blender closed during startup")
                file = output/"blender-status.json"
                if file.exists():
                    state = json.loads(file.read_text())
                    if state.get("points") and "full" in state["status"]:
                        return state
            state = wait_until(ready, timeout=240)
            window = owned_window(host.pid)
            user = ctypes.windll.user32
            # Keep this owned benchmark window visible for the whole acquisition.
            # SWP_NOACTIVATE avoids redirecting the user's keyboard focus.
            user.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.c_int, ctypes.c_int,
                                          ctypes.c_int, ctypes.c_int, wintypes.UINT]
            x, y = desktop_origin or (0, 0)
            flags = 0x0011  # SWP_NOACTIVATE | SWP_NOSIZE
            if desktop_origin is None:
                flags |= 0x0002  # SWP_NOMOVE
            if not user.SetWindowPos(window, -1, x, y, 0, 0, flags):
                raise RuntimeError("Could not keep the test viewport visible")
            user.WindowFromPoint.argtypes = [wintypes.POINT]
            user.WindowFromPoint.restype = wintypes.HWND
            user.ClientToScreen.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.POINT)]
            user.GetClientRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
            user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
            origin = wintypes.POINT()
            actual = wintypes.RECT()
            if not (user.ClientToScreen(window, ctypes.byref(origin))
                    and user.GetClientRect(window, ctypes.byref(actual))):
                raise RuntimeError("Could not measure the Blender viewport's desktop bounds")
            scale = [actual.right / state["window"][0], actual.bottom / state["window"][1]]

            def screen(point):
                return round(origin.x + point[0]*scale[0]), round(origin.y + point[1]*scale[1])

            # GetPixel samples just the displayed desktop pixel. A full-screen GDI
            # grab on every probe would inflate latency on a high-DPI monitor.
            gdi = ctypes.windll.gdi32
            user.GetDC.argtypes = [wintypes.HWND]
            user.GetDC.restype = wintypes.HDC
            user.ReleaseDC.argtypes = [wintypes.HWND, wintypes.HDC]
            gdi.GetPixel.argtypes = [wintypes.HDC, ctypes.c_int, ctypes.c_int]
            gdi.GetPixel.restype = wintypes.DWORD

            def sample_owner(x, y):
                owner = wintypes.DWORD()
                owner_window = user.WindowFromPoint(wintypes.POINT(x, y))
                user.GetWindowThreadProcessId(owner_window, ctypes.byref(owner))
                return owner_window, owner.value

            def sample(index):
                x, y = screen(state["points"][index])
                owner_window, owner = sample_owner(x, y)
                if owner != host.pid:
                    window_class = ctypes.create_unicode_buffer(256)
                    user.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
                    user.GetClassNameW(owner_window, window_class, len(window_class))
                    raise RuntimeError(
                        f"Blender viewport pixel {index} at ({x}, {y}) belongs to process {owner}"
                        f" ({window_class.value}); expected {host.pid}. Blender client origin is"
                        f" ({origin.x}, {origin.y}), size is ({actual.right}, {actual.bottom}),"
                        f" and the viewport point is {state['points'][index]}."
                    )
                dc = user.GetDC(None)
                try:
                    rgb = gdi.GetPixel(dc, x, y)
                    if rgb == 0xffffffff:
                        raise RuntimeError("Unable to read the displayed Blender pixel")
                    return rgb & 255, (rgb >> 8) & 255, (rgb >> 16) & 255
                finally:
                    user.ReleaseDC(None, dc)

            # Capture only the plane ROI. Pillow ImageGrab on Windows copies the
            # entire 4K desktop before cropping, delaying the next pixel probe.
            gdi.CreateCompatibleDC.argtypes = [wintypes.HDC]
            gdi.CreateCompatibleDC.restype = wintypes.HDC
            gdi.CreateDIBSection.argtypes = [wintypes.HDC, ctypes.c_void_p, wintypes.UINT,
                                           ctypes.POINTER(ctypes.c_void_p), wintypes.HANDLE, wintypes.DWORD]
            gdi.CreateDIBSection.restype = wintypes.HANDLE
            gdi.SelectObject.argtypes = [wintypes.HDC, wintypes.HANDLE]
            gdi.SelectObject.restype = wintypes.HANDLE
            gdi.BitBlt.argtypes = [wintypes.HDC, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                                  wintypes.HDC, ctypes.c_int, ctypes.c_int, wintypes.DWORD]
            gdi.DeleteObject.argtypes = [wintypes.HANDLE]
            gdi.DeleteDC.argtypes = [wintypes.HDC]

            def capture():
                (x, y), (x1, y1) = map(screen, state["plane"])
                w, h = x1-x, y1-y
                header = struct.pack("<IiiHHIIiiII", 40, w, -h, 1, 32, 0, w*h*4, 0, 0, 0, 0)
                display = user.GetDC(None)
                dest = gdi.CreateCompatibleDC(display)
                bits = ctypes.c_void_p()
                bitmap = gdi.CreateDIBSection(display, header, 0, ctypes.byref(bits), None, 0)
                previous = gdi.SelectObject(dest, bitmap)
                try:
                    if not bitmap or not gdi.BitBlt(dest, 0, 0, w, h, display, x, y, 0x00cc0020):
                        raise RuntimeError("Failed to capture the visible plane")
                    gdi.GdiFlush()
                    return Image.frombytes("RGB", (w, h), ctypes.string_at(bits, w*h*4), "raw", "BGRX")
                finally:
                    gdi.SelectObject(dest, previous)
                    gdi.DeleteObject(bitmap)
                    gdi.DeleteDC(dest)
                    user.ReleaseDC(None, display)

            startup_points = (0, 6, 11)
            # The desktop may still be compositing the repositioned window.
            # Once measurement starts, any covered pixel invalidates the run.
            approximate_origin_deadline = time.monotonic() + 3
            while time.monotonic() < approximate_origin_deadline:
                if all(sample_owner(*screen(state["points"][i]))[1] == host.pid for i in startup_points):
                    break
                time.sleep(0.05)
            wait_until(lambda: all((c := sample(i))[2] > 1.25*c[0] for i in startup_points), timeout=90)
            pictures.append(capture())
            left, top, right, bottom = controls.region("asset-uv-canvas")

            def contact(phase, uv):
                u, v = uv
                client.call("input.send", expected_revision=rev, events=[dict(
                    type="contact", device_id=1, id=47, phase=phase,
                    x=left+(right-left)*u, y=bottom-(bottom-top)*v, force=1.0)])

            def red(color):
                return color[0] > 1.35*max(color[1],color[2]) and color[0] > 40

            assert all(not red(sample(i)) for i in range(len(POINTS)))
            sent = []
            timed = []
            first = threading.Event()
            stop = threading.Event()
            failed = []
            pace = 0.080
            def send_path():
                try:
                    # Keep the first press separate so initial driver or shader
                    # startup does not silently absorb the warm workload.
                    due = time.monotonic()
                    for i, point in enumerate(POINTS):
                        if stop.wait(max(0, due-time.monotonic())):
                            return
                        record = {"input_ns": time.time_ns(), "index": i}
                        sent.append(record)
                        contact("move" if i else "start", point)
                        record["rpc_reply_ns"] = time.time_ns()
                        if not i:
                            if not first.wait(timeout=40):
                                raise TimeoutError("First input never became visible")
                            due = time.monotonic() + pace
                        else:
                            due = max(time.monotonic(), due + pace)
                except BaseException as error:
                    failed.append(error)

            sender = threading.Thread(target=send_path)
            sender.start()
            try:
                while len(timed) < len(POINTS):
                    if failed: raise failed[0]
                    i = len(timed)
                    if len(sent) <= i:
                        time.sleep(.001)
                        continue
                    color = sample(i)
                    if red(color):
                        stamp = time.time_ns()
                        timed.append(stamp)
                        samples.append((stamp-sent[i]["input_ns"])/1e6)
                        if i == 0:
                            first.set()
                        # Sparse screen evidence keeps bulk capture off most
                        # samples; reported timings include this observer cost.
                        if i % 12 == 11:
                            pictures.append(capture())
                    elif (time.time_ns()-sent[i]["input_ns"]) > 30_000_000_000:
                        raise TimeoutError(f"No visible in-progress paint at point {i}: {color}")
                    else:
                        time.sleep(.001)
            finally:
                stop.set()
                first.set()
                sender.join(timeout=18)
                for record, stamp in zip(sent, timed):
                    record["visible_ns"] = stamp
                (output/"input-display.json").write_text(json.dumps(sent))
            if failed: raise failed[0]
            assert client.project()["revision"] == rev
            contact("end", POINTS[-1])
            wait_until(lambda: client.paint_strokes(1, layer)["total"] == 1)
            assert client.project()["revision"] == rev + 1
            wait_until(lambda: (status := ready()) and f"revision {rev+1}" in status["status"], timeout=180)
            client.undo(expected_revision=rev+1)
            wait_until(lambda: not red(sample(0)), timeout=60)
            client.redo(expected_revision=rev+2)
            wait_until(lambda: red(sample(0)), timeout=60)
            rev_initial = rev
            rev = client.project()["revision"]
            extra = len(POINTS)
            assert not red(sample(extra))
            contact("start", (0.50, 0.95))
            wait_until(lambda: red(sample(extra)), timeout=60)
            contact("cancel", (0.50, 0.95))
            wait_until(lambda: not red(sample(extra)), timeout=60)
            assert red(sample(0))
            assert client.project()["revision"] == rev
            assert client.paint_strokes(1, layer)["total"] == 1
            stage = [json.loads(row) for row in (output/"blender-stages.jsonl").read_text().splitlines()]
            connect = next(row["connect_ns"] for row in stage if "connect_ns" in row)
            full = next(row["sequence"] for row in stage if row.get("quality") == "full")
            first_image = next(row["applied_ns"] for row in stage if "applied_ns" in row)
            first_full = next(row["applied_ns"] for row in stage if row.get("sequence") == full and "applied_ns" in row)
            client.save_asset_project(output/"viewport-proof.twproj", expected_revision=rev)
            pictures[0].save(output/"visible-stroke.gif", save_all=True, append_images=pictures[1:], duration=150, loop=0)
            report = dict(blender=state["blender"], gpu=client.view().get("gpu_device"), method="egui injected held contact to red pixel on the visible Blender plane",
                          resolution=[1024, 1024], samples_ms=samples,
                          p95_ms=sorted(samples)[math.ceil(.95*len(samples))-1], first_input_ms=samples[0],
                          warm_p95_ms=sorted(samples[1:])[math.ceil(.95*(len(samples)-1))-1],
                          requested_input_interval_ms=pace*1000, revision_before=rev_initial,
                          visible_undo_redo=True, visible_cancel=True,
                          link_to_first_applied_ms=(first_image-connect)/1e6,
                          link_to_first_full_applied_ms=(first_full-connect)/1e6,
                          committed_strokes=1)
            (output/"results.json").write_text(json.dumps(report, indent=2))
            print(json.dumps(report))
        finally:
            if pictures:
                pictures[-1].save(output/"last-visible-plane.png")
            if host is not None:
                (output/"close").touch()
                try:
                    host.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    host.terminate()
                    host.wait(timeout=10)
            close_window(editor)
            # The fixture exclusively owns this workspace and has stopped its editor.
            (output/"session.json").unlink(missing_ok=True)


if __name__ == "__main__":
    if "--" in sys.argv and "blender" in Path(sys.argv[0]).name.lower():
        blender_scene()
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        for name in ["output", "--executable", "--blender", "--addon"]:
            parser.add_argument(name, type=lambda p: Path(p).resolve(), **({"required":True} if name.startswith("--") else {}))
        parser.add_argument("--desktop-origin", nargs=2, type=int, metavar=("X", "Y"))
        args = parser.parse_args()
        exercise(args.output, args.executable, args.blender, args.addon, desktop_origin=args.desktop_origin)
