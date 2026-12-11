"""Ordered layer filters through the normal editor, CLI stream/call and portable reopen.

Uses the supplied executable in place, real egui input, and isolated profiles.
"""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time
import traceback

from PIL import Image, ImageDraw
from native_asset_workflow import Client, close_window, wait_until
from native_asset_stabilization import NativeControls
from native_asset_export import maps, transport


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', required=True, type=Path)
    args = parser.parse_args()
    output, exe = args.output.resolve(), args.executable.resolve()
    output.mkdir(parents=True, exist_ok=False)
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    mesh = output/'panel.obj'
    mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n'
                    'vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n', encoding='ascii')
    source_path, mask_path = output/'colour.png', output/'mask.png'
    image = Image.new('RGBA', (64,64))
    image.putdata([(235 if x<32 else 30, 50+x*2, 40+y*2, 255)
                   for y in range(64) for x in range(64)])
    image.save(source_path)
    bitmap = Image.new('L', (64,64), 0)
    ImageDraw.Draw(bitmap).rectangle((8,8,55,55), fill=255)
    bitmap.save(mask_path)
    project = output/'filters.twproj'
    evidence = dict(state='in_progress', started=time.time(),
                    binary_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
                    artist_approval='open', reference_hardware='open',
                    group_spatial_content='pending; guarded rejection')

    def record(stage=None):
        if stage:
            evidence['stage'] = stage
        (output/'evidence.json').write_text(json.dumps(evidence,indent=2),encoding='utf-8')

    record('startup')
    session = output/'native-session.json'
    with (output/'native.log').open('w',encoding='utf-8') as log:
        process = subprocess.Popen([str(exe),'--workspace',str(output),'--session',str(session)],
            env=environment,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            assert 'twproj-v7' in client.capabilities()['supported_project_formats']
            client.set_view(window_size=[1400,1000])
            client.import_asset(mesh,resolution=(64,64))
            controls = NativeControls(client,output)
            def revision(): return client.project()['revision']
            def layers(): return client.material_layers(1)['layers']
            def effects(scope='content'): return client.layer_effects(1,layer,scope)['effects']
            def ready():
                client.wait_for_render(timeout=120)
                wait_until(lambda: client.view()['asset']['display_ready'],timeout=120)
            def export(folder):
                request = client.export_asset(output/folder,preset='standard',bit_depth=16,
                                              expected_revision=revision())
                client.wait_for_job(request['job_id'],timeout=120)
                return maps(output/folder)[1]
            def apply(scope):
                before = revision()
                controls.click(f'asset-effect-{scope}-apply'); controls.idle()
                assert revision()==before+1, client.view()['asset']['input']
            def add(scope,kind,global_menu=False):
                before = revision()
                if global_menu:
                    controls.click('asset-add-effect')
                    controls.click(f'asset-add-{scope}-filters')
                    controls.click(f'asset-add-{kind}-{scope}')
                else:
                    controls.click(f'asset-effect-{scope}-add')
                    controls.click(f'asset-effect-{scope}-add-{kind}')
                controls.idle()
                assert revision()==before+1
                assert effects(scope)[-1]['operation']['type']==kind
                return effects(scope)[-1]['id']

            session_id = client.capabilities()['session_id']
            source = client.import_asset_image(source_path,expected_revision=revision(),
                session_id=session_id,request_id='colour-import')['resource']
            mask = client.import_asset_image(mask_path,expected_revision=revision(),
                session_id=session_id,request_id='mask-import')['resource']
            selection = client.create_selection('Upper triangle',client.mesh()['mesh_hash'],
                                                triangles=[0])['selection_id']
            client.add_material_layer(1,'Foundation',dict(type='fill'),
                channels=dict(base_color=[.03,.05,.2,1]),expected_revision=revision())
            independent = copy.deepcopy(layers()[0])
            layer = client.add_material_layer(1,'Artist material',dict(type='projection',
                images=dict(base_color=source),offset=[0,0],scale=[1,1],rotation=0,repeat=False),
                channels=dict(base_color=[1,1,1,1]),expected_revision=revision())['selected_layer']
            client.update_material_layer_mask(1,layer,expected_revision=revision(),image=mask)
            controls.click('asset-view-uv'); ready()
            record('native-levels-curves')
            original = add('content','levels',global_menu=True)
            before = revision()
            controls.click('asset-effect-content-gamma',.15)
            assert revision()==before
            assert effects()[0]['operation']['gamma']==1
            apply('content')
            assert effects()[0]['operation']['gamma']!=1
            before = revision()
            controls.click('asset-effect-content-type')
            controls.click('asset-effect-content-type-curves')
            controls.click('asset-effect-content-curve-add')
            left,top,right,bottom = controls.region('asset-effect-content-curve-canvas')
            left,top,right,bottom = left+8,top+8,right-8,bottom-8
            controls.pointer((left+right)/2,(top+bottom)/2,True)
            client.send_input([dict(type='move',x=left+(right-left)*.62,y=top+(bottom-top)*.3)])
            controls.consumed()
            controls.pointer(left+(right-left)*.62,top+(bottom-top)*.3,False)
            assert revision()==before and effects()[0]['operation']['type']=='levels'
            apply('content')
            curve = effects()[0]
            assert curve['id']==original and len(curve['operation']['points'])==3
            assert abs(curve['operation']['points'][1][1]-.7)<.06
            ready(); controls.capture('01-editable-curve.png')

            record('native-ownership-history-recovery')
            before = copy.deepcopy(effects())
            controls.click('asset-effect-content-duplicate'); controls.idle()
            copied = next(item['id'] for item in effects() if item['id']!=original)
            controls.click(f'asset-effect-content-row-{copied}')
            controls.click('asset-effect-content-down'); controls.idle()
            assert effects()[0]['id']==copied
            controls.click('asset-effect-content-up'); controls.idle()
            before_toggle = copy.deepcopy(effects())
            controls.click('asset-effect-content-enabled')
            assert effects()==before_toggle
            apply('content')
            assert not effects()[-1]['enabled'] and effects()[0]['enabled']
            client.call('history.undo',expected_revision=revision())
            assert effects()==before_toggle
            client.call('history.redo',expected_revision=revision())
            assert not effects()[-1]['enabled']
            controls.click(f'asset-effect-content-row-{copied}')
            controls.click('asset-effect-content-remove'); controls.idle()
            assert effects()==before
            controls.click(f'asset-effect-content-row-{original}')
            saved = copy.deepcopy(effects()); before = revision()
            controls.click('asset-effect-content-channels')
            controls.click('asset-effect-content-channel-base_color')
            controls.click('asset-effect-content-channels')
            assert revision()==before and effects()==saved
            controls.click('asset-effect-content-name')
            controls.region('asset-effect-content-apply')
            controls.capture('02-invalid-draft.png')
            controls.click('asset-effect-content-reset')
            assert revision()==before and effects()==saved
            evidence['native_independence_order_enable_history_invalid_recovery']=True

            record('native-content-filters')
            for kind,field in [('contrast','contrast'),('hsl','hue'),('blur','radius-0'),
                               ('sharpen','sharpen-amount'),('warp','warp-frequency')]:
                add('content',kind)
                controls.click(f'asset-effect-content-{field}',.18)
                apply('content')
            controls.click('asset-effect-content-warp-image')
            controls.click(f'asset-effect-content-warp-image-{mask}')
            apply('content')
            assert effects()[-1]['operation']['image']==mask
            evidence['native_warp_image_source']=True
            ready(); controls.region('asset-effect-content-warp-image')
            controls.capture('03-content-spatial.png')
            record('native-mask-filters')
            for kind,field in [('levels','gamma'),('curves','curve-add'),('contrast','contrast'),
                               ('blur','radius-0'),('dilate','radius-0'),('erode','radius-0')]:
                add('mask',kind)
                controls.click(f'asset-effect-mask-{field}',.18)
                apply('mask')
            add('mask','combine')
            assert effects('mask')[-1]['operation']['source']==dict(type='selection',selection_id=selection)
            controls.click('asset-effect-mask-source')
            controls.click(f'asset-effect-mask-source-image-{mask}')
            controls.click('asset-effect-mask-combine-mode')
            controls.click('asset-effect-mask-combine-mode-6')
            controls.click('asset-effect-mask-source-inverted')
            apply('mask')
            assert effects('mask')[-1]['operation']['mode']=='difference'
            assert effects('mask')[-1]['operation']['source']==dict(type='image',image=mask)
            ready(); controls.region('asset-effect-mask-apply')
            controls.capture('04-mask-combination.png')
            usages=client.image_uses(mask,expected_revision=revision(),session_id=session_id,
                request_id='effect-image-uses')['uses']
            assert {use['target']['kind'] for use in usages}=={'mask_image','mask_effect','content_effect'}
            evidence['live_image_inventory_covers_mask_and_content_effects']=True
            assert layers()[0]==independent
            evidence['native_operations']=sorted({e['operation']['type'] for scope in ('mask','content') for e in effects(scope)})
            assert len(evidence['native_operations'])==10

            record('cli-stream-call-guards')
            for kind in ('cli','call'):
                before = revision()
                params = dict(texture_set_id=1,layer_id=layer,scope='mask',
                    expected_revision=before,session_id=session_id,request_id='effect-'+kind,
                    operation=dict(type='curves',points=[[0,.2],[1,.8]],interpolation='linear'))
                result = transport(exe,session,environment,kind,params,method='asset.effect.add')
                assert revision()==before+1
                snapshot = copy.deepcopy(effects('mask'))
                assert transport(exe,session,environment,kind,params,method='asset.effect.add')==result
                transport(exe,session,environment,kind,dict(params,request_id='stale-'+kind,
                    expected_revision=before-1),False,method='asset.effect.add')
                assert revision()==before+1 and effects('mask')==snapshot
            evidence['cli_stream_call_receipts_stale_atomic_rejection']=True
            record('export-cancellation')
            cancelled = output/'cancelled-export'
            request = client.export_asset(cancelled,preset='standard',resolution=[2048,2048],
                                          bit_depth=16,expected_revision=revision())
            client.call('job.cancel',id=request['job_id'],expected_revision=revision())
            def terminal():
                state = client.call('job.status',id=request['job_id'])
                return state if state['state'] in ('cancelled','error','complete') else None
            state = wait_until(terminal,timeout=180)
            assert state['state']=='cancelled' and not cancelled.exists(), state
            evidence['cancelled_export_left_no_published_directory']=True
            client.save_asset_project(project,expected_revision=revision())
            saved_effects = {scope:copy.deepcopy(effects(scope)) for scope in ('mask','content')}
            expected = export('native-export')
            assert len(expected)==9
            record('saved-native')
        except Exception:
            (output/'failure.txt').write_text(traceback.format_exc(),encoding='utf-8')
            if 'client' in locals():
                try:
                    evidence['failure_notice']=client.view()['asset']['input']['notice']
                    controls.capture('failure.png')
                except Exception:
                    pass
            raise
        finally:
            record(); close_window(process)

    for path in (mesh,source_path,mask_path):
        path.rename(path.with_suffix(path.suffix+'.held'))
        assert not path.exists()
    session = output/'headless-session.json'
    with (output/'headless.log').open('w',encoding='utf-8') as log:
        process = subprocess.Popen([str(exe),'serve','--headless','--project',str(project),
            '--workspace',str(output),'--session',str(session)],env=environment,
            stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists); client = Client(session)
            assert client.capabilities()['project_format']=='twproj-v7'
            assert {scope:effects(scope) for scope in ('mask','content')}==saved_effects
            assert export('reopened')==expected
            client.call('session.close',expected_revision=revision()); process.wait(timeout=30)
        finally:
            if process.poll() is None:
                process.terminate(); process.wait(timeout=30)
    evidence.update(state='complete',portable_nine_map_equality=True,seconds=time.time()-evidence['started'])
    record('complete'); print(json.dumps(evidence,indent=2))


if __name__=='__main__':
    main()
