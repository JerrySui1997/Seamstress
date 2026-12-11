"""Object placement through the normal editor and actual CLI stream/call transports."""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time
import traceback
import zipfile

from PIL import Image

from native_asset_export import maps, transport
from native_asset_stabilization import NativeControls
from native_asset_workflow import Client, close_window, wait_until


def move_control(controls, region, dx, dy=0):
    left, top, right, bottom = controls.region(region)
    x, y = (left + right) / 2, (top + bottom) / 2
    handle = '-handle' in region
    if handle:
        # Put the previous input far away, then move and press in one frame.
        controls.client.send_input([dict(type='move', x=50, y=70)])
    else:
        controls.client.send_input([dict(type='move', x=x, y=y)])
    controls.consumed()
    controls.pointer(x, y, True)
    if handle:
        on_press = controls.region(region)
        assert on_press == [left, top, right, bottom], (region, [left, top, right, bottom], on_press)
    controls.client.send_input([dict(type='move', x=x + dx, y=y + dy)])
    controls.consumed()
    controls.pointer(x + dx, y + dy, False)
    controls.idle()


def export_maps(client, path):
    request = client.export_asset(path, preset='standard', resolution=(64, 64), bit_depth=16,
                                  expected_revision=client.project()['revision'])
    client.wait_for_job(request['job_id'], timeout=180)
    return maps(path)[1]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', required=True, type=Path)
    args = parser.parse_args()
    exe, output = args.executable.resolve(), args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    mesh, source, project = output/'panel.obj', output/'aligned-tile.png', output/'projection.twproj'
    mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n'
                    'vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n'
                    'f 1/1 2/2 3/3\nf 1/1 3/3 4/4\n', encoding='ascii')
    image = Image.new('RGBA', (32, 32), (220, 120, 80, 255))
    image.paste((72, 112, 175, 255), (0, 0, 14, 12))
    image.save(source)
    evidence = dict(state='in_progress', artist_approval='open',
                    binary_sha256=hashlib.sha256(exe.read_bytes()).hexdigest())
    started = time.monotonic()

    def record(stage):
        evidence.update(stage=stage, seconds=round(time.monotonic()-started, 2))
        (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')
        print(f'{evidence["seconds"]:.2f}s {stage}', flush=True)

    record('native-start')
    session = output/'native-session.json'
    with (output/'native.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(exe), '--workspace', str(output), '--session', str(session)],
            env=environment, stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            controls = NativeControls(client, output)
            client.set_view(window_size=[1400, 1000])
            client.import_asset(mesh, resolution=(64, 64))
            identity = client.capabilities()['session_id']
            assert 'twproj-v9' in client.capabilities()['supported_project_formats']

            def revision():
                return client.project()['revision']

            def operation(layer):
                return next(row['operation'] for row in client.material_layers(1)['layers']
                            if row['id'] == layer)

            def choose(mode):
                controls.click('asset-material-mapping')
                controls.click(f'asset-material-mapping-{mode}')

            def ready():
                controls.idle(timeout=180)
                client.wait_for_render(timeout=180)
                wait_until(lambda: client.view()['asset']['display_ready'], timeout=180)

            def apply():
                before = revision()
                controls.click('asset-material-apply')
                ready()
                assert revision() == before + 1

            resource = client.import_asset_image(source, expected_revision=revision(),
                session_id=identity, request_id='projection-fixture')['resource']
            layer = client.add_material_layer(1, 'Material placement', dict(type='projection',
                images=dict(base_color=resource, roughness=resource), offset=[0, 0], scale=[1, 1],
                rotation=0, repeat=True), channels=dict(base_color=[1]*4, roughness=[1]*4),
                expected_revision=revision(), session_id=identity, request_id='projection-layer')['selected_layer']
            ready()
            assert 'mapping' not in operation(layer)
            if not client.view()['asset']['mesh_view']:
                controls.click('asset-view-mesh')
            controls.click('asset-view-material')
            record('native-planar-draft')
            start = revision()
            choose(1)
            controls.click('asset-material-axis-z')
            assert revision() == start and 'mapping' not in operation(layer)
            apply()
            planar = copy.deepcopy(operation(layer))
            assert planar['mapping']['type'] == 'object_planar' and planar['mapping']['axis'] == 'z'
            original_maps = export_maps(client, output/'before-move')
            controls.capture('01-planar-placement.png')

            record('native-handles-history-and-recovery')
            start = revision()
            move_control(controls, 'asset-material-position-handle', 50, 25)
            move_control(controls, 'asset-material-tile-handle-0', 35)
            assert operation(layer) == planar and revision() == start
            apply()
            moved = copy.deepcopy(operation(layer))
            assert moved['mapping']['transform']['origin'] != planar['mapping']['transform']['origin']
            assert moved['mapping']['transform']['tile_size'][0] != planar['mapping']['transform']['tile_size'][0]
            moved_maps = export_maps(client, output/'after-move')
            assert {name.split('/')[-1] for name in moved_maps if moved_maps[name] != original_maps[name]} == {
                'base_color.png', 'roughness.png', 'metallic_smoothness.png'}
            client.undo(expected_revision=revision())
            assert operation(layer) == planar
            client.redo(expected_revision=revision())
            assert operation(layer) == moved
            before = revision()
            controls.click('asset-material-fit')
            move_control(controls, 'asset-material-tile-0', -160)
            controls.click('asset-material-apply')
            controls.idle()
            assert revision() == before and operation(layer) == moved
            controls.capture('02-invalid-tile.png')
            controls.click('asset-material-reset')
            choose(2)
            apply()
            triplanar = copy.deepcopy(operation(layer))
            assert triplanar['mapping']['type'] == 'triplanar'
            assert triplanar['mapping']['transform'] == moved['mapping']['transform']
            controls.capture('03-triplanar-placement.png')
            evidence['native_draft_handles_history_and_invalid_recovery'] = True

            record('native-independent-instance')
            second = client.add_material_layer(1, 'Independent placement', planar,
                channels=dict(base_color=[1]*4), expected_revision=revision(),
                session_id=identity, request_id='other-layer')['selected_layer']
            client.update_material_layer(1, second, enabled=False, expected_revision=revision(),
                session_id=identity, request_id='other-layer-disable')
            assert client.view()['asset']['selected_layer'] == second
            controls.click('asset-material-axis-y')
            apply()
            assert operation(layer) == triplanar and operation(second)['mapping']['axis'] == 'y'
            controls.click(f'asset-layer-{layer}')
            assert client.view()['asset']['selected_layer'] == layer
            evidence['independent_projection_instances'] = True

            record('cli-stream-call-guarded-edit')
            for kind in ('cli', 'call'):
                desired = copy.deepcopy(triplanar)
                desired['mapping']['blend_sharpness'] = 6 if kind == 'cli' else 8
                before = revision()
                params = dict(texture_set_id=1, layer_id=layer, operation=desired,
                              expected_revision=before, session_id=identity, request_id='projection-'+kind)
                result = transport(exe, session, environment, kind, params, method='asset.layer.update')
                assert revision() == before + 1 and operation(layer) == desired
                assert transport(exe, session, environment, kind, params, method='asset.layer.update') == result
                transport(exe, session, environment, kind, dict(params, request_id='stale-'+kind),
                          succeeds=False, method='asset.layer.update')
                assert revision() == before + 1 and operation(layer) == desired
            evidence['cli_stream_call_atomic_stale_rejection_and_receipt_replay'] = True
            client.save_asset_project(project, expected_revision=revision())
            ready()
            saved = copy.deepcopy(operation(layer))
            expected = export_maps(client, output/'native-export')
            assert len(expected) == 9
        except Exception:
            evidence['state'] = 'failed'
            record(evidence['stage'])
            (output/'failure.txt').write_text(traceback.format_exc(), encoding='utf-8')
            raise
        finally:
            close_window(process)

    record('portable-headless-reopen')
    with zipfile.ZipFile(project) as archive:
        assert json.loads(archive.read('manifest.json'))['version'] == 9
    source.rename(source.with_suffix('.withheld'))
    session = output/'headless-session.json'
    with (output/'headless.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(exe), 'serve', '--headless', '--workspace', str(output),
           '--session', str(session), '--project', str(project)], env=environment, stdout=log,
           stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists, timeout=180)
            client = Client(session)
            client.wait_for_render(timeout=180)
            actual = next(row['operation'] for row in client.material_layers(1)['layers'] if row['id'] == layer)
            assert actual == saved
            assert export_maps(client, output/'headless-export') == expected
            evidence['nine_png16_maps_equal_after_source_withheld'] = True
            evidence['state'] = 'complete'
            record('complete')
        except Exception:
            evidence['state'] = 'failed'
            record(evidence['stage'])
            (output/'failure.txt').write_text(traceback.format_exc(), encoding='utf-8')
            raise
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=15)


if __name__ == '__main__':
    main()
