"""Independent pixel oracle and visual evidence for actual export-job UV padding."""
import argparse
import json
import os
import shutil
from pathlib import Path
import subprocess

from PIL import Image
from native_asset_workflow import Client, wait_until


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('output',type=Path)
    parser.add_argument('--executable',required=True,type=Path)
    parser.add_argument('--project',required=True,type=Path)
    args=parser.parse_args()
    output=args.output.resolve();output.mkdir(parents=True,exist_ok=False)
    shutil.copy2(args.project.resolve(),output/'source.twproj')
    # A smooth colour fixture makes false wrap, changed interiors and wrong
    # nearest-source copies visible; it is test input, never an SDK pixel engine.
    source=Image.new('RGB',(8,8))
    source.putdata([(x*32,y*32,255-x*16-y*16) for y in range(8) for x in range(8)])
    source.save(output/'gradient.png')
    environment=dict(os.environ,APPDATA=str(output/'profile/roaming'),
        LOCALAPPDATA=str(output/'profile/local'),WGPU_BACKEND='dx12')
    session=output/'session.json'
    with (output/'editor.log').open('w',encoding='utf-8') as log:
        process=subprocess.Popen([str(args.executable.resolve()),'serve','--headless',
            '--project',str(output/'source.twproj'),'--workspace',str(output),
            '--session',str(session)],env=environment,stdout=log,stderr=log,
            creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists);client=Client(session)
            resource=client.import_asset_image(output/'gradient.png',expected_revision=client.project()['revision'])['resource']
            client.add_material_layer(1,'Gradient fixture',dict(type='projection',images=dict(base_color=resource),
                offset=[0,0],scale=[1,1],rotation=0,repeat=False),expected_revision=client.project()['revision'])
            revision=client.project()['revision']
            images={}
            for mode in ('disabled','dilate','infinite'):
                receipt=client.export_asset(output/mode,preset='standard',maps=['base_color'],
                    padding=dict(mode=mode,width=2),expected_revision=revision)
                client.wait_for_job(receipt['job_id'],timeout=120)
                with Image.open(output/mode/'set_1/base_color.png') as image:
                    assert image.size==(32,16)
                    images[mode]=image.convert('RGBA').copy()
            baseline=images['disabled']
            assert len(set(baseline.tobytes()[::4]))>4,'fixture must actually vary'
            compared=0
            # The fixture mesh has a .25-.75 rectangular UV island. Pixel-centre
            # coverage is x=8..23,y=4..11, independent of production rasterization.
            for y in range(16):
                for x in range(32):
                    nearest=(min(23,max(8,x)),min(11,max(4,y)))
                    distance=(nearest[0]-x)**2+(nearest[1]-y)**2
                    assert images['infinite'].getpixel((x,y))==baseline.getpixel(nearest),(x,y,'infinite')
                    expected=nearest if distance<=4 else (x,y)
                    assert images['dilate'].getpixel((x,y))==baseline.getpixel(expected),(x,y,'finite')
                    compared+=2
            assert client.project()['revision']==revision
            client.save_asset_project(output/'padding.twproj',expected_revision=revision)
            board=Image.new('RGBA',(32*3,16))
            for index,mode in enumerate(('disabled','dilate','infinite')):board.paste(images[mode],(index*32,0))
            board.resize((960,160),Image.Resampling.NEAREST).save(output/'padding-comparison.png')
            (output/'evidence.json').write_text(json.dumps(dict(pixel_comparisons=compared,
                interior_alpha_unchanged=True,finite_radius=True,no_wrap=True,
                visual_order=['disabled','dilate_2px','infinite'],artist_approval='open'),indent=2),encoding='utf-8')
            client.call('session.close',expected_revision=client.project()['revision']);process.wait(timeout=30)
            print('Padding export oracle: 1024 pixel comparisons passed')
        finally:
            if process.poll() is None:process.terminate();process.wait(timeout=15)


if __name__=='__main__':main()
