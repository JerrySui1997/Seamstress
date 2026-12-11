"""M02 normal editor controls, prepared transports, history and portable replay.

Run only at the completed batch checkpoint; reuse the supplied normal executable.
"""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import subprocess

from PIL import Image
from native_asset_workflow import Client, close_window, wait_until
from native_asset_stabilization import NativeControls
from native_asset_export import maps, transport


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', type=Path, required=True)
    args = parser.parse_args()
    output, exe = args.output.resolve(), args.executable.resolve()
    output.mkdir(parents=True, exist_ok=False)
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    mesh = output/'overlapping-panels.obj'
    mesh.write_text('v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\n'
        'v -.4 -.4 -.5\nv .4 -.4 -.5\nv .4 .4 -.5\nv -.4 .4 -.5\n'
        'vt 0 0\nvt .5 0\nvt .5 1\nvt 0 1\nvt .5 0\nvt 1 0\nvt 1 1\nvt .5 1\n'
        'f 1/1 2/2 3/3\nf 1/1 3/3 4/4\nf 5/5 6/6 7/7\nf 5/5 7/7 8/8\n', encoding='ascii')
    image_path = output/'opacity.png'
    image = Image.new('L', (32, 16), 255)
    # A transparent guard band keeps bilinear samples at the front UV edge zero.
    # Any visible edge pixel legitimately selects its entire mesh face.
    image.paste(0, (0, 0, 18, 16)); image.save(image_path)
    project = output/'selected.twproj'
    evidence = dict(state='in_progress', binary_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
                    artist_approval='open', physical_tablet='open')
    def record():
        (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')
    record()
    session = output/'native-session.json'
    with (output/'native.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(exe),'--workspace',str(output),'--session',str(session)],
            env=environment,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            client.set_view(window_size=[1400,1000])
            client.import_asset(mesh,resolution=(32,16))
            controls = NativeControls(client,output)
            def revision(): return client.project()['revision']
            def layers(): return client.material_layers(1)['layers']
            def draft(): return client.view()['asset']['input']['screen_selection']
            def ready():
                client.wait_for_render(timeout=120)
                wait_until(lambda:client.view()['asset']['display_ready'],timeout=120)
            def select_area(shape='rectangle'):
                controls.click('asset-selection-'+shape)
                ready()
                points = [(0.05,0.05),(0.95,0.95)] if shape=='rectangle' else [
                    (0.05,0.05),(0.95,0.05),(0.95,0.95),(0.05,0.95),(0.05,0.05)]
                before = revision()
                controls.drag('asset-mesh-canvas',points)
                assert draft()['ready'] and revision()==before, draft()
            def apply(expected):
                before = revision()
                controls.click('asset-selection-apply'); controls.idle()
                wait_until(lambda:revision()==before+1)
                selection = client.selections()['selections'][-1]['id']
                assert client.selection(selection)['triangles']==expected
                return selection

            controls.click('asset-add-effect'); controls.click('asset-add-fill'); controls.idle()
            independent = copy.deepcopy(layers()[0])
            controls.click('asset-add-effect'); controls.click('asset-add-paint'); controls.idle()
            layer = client.view()['asset']['selected_layer']
            # A real pre-existing mask stroke and image must survive selection binding.
            resource = client.import_asset_image(image_path)['resource']
            tool = client.brush_tool(1,layer)
            stroke = dict(evaluator_version=1,reference_resolution=[32,16],mode='paint',
                brush=tool['settings']['brush'],path=dict(space='uv',points=[[.25,.5,1]]))
            client.paint_stroke(1,layer,stroke,mask=True)
            client.update_material_layer_mask(1,layer,image=resource,inverted=True,expected_revision=revision())
            before_mask = copy.deepcopy(layers()[-1]['mask'])
            before_strokes = client.paint_strokes(1,layer,mask=True)['strokes']
            controls.click('asset-selection-section'); controls.click('asset-selection-enable')
            assert draft()['enabled']
            ready()
            before = revision()
            controls.drag('asset-mesh-canvas',[(.01,.01),(.04,.04)])
            controls.click('asset-selection-apply'); controls.idle()
            assert revision()==before and not client.selections()['selections']
            assert 'No selectable faces' in client.view()['asset']['input']['notice']
            select_area()
            assert 'No selectable faces' not in client.view()['asset']['input']['notice']
            controls.region('asset-selection-apply')
            controls.capture('01-rectangle-draft.png')
            selected = apply([0,1])
            after_mask = layers()[-1]['mask']
            assert after_mask==dict(before_mask,selection=selected)
            assert client.paint_strokes(1,layer,mask=True)['strokes']==before_strokes
            assert layers()[0]==independent
            client.undo(expected_revision=revision())
            assert layers()[-1]['mask']==before_mask and not client.selections()['selections']
            client.redo(expected_revision=revision())
            assert client.selection(selected)['triangles']==[0,1]
            evidence['native_rectangle_one_undo_preserved_mask_inputs_and_independent_layer']=True

            select_area('lasso'); apply([0,1])
            controls.click('asset-selection-visible-only')
            select_area(); apply([0,1,2,3])
            evidence['native_lasso_and_through_selection']=True
            select_area()
            controls.click('asset-view-uv')
            before = revision()
            controls.drag('asset-uv-canvas',[(.2,.2),(.8,.8)])
            assert revision()==before and not draft()['ready'] and draft()['enabled']
            controls.capture('02-uv-recovery.png')
            controls.click('asset-view-mesh'); ready()
            select_area()
            controls.click('asset-selection-cancel')
            assert not draft()['enabled'] and revision()==before
            evidence['native_draft_cancel_and_uv_paint_protection']=True

            # Exact opacity from an earlier transaction member changes the candidate
            # before resolution. Geometry-only remains independent of that source.
            camera = dict(eye=[0,0,3],target=[0,0,0],up=[0,1,0],
                          vertical_fov_degrees=60,near=.1,far=10)
            captured = dict(camera=camera,viewport=[64,64],
                region=dict(shape='rectangle',bounds=[0,0,64,64]),respect_opacity=True)
            mesh_hash = client.mesh()['mesh_hash']
            for kind in ('cli','call'):
                source_revision = revision()
                arguments = dict(expected_revision=source_revision,session_id=client.capabilities()['session_id'],
                    request_id='screen-'+kind,commands=[
                        dict(method='asset.layer.add',params=dict(texture_set_id=1,name='Opacity source',
                            operation=dict(type='projection',images=dict(opacity=resource),offset=[0,0],scale=[1,1],rotation=0,repeat=False),
                            channels=dict(opacity=[1]*4))),
                        dict(method='selection.create',params=dict(name=kind+' visible through opacity',mesh_hash=mesh_hash,screen=captured))])
                transport(exe,session,environment,kind,arguments,method='transaction.apply')
                assert revision()==source_revision+1
                saved = client.selections()['selections'][-1]['id']
                actual=client.selection(saved)['triangles']
                evidence[kind+'_opacity_faces']=actual
                record()
                assert actual==[2,3],actual
                assert client.selection(saved,limit=0)['triangles']==[]
                transport(exe,session,environment,kind,arguments,method='transaction.apply')
                assert revision()==source_revision+1, 'receipt retry duplicated the edit'
                stale = dict(arguments,expected_revision=source_revision-1,request_id='stale-'+kind)
                transport(exe,session,environment,kind,stale,False,method='transaction.apply')
                assert revision()==source_revision+1
                client.undo(expected_revision=revision())
            evidence['cli_stream_call_candidate_opacity_receipts_and_stale_guards']=True
            client.save_asset_project(project,expected_revision=revision())
            saved_selections = client.selections()
            job = client.export_asset(output/'native-export',preset='standard',bit_depth=16,expected_revision=revision())
            client.wait_for_job(job['job_id'],timeout=120)
            expected = maps(output/'native-export')[1]
            assert len(expected)==9
            record()
            # Keep the ordinary Apply worker busy with exact authored opacity.
            # This exercises the visible cancellation control without a helper build
            # or a test-only gate in the normal application.
            cancellation_mesh=output/'cancellation-overdraw.obj'
            mesh_lines=mesh.read_text(encoding='ascii').splitlines(keepends=True)
            cancellation_mesh.write_text(''.join(line for line in mesh_lines if not line.startswith('f '))+
                ''.join(line for line in mesh_lines if line.startswith('f '))*400,encoding='ascii')
            client.import_asset(cancellation_mesh,resolution=(1024,1024))
            client.add_material_layer(1,'Opacity cancellation',dict(type='fill'),
                channels=dict(opacity=[1]*4),expected_revision=revision())
            if 'asset-selection-enable' not in client.view()['regions']:
                controls.click('asset-selection-section')
            controls.click('asset-selection-enable')
            select_area()
            before=revision()
            controls.click('asset-selection-apply')
            controls.click('asset-selection-cancel-preparation')
            controls.idle()
            assert revision()==before and not client.selections()['selections']
            evidence['native_cancel_preparing_selection_without_commit']=True
            record()
        finally:
            record()
            close_window(process)
    session = output/'headless-session.json'
    with (output/'headless.log').open('w',encoding='utf-8') as log:
        process = subprocess.Popen([str(exe),'serve','--headless','--project',str(project),
            '--workspace',str(output),'--session',str(session)],env=environment,
            stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client=Client(session)
            assert client.selections()['selections']==saved_selections['selections']
            job=client.export_asset(output/'reopened',preset='standard',bit_depth=16,expected_revision=client.project()['revision'])
            client.wait_for_job(job['job_id'],timeout=120)
            assert maps(output/'reopened')[1]==expected
            client.call('session.close',expected_revision=client.project()['revision'])
            process.wait(timeout=30)
        finally:
            if process.poll() is None:
                process.terminate(); process.wait(timeout=30)
    evidence['portable_saved_faces_and_nine_map_equality']=True
    evidence['state']='complete'; record()
    print(json.dumps(evidence,indent=2))


if __name__=='__main__':
    main()
