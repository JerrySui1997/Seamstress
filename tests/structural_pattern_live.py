"""Capture actual native Wood/Roof piece reconstruction through the editor SDK."""
from pathlib import Path
import hashlib
import json
import shutil
import sys
import traceback

from reconstruction_live import NativeRun, wait


def main(exe, out):
    root = Path(__file__).resolve().parents[1]
    out = Path(out).resolve()
    out.mkdir(parents=True, exist_ok=False)
    own_exe = out / "structural-native-check.exe"
    shutil.copyfile(Path(exe).resolve(), own_exe)
    evidence = {"success": False, "cases": {}, "scope": "Actual editor/SDK and native GPU captures; local visual witnesses, not whole-image ground truth or artist acceptance."}
    native = None
    try:
        for name in ("Wood", "Roof"):
            shutil.copyfile(root / "assets/kit" / (name + ".png"), out / (name + ".png"))
        native = NativeRun(own_exe, out, "structural")
        c = native.client

        def click(key):
            r = c.view()["regions"][key]
            x, y = (r[0] + r[2]) / 2, (r[1] + r[3]) / 2
            c.send_input([{"type": "move", "x": x, "y": y}, {"type": "button", "button": "primary", "pressed": True, "x": x, "y": y}])
            c.send_input([{"type": "button", "button": "primary", "pressed": False, "x": x, "y": y}])

        for name in ("Wood", "Roof"):
            source = out / (name + ".png")
            before = hashlib.sha256(source.read_bytes()).hexdigest()
            c.import_source(name + ".png")
            c.apply_preset("diagnosis")
            c.wait_for_render()
            node = c.add_reconstruction({"analysis": {"family": name.lower()}}, name + " physical pieces")["selected_layer"]
            summary = c.wait_for_material(layer_id=node)
            c.set_view(browser=False, inspector=3, target="layer", mode="split", shape="relief", tiling=1,
                       lighting=2, light_angle=-.7, yaw=.35, pitch=.2)
            wait(lambda: c.view()["reconstruction"]["display_ready"], description=name + " native maps")
            c.export_material(name + "-material")
            captures = []
            for channel in ("ids", "clay"):
                click("reconstruction-channel-" + channel)
                filename = name.lower() + "-native-" + channel + ".png"
                c.capture(filename)
                wait(lambda: (out / filename).exists())
                captures.append(filename)
            labels_bytes = (out / (name + "-material") / "labels.bin").read_bytes()
            import struct
            labels = struct.unpack("<" + "I" * (len(labels_bytes) // 4), labels_bytes)
            width, height = summary["size"]
            at = lambda p: labels[p[1] * width + p[0]]
            if name == "Wood":
                same = [([x, 80], [x, y]) for x in (30, 170, 300, 430, 560) for y in (270, 520)]
                same += [([x, 80], [other, 270]) for x, others in
                         ((30, (70, 90)), (170, (140, 220)), (300, (280, 335)),
                          (430, (390, 470)), (560, (540, 590))) for other in others]
                distinct = [([x, 270], [xx, 270]) for x, xx in zip((30, 170, 300, 430), (170, 300, 430, 560))]
            else:
                same = [([20, 70], [40, 100]), ([150, 130], [175, 158]), ([150, 195], [175, 235])]
                distinct = [([150, 150], [150, 210]), ([90, 155], [150, 155]),
                            ([610, 180], [610, 260]), ([610, 260], [600, 350]),
                            ([570, 180], [610, 180])]
            assert all(at(a) == at(b) for a, b in same), name + " same-piece witness split"
            assert all(at(a) != at(b) for a, b in distinct), name + " joint witness merged"
            assert before == hashlib.sha256(source.read_bytes()).hexdigest()
            assert c.view()["gpu_error"] is None
            evidence["cases"][name] = {"layer_id": node, "region_count": summary["region_count"], "dimensions": [width, height],
                                      "same_piece_pairs_passed": len(same), "different_piece_pairs_passed": len(distinct),
                                      "source_sha256": before, "source_unchanged": True, "captures": captures,
                                      "evidence": summary["evidence"]}
        evidence["success"] = True
    except Exception:
        evidence["error"] = traceback.format_exc()
        raise
    finally:
        if native is not None:
            native.close()
        own_exe.unlink(missing_ok=True)
        (out / "verification.json").write_text(json.dumps(evidence, indent=2), encoding="utf8")
    print(json.dumps(evidence, indent=2))


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
