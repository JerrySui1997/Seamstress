"""B12/B13 native and real CLI stream/call acceptance; reuse the normal app in place."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time
import zipfile
from PIL import Image
from native_asset_workflow import Client, close_window, wait_until
from native_asset_stabilization import NativeControls
from cli_transport import request


def run_transport(executable, session, environment, transport, arguments):
    response = request(executable, session, "paint.stroke", arguments, env=environment, style=transport)
    assert response["ok"], response


def reopen(executable, output, environment, project, layer, strokes, evidence):
    session = output/'reopen-session.json'
    with (output/'reopen.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(executable), 'serve', '--headless', '--workspace',
                                   str(output), '--session', str(session), '--project', str(project)],
                                  env=environment, stdout=log, stderr=log,
                                  creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            revision = lambda: client.project()['revision']
            client.wait_for_render(timeout=120)
            assert client.paint_strokes(1, layer, limit=100)['strokes'] == strokes
            assert client.brush_tool(1, layer)['sampling'] == dict(blur_radius_texels=4.0, smudge_pull=0.5)
            times = {}
            for transport in ('cli', 'call'):
                for mode in ('blur', 'smudge', 'clone_below'):
                    stroke = dict(evaluator_version=2, reference_resolution=[64, 32], mode=mode,
                                  brush=dict(strokes[0]['brush'], radius=3, hardness=1, flow=1, opacity=1,
                                             channels=dict(base_color=[1, 1, 1, 1])),
                                  path=dict(space='uv', points=[[0.3, 0.5, 1], [0.7, 0.5, 1]]),
                                  clone_offset=[-0.1, 0],
                                  sampling=dict(settings=dict(blur_radius_texels=2, smudge_pull=0.8)))
                    arguments = dict(texture_set_id=1, layer_id=layer, stroke=stroke,
                                     expected_revision=revision(), session_id=client.capabilities()['session_id'],
                                     request_id=f'{transport}-{mode}')
                    started = time.monotonic()
                    run_transport(executable, session, environment, transport, arguments)
                    times[f'{transport}-{mode}'] = round(time.monotonic()-started, 3)
                    actual = client.paint_strokes(1, layer, limit=100)['strokes']
                    assert len(actual) == len(strokes)+1 and actual[-1]['sampling']['capture']
                    assert actual[-1]['mode'] == mode
                    client.call('history.undo', expected_revision=revision())
                    assert client.paint_strokes(1, layer, limit=100)['strokes'] == strokes
            evidence['transport_seconds'] = times
            receipt = client.export_asset(output/'reopen-export', bit_depth=16)
            client.wait_for_job(receipt['job_id'], timeout=120)
            names = sorted(p.name for p in (output/'export/set_1').glob('*.png'))
            assert len(names) == 9
            for name in names:
                left = (output/'export/set_1'/name).read_bytes()
                assert left[24] == 16 and tuple(int.from_bytes(left[i:i+4], 'big') for i in (16, 20)) == (64, 32)
                assert left == (output/'reopen-export/set_1'/name).read_bytes(), name
            evidence['portable_strokes_and_nine_png16_maps_equal'] = True
            client.call('session.close', expected_revision=revision())
            process.wait(timeout=20)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', type=Path, required=True)
    parser.add_argument('--reopen-only', action='store_true')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=args.reopen_only)
    executable = args.executable.resolve()
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    project = output/'sampling.twproj'
    evidence = dict(binary_sha256=hashlib.sha256(executable.read_bytes()).hexdigest(),
                    artist_approval='open', configuration='normal native Workbench; authenticated native input')
    if args.reopen_only:
        evidence = json.loads((output/'native-evidence.json').read_text(encoding='utf-8'))
        with zipfile.ZipFile(project) as archive:
            document = json.loads(archive.read('manifest.json'))['document']
        target = next(l for l in document['asset']['texture_sets'][0]['layers'] if l['operation']['type'] == 'paint')
        layer, strokes = target['id'], target['operation']['strokes']
    else:
        mesh = output/'panel.obj'
        mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n', encoding='ascii')
        image = Image.new('RGBA', (64, 32), (0, 0, 0, 255))
        image.paste((255, 255, 255, 255), (32, 0, 64, 32))
        image.save(output/'split.png')
        session = output/'native-session.json'
        with (output/'native.log').open('w', encoding='utf-8') as log:
            process = subprocess.Popen([str(executable), '--workspace', str(output), '--session', str(session)],
                                      env=environment, stdout=log, stderr=log)
            try:
                wait_until(session.exists)
                client = Client(session)
                revision = lambda: client.project()['revision']
                client.set_view(window_size=[1400, 1000])
                client.import_asset(mesh, resolution=(64, 32))
                source = client.call('asset.image.import', path=str(output/'split.png'), expected_revision=revision())['resource']
                client.add_material_layer(1, 'Split source', dict(type='projection', images=dict(base_color=source),
                                          offset=[0, 0], scale=[1, 1], rotation=0, repeat=False),
                                          channels=dict(base_color=[1, 1, 1, 1]), expected_revision=revision())
                controls = NativeControls(client, output)
                controls.click('asset-add-effect')
                controls.click('asset-add-paint')
                controls.click('asset-view-uv')
                controls.idle()
                layer = client.view()['asset']['selected_layer']
                controls.click('asset-brush-mode-blur')
                controls.click('asset-sampling-blur-radius', 0.3)
                assert client.brush_tool(1, layer)['sampling']['blur_radius_texels'] != 4
                controls.drag('asset-uv-canvas', [(0.47, 0.5), (0.53, 0.5)])
                strokes = client.paint_strokes(1, layer, limit=100)['strokes']
                assert strokes[-1]['mode'] == 'blur' and strokes[-1]['sampling']['capture']
                controls.capture('01-blur.png')
                controls.click('asset-brush-mode-smudge')
                controls.click('asset-sampling-smudge-pull', 0.25)
                assert client.brush_tool(1, layer)['sampling']['smudge_pull'] != 0.5
                controls.drag('asset-uv-canvas', [(0.25, 0.45), (0.4, 0.45), (0.6, 0.45), (0.75, 0.45)])
                strokes = client.paint_strokes(1, layer, limit=100)['strokes']
                assert strokes[-1]['mode'] == 'smudge' and len(strokes[-1]['sampling']['knots']) >= 2
                controls.capture('02-smudge.png')
                controls.click('asset-paint-mask')
                before = revision()
                controls.drag('asset-uv-canvas', [(0.35, 0.4), (0.65, 0.4)])
                assert revision() == before
                controls.capture('03-mask-recovery.png')
                controls.click('asset-paint-mask')
                controls.click('asset-brush-mode-clone-below')
                controls.drag('asset-uv-canvas', [(0.35, 0.55), (0.65, 0.55)])
                strokes = client.paint_strokes(1, layer, limit=100)['strokes']
                assert strokes[-1]['mode'] == 'clone_below'
                controls.capture('04-clone-below.png')
                controls.click('asset-paint-mask')
                controls.drag('asset-uv-canvas', [(0.4, 0.65), (0.6, 0.65)])
                assert client.paint_strokes(1, layer, limit=100)['strokes'] == strokes
                controls.click('asset-paint-mask')
                controls.click('asset-view-mesh')
                controls.drag('asset-mesh-canvas', [(0.4, 0.5), (0.6, 0.5)])
                strokes = client.paint_strokes(1, layer, limit=100)['strokes']
                assert strokes[-1]['path']['space'].startswith('surface')
                controls.capture('05-3d-clone.png')
                controls.click('asset-brush-mode-smudge')
                controls.click('asset-brush-stabilization')
                controls.click('asset-brush-stabilization-lazy')
                controls.drag('asset-mesh-canvas', [(0.4, 0.55), (0.5, 0.55), (0.6, 0.55)])
                strokes = client.paint_strokes(1, layer, limit=100)['strokes']
                assert strokes[-1]['path']['space'] == 'surface_stabilized'
                assert strokes[-1]['sampling']['knots']
                controls.capture('06-stabilized-3d-smudge.png')
                client.call('history.undo', expected_revision=revision())
                assert len(client.paint_strokes(1, layer, limit=100)['strokes']) == len(strokes)-1
                client.call('history.redo', expected_revision=revision())
                assert client.paint_strokes(1, layer, limit=100)['strokes'] == strokes
                client.save_project(project)
                receipt = client.export_asset(output/'export', bit_depth=16)
                client.wait_for_job(receipt['job_id'], timeout=120)
                evidence['native_modes'] = [s['mode'] for s in strokes]
                evidence['mask_rejection_and_undo_redo'] = True
                (output/'native-evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')
                close_window(process)
            finally:
                if process.poll() is None:
                    process.terminate()
                    process.wait(timeout=10)
    reopen(executable, output, environment, project, layer, strokes, evidence)
    (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')


if __name__ == '__main__':
    main()
