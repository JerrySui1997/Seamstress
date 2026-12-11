"""Normal-editor channel mixing and portable-stack acceptance; no helper binary."""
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
    parser.add_argument('--mixing-proof', type=Path,
                        help='Reuse successful native mixing evidence after a preset-only correction.')
    args = parser.parse_args()
    output, exe = args.output.resolve(), args.executable.resolve()
    output.mkdir(parents=True, exist_ok=False)
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    mesh, image_path, project = output/'panel.obj', output/'mask.png', output/'mixing.twproj'
    mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n'
                    'vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n', encoding='ascii')
    bitmap = Image.new('L', (64,64), 0)
    ImageDraw.Draw(bitmap).rounded_rectangle((8,8,55,55), radius=7, fill=255)
    bitmap.save(image_path)
    evidence = dict(state='in_progress', started=time.time(),
        binary_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
        artist_approval='open', reference_hardware='open')
    def record(stage=None):
        if stage: evidence['stage'] = stage
        (output/'evidence.json').write_text(json.dumps(evidence,indent=2),encoding='utf-8')
    record('startup')
    session = output/'native-session.json'
    with (output/'native.log').open('w',encoding='utf-8') as log:
        process = subprocess.Popen([str(exe),'--workspace',str(output),'--session',str(session)],
            env=environment,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists); client = Client(session)
            assert 'twproj-v8' in client.capabilities()['supported_project_formats']
            session_id = client.capabilities()['session_id']
            client.set_view(window_size=[1400,1000]); client.import_asset(mesh,resolution=(64,64))
            controls = NativeControls(client,output)
            def revision(): return client.project()['revision']
            def layers(): return client.material_layers(1)['layers']
            def layer(target): return next(item for item in layers() if item['id']==target)
            def ready():
                controls.idle(); client.wait_for_render(timeout=120)
                wait_until(lambda: client.view()['asset']['display_ready'],timeout=120)
            def preset_idle():
                wait_until(lambda: not client.view()['asset']['preset_pending'],timeout=120)
                controls.idle()
            def section(header,probe):
                if probe not in client.view()['regions']: controls.click(header)
            def channel(name):
                controls.click('asset-mixing-channel'); controls.click('asset-mixing-channel-'+name)
            def blend(mode):
                controls.click('asset-mixing-blend')
                if mode>=7:
                    # Fresh overrides inherit, so that first selected row is
                    # visible. Scroll inside the popup, not the properties pane.
                    left,top,right,bottom=controls.region('asset-mixing-blend-inherit')
                    client.send_input([dict(type='move',x=(left+right)/2,y=(top+bottom)/2),dict(type='scroll',delta=-240)])
                    controls.consumed()
                controls.click(f'asset-mixing-blend-{mode}'); controls.idle()
            def export(folder):
                request=client.export_asset(output/folder,bit_depth=16,expected_revision=revision())
                client.wait_for_job(request['job_id'],timeout=120)
                return maps(output/folder)[1]
            def without_ids(value):
                if isinstance(value,dict): return {k:without_ids(v) for k,v in value.items() if k!='id'}
                if isinstance(value,list): return [without_ids(v) for v in value]
                return value
            resource=client.import_asset_image(image_path,expected_revision=revision(),
                session_id=session_id,request_id='mask-import')['resource']
            base=client.add_material_layer(1,'Foundation',dict(type='fill'),expected_revision=revision(),
                channels=dict(base_color=[.08,.14,.5,1],roughness=[.8,.8,.8,1],height=[-.01,-.01,-.01,1]))['selected_layer']
            group=client.add_material_layer(1,'Reusable glaze',dict(type='group'),expected_revision=revision())['selected_layer']
            client.update_material_layer_mask(1,group,image=resource,expected_revision=revision())
            client.add_layer_effect(1,group,'mask',dict(type='blur',radius_uv=[1/64,1/64]),expected_revision=revision())
            child=client.add_material_layer(1,'Pigment',dict(type='fill'),parent=group,expected_revision=revision(),
                channels=dict(base_color=[.9,.25,.06,1],roughness=[.2,.2,.2,1],height=[.01,.01,.01,1],normal=[.6,0,.8,1]))['selected_layer']
            client.add_layer_effect(1,child,'content',dict(type='levels',gamma=1.4),expected_revision=revision())
            controls.click('asset-view-uv'); ready()
            if args.mixing_proof:
                proof=json.loads(args.mixing_proof.read_text(encoding='utf-8'))
                assert proof['native_channel_opacity_blends_normal_reset_history'] is True
                authored=copy.deepcopy(proof['mixing_steps']['base_color'])
                authored['normal']=dict(opacity=1,blend=None,normal_blend='whiteout')
                client.update_material_layer(1,child,channel_mixing=authored,expected_revision=revision())
                authored=copy.deepcopy(layer(child)['channel_mixing'])
                evidence['mixing_controls_evidence']=str(args.mixing_proof.resolve())
                evidence['mixing_controls_binary_sha256']=proof['binary_sha256']
            else:
                record('native-channel-mixing')
                section('asset-channel-mixing','asset-mixing-channel')
                for name,mode in [('roughness',8),('height',8),('base_color',1)]:
                    channel(name); controls.click('asset-mixing-enabled'); controls.idle()
                    controls.click('asset-mixing-opacity',.27); controls.idle()
                    blend(mode)
                    evidence.setdefault('mixing_steps',{})[name]=copy.deepcopy(layer(child)['channel_mixing'])
                    record()
                    assert layer(child)['channel_mixing'][name]['blend']==('multiply' if mode==1 else 'maximum'),evidence['mixing_steps']
                channel('normal'); controls.click('asset-mixing-enabled'); controls.idle()
                controls.click('asset-mixing-normal'); controls.click('asset-mixing-normal-1'); controls.idle()
                authored=copy.deepcopy(layer(child)['channel_mixing'])
                assert authored['normal']['normal_blend']=='whiteout'
                assert authored['height']['blend']=='maximum' and authored['base_color']['blend']=='multiply'
                assert 0<authored['roughness']['opacity']<1
                before=revision(); controls.click('asset-mixing-reset'); controls.idle()
                assert not layer(child)['channel_mixing'] and revision()==before+1
                client.call('history.undo',expected_revision=revision()); assert layer(child)['channel_mixing']==authored
                client.call('history.redo',expected_revision=revision()); assert not layer(child)['channel_mixing']
                client.call('history.undo',expected_revision=revision()); ready()
                controls.capture('01-channel-mixing.png')
                evidence['native_channel_opacity_blends_normal_reset_history']=True

            record('native-material-save-recovery-apply')
            controls.click(f'asset-layer-{group}'); controls.idle()
            section('asset-stack-presets','asset-stack-name')
            controls.click('asset-stack-name'); client.send_input([dict(type='text',text='Reusable glaze')]); controls.consumed()
            controls.click('asset-stack-save'); preset_idle()
            material=client.material_presets()['assets'][0]['id']
            inspected=client.material_preset(material)
            saved_subtree=[without_ids(layer(group)),without_ids(layer(child))]
            payload=(output/'.texture-workshop/brush-presets'/material.split('/')[0].split('-',1)[1]/'preset.json').resolve()
            assert payload.is_relative_to(output) and payload.exists()
            held=payload.with_suffix('.json.held'); assert not held.exists()
            payload.rename(held)
            before=revision(); snapshot=copy.deepcopy(layers())
            controls.click('asset-stack-apply'); controls.idle()
            assert revision()==before and layers()==snapshot
            assert client.view()['asset']['input']['notice']
            controls.capture('02-missing-preset-recovery.png')
            held.rename(payload)
            controls.click('asset-stack-search'); preset_idle()
            controls.click('asset-stack-item-0'); preset_idle()
            client.update_material_layer(1,child,name='Changed after save',expected_revision=revision())
            before=len(layers()); controls.click('asset-stack-apply'); controls.idle(); ready()
            assert len(layers())==before+2
            new_root=next(item for item in layers() if item['id']!=group and item['name']=='Reusable glaze')
            new_child=next(item for item in layers() if item['parent']==new_root['id'])
            assert new_child['name']=='Pigment' and new_child['channel_mixing']==authored
            assert without_ids(new_root['mask'])==saved_subtree[0]['mask']
            controls.region('asset-stack-presets'); controls.capture('03-portable-material.png')
            evidence['native_material_subtree_independence_missing_pack_recovery']=True

            record('native-mask-save-apply')
            controls.click(f'asset-layer-{group}'); controls.idle()
            section('asset-stack-presets','asset-stack-name')
            controls.click('asset-stack-kind-mask'); controls.click('asset-stack-save'); preset_idle()
            mask=client.material_presets(kind='mask')['assets'][0]['id']
            controls.click(f'asset-layer-{base}'); controls.idle()
            section('asset-stack-presets','asset-stack-name')
            controls.click('asset-stack-search'); preset_idle(); controls.click('asset-stack-item-0'); preset_idle()
            controls.click('asset-stack-apply'); controls.idle(); ready()
            assert without_ids(layer(base)['mask'])==without_ids(layer(group)['mask'])
            assert layer(base)['mask']['effects'][0]['id']!=layer(group)['mask']['effects'][0]['id']
            controls.region('asset-stack-apply'); controls.capture('04-portable-mask.png')
            evidence['native_mask_replace_fresh_ids']=True

            record('cli-stream-call-guards')
            for kind in ('cli','call'):
                before=revision()
                params=dict(texture_set_id=1,id=material,preset_sha256=inspected['preset_sha256'],
                    expected_revision=before,session_id=session_id,request_id='stack-'+kind)
                result=transport(exe,session,environment,kind,params,method='asset.preset.apply')
                assert revision()==before+1
                snapshot=copy.deepcopy(layers())
                assert transport(exe,session,environment,kind,params,method='asset.preset.apply')==result
                transport(exe,session,environment,kind,dict(params,request_id='stale-'+kind,expected_revision=before-1),False,method='asset.preset.apply')
                transport(exe,session,environment,kind,dict(texture_set_id=1,layer_id=child,expected_revision=revision(),channel_mixing=dict(roughness=dict(opacity=2))),False,method='asset.layer.update')
                assert layers()==snapshot
            evidence['cli_stream_call_receipts_stale_invalid_atomic_rejection']=True
            client.save_asset_project(project,expected_revision=revision())
            saved_layers=copy.deepcopy(layers()); expected=export('native-export'); assert len(expected)==9
            record('saved-native')
        except Exception:
            evidence.update(state='failed',seconds=time.time()-evidence['started'])
            (output/'failure.txt').write_text(traceback.format_exc(),encoding='utf-8')
            if 'client' in locals():
                try:
                    evidence['failure_notice']=client.view()['asset']['input']['notice']
                    controls.capture('failure.png')
                except Exception: pass
            raise
        finally:
            record(); close_window(process)
    for path in (mesh,image_path,output/'.texture-workshop/brush-presets'):
        assert path.resolve().is_relative_to(output)
        target=path.with_name(path.name+'.held'); assert not target.exists(); path.rename(target)
    session=output/'headless-session.json'
    with (output/'headless.log').open('w',encoding='utf-8') as log:
        process=subprocess.Popen([str(exe),'serve','--headless','--project',str(project),'--workspace',str(output),'--session',str(session)],
            env=environment,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists); client=Client(session)
            assert client.capabilities()['project_format']=='twproj-v8'
            assert layers()==saved_layers and export('reopened')==expected
            client.call('session.close',expected_revision=revision()); process.wait(timeout=30)
        finally:
            if process.poll() is None: process.terminate(); process.wait(timeout=30)
    evidence.update(state='complete',portable_nine_map_equality=True,seconds=time.time()-evidence['started'])
    record('complete'); print(json.dumps(evidence,indent=2))


if __name__=='__main__': main()
