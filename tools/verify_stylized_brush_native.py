"""Exercise the delivered brush starter in the real native editor, in isolation."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

REPO=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(REPO/"tests"))
from native_asset_workflow import Client, close_window, wait_until


def main():
    ap=argparse.ArgumentParser()
    ap.add_argument("pack",type=Path)
    ap.add_argument("output",type=Path)
    a=ap.parse_args()
    pack,out=a.pack.resolve(),a.output.resolve()
    out.mkdir(parents=True,exist_ok=False)
    source=pack/"Stylized-Marks-Starter.twproj"
    project_path=out/"starter.twproj"
    shutil.copy2(source,project_path)
    manifest=json.loads((pack/"manifest.json").read_text(encoding="utf8"))
    expected=next(b['alpha_sha256'] for b in manifest['brushes'] if b['id']=='sm-poster-square-strokes-03')
    env=os.environ.copy()
    env['APPDATA']=str(out/'profile/roaming')
    env['LOCALAPPDATA']=str(out/'profile/local')
    session=out/'session.json'
    exe=REPO/'target/release/texture-workshop.exe'
    with (out/'native.log').open('w',encoding='utf8') as log:
        process=subprocess.Popen([str(exe),'--workspace',str(out),'--session',str(session)],
            env=env,stdout=log,stderr=log)
        try:
            wait_until(session.exists)
            c=Client(session)
            project=c.open_asset_project(project_path)
            c.wait_for_render(timeout=180)

            def pointer(x,y,pressed):
                c.send_input([dict(type='move',x=x,y=y),dict(type='button',button='primary',x=x,y=y,pressed=pressed)])
                time.sleep(.1)

            def click(name):
                l,t,r,b=wait_until(lambda:c.view()['regions'].get(name))
                pointer((l+r)/2,(t+b)/2,True)
                pointer((l+r)/2,(t+b)/2,False)

            sid=project['asset']['texture_sets'][0]['id']
            layer=project['asset']['texture_sets'][0]['layers'][-1]['id']
            click('asset-view-uv')
            click(f'asset-layer-{layer}')
            wait_until(lambda:c.view()['asset']['display_ready'],timeout=180)
            c.capture(out/'01-starter-native.png')
            wait_until((out/'01-starter-native.png').exists)
            before=c.paint_strokes(sid,layer)
            l,t,r,b=wait_until(lambda:c.view()['regions'].get('asset-uv-canvas'))
            # Empty lower-right area of the practice plane.
            points=[(l+(r-l)*x,t+(b-t)*.76) for x in [.57,.62,.68,.73]]
            pointer(*points[0],True)
            for x,y in points[1:]:
                c.send_input([dict(type='move',x=x,y=y)])
                time.sleep(.1)
            pointer(*points[-1],False)
            after=c.paint_strokes(sid,layer)
            assert after['total']==before['total']+1
            assert after['strokes'][-1]['brush']['alpha']==expected
            c.wait_for_render(timeout=180)
            wait_until(lambda:c.view()['asset']['display_ready'],timeout=180)
            c.capture(out/'02-native-alpha-stroke.png')
            wait_until((out/'02-native-alpha-stroke.png').exists)
            c.undo()
            assert c.paint_strokes(sid,layer)['total']==before['total']
            c.redo()
            assert c.paint_strokes(sid,layer)['total']==after['total']
            continued=out/'native-painted.twproj'
            c.save_asset_project(continued)
            reopened=c.open_asset_project(continued)
            assert len(reopened['asset']['resources'])==185
            assert c.paint_strokes(sid,layer)['total']==after['total']
            c.wait_for_render(timeout=180)
            evidence=dict(native_open=True,embedded_resources=185,native_alpha_stroke=True,
                stroke_uses_expected_alpha=True,undo_redo=True,save_reopen=True,
                source_project_unchanged=source.read_bytes()==project_path.read_bytes(),
                source_project_sha256=hashlib.sha256(source.read_bytes()).hexdigest(),
                new_stroke_points=len(after['strokes'][-1]['path']['points']))
            assert evidence['source_project_unchanged']
            (out/'evidence.json').write_text(json.dumps(evidence,indent=2),encoding='utf8')
            print(json.dumps(evidence),flush=True)
        finally:
            close_window(process)


if __name__=='__main__':
    main()
