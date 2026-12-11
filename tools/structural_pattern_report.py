"""Verification-only figure/report builder; production reconstruction is native Rust."""
from pathlib import Path
import html
import json
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]


def font(size):
    try:
        return ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", size)
    except OSError:
        return ImageFont.load_default()


def labels(directory, size):
    return np.fromfile(directory / "labels.bin", dtype="<u4").reshape(size[1], size[0])


def id_image(values):
    hashed = values.astype(np.uint64) * 2654435761
    rgb = np.stack([70 + ((hashed >> shift) & 159) for shift in (0, 8, 16)], axis=-1).astype(np.uint8)
    return Image.fromarray(rgb)


def scalar(path):
    values = np.array(Image.open(path))
    if values.max() > 255 or values.dtype.itemsize > 1:
        values = np.uint8(np.clip(values.astype(float) / 65535 * 255, 0, 255))
    return Image.fromarray(values).convert("RGB")


def figure(name, output, mode):
    before = ROOT / "outputs/material-reconstruction-2026-10-26" / name / mode
    after = output / name / mode
    source = Image.open(after / "colour.png").convert("RGB")
    old = labels(before, source.size)
    new = labels(after, source.size)
    boundary = np.zeros(new.shape, dtype=bool)
    boundary[:, 1:] |= new[:, 1:] != new[:, :-1]
    boundary[1:, :] |= new[1:, :] != new[:-1, :]
    overlay = np.array(source).copy()
    overlay[boundary] = [255, 64, 94]
    old_meta = json.loads((before / "study.json").read_text(encoding="utf8"))
    report = json.loads((after / "study.json").read_text(encoding="utf8"))
    assert old_meta["source_hash_before"] == report["source_hash_before"], "Before/after source differs"
    assert report["source_file_unchanged"] and report["source_pixels_unchanged"]
    panels = [
        ("Untouched source", source, False),
        (f"Before: {len(np.unique(old))} patch IDs", id_image(old), True),
        (f"After: {len(np.unique(new))} pattern IDs", id_image(new), True),
        ("After joints over source", Image.fromarray(overlay), False),
        ("Before height (0..1)", scalar(before / "height.png"), False),
        ("After height (0..1)", scalar(after / "height.png"), False),
        ("After canonical normal", Image.open(after / "normal.png").convert("RGB"), False),
        ("After geometry ink", Image.alpha_composite(Image.new("RGBA", source.size, "white"), Image.open(after / "ink.png").convert("RGBA")).convert("RGB"), False),
    ]
    width, gap, title, top = 360, 12, 32, 48
    board = Image.new("RGB", (width * 4 + gap * 5, (width + title + gap) * 2 + top), "#151c23")
    draw = ImageDraw.Draw(board)
    draw.text((gap, 10), f"{name} / {mode}: physical-piece quality comparison", font=font(22), fill="#e8eff4")
    for i, (caption, image, categorical) in enumerate(panels):
        x = gap + (i % 4) * (width + gap)
        y = top + (i // 4) * (width + title + gap)
        draw.text((x, y + 2), caption, font=font(17), fill="#c8d7df")
        board.paste(image.resize((width, width), Image.Resampling.NEAREST if categorical else Image.Resampling.LANCZOS), (x, y + title))
    filename = name.lower() + "-" + mode + "-comparison.png"
    board.save(output / filename)
    pairs = report["witnesses"]["same_piece"] + report["witnesses"]["different_piece"]
    return filename, report, sum(p["pass"] for p in pairs), len(pairs)


def main(output):
    output = Path(output).resolve()
    rows, sections, evidence = [], [], []
    for name in ("Wood", "Roof"):
        for mode in ("explicit", "auto"):
            filename, report, passed, total = figure(name, output, mode)
            evidence.append(report)
            rows.append(f"<tr><td>{name}</td><td>{mode}</td><td>{report['family_resolved']}</td><td>{report['regions']}</td><td>{report['unresolved_regions']}</td><td>{passed}/{total}</td><td>{report['timing']['analysis_seconds']:.3f} s</td></tr>")
            notes = "".join("<li>" + html.escape(note) + "</li>" for note in report["evidence"]["notes"])
            sections.append(f'<section><h2>{name}: {mode}</h2><a href="{filename}"><img src="{filename}" alt="{name} source, before and after IDs, joint overlay, relief and normals"></a><p>{passed}/{total} local same-piece / different-piece witnesses pass. These points do not certify every contour.</p><details><summary>Method evidence</summary><ul>{notes}</ul></details><p><a href="{name}/{mode}/metadata.json">Full metadata</a> · <a href="{name}/{mode}/study.json">Native measurements and witnesses</a></p></section>')
    metrics = []
    log = ROOT / "outputs/structural-quality-verified.log"
    if log.exists():
        raw = log.read_bytes()
        text = raw.decode("utf-16") if raw.startswith(b"\xff\xfe") else raw.decode("utf8")
        for line in text.splitlines():
            if "STRUCTURE_QUALITY " in line:
                metrics.append(json.loads(line.split("STRUCTURE_QUALITY ", 1)[1]))
    (output / "quality-metrics.json").write_text(json.dumps(metrics, indent=2), encoding="utf8")
    (output / "index.html").write_text('''<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Structural pattern IDs — wood and roof quality</title><style>body{max-width:1500px;margin:2rem auto;padding:0 1.5rem;background:#11181f;color:#e0e9f0;font:16px/1.6 system-ui}h1{font-size:2.4rem;line-height:1.15}h2{margin-top:2.4rem}a{color:#88d5cc}strong{color:#f4c177}img{max-width:100%;border:1px solid #344852}table{border-collapse:collapse}td,th{padding:.6rem 1rem;border:1px solid #344852;text-align:left}p{max-width:1100px}section{border-top:1px solid #344852;margin-top:2rem}summary{cursor:pointer}</style><h1>Pattern IDs must represent physical pieces</h1><p><strong>The earlier colour-patch segmentation is rejected as a reliable piece detector.</strong> Grain, shadows and paint changes inside one plank or tile should not split its ID or carve extra geometry seams. The comparison below uses the exact same unchanged native source textures before and after the structural-analysis correction.</p><p>The new path detects persistent narrow joint contours, follows supported geometry and partitions interiors. Wood uses longitudinal joints. Roof uses independently staggered eaves within each drifting column. Unsupported regions remain unresolved; no grid is fabricated from requested counts. Automatic 2D joint networks suggest masonry; roof-specific relief remains an explicit preset.</p><p>Adversarial synthetic fixtures have independent physical IDs and unrelated stronger paint/grain. Their tests measure per-piece recall, purity and IoU, including transposition and native-size lifting. Native sources have local visual witnesses only. Counts, functional test passes and screenshots do not establish whole-image artistic approval.</p><table><thead><tr><th>Source</th><th>Mode</th><th>Family</th><th>IDs</th><th>Unresolved</th><th>Local witnesses</th><th>CPU analysis</th></tr></thead><tbody>'''+"".join(rows)+'''</tbody></table><p><a href="quality-metrics.json">Synthetic quality metrics</a> · <a href="../../docs/StructuralPatternIds-design.md">Correction design and limits</a></p>'''+"".join(sections)+'''<p><strong>Current scope:</strong> near-axis patterns, modest curvature and narrow dark joints. Larger rotations, wide grooves and strongly curved or branched patterns can remain unresolved. Existing accepted IDs are preserved until explicit reanalysis. Confidence measures contour support rather than semantic certainty.</p><p><a href="../../docs/StructuralPatternIds-acceptance.md">Full quality acceptance and limits</a> ? <a href="../structural-pattern-live-final-2026-10-26/verification.json">Actual native editor verification</a> ? <a href="../structural-pattern-live-final-2026-10-26/wood-native-ids.png">Native Wood IDs</a> ? <a href="../structural-pattern-live-final-2026-10-26/roof-native-ids.png">Native Roof IDs</a></p><p>Images are technical verification figures derived from native CPU outputs. No source artwork was repaired or repainted. No AI model/runtime was added. Actual 8 GB GPU compatibility remains unverified.</p></html>''', encoding="utf8")
    print(json.dumps({"report": str(output / "index.html"), "cases": len(evidence), "synthetic_metric_records": len(metrics)}))


if __name__ == "__main__":
    main(sys.argv[1])
