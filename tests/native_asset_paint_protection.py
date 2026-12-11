"""M01/M04/M05 completed-family acceptance using the normal editor executable.

Fixture setup uses the SDK; tested controls use ordinary egui pointer input.
No executable copies, test-only gates or real user profiles are used.
"""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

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
    mesh = output/'quad-grid.obj'
    vertices = [(x, y) for y in (-1, 0, 1) for x in (-1, 0, 1)]
    mesh.write_text(''.join(f'v {x} {y} 0\n' for x, y in vertices)
        + ''.join(f'vt {(x+1)/2} {(y+1)/2}\n' for x, y in vertices)
        + ''.join('f '+' '.join(f'{i}/{i}' for i in face)+'\n'
                  for face in ((1,2,5,4),(2,3,6,5),(4,5,8,7),(5,6,9,8))), encoding='ascii')
    project = output/'protected.twproj'
    evidence = dict(state='in_progress', binary_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
                    artist_approval='open', physical_tablet='open', started=time.time())
    def record():
        (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')
    record()
    session = output/'native-session.json'
    with (output/'native.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(exe),'--workspace',str(output),'--session',str(session)],
            env=environment, stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            assert 'twproj-v6' in client.capabilities()['supported_project_formats']
            client.set_view(window_size=[1400,1000])
            client.import_asset(mesh, resolution=(32,32))
            assert client.mesh()['source_polygon_count'] == 4
            assert client.capabilities()['project_format']=='twproj-v6'
            controls = NativeControls(client, output)
            def revision(): return client.project()['revision']
            def layers(): return client.material_layers(1)['layers']
            def ready():
                client.wait_for_render(timeout=120)
                wait_until(lambda: client.view()['asset']['display_ready'], timeout=120)
            def export(folder, bits=16):
                request = client.export_asset(output/folder, preset='standard', bit_depth=bits,
                                              expected_revision=revision())
                client.wait_for_job(request['job_id'], timeout=120)
                return maps(output/folder)
            client.add_material_layer(1,'Blue foundation',dict(type='fill'),
                channels=dict(base_color=[.02,.05,.4,1]), expected_revision=revision())
            independent = copy.deepcopy(layers()[0])
            controls.click('asset-add-effect'); controls.click('asset-add-paint'); controls.idle()
            layer = client.view()['asset']['selected_layer']
            def tool(): return client.brush_tool(1,layer)
            def strokes(): return client.paint_strokes(1,layer,limit=100)['strokes']
            settings = copy.deepcopy(tool()['settings'])
            settings['brush'].update(radius=4,hardness=1,channels=dict(base_color=[1,1,1,1]))
            client.set_brush_tool(1,layer,settings,expected_revision=revision(),
                                  expected_tool_generation=tool()['tool_generation'])
            left = client.create_selection('Left quads',client.mesh()['mesh_hash'],
                                            triangles=[0,1,4,5])['selection_id']
            permanent = copy.deepcopy(layers()[-1]['mask'])
            before = revision()
            controls.click('asset-quick-mask-selection')
            controls.click(f'asset-quick-mask-selection-{left}')
            controls.click('asset-quick-mask-enabled')
            assert tool()['quick_mask']['enabled'] and revision()==before
            controls.click('asset-view-uv')
            controls.drag('asset-uv-canvas',[(.2,.5),(.8,.5)])
            protected = copy.deepcopy(strokes()[0])
            assert protected['protection']['triangles']==[0,1,4,5], protected
            assert protected['evaluator_version']==2 and layers()[-1]['mask']==permanent
            manifest, _ = export('quick-mask-pixels',8)
            entry = manifest['materials'][0]
            image = Image.open(output/'quick-mask-pixels'/entry['directory']/'base_color.png').convert('RGB')
            white = lambda pixel: min(pixel)>220
            counts = [sum(white(image.getpixel((x,y))) for x in range(a,b) for y in range(32))
                      for a,b in ((0,16),(16,32))]
            assert counts[0]>10 and counts[1]==0, counts
            controls.region('asset-quick-mask-clear'); controls.capture('01-quick-mask.png')
            before = revision()
            controls.click('asset-quick-mask-clear')
            assert revision()==before and not tool()['quick_mask']['enabled']
            controls.drag('asset-uv-canvas',[(.7,.3),(.8,.3)])
            assert 'protection' not in strokes()[-1] and strokes()[0]==protected
            client.undo(expected_revision=revision()); assert strokes()==[protected]
            client.redo(expected_revision=revision()); assert len(strokes())==2
            assert layers()[0]==independent and layers()[-1]['mask']==permanent
            evidence['native_quick_mask_snapshot_clear_history_and_pixels']=counts
            record()

            mask_path=output/'half-mask.png'
            bitmap=Image.new('L',(32,32),0); bitmap.paste(255,(0,0,16,32)); bitmap.save(mask_path)
            resource=client.import_asset_image(mask_path,expected_revision=revision(),
                session_id=client.capabilities()['session_id'],request_id='native-bitmap-import')['resource']
            before=revision()
            controls.click('asset-quick-mask-image')
            controls.click(f'asset-quick-mask-image-{resource}')
            controls.click('asset-quick-mask-enabled'); controls.click('asset-quick-mask-inverted')
            assert revision()==before
            controls.drag('asset-uv-canvas',[(.2,.8),(.8,.8)])
            capture=strokes()[-1]['protection']
            assert capture['image']==resource and capture['inverted'] and capture['triangles'] is None
            controls.click('asset-quick-mask-clear')
            assert strokes()[-1]['protection']==capture and layers()[-1]['mask']==permanent
            evidence['native_bitmap_choice_inversion_and_clear_snapshot']=True
            record()

            controls.click('asset-exclusion-section')
            controls.click('asset-exclusion-parts'); controls.click('asset-exclusion-part-0')
            # Close the multi-select popup through the same button.
            controls.click('asset-exclusion-parts')
            assert tool()['quick_mask']['excluded_parts']==[0]
            controls.drag('asset-uv-canvas',[(.3,.7),(.7,.7)])
            assert strokes()[-1]['protection']['excluded_parts']==[0]
            controls.click('asset-view-mesh'); ready()
            before, count = revision(), len(strokes())
            controls.click('asset-exclusion-hide'); ready()
            assert client.view()['asset']['view']['hidden_parts']==[0]
            controls.region('asset-exclusion-hide'); controls.capture('02-hidden-geometry.png')
            controls.drag('asset-mesh-canvas',[(.4,.5),(.6,.5)])
            assert revision()==before and len(strokes())==count
            controls.click('asset-exclusion-restore'); ready()
            assert not tool()['quick_mask']['excluded_parts']
            assert not client.view()['asset']['view'].get('hidden_parts',[])
            assert revision()==before
            evidence['native_exclusion_captured_hidden_unpickable_and_restored']=True
            record()

            controls.click('asset-selection-section'); controls.click('asset-selection-enable')
            controls.click('asset-selection-polygon-loop')
            ready(); before=revision()
            controls.drag('asset-mesh-canvas',[(.01,.01)])
            controls.click('asset-selection-apply'); controls.idle()
            assert revision()==before
            assert 'No selectable faces' in client.view()['asset']['input']['notice']
            evidence['native_empty_loop_rejection']=True
            loop_faces=[]
            for direction in (0,1):
                controls.click(f'asset-selection-loop-direction-{direction}')
                ready(); before=revision()
                controls.drag('asset-mesh-canvas',[(.45,.55)])
                assert client.view()['asset']['input']['screen_selection']['ready']
                assert 'No selectable faces' not in client.view()['asset']['input']['notice']
                assert revision()==before
                controls.region('asset-selection-apply')
                controls.capture(f'03-loop-{direction}-draft.png')
                controls.click('asset-selection-apply'); controls.idle()
                assert revision()==before+1, client.view()['asset']['input']['notice']
                selected=client.selections()['selections'][-1]['id']
                faces=client.selection(selected)['triangles']
                assert len(faces)==4, faces
                loop_faces.append(faces)
                assert layers()[-1]['mask']==dict(permanent,selection=selected)
                client.undo(expected_revision=revision())
                assert layers()[-1]['mask']==permanent and layers()[0]==independent
            assert len(set(loop_faces[0]) & set(loop_faces[1]))==2, loop_faces
            controls.click('asset-selection-cancel')
            evidence['native_polygon_loop_directions_one_undo_preserved_mask']=loop_faces
            record()

            stroke=dict(evaluator_version=2,reference_resolution=[32,32],mode='paint',
                        brush=settings['brush'],path=dict(space='uv',points=[[.25,.2,1]]))
            session_id=client.capabilities()['session_id']
            for kind in ('cli','call'):
                loop=transport(exe,session,environment,kind,dict(name=kind+' loop',
                    mesh_hash=client.mesh()['mesh_hash'],polygon_loop=dict(triangle=0,direction=1),
                    expected_revision=revision(),session_id=session_id,request_id='loop-'+kind),
                    method='selection.create')
                faces=client.selection(loop['selection_id'])['triangles']
                assert len(faces)==4 and 0 in faces, faces
                before=revision()
                params=dict(texture_set_id=1,layer_id=layer,expected_revision=before,
                    session_id=session_id,request_id='compact-'+kind,stroke=stroke,
                    protection_settings=dict(enabled=True,selection=left))
                transport(exe,session,environment,kind,params,method='paint.stroke')
                assert revision()==before+1 and strokes()[-1]['protection']['triangles']==[0,1,4,5]
                transport(exe,session,environment,kind,params,method='paint.stroke')
                assert revision()==before+1
                transport(exe,session,environment,kind,
                    dict(params,request_id='stale-'+kind,expected_revision=before-1),False,method='paint.stroke')
                assert revision()==before+1 and not tool()['quick_mask']['enabled']
            evidence['cli_stream_call_polygon_loops_compact_capture_receipts_stale_rejection_draft_isolation']=True
            client.save_asset_project(project,expected_revision=revision())
            saved_strokes=copy.deepcopy(strokes())
            expected=export('native-export')[1]
            assert len(expected)==9
            record()
        except Exception:
            if 'client' in locals():
                evidence['failure_notice']=client.view()['asset']['input']['notice']
                controls.capture('failure.png')
            raise
        finally:
            record(); close_window(process)
    mesh.rename(output/'quad-grid.obj.held')
    mask_path.rename(output/'half-mask.png.held')
    assert not mesh.exists() and not mask_path.exists()
    session=output/'headless-session.json'
    with (output/'headless.log').open('w',encoding='utf-8') as log:
        process=subprocess.Popen([str(exe),'serve','--headless','--project',str(project),
            '--workspace',str(output),'--session',str(session)],env=environment,
            stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists); client=Client(session)
            assert client.mesh()['source_polygon_count']==4
            assert client.paint_strokes(1,layer,limit=100)['strokes']==saved_strokes
            assert export('reopened')[1]==expected
            client.call('session.close',expected_revision=revision()); process.wait(timeout=30)
        finally:
            if process.poll() is None:
                process.terminate(); process.wait(timeout=30)
    evidence.update(state='complete',portable_protection_and_nine_map_equality=True,
                    seconds=time.time()-evidence['started'])
    record(); print(json.dumps(evidence,indent=2))


if __name__=='__main__':
    main()
