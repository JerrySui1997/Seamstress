"""Independent reader regression for gray+alpha export jobs and codec fallback."""
import argparse
import json
import math
import os
from pathlib import Path
import shutil
import subprocess

from PIL import Image
from native_asset_workflow import Client, wait_until
from texture_workshop import WorkshopError


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('output',type=Path)
    parser.add_argument('--executable',type=Path,required=True)
    parser.add_argument('--project',type=Path,required=True)
    args=parser.parse_args()
    root=args.output.resolve();root.mkdir(parents=True,exist_ok=False)
    shutil.copy2(args.project.resolve(),root/'input.twproj')
    environment=dict(os.environ,APPDATA=str(root/'profile/roaming'),
        LOCALAPPDATA=str(root/'profile/local'),WGPU_BACKEND='dx12')
    session=root/'session.json'
    with (root/'editor.log').open('w',encoding='utf-8') as log:
        process=subprocess.Popen([str(args.executable.resolve()),'serve','--headless',
            '--project',str(root/'input.twproj'),'--workspace',str(root),'--session',str(session)],
            env=environment,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists);client=Client(session)
            revision=client.project()['revision']
            template=dict(version=1,filename='{map}',outputs=[dict(id='gray_alpha',
                channels=[dict(source='constant',value=v) for v in (.3,.7)])])
            results=[]
            for format,bits in [('png',8),('png',16),('tga',8),('jpeg',8)]:
                folder=root/f'{format}{bits}'
                receipt=client.export_asset(folder,preset='standard',template=template,format=format,
                    bit_depth=bits,expected_revision=revision)
                client.wait_for_job(receipt['job_id'])
                manifest=json.loads((folder/'texture-workshop.json').read_text(encoding='utf-8'))
                entry=manifest['materials'][0]['outputs'][0]
                path=folder/'set_1'/entry['file']
                with Image.open(path) as image:
                    assert image.size==(32,16)
                    image.load()  # RLE gray+alpha used to fail here in Pillow.
                    expected=tuple(math.floor(v*255+.5) for v in (.3,.7))
                    for point in [(0,0),(31,0),(0,15),(31,15),(15,8)]:
                        pixel=image.convert('LA').getpixel(point)
                        assert all(abs(a-b)<=1 for a,b in zip(pixel,expected)),(format,bits,point,pixel)
                assert entry['format']==('png' if format=='jpeg' else format)
                assert entry['bit_depth']==bits
                if format=='tga':assert path.read_bytes()[2]==3  # Uncompressed grayscale+alpha.
                results.append(dict(format=format,precision=bits,actual_format=entry['format'],alpha_preserved=True))
            try:client.plan_asset_export(preset='standard',template=template,format='tiff',expected_revision=revision)
            except WorkshopError:results.append(dict(gray_alpha_tiff_rejected=True))
            else:raise AssertionError('Unsupported gray-alpha TIFF was accepted')
            assert client.project()['revision']==revision
            (root/'evidence.json').write_text(json.dumps(results,indent=2),encoding='utf-8')
            client.call('session.close',expected_revision=revision);process.wait(timeout=30)
            print(json.dumps(results,indent=2))
        finally:
            if process.poll() is None:process.terminate();process.wait(timeout=15)


if __name__=='__main__':main()
