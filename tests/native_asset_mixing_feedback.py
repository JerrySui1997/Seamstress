"""Focused main-app feedback regression and unclipped mixing-control captures."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time
import traceback

from native_asset_workflow import Client, close_window, wait_until
from native_asset_stabilization import NativeControls


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('output',type=Path)
    parser.add_argument('--executable',type=Path,required=True)
    args=parser.parse_args()
    output,exe=args.output.resolve(),args.executable.resolve()
    output.mkdir(parents=True,exist_ok=False)
    environment=dict(os.environ,APPDATA=str(output/'profile/roaming'),
        LOCALAPPDATA=str(output/'profile/local'),WGPU_BACKEND='dx12')
    mesh=output/'panel.obj'
    mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n'
        'vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n',encoding='ascii')
    session=output/'native-session.json'
    evidence=dict(state='in_progress',started=time.time(),binary_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),artist_approval='open')
    def record(): (output/'evidence.json').write_text(json.dumps(evidence,indent=2),encoding='utf-8')
    record()
    with (output/'native.log').open('w',encoding='utf-8') as log:
        process=subprocess.Popen([str(exe),'--workspace',str(output),'--session',str(session)],
            env=environment,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists);client=Client(session);controls=NativeControls(client,output)
            client.set_view(window_size=[1400,1000]);client.import_asset(mesh,resolution=(64,64))
            def revision():return client.project()['revision']
            def layer(target):return next(item for item in client.material_layers(1)['layers'] if item['id']==target)
            def ready():
                controls.idle();client.wait_for_render(timeout=180)
                wait_until(lambda:client.view()['asset']['display_ready'],timeout=180)
            def quiet():
                assert 'input cancelled because' not in client.view()['asset']['input']['notice'].lower(),client.view()['asset']['input']['notice']
            normal=client.add_material_layer(1,'Normal base',dict(type='fill'),expected_revision=revision(),channels=dict(normal=[.6,0,.8,1]))['selected_layer']
            client.update_material_layer(1,normal,channel_mixing=dict(normal=dict(normal_blend='whiteout')),expected_revision=revision())
            paint=client.add_material_layer(1,'Mixed paint',dict(type='paint'),expected_revision=revision(),channels=dict(base_color=[1,1,1,1]))['selected_layer']
            client.update_material_layer(1,paint,channel_mixing=dict(base_color=dict(opacity=.7,blend='multiply')),expected_revision=revision())
            controls.click('asset-view-uv');ready();quiet()
            evidence['stage']='native-paint-feedback';record()
            controls.drag('asset-uv-canvas',[(.25,.5),(.5,.4),(.7,.6)]);ready();quiet()
            assert layer(paint)['operation']['stroke_count']==1
            client.call('history.undo',expected_revision=revision());ready();quiet()
            assert layer(paint)['operation']['stroke_count']==0
            client.call('history.redo',expected_revision=revision());ready();quiet()
            assert layer(paint)['operation']['stroke_count']==1
            controls.click('asset-channel-mixing')
            original=layer(paint)['channel_mixing']
            controls.click('asset-mixing-opacity',.1);controls.idle()
            assert layer(paint)['channel_mixing']!=original
            client.call('history.undo',expected_revision=revision());ready();quiet()
            assert layer(paint)['channel_mixing']==original
            controls.region('asset-mixing-blend');controls.capture('01-paint-channel-mixing.png')
            evidence['native_paint_property_undo_redo_without_false_cancellation']=True;record()
            controls.click(f'asset-layer-{normal}');controls.idle()
            if 'asset-mixing-channel' not in client.view()['regions']:controls.click('asset-channel-mixing')
            before=revision()
            controls.click('asset-mixing-channel');controls.click('asset-mixing-channel-normal')
            controls.region('asset-mixing-normal');controls.capture('02-normal-mixing.png')
            assert revision()==before and layer(normal)['channel_mixing']['normal']['normal_blend']=='whiteout'
            quiet();evidence.update(state='complete',stage='complete',seconds=time.time()-evidence['started']);record()
        except Exception:
            evidence.update(state='failed',seconds=time.time()-evidence['started'])
            (output/'failure.txt').write_text(traceback.format_exc(),encoding='utf-8')
            try:controls.capture('failure.png')
            except Exception:pass
            raise
        finally:record();close_window(process)
    print(json.dumps(evidence,indent=2))


if __name__=='__main__':main()
