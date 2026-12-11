"""Verify the retained evidence, original sources and native/editor equivalence."""
from pathlib import Path
from html.parser import HTMLParser
import base64
import hashlib
import json
import math
import re
import sys
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]


def read(path):
    return json.loads(path.read_text(encoding='utf8'))


def finite(value):
    if isinstance(value, float):
        assert math.isfinite(value)
    elif isinstance(value, dict):
        for v in value.values(): finite(v)
    elif isinstance(value, list):
        for v in value: finite(v)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    root = Path(sys.argv[1]).resolve()
    summary = read(root/'summary.json')
    prepared = read(root/'prepared-summary.json')
    recommended = read(root/'recommendations.json')
    assert len(summary)==len(prepared)==len(recommended)==11
    assert sum(a['candidates'] for a in summary)==1034
    assert sum(len(a['variants']) for a in prepared)==92
    retained = 0
    sources = {}
    primary_mip_max = {}
    required_live = set()
    for asset in summary:
        name = asset['material']
        directory = root/name
        source = ROOT/'assets/kit'/(name+'.png')
        sources[name] = sha(source)
        assert sources[name]==asset['source_sha256']
        rows = {r['id']:r for r in read(directory/'metrics.json')}
        exported = set(['painted','organic','grain','roof','diagnosis','smooth','painted-smooth']+asset['selected'])
        for filename in ['prepared-metrics.json','border-metrics.json']:
            if (directory/filename).exists():
                follow = read(directory/filename)
                rows.update({r['id']:r for r in follow})
                exported.update(r['id'] for r in follow)
        required_live.update([(name,asset['selected'][0]),(name,recommended[name]['candidate'])])
        for id_ in sorted(exported):
            row = rows[id_]
            finite(row)
            png = directory/(id_+'.png')
            with Image.open(png) as image:
                assert list(image.size)==row['size'],(name,id_)
                image.verify()
            project = read(directory/(id_+'.project.json'))
            embedded = base64.b64decode(project['source']['encoded_base64'])
            assert hashlib.sha256(embedded).hexdigest()==sources[name]
            assert project['source']['sha256']==sources[name]
            recipe = read(directory/(id_+'.recipe.json'))
            assert recipe['source_size']==asset['source_size']
            mips = read(directory/(id_+'.mips.json'))
            assert [m['level'] for m in mips]==[0,1,2,3]
            finite(mips)
            retained += 1
        top = read(directory/(asset['selected'][0]+'.mips.json'))
        primary_mip_max[name] = max(m['quality'][axis]['wrap_ratio'] for m in top for axis in ['x','y'])
    assert retained==236,retained
    border_count = sum(len(read(root/name/'border-metrics.json')) for name in ['Brass','Iron','Reed'])
    assert border_count==12
    verified = set()
    assert (root/'live/verification.json').is_file()
    for folder in sorted(p.name for p in root.iterdir() if p.is_dir() and p.name.startswith('live') and (p/'verification.json').is_file()):
        evidence = read(root/folder/'verification.json')
        for item in evidence['assets']:
            name,id_ = item['material'],item['candidate']
            png = root/name/(id_+'.png')
            native = root/folder/(name+'-'+id_+'.png')
            assert png.read_bytes()==native.read_bytes()
            assert sha(png)==item['sha256']
            with Image.open(root/folder/item['native_capture']) as image:
                assert image.width>1000 and image.height>700
                image.verify()
            verified.add((name,id_))
    assert required_live<=verified
    assert not list(root.rglob('session.json')),'Do not retain test session credentials'
    class Links(HTMLParser):
        def handle_starttag(self,tag,attrs):
            for key,value in attrs:
                if key=='href' and not value.startswith(('http:','https:','#')):
                    assert (root/value).is_file(),value
    Links().feed((root/'index.html').read_text(encoding='utf8'))
    logs = (ROOT/'outputs/tests-final.log').read_bytes()
    log = logs.decode('utf-16') if logs.startswith((b'\xff\xfe',b'\xfe\xff')) else logs.decode('utf8')
    passed = sum(int(n) for n in re.findall(r'test result: ok\. (\d+) passed',log))
    assert passed==61 and 'FAILED' not in log
    fingerprint = hashlib.sha256()
    files = sorted([*ROOT.joinpath('src').rglob('*'),ROOT/'Cargo.toml',ROOT/'Cargo.lock'])
    for path in files:
        if path.is_file():
            fingerprint.update(path.relative_to(ROOT).as_posix().encode())
            fingerprint.update(b'\0')
            fingerprint.update(path.read_bytes())
    audit = {'original_assets_unchanged':True,'source_sha256':sources,
             'comparisons':1034+92+border_count,'retained_output_sets':retained,
             'png_project_recipe_mip_files_present':True,'mip_levels':[0,1,2,3],
             'all_recommended_candidates_verified_in_native_editor':True,
             'distinct_native_project_exports':len(verified),'regression_tests_passed':passed,
             'primary_top_cut_worst_wrap_ratio_at_mips_0_to_3':primary_mip_max,
             'source_and_cargo_fingerprint_sha256':fingerprint.hexdigest(),
             'release_executable_sha256':sha(ROOT/'target/release/texture-workshop.exe'),
             'cargo_lock_sha256':sha(ROOT/'Cargo.lock'),'session_credentials_present':False,
             'html_static_links_resolve':True,'artistic_acceptance':False}
    (root/'artifact-audit.json').write_text(json.dumps(audit,indent=2),encoding='utf8')
    print(json.dumps({k:v for k,v in audit.items() if k not in ['source_sha256','primary_top_cut_worst_wrap_ratio_at_mips_0_to_3']},indent=2))


if __name__ == '__main__':
    main()
