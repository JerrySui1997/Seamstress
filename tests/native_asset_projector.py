"""B10/B11 normal-app checkpoint, reusing the executable in place.

Imports use the shared API; placement, paint and recovery use native controls.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from PIL import Image
from native_asset_workflow import Client, close_window, wait_until
from native_asset_stabilization import NativeControls
from cli_transport import request as cli_request


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', required=True, type=Path)
    parser.add_argument('--reopen-only', action='store_true', help='Reuse the saved native project and exports for transport/reopen verification.')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=args.reopen_only)
    executable = args.executable.resolve()
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    if args.reopen_only:
        import zipfile
        project=output/'projector.twproj'
        with zipfile.ZipFile(project) as archive:
            document=json.loads(archive.read('manifest.json'))['document']
        layer=next(layer for layer in document['asset']['texture_sets'][0]['layers'] if layer['operation']['type']=='paint')
        evidence=dict(binary_sha256=hashlib.sha256(executable.read_bytes()).hexdigest(),
                      native_evidence='Native assertions and captures from the preceding run; reopen/transport rerun independently.',
                      artist_approval='open',export_maps=sorted(p.name for p in (output/'export/set_1').glob('*.png')))
        verify_reopened(executable,output,environment,project,layer['id'],layer['operation']['strokes'],evidence)
        (output/'evidence.json').write_text(json.dumps(evidence,indent=2),encoding='utf-8')
        return
    session = output/'native-session.json'
    mesh = output/'panel.obj'
    mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n'
                    'vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n', encoding='ascii')
    source = output/'colour.png'
    stencil = output/'stencil.png'
    Image.new('RGBA', (16,16), (210,70,20,255)).save(source)
    image = Image.new('RGBA', (16,16), (0,0,0,255))
    image.paste((255,255,255,255), (8,0,16,16))
    image.save(stencil)
    evidence = dict(binary_sha256=hashlib.sha256(executable.read_bytes()).hexdigest(),
                    configuration='normal native Workbench; API image import', artist_approval='open')
    with (output/'native.log').open('w',encoding='utf-8') as log:
        process = subprocess.Popen([str(executable),'--workspace',str(output),'--session',str(session)],
                                   env=environment,stdout=log,stderr=log)
        try:
            wait_until(session.exists)
            client = Client(session)
            client.set_view(window_size=[1400,1000])
            client.import_asset(mesh,resolution=(128,128))
            client.wait_for_render(timeout=120)
            controls = NativeControls(client,output)
            controls.click('asset-add-effect')
            controls.click('asset-add-paint')
            controls.idle()
            layer = client.view()['asset']['selected_layer']
            def revision(): return client.project()['revision']
            color = client.call('asset.image.import',path=str(source),expected_revision=revision())['resource']
            mask = client.call('asset.image.import',path=str(stencil),expected_revision=revision())['resource']
            tool = client.brush_tool(1,layer)
            settings = dict(enabled=True,images=dict(base_color=color),stencil=dict(image=mask),scale=[0.7,0.7],offset=[0.1,0])
            client.set_brush_projector(1,layer,settings,expected_revision=revision(),expected_tool_generation=tool['tool_generation'])
            # Open via the normal header if its previous Off draft kept it closed.
            if 'asset-projector-rotation' not in client.view()['regions']:
                controls.click('asset-projector-header')
            controls.region('asset-projector-rotation')
            controls.capture('01-projector-controls.png')
            controls.click('asset-projector-reset')
            reset = client.brush_tool(1,layer)['projector']
            assert reset['offset']==[0,0] and reset['scale']==[1,1]
            controls.drag('asset-mesh-canvas',[(0.35,0.5),(0.5,0.5),(0.65,0.5)])
            strokes = client.paint_strokes(1,layer,limit=100)['strokes']
            assert strokes and all(s['evaluator_version']==2 and s['projector']['settings']==reset for s in strokes)
            client.wait_for_render(timeout=120)
            samples = [client.sample_material(1,[x,y])['channels']['base_color']
                       for x in (0.3,0.4,0.5,0.6,0.7) for y in (0.45,0.5,0.55)]
            assert any(color[0]>color[2]+0.1 for color in samples),samples
            evidence['projected_colour_samples'] = samples
            controls.click('asset-brush-stabilization')
            controls.click('asset-brush-stabilization-lazy')
            controls.drag('asset-mesh-canvas',[(0.4,0.55),(0.5,0.55),(0.6,0.55)])
            strokes = client.paint_strokes(1,layer,limit=100)['strokes']
            assert strokes[-1]['path']['space']=='surface_stabilized' and strokes[-1]['projector']['settings']==reset
            evidence['captured_strokes'] = len(strokes)
            request = dict(id='projector-schema',method='capabilities.schema',params=dict(command='paint.projector.set'))
            result = subprocess.run([str(executable),'agent','stream','--session',str(session)],
                                    input=json.dumps(request)+'\n',text=True,capture_output=True,timeout=30)
            assert result.returncode==0,result.stderr
            evidence['cli_schema'] = json.loads(result.stdout)
            current = client.brush_tool(1,layer)
            response = cli_request(executable, session, "paint.projector.set", dict(
                texture_set_id=1, layer_id=layer, settings=current["projector"],
                expected_revision=revision(), expected_tool_generation=current["tool_generation"]),
                env=environment, timeout=30)
            assert response["ok"], response
            evidence["cli_call_draft"] = response["result"]
            controls.click('asset-view-uv')
            before = len(strokes)
            controls.drag('asset-uv-canvas',[(0.3,0.4),(0.6,0.4)])
            assert len(client.paint_strokes(1,layer,limit=100)['strokes'])==before
            controls.click('asset-projector-enabled')
            controls.drag('asset-uv-canvas',[(0.3,0.4),(0.6,0.4)])
            all_strokes = client.paint_strokes(1,layer,limit=100)['strokes']
            assert len(all_strokes)>before and 'projector' not in all_strokes[-1]
            assert all_strokes[:before]==strokes
            project = output/'projector.twproj'
            client.save_project(project)
            client.wait_for_render(timeout=120)
            export = client.export_asset(output/'export',resolution=(128,128),bit_depth=16)
            client.wait_for_job(export['job_id'],timeout=120)
            evidence['export_maps'] = sorted(p.name for p in (output/'export/set_1').glob('*.png'))
            assert len(evidence['export_maps'])==9
            controls.capture('02-uv-recovery.png')
            evidence['uv_recovery'] = True
            close_window(process)
            process.wait(timeout=20)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
    verify_reopened(executable,output,environment,project,layer,all_strokes,evidence)
    (output/'evidence.json').write_text(json.dumps(evidence,indent=2),encoding='utf-8')


def verify_reopened(executable,output,environment,project,layer,all_strokes,evidence):
    headless = output/'headless-reopen-session.json'
    if headless.exists():
        raise FileExistsError(headless)
    with (output/'headless.log').open('w',encoding='utf-8') as log:
        process = subprocess.Popen([str(executable),'serve','--headless','--workspace',str(output),
                                    '--session',str(headless),'--project',str(project)],
                                   env=environment,stdout=log,stderr=log)
        try:
            wait_until(headless.exists)
            client = Client(headless)
            def revision(): return client.project()['revision']
            client.wait_for_render(timeout=120)
            assert client.paint_strokes(1,layer,limit=100)['strokes']==all_strokes
            assert not client.brush_tool(1,layer)['projector']['enabled']
            # Authored projected strokes travel unchanged through both real agent transports.
            for transport in ('cli','call'):
                arguments=dict(texture_set_id=1,layer_id=layer,stroke=all_strokes[0],expected_revision=revision(),
                               session_id=client.capabilities()['session_id'],request_id='projector-copy-'+transport)
                response = cli_request(executable, headless, "paint.stroke", arguments,
                                       env=environment, style=transport, timeout=60)
                assert response["ok"], response
                returned=client.paint_strokes(1,layer,limit=100)['strokes']
                assert len(returned)==len(all_strokes)+1 and returned[-1]==all_strokes[0]
                client.call('history.undo',expected_revision=revision())
                assert client.paint_strokes(1,layer,limit=100)['strokes']==all_strokes
            evidence['cli_stream_call_projected_stroke_and_undo']=True
            client.wait_for_render(timeout=120)
            export = client.export_asset(output/'headless-export',resolution=(128,128),bit_depth=16)
            client.wait_for_job(export['job_id'],timeout=120)
            for name in evidence['export_maps']:
                assert (output/'export/set_1'/name).read_bytes()==(output/'headless-export/set_1'/name).read_bytes(),name
            evidence['portable_capture_and_exports_equal'] = True
            client.call('session.close',expected_revision=client.project()['revision'])
            process.wait(timeout=20)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)


if __name__=='__main__':
    main()
