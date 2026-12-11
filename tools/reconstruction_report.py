"""Verification-only visual report for examples/reconstruction_study.rs.

Uses Pillow, already installed in the verification environment. The application
and its material reconstruction runtime do not require Python.
"""
import argparse
import csv
import html
import hashlib
import json
import math
import struct
from pathlib import Path

from PIL import Image, ImageDraw, ImageStat


def image(path):
    with Image.open(path) as p:
        if p.mode in ("I", "I;16"):
            # Sixteen-bit maps are displayed over the same global 0..1 range.
            p = p.point(lambda v: v / 257).convert("L")
        return p.convert("RGBA")


def panel(path, width=240, height=240, label=""):
    canvas = Image.new("RGB", (width, height + 28), (28, 31, 38))
    p = image(path)
    if path.name == "ink.png":
        background = Image.new("RGBA", p.size, "white")
        p = Image.alpha_composite(background, p)
    p.thumbnail((width, height), Image.Resampling.LANCZOS)
    canvas.paste(p.convert("RGB"), ((width - p.width) // 2, (height - p.height) // 2))
    ImageDraw.Draw(canvas).text((7, height + 7), label, fill="white")
    return canvas


def composite(directory):
    colour = image(directory / "colour.png")
    ink = image(directory / "ink.png")
    return Image.alpha_composite(colour, ink).convert("RGB")


def tiled_preview(p, tile_max=256):
    p = p.copy()
    p.thumbnail((tile_max, tile_max), Image.Resampling.LANCZOS)
    result = Image.new("RGB", (p.width * 2, p.height * 2))
    for y in range(2):
        for x in range(2):
            result.paste(p, (x * p.width, y * p.height))
    return result


def stats(path):
    with Image.open(path) as p:
        if p.mode in ("I", "I;16"):
            lo, hi = p.getextrema()
            # ImageStat bins I images into 256 buckets; use exact moments instead.
            count = p.width * p.height
            total = total2 = 0.0
            for v in p.get_flattened_data():
                z = v / 65535.0
                total += z
                total2 += z * z
            mean = total / count
            return {"minimum": lo / 65535.0, "maximum": hi / 65535.0,
                    "mean": mean, "standard_deviation": math.sqrt(max(0, total2 / count - mean * mean)),
                    "source": "exported grayscale16 height PNG"}
        return {"standard_deviation": ImageStat.Stat(p).stddev[0] / 255.0}


def reference_ids(directory, size):
    width, height = size
    scale = min(1, 512 / max(size))
    ow, oh = max(1, round(width * scale)), max(1, round(height * scale))
    pixels = []
    with (directory / "reference_ids.bin").open("rb") as f:
        for y in range(oh):
            sy = y * height // oh
            f.seek(sy * width * 4)
            row = f.read(width * 4)
            for x in range(ow):
                identifier = struct.unpack_from("<I", row, (x * width // ow) * 4)[0]
                hashed = identifier * 0x9E3779B9 & 0xFFFFFFFF
                pixels.append(tuple(round(51 + ((hashed >> shift) & 255) * 0.6) for shift in (16, 8, 0)) if identifier else (0, 0, 0))
    p = Image.new("RGB", (ow, oh))
    p.putdata(pixels)
    p.save(directory / "reference_ids_preview.png")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    root = args.output.resolve()
    study = json.loads((root / "study.json").read_text(encoding="utf-8"))
    rows = []
    names = list(dict.fromkeys(case["name"] for case in study["cases"]))
    sections = []
    for name in names:
        variants = [case for case in study["cases"] if case["name"] == name]
        columns = [("colour.png", "Original colour"), ("ids.png", "Categorical IDs"),
                   ("height.png", "Shape height"), ("normal.png", "Derived normal"),
                   ("lines.png", "Line coverage"), ("ink.png", "Transparent ink / white"),
                   ("feature_boundaries.png", "Boundary feature"), ("repair_mask.png", "Repair footprint"),
                   ("confidence.png", "Confidence"), ("baseline_height.png", "Grayscale height baseline"),
                   ("baseline_normal.png", "Baseline derived normal")]
        if name.startswith("synthetic"):
            columns += [("reference_height.png", "Analytic reference height"),
                        ("reference_normal.png", "Analytic reference normal"),
                        ("reference_ids_preview.png", "Analytic reference IDs")]
            for case in variants:
                reference_ids(root / name / case["mode"], case["dimensions"])
        board = Image.new("RGB", (240 * len(columns), 294 * len(variants)), (17, 19, 24))
        for row_index, case in enumerate(variants):
            directory = root / name / case["mode"]
            for filename in ["colour.png","height.png","normal.png","lines.png","ink.png","repair_mask.png","confidence.png","ids.png","baseline_height.png","baseline_normal.png"]:
                with Image.open(directory / filename) as verified:
                    if verified.size != tuple(case["dimensions"]):
                        raise ValueError(f"{directory / filename}: native dimensions changed")
            if (directory / "labels.bin").stat().st_size != case["dimensions"][0] * case["dimensions"][1] * 4:
                raise ValueError(f"{directory}: incorrect categorical binary label length")
            if not case["source_pixels_unchanged"] or not case["source_file_unchanged"]:
                raise ValueError(f"{directory}: source changed during study")
            case["height_statistics"] = stats(directory / "height.png")
            for index, (file, title) in enumerate(columns):
                board.paste(panel(directory / file, label=title), (index * 240, row_index * 294 + 26))
            ImageDraw.Draw(board).text((8, row_index * 294 + 6),
                                      f"{name} / {case['mode']} / {case['family_resolved']} / {case['regions']} IDs", fill="white")
            memory = case["memory"]
            peak = memory["process_completion"].get("peak_commit_bytes", 0)
            rows.append({"name": name, "mode": case["mode"], "width": case["dimensions"][0],
                         "height": case["dimensions"][1], "family": case["family_resolved"],
                         "regions": case["regions"], "structural": case["structural_regions"],
                         "appearance": case["appearance_regions"],
                         "height_std": case["height_statistics"]["standard_deviation"],
                         "analysis_seconds": case["timing"]["analysis_seconds"],
                         "generation_seconds": case["timing"]["generation_seconds"],
                         "export_seconds": case["timing"]["export_seconds"],
                         "peak_commit_gib": peak / 2 ** 30,
                         "reconstruction_delta_gib": memory["reconstruction_peak_commit_above_source_private_bytes"] / 2 ** 30,
                         "source_unchanged": case["source_pixels_unchanged"] and case["source_file_unchanged"]})
        board.save(root / name / "comparison.png")
        tiles = [tiled_preview(image(root / name / "explicit" / "colour.png").convert("RGB"))]
        for case in variants:
            tiles.append(tiled_preview(composite(root / name / case["mode"])))
        tiles_width = max(p.width for p in tiles)
        tiled = Image.new("RGB", (tiles_width * len(tiles), max(p.height for p in tiles) + 30), (17, 19, 24))
        for i, p in enumerate(tiles):
            tiled.paste(p, (i * tiles_width, 30))
            ImageDraw.Draw(tiled).text((i * tiles_width + 8, 8), ["Original colour", "Explicit colour + ink", "Auto colour + ink"][i], fill="white")
        tiled.save(root / name / "tiled-colour-ink.png")
        reference_links = f'<p>Native analytic references: <a href="{name}/explicit/reference_height.png">height</a> | <a href="{name}/explicit/reference_normal.png">normal</a> | <a href="{name}/explicit/reference_ids.bin">IDs: uint32 little endian, source dimensions, row-major</a></p>' if name.startswith("synthetic") else ""
        sections.append(f'<section><h2>{html.escape(name)}</h2><a href="{name}/comparison.png"><img src="{name}/comparison.png" alt="{name} maps"></a><a href="{name}/tiled-colour-ink.png"><img src="{name}/tiled-colour-ink.png" alt="{name} two by two tile comparison"></a><p>Native maps and settings: ' + " | ".join(f'<a href="{name}/{c["mode"]}/metadata.json">{c["mode"]} metadata</a> / <a href="{name}/{c["mode"]}/study.json">measurements</a>' for c in variants) + "</p>" + reference_links + "</section>")
    binary=Path(__file__).resolve().parents[1] / "target/release/examples/reconstruction_study.exe"
    study["report_checks"]={"native_map_dimension_checks":len(rows)*10,"categorical_binary_length_checks":len(rows),"source_unchanged_cases":len(rows),"report_time_binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest() if binary.exists() else None,"binary_hash_scope":"Executable present at report generation; stage timings and memory come from native case processes, not this Python report"}
    (root / "study-with-display-statistics.json").write_text(json.dumps(study, indent=2), encoding="utf-8")
    with (root / "summary.csv").open("w", newline="", encoding="utf-8") as f:
        writer = csv.DictWriter(f, fieldnames=rows[0].keys())
        writer.writeheader()
        writer.writerows(rows)
    headers = list(rows[0])
    table = "<table><thead><tr>" + "".join(f"<th>{html.escape(k)}</th>" for k in headers) + "</tr></thead><tbody>"
    for row in rows:
        table += "<tr>" + "".join(f"<td>{v:.4f}</td>" if isinstance(v, float) else f"<td>{html.escape(str(v))}</td>" for v in row.values()) + "</tr>"
    table += "</tbody></table>"
    intro = """<h1>Native material reconstruction study</h1><p>Untouched native-resolution kit crops, explicit family and Auto, plus independently authored synthetic geometry. Region counts are segmentation hypotheses; the kit has no semantic or geometric ground truth. Height/normal error metrics apply only to synthetic cases. No user markers, guides, repairs or hand fixes were added.</p><p>Each run used its own native CPU process. Peak commit and peak working set are Windows process counters. Reconstruction delta subtracts current private bytes after source creation from cumulative peak commit through generation; it is an estimate of the process increase, not an allocator measurement. Export/baseline/reference memory is included in the separate completion peak. This tool does not exercise the GPU. An 8 GB GPU and artist acceptance remain unverified.</p><p>Height display uses the full 0..1 encoded range, so a deliberately conservative continuous surface can look flat. Transparent ink is shown on white in the map board and composited onto unchanged colour in the tiled board. Baseline is direct luminance-to-height, with normals derived using the same physical relief scale.</p>"""
    hardware_path=root / "hardware.json"
    hardware=""
    if hardware_path.exists():
        h=json.loads(hardware_path.read_text(encoding="utf-8"))
        hardware=f'<p>Measured host: {html.escape(h["cpu"]["name"])} ({h["cpu"]["logical_processors"]} logical processors), {h["memory"]["total_physical_bytes"] / 2**30:.2f} GiB physical RAM; {html.escape(h["gpu"]["name"])} ({h["gpu"]["dedicated_memory_mib"]} MiB, driver {html.escape(h["gpu"]["driver"])}). The six-core / 16 GB RAM / 8 GB GPU target was not tested. <a href="hardware.json">Hardware/provenance JSON</a>.</p>'
    page = '<!doctype html><meta charset="utf-8"><title>Material reconstruction study</title><style>body{font:15px system-ui;background:#11151c;color:#e2e8f0;margin:24px}a{color:#93c5fd}img{max-width:100%;height:auto;display:block;margin:16px 0}table{border-collapse:collapse;font-size:12px;display:block;overflow:auto}td,th{border:1px solid #445;padding:6px;text-align:left}section{border-top:1px solid #445;margin-top:32px}p{max-width:1100px;line-height:1.5}</style>' + intro + hardware + table + "".join(sections)
    (root / "index.html").write_text(page, encoding="utf-8")
    print(f"Verified {len(rows)} native case reports; wrote {root / 'index.html'}")
    for row in rows:
        print(f"{row['name']:12s} {row['mode']:8s} {row['regions']:4d} IDs  height std={row['height_std']:.6f}  peak={row['peak_commit_gib']:.3f} GiB")


if __name__ == "__main__":
    main()
