"""Convert supplied alpha collections into a portable Seamstress asset pack.

Offline asset preparation only; material evaluation remains in the Rust editor.
Requires Pillow, numpy and psd-tools. RAR reading uses Windows' bsdtar.
"""
import argparse
import hashlib
import html
import io
import json
import re
import subprocess
import zipfile
from collections import Counter
from pathlib import Path, PurePosixPath

import numpy as np
from PIL import Image, ImageDraw, ImageFont, ImageOps
from psd_tools import PSDImage


COLLECTIONS = {
    "poster": ("Poster Paint", "JW_NM_PosterColor_"),
    "surface": ("Painterly Surfaces", "JW_GHIBLI_"),
    "chunky": ("Chunky Wear", "JW_V2_"),
}


def sha(data):
    return hashlib.sha256(data).hexdigest()


def slug(name):
    name = name.replace("TIle", "Tile").replace("Tiriplet", "Triplet")
    name = re.sub(r"([a-z])([A-Z])", r"\1-\2", name)
    name = re.sub(r"([A-Za-z])(\d+)", r"\1-\2", name)
    name = re.sub(r"(\d)([A-Za-z])", r"\1-\2", name)
    return re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")


def family(name):
    n = name.lower()
    for term, value in [("tile", "surface-tiles"), ("trim", "trim"),
                        ("grunge", "grunge"), ("leak", "leaks"),
                        ("lichen", "lichen"), ("plaster", "plaster"),
                        ("gradient", "gradients"), ("rake", "rakes"),
                        ("edge", "edges"), ("wash", "washes"),
                        ("splotch", "splotches"), ("shape", "shapes"),
                        ("cluster", "clusters"), ("line", "lines"),
                        ("tex_", "textures"), ("tip", "tips")]:
        if term in n:
            return value
    return "strokes"


def profile(group):
    # Suggestions, not calibrated artistic presets. Radius is in reference texels.
    return dict(radius=64.0, hardness=1.0, opacity=1.0,
                flow=0.35 if group in {"textures", "washes", "gradients"} else 0.8,
                spacing=0.15, angle=0.0, size_jitter=0.0, angle_jitter=0.0, seed=0)


def font(size):
    try:
        return ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", size)
    except OSError:
        return ImageFont.load_default(size=size)


def composite_group(group, size):
    """This input's groups contain only normal, unmasked, opaque child layers."""
    assert group.is_group() and group.opacity == 255 and not group.has_mask()
    canvas = Image.new("RGBA", size, (0, 0, 0, 255))
    children = []
    for child in group:
        assert child.kind == "pixel" and child.visible and child.opacity == 255
        assert not child.has_mask() and not child.clipping
        assert str(child.blend_mode) == "BlendMode.NORMAL"
        layer = child.topil(apply_icc=False).convert("RGBA")
        canvas.alpha_composite(layer, (child.left, child.top))
        children.append(dict(name=child.name, bbox=list(child.bbox)))
    # Group visibility chooses a Photoshop preview, not which brush exists.
    return canvas.getchannel("R"), children


def safe_png_member(name):
    p = PurePosixPath(name)
    if p.is_absolute() or ".." in p.parts or "\\" in name or ":" in name:
        raise ValueError(f"Unsafe archive member: {name}")
    return p.suffix.lower() == ".png"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--zip", type=Path, required=True)
    ap.add_argument("--rar", type=Path, required=True)
    ap.add_argument("--psd", type=Path, required=True)
    ap.add_argument("--pack", type=Path, required=True)
    ap.add_argument("--evidence", type=Path, required=True)
    ap.add_argument("--tar", default="C:/Windows/System32/tar.exe")
    a = ap.parse_args()
    a.pack.mkdir(parents=True, exist_ok=False)
    a.evidence.mkdir(parents=True, exist_ok=True)
    for sub in ["masters", "alphas", "previews", "contact-sheets"]:
        (a.pack / sub).mkdir()
    manifest = dict(schema="texture-workshop-alpha-library", version=1,
                    id="stylized-marks-v1", name="Stylized Marks", working_size=1024,
                    semantics="linear coverage: black=0, white=1; no gamma conversion",
                    native_pack_import=False, sources=[], brushes=[], aliases=[])
    for key in ["zip", "rar", "psd"]:
        p = getattr(a, key)
        manifest["sources"].append(dict(id=key, file=p.name,
            bytes=p.stat().st_size, sha256=sha(p.read_bytes())))
    seen = {}
    validation = []

    def add(collection, original, image, provenance):
        label, prefix = COLLECTIONS[collection]
        name = Path(original).stem.removeprefix(prefix)
        key = f"sm-{collection}-{slug(name)}"
        assert image.mode == "L"
        digest = sha(str(image.size).encode() + image.tobytes())
        if digest in seen:
            manifest["aliases"].append(dict(original=original, source=provenance,
                                             brush_id=seen[digest]))
            return
        seen[digest] = key
        group = family(name)
        master = f"masters/{collection}/{key}.png"
        working = f"alphas/{collection}/{key}.png"
        preview = f"previews/{key}.png"
        for rel in [master, working]:
            (a.pack / rel).parent.mkdir(parents=True, exist_ok=True)
        image.save(a.pack / master, optimize=True, compress_level=9)
        # Pad only the small non-square sources; never crop, stretch or auto-level.
        reduced = ImageOps.contain(image, (1024, 1024), Image.Resampling.LANCZOS)
        work = Image.new("L", (1024, 1024), 0)
        offset = ((1024 - reduced.width) // 2, (1024 - reduced.height) // 2)
        work.paste(reduced, offset)
        work.save(a.pack / working, optimize=True, compress_level=9)
        work.resize((192, 192), Image.Resampling.LANCZOS).save(a.pack / preview, optimize=True)
        yy, xx = np.ogrid[:1024, :1024]
        values = np.asarray(work)
        outside = ((xx + .5 - 512) / 512)**2 + ((yy + .5 - 512) / 512)**2 >= 1
        clipping = float(values[outside].sum() / max(1, int(values.sum())))
        entry = dict(id=key, name=re.sub(r"-", " ", slug(name)).title(),
            collection=label, collection_id=collection, family=group,
            original_name=original, provenance=provenance,
            master=master, alpha=working, preview=preview,
            source_size=list(image.size), working_size=[1024, 1024],
            content_bbox=list(image.getbbox() or (0, 0, 0, 0)),
            working_content_rect=[*offset, offset[0]+reduced.width, offset[1]+reduced.height],
            master_pixel_sha256=digest, master_sha256=sha((a.pack/master).read_bytes()),
            alpha_sha256=sha((a.pack/working).read_bytes()),
            circular_footprint_coverage_loss=round(clipping, 6),
            suggested_brush=profile(group))
        manifest["brushes"].append(entry)
        # Reopen the encoded output and check the independent source coverage.
        assert Image.open(a.pack / master).tobytes() == image.tobytes()
        assert Image.open(a.pack / working).tobytes() == work.tobytes()
        validation.append(dict(id=key, master_exact=True, working_roundtrip=True,
                               nonempty=image.getextrema()[1] > 0))
        if len(validation) % 10 == 0:
            print(f"Converted {len(validation)} brushes", flush=True)

    with zipfile.ZipFile(a.zip) as z:
        for info in z.infolist():
            if not safe_png_member(info.filename):
                continue
            data = z.read(info)
            im = Image.open(io.BytesIO(data))
            assert im.mode in {"L", "RGB", "RGBA"}
            if im.mode == "RGBA":
                assert im.getchannel("A").getextrema() == (255, 255)
            add("poster", info.filename, im.convert("RGB").getchannel("R"),
                dict(source="zip", member=info.filename, member_sha256=sha(data),
                     extraction="source red channel; opaque RGB(A)"))
    members = subprocess.check_output([a.tar, "-tf", str(a.rar)], text=True).splitlines()
    for member in members:
        if not safe_png_member(member):
            continue
        data = subprocess.check_output([a.tar, "-xOf", str(a.rar), member])
        im = Image.open(io.BytesIO(data))
        assert im.mode in {"L", "RGB", "RGBA"}
        if im.mode == "RGBA":
            assert im.getchannel("A").getextrema() == (255, 255)
        add("surface", member, im.convert("RGB").getchannel("R"),
            dict(source="rar", member=member, member_sha256=sha(data),
                 extraction="source red channel; matches editor brush sampler"))
    psd = PSDImage.open(a.psd)
    assert psd.depth == 8
    for index, g in enumerate(psd):
        image, children = composite_group(g, psd.size)
        add("chunky", g.name, image, dict(source="psd", group_index=index,
            group=g.name, original_visible=g.visible, children=children,
            extraction="isolated normal group over black at document bounds; raw channels, no ICC"))
    manifest["brushes"].sort(key=lambda b: b["id"])
    (a.pack / "manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf8")
    (a.evidence / "conversion-validation.json").write_text(json.dumps(validation, indent=2), encoding="utf8")
    make_catalog(a.pack, manifest)
    (a.pack / "README.md").write_text(readme(manifest), encoding="utf8")
    print(json.dumps(dict(brushes=len(manifest['brushes']), aliases=len(manifest['aliases']),
                          collections=dict(Counter(b['collection'] for b in manifest['brushes'])))), flush=True)


def make_catalog(root, manifest):
    brushes = manifest["brushes"]
    for collection, (label, _) in COLLECTIONS.items():
        entries = [b for b in brushes if b["collection_id"] == collection]
        for page in range((len(entries)+29)//30):
            items = entries[page*30:page*30+30]
            rows = (len(items)+5)//6
            sheet = Image.new("RGB", (1440, 100+rows*266), "#20252a")
            d = ImageDraw.Draw(sheet)
            d.text((24, 17), f"STYLIZED MARKS / {label} / {page+1}", font=font(27), fill="#eed7ac")
            d.text((24, 57), "Source canvas preserved / white = coverage / all marks supplied by the user",font=font(16),fill="#c3c7c9")
            for i,b in enumerate(items):
                x=24+(i%6)*238; y=100+(i//6)*266
                im=Image.open(root/b["preview"]).convert("RGB")
                sheet.paste(im,(x+11,y))
                d.text((x,y+200), b["name"][:29], font=font(15), fill="#f2eee6")
                d.text((x,y+224), b["family"], font=font(13), fill="#b5bec7")
            sheet.save(root/f"contact-sheets/{collection}-{page+1:02}.jpg",quality=92)
    sample=[]
    for collection in COLLECTIONS:
        entries=[b for b in brushes if b['collection_id']==collection]
        # One representative per family, with a broad mark first.
        chosen={}
        for b in entries:
            chosen.setdefault(b['family'],b)
        sample.extend(list(chosen.values())[:8])
    sheet=Image.new('RGB',(1440,120+4*240),'#20252a');d=ImageDraw.Draw(sheet)
    d.text((28,17),'STYLIZED MARKS',font=font(38),fill='#eed7ac')
    d.text((30,70),f"{len(brushes)} alphas / Poster Paint / Painterly Surfaces / Chunky Wear",font=font(22),fill='#e2e5e5')
    for i,b in enumerate(sample):
        x=24+i%6*238;y=120+i//6*240
        sheet.paste(Image.open(root/b['preview']).convert('RGB'),(x+11,y))
        d.text((x,y+198),b['id'].removeprefix('sm-')[:31],font=font(14),fill='#f2eee6')
    sheet.save(root/'overview.jpg',quality=94)
    cards=[]
    for b in brushes:
        search=html.escape(' '.join([b['id'],b['original_name'],b['collection'],b['family']]),quote=True)
        cards.append(f'<article data-search="{search.lower()}"><a href="{b["alpha"]}"><img loading="lazy" src="{b["preview"]}" alt="{b["name"]}"></a><h3>{b["name"]}</h3><p>{b["collection"]} · {b["family"]}</p><small>{html.escape(b["id"])}</small><p><a href="{b["alpha"]}">1024 PNG</a> · <a href="{b["master"]}">Master</a></p></article>')
    page='''<!doctype html><meta charset="utf-8"><title>Stylized Marks — Alpha Catalog</title>
<style>body{background:#20252a;color:#eee8df;font:16px system-ui;margin:32px}h1{color:#eed7ac}header{max-width:1000px}input{padding:14px;width:min(80%,640px);background:#11181e;color:white;border:1px solid #75818a;font:inherit;margin:20px 0}main{display:grid;grid-template-columns:repeat(auto-fill,minmax(215px,1fr));gap:20px}article{background:#2a3037;padding:16px}img{width:100%;max-width:192px;background:black}h3{margin-bottom:5px}p,small{color:#bfc7ce}a{color:#eed7ac}small{overflow-wrap:anywhere}article[hidden]{display:none}</style>
<header><h1>STYLIZED MARKS</h1><p>185 source brushes for Seamstress. Search by collection, mark, or original name. White paints; black leaves the surface untouched.</p><p>Lossless full-resolution red-channel masters + 1024 coverage PNGs. Source canvas and orientation retained. Tile/edge marks may be clipped by the editor's circular brush footprint; use projection for full square coverage. See <a href="README.md">usage and provenance</a>.</p><input id="search" placeholder="Search: poster rakes, chunky grunge, lichen…"><p id="count"></p></header><main>'''+''.join(cards)+'''</main><script>const cards=[...document.querySelectorAll('article')];function filter(){const terms=document.querySelector('#search').value.toLowerCase().split(/\\s+/).filter(Boolean);for(const c of cards)c.hidden=!terms.every(t=>c.dataset.search.includes(t));document.querySelector('#count').textContent=cards.filter(c=>!c.hidden).length+' brushes';}document.querySelector('#search').addEventListener('input',filter);filter();</script>'''
    (root/'catalog.html').write_text(page,encoding='utf8')


def readme(m):
    return f'''# Stylized Marks v1

{len(m['brushes'])} unique alphas organized into Poster Paint, Painterly Surfaces and Chunky Wear.
The collection names describe this bundle; original creators' names remain in manifest.json.

## Files

- `alphas/`: 1024 × 1024, 8-bit grayscale PNGs for ordinary painting.
- `masters/`: original-resolution, lossless coverage masters (up to 4096 × 4096).
- `catalog.html`: searchable offline visual catalog with working/master links.
- `contact-sheets/` and `overview.jpg`: quick visual indexes.
- `manifest.json`: stable IDs, original filenames/PSD group names, source checksums,
  exact conversion rules, families and suggested brush settings.
- `Stylized-Marks-Starter.twproj`: portable practice plane with working alphas embedded.
  Select a Paint layer, open Advanced brush, choose the alpha, and paint.

## Naming

`sm-<collection>-<mark>-<variant>.png`, for example `sm-poster-square-strokes-01.png`.
Collections: `poster`, `surface`, `chunky`. Original numbering is retained; numbering
gaps reflect the supplied sources. Reverse and stamp variants stay distinct.

## Using these in Seamstress

Open the starter project and choose the practice Paint layer. Paint controls live
in Layer Properties. Select **Advanced brush** to choose an embedded alpha.
Use hardness 1 for faithful marks. Suggested settings are starting points only.
Use flow around .35 for washes and .8 for opaque marks; lower opacity for glazes.
Keep rotation variation off for trim, leaks and directional grain. Use separate
Paint layers for dark wear, light edges and broad colour breakup; choose material
channels deliberately. These alphas are coverage, not finished materials or calibrated relief.

For an existing mesh project: **Add Effect -> Image projection**, choose one PNG,
then disable the temporary projection layer. Its image remains embedded. Select
your Paint layer and choose that image under **Advanced brush**. For many resources,
the Python SDK's guarded `import_asset_image` can embed selected files without
adding projection layers. This bundle is an asset library: the app does not
currently have a one-click brush-theme installer or a native preset-file format.
Opening the starter project changes the active document; save existing work first.

The shader uses a circular footprint, even at hardness 1. Corners of square/tile
alphas and long edge marks may be clipped. The manifest records the fraction of
coverage outside that circle. For an intact square pattern, use Image projection
and configure repeat where appropriate. Source names containing Tile are retained
as intent; seamlessness is not certified. Filled UV polygons cannot use brush alphas.

## Conversion and preservation

PNG masters use the source red channel, exactly matching the editor's scalar brush
sampler. The supplied alpha channels are opaque. Some RAR RGB channels differ;
their red coverage is preserved exactly rather than averaging or color managing.
The PSD is 8-bit RGB with 35 independent two-layer groups. Each group is isolated
over black at the original 4096 canvas, including hidden Cluster02. Normal source
alpha compositing is applied; ICC conversion is disabled. Content extending beyond
the PSD document is clipped at its original canvas boundary.

Working images use Lanczos downsampling, without sharpening, thresholding,
contrast normalization or upscaling. The few non-square sources are proportionally
fitted and black-padded to 1024 square; masters retain their original dimensions.
Full-size masters preserve coverage samples; working images trade fine detail for
lower storage and memory use. PNG is lossless; the 1024 reduction itself is lossy.
The current evaluator expands active images to RGBA floats with a bounded buffer.
Use the supplied 1024 working images in Seamstress. The 4096 masters exceed its
current single-image decode budget and are retained for archival/derivative work,
rather than direct brush use. Import only what a project needs. Identical decoded
coverage is deduplicated with aliases in the manifest.

The three supplied source files are read-only and remain in their original locations.
This pack is derived from user-supplied third-party assets; no new redistribution
license or ownership claim is assigned. Confirm the original licenses before sharing.
'''


if __name__ == "__main__":
    main()
