"""Build inspectable comparison boards from quality_review's real PNG exports.

Usage: python tools/quality_report.py outputs/quality-YYYY-MM-DD
Requires Pillow. It does not modify input art or render replacement textures.
"""
from pathlib import Path
import json
import sys
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
FONT = ImageFont.truetype('C:/Windows/Fonts/arial.ttf', 17)
SMALL = ImageFont.truetype('C:/Windows/Fonts/arial.ttf', 14)


def repeat(image, size, footprint):
    # Compare at equal texel density. Never stretch a rectangular output to square.
    board = Image.new('RGB', (footprint, footprint))
    for y in range((footprint+image.height-1)//image.height):
        for x in range((footprint+image.width-1)//image.width):
            board.paste(image, (x*image.width, y*image.height))
    return board.resize(size, Image.Resampling.LANCZOS)


def intersection(image, size=240):
    """Native-size crop centered on a four-tile intersection, without filtering."""
    board = Image.new('RGB', (image.width*2, image.height*2))
    for y in range(2):
        for x in range(2):
            board.paste(image, (x*image.width, y*image.height))
    x, y = image.width, image.height
    return board.crop((x-size//2, y-size//2, x+size//2, y+size//2))


def make_board(directory, name, ids, rows, filename):
    cell = 410
    board = Image.new('RGB', (cell*len(ids), 870), '#191e25')
    draw = ImageDraw.Draw(board)
    draw.text((12, 8), name+' | top: equal texel scale, 3 source widths; bottom: native 240px wrap intersection', font=FONT, fill='white')
    source = Image.open(directory/'diagnosis.png')
    footprint = max(source.size)*3
    for i, id_ in enumerate(ids):
        row = rows[id_]
        im = Image.open(directory/(id_+'.png')).convert('RGB')
        x = i*cell+10
        draw.text((x, 44), id_+f'  {im.width}x{im.height}', font=FONT, fill='white')
        board.paste(repeat(im, (390,390), footprint), (x,76))
        board.paste(intersection(im), (x,490))
        q = row['quality']
        text = [f"wrap/interior X {q['x']['wrap_ratio']:.2f}  Y {q['y']['wrap_ratio']:.2f}",
                f"gradient {row['detail_ratio']:.2f}x  contrast {row['contrast_ratio']:.2f}x",
                f"output area/source {row['area_retained']:.1%}",
                f"out-of-range float samples {row['out_of_range_samples']}"]
        for j, line in enumerate(text):
            draw.text((x, 750+j*24), line, font=SMALL, fill='#d0d6e0')
    board.save(directory/filename)


def main():
    root = Path(sys.argv[1]).resolve()
    summary = json.loads((root/'summary.json').read_text())
    recommendations = json.loads((root/'recommendations.json').read_text()) if (root/'recommendations.json').exists() else {}
    sections = []
    table = []
    board_count = 0
    for asset in summary:
        name = asset['material']
        directory = root/name
        rows = {r['id']:r for r in json.loads((directory/'metrics.json').read_text())}
        if (directory/'prepared-metrics.json').exists():
            rows.update({r['id']:r for r in json.loads((directory/'prepared-metrics.json').read_text())})
        if (directory/'border-metrics.json').exists():
            rows.update({r['id']:r for r in json.loads((directory/'border-metrics.json').read_text())})
        selected = asset['selected']
        make_board(directory, name, ['diagnosis','painted',selected[0],'smooth','organic'], rows, 'comparison.png')
        make_board(directory, name+' cut candidates', ['painted']+selected, rows, 'candidates.png')
        board_count += 2
        if 'trim-source' in rows:
            make_board(directory, name+' source preparation', ['smooth','trim-smooth',selected[0],'trim-tuned','trim-tuned-smooth'], rows, 'prepared.png')
            board_count += 1
        if 'border-3-smooth' in rows:
            make_board(directory, name+' perimeter margin comparison', ['trim-smooth','border-3-smooth','border-4-smooth','border-6-smooth','border-8-smooth'], rows, 'borders.png')
            board_count += 1
        proposed = [v for v in rows if v.startswith('proposed-')]
        if proposed:
            make_board(directory, name+' unverified alignment proposals', ['diagnosis','roof']+proposed, rows, 'alignment.png')
            board_count += 1
        options = ['diagnosis','painted','grain','roof','organic','smooth','painted-smooth']+selected
        options += [v for v in rows if v.startswith(('trim-','proposed-','border-')) or v=='tuned-smooth']
        preferred = recommendations.get(name,{}).get('candidate',selected[0])
        options_html = ''.join(f'<option value="{v}"'+(' selected' if v==preferred else '')+f'>{v}</option>' for v in options)
        note = recommendations.get(name,{}).get('note','Diagnostic shortlist; artistic acceptance pending.')
        alignment_link = f' | <a href="{name}/alignment.png">Unverified alignment comparison</a>' if proposed else ''
        if 'border-3-smooth' in rows:
            alignment_link += f' | <a href="{name}/borders.png">Wider perimeter crops</a>'
        figures = ''.join(f'<a href="{name}/{v}.png">{v}</a> &middot; ' for v in options)
        sections.append(f'''<section><h2>{name}</h2><p>{note}</p>
<p><a href="{name}/comparison.png">Comparison board</a> | <a href="{name}/candidates.png">Top five cut candidates</a> | <a href="{name}/prepared.png">Source preparation</a> | <a href="{name}/metrics.json">All measurements</a>{alignment_link}</p>
<label>Texture <select onchange="change(this,'{name}')">{options_html}</select></label>
<div class="repeat" id="repeat-{name}" style="background-image:url('{name}/{preferred}.png')"></div>
<p id="links-{name}"><a href="{name}/{preferred}.project.json">Editable project</a> | <a href="{name}/{preferred}.recipe.json">Resolved recipe</a></p>
<details><summary>All exported alternatives</summary>{figures}</details></section>''')
        b, a = rows[selected[0]], rows['painted']
        table.append({'material':name,'selected_by_measurement':selected[0],
                      'painted_wrap_x':a['quality']['x']['wrap_ratio'],'painted_wrap_y':a['quality']['y']['wrap_ratio'],
                      'selected_wrap_x':b['quality']['x']['wrap_ratio'],'selected_wrap_y':b['quality']['y']['wrap_ratio'],
                      'painted_detail':a['detail_ratio'],'selected_detail':b['detail_ratio'],
                      'selected_area':b['area_retained']})
    page = '''<!doctype html><meta charset="utf-8"><title>Seamstress asset validation</title>
<style>body{font:16px system-ui;background:#191e25;color:#e5ebf4;max-width:1250px;margin:30px auto;padding:0 24px}a{color:#8bd7d0}section{margin:48px 0}select{padding:8px;background:#333b49;color:white}.repeat{height:650px;margin-top:18px;background-repeat:repeat;background-size:auto;image-rendering:auto;border:1px solid #637080}button{padding:10px}p{line-height:1.5}</style>
<h1>Seamstress: eleven-asset quality review</h1>
<p>Actual native-resolution Rust outputs. Use the selector to compare unchanged source, defaults and measured cut candidates. This view repeats each PNG at its native pixel size. No artificial seam-hiding filters. The PNG boards also include native-resolution wrap intersections.</p>
<p>Low boundary error does not establish structural continuity, lack of repeated motifs, or artistic approval. A cut can move a defect inside the tile. Candidate ranking is a diagnostic shortlist, not a claim of global optimality.</p>
<p><a href="summary.json">Run summary and source hashes</a> | <a href="visual-review.md">Visual findings and selected settings</a></p>'''+''.join(sections)+'''
<script>function change(s,n){const id=s.value;document.getElementById('repeat-'+n).style.backgroundImage='url('+n+'/'+id+'.png)';document.getElementById('links-'+n).innerHTML='<a href="'+n+'/'+id+'.project.json">Editable project</a> | <a href="'+n+'/'+id+'.recipe.json">Resolved recipe</a>';}</script>'''
    (root/'index.html').write_text(page,encoding='utf8')
    (root/'comparison-summary.json').write_text(json.dumps(table,indent=2),encoding='utf8')
    print(f'Built {board_count} comparison boards and {root / "index.html"}')


if __name__ == '__main__':
    main()
