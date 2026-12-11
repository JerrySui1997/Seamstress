"""Current-mesh maps through real Layer Properties and the same CLI stream/call session."""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import time
import traceback

from PIL import Image
from native_asset_workflow import Client, close_window, wait_until
from native_asset_stabilization import NativeControls
from native_asset_export import maps, transport
from texture_workshop import WorkshopError


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', required=True, type=Path)
    parser.add_argument('--project', type=Path)
    parser.add_argument('--texture-set', type=int, default=1)
    parser.add_argument('--resolution', type=int, choices=[64, 128, 256, 512, 1024], default=64)
    parser.add_argument('--ao-samples', type=int, choices=[8, 16, 32, 64, 128], default=32)
    parser.add_argument('--export-resolution', type=int, default=128)
    parser.add_argument('--quick-real', action='store_true', help='Reuse synthetic recovery/transport gates; prove this real mesh generation and reopen.')
    args = parser.parse_args()
    output, executable = args.output.resolve(), args.executable.resolve()
    output.mkdir(parents=True, exist_ok=False)
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), TEMP=str(output/'temp'),
                       TMP=str(output/'temp'), WGPU_BACKEND='dx12')
    (output/'temp').mkdir()
    mesh = output/'panel.obj'
    copied_project = output/'input.twproj'
    command = [str(executable), '--workspace', str(output), '--session', str(output/'session.json')]
    if args.project:
        shutil.copy2(args.project.resolve(), copied_project)
    else:
        mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n'
                        'v .3 .3 .04\nv .7 .3 .04\nv .7 .7 .04\nv .3 .7 .04\n'
                        'vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n'
                        'f 1/1 2/2 3/3\nf 1/1 3/3 4/4\n'
                        'usemtl occluder\nf 5/1 6/2 7/3\nf 5/1 7/3 8/4\n', encoding='ascii')
    Image.new('RGBA', (16, 16), (64, 64, 64, 255)).save(output/'ao.png')
    evidence = dict(state='in_progress', started=time.time(), artist_approval='open',
                    binary_sha256=hashlib.sha256(executable.read_bytes()).hexdigest(),
                    map_resolution=[args.resolution]*2, set=args.texture_set, ao_samples=args.ao_samples,
                    native_action_seconds={})
    if args.project:
        evidence['source_project_sha256'] = hashlib.sha256(args.project.read_bytes()).hexdigest()

    def record(stage):
        evidence['stage'] = stage
        (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')

    record('startup')
    session_file = output/'session.json'
    saved_project = output/'mesh-maps.twproj'
    with (output/'native.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen(command, env=environment, stdout=log, stderr=log,
                                   creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            def session_ready():
                if process.poll() is not None:
                    raise RuntimeError(f'Native host exited with code {process.returncode} before publishing a session')
                return session_file.exists()

            wait_until(session_ready)
            client = Client(session_file)
            session_id = client.capabilities()['session_id']
            serial = 0

            def revision():
                return client.project()['revision']

            def edit(method, **params):
                nonlocal serial
                serial += 1
                params.update(expected_revision=revision(), session_id=session_id,
                              request_id=f'mesh-map-{serial}')
                try:
                    return client.call(method, **params)
                except (TimeoutError, ConnectionError, WorkshopError) as error:
                    if isinstance(error, WorkshopError) and str(error) != 'Editor did not answer in time':
                        raise
                    return client.wait_for_preparation(params['request_id'], session_id=session_id,
                        timeout=900, original_method=method, original_parameters=params)

            client.set_view(window_size=[1400, 1000])
            if args.project:
                record('opening-copied-project')
                edit('project.open', path=str(copied_project))
            else:
                client.import_asset(mesh, resolution=(128, 128))
            controls = NativeControls(client, output)
            set_id = args.texture_set
            controls.click(f'asset-texture-set-{set_id}')
            assert client.view()['asset']['texture_set_id'] == set_id

            def draft():
                return client.view()['asset']['input']['mesh_maps']

            def layer():
                return next(item for item in client.material_layers(set_id)['layers'] if item['id'] == provider)

            def choose(name, option):
                controls.click(name)
                controls.click(option)
                controls.consumed()

            def inspection(kind):
                return edit('asset.mesh_map.inspect', texture_set_id=set_id, layer_id=provider,
                            kind=kind, preview=False)

            def save_provider():
                try:
                    client.call('project.save', path=str(saved_project), expected_revision=revision())
                except WorkshopError as error:
                    if str(error) != 'Editor did not answer in time':
                        raise
                    # The archive may still be writing after the bridge waiter
                    # expires. Observe its atomic publication instead of saving twice.
                    wait_until(saved_project.is_file, timeout=180)
                    evidence['save_completed_after_rpc_wait'] = True
                evidence['saved_project_sha256'] = hashlib.sha256(saved_project.read_bytes()).hexdigest()
                evidence['provider_layer_id'] = provider

            baseline_maps = None
            if not args.quick_real or args.project:
                record('before-map-output')
                request = client.export_asset(output/'before-map-export', preset='standard', bit_depth=16,
                    texture_sets=[set_id], resolution=[args.export_resolution]*2, expected_revision=revision())
                client.wait_for_job(request['job_id'], timeout=900)
                baseline_maps = maps(output/'before-map-export')[1]

            record('native-add-and-draft')
            before = revision()
            controls.click('asset-add-effect')
            controls.click('asset-add-mesh-maps')
            controls.idle()
            provider = client.view()['asset']['selected_layer']
            assert revision() == before+1, client.view()['asset']['input'].get('notice')
            assert layer()['operation']['type'] == 'mesh_maps'
            assert layer()['channels'] == {} and layer()['effects'] == []
            assert draft()['resolution'] == [1024, 1024]
            assert 'asset-layer-opacity' not in client.view()['regions']
            before = revision()
            choose('asset-mesh-map-resolution', f'asset-mesh-map-resolution-{args.resolution}')
            assert revision() == before and layer()['operation']['settings']['resolution'] == [1024, 1024]
            if args.ao_samples != 32:
                choose('asset-mesh-map-quality', f'asset-mesh-map-quality-{args.ao_samples}')
            controls.capture('01-unapplied-properties.png')
            record('generate-mesh-maps')
            start = time.monotonic()
            controls.click('asset-mesh-map-generate')
            controls.idle(timeout=900)
            evidence['native_action_seconds']['generate'] = time.monotonic()-start
            assert revision() == before+1, client.view()['asset']['input'].get('notice')
            source = layer()['operation']
            assert len(source['bindings']) == 4 and source['settings']['ao_samples'] == args.ao_samples
            if args.quick_real:
                record('save-committed-mesh-maps')
                save_provider()
                record('committed-and-saved-mesh-maps')
            evidence['mesh_hash'] = client.mesh()['mesh_hash']
            evidence['map_stats'] = {}
            for kind in ['ao', 'curvature', 'object_normal', 'position']:
                observed = inspection(kind)
                assert observed['resolution'] == [args.resolution]*2 and observed['covered_texels'] > 0
                evidence['map_stats'][kind] = {key: observed[key] for key in
                    ['resolution', 'covered_texels', 'minimum', 'maximum', 'resource']}
            assert all(value >= 0 for value in evidence['map_stats']['position']['minimum'])
            assert all(value <= 1 for value in evidence['map_stats']['position']['maximum'])
            controls.click('asset-mesh-map-inspect')
            controls.idle()
            wait_until(lambda: draft()['preview_ready'])
            controls.capture('02-generated-ao-properties.png')
            choose('asset-mesh-map-inspect-role', 'asset-mesh-map-inspect-role-object_normal')
            controls.click('asset-mesh-map-inspect')
            controls.idle()
            wait_until(lambda: draft()['preview_ready'])
            controls.capture('03-object-normal-properties.png')

            if args.quick_real:
                for kind in ['curvature', 'position']:
                    choose('asset-mesh-map-inspect-role', 'asset-mesh-map-inspect-role-'+kind)
                    controls.click('asset-mesh-map-inspect')
                    controls.idle(timeout=900)
                    wait_until(lambda: draft()['preview_ready'])
                    controls.capture(f'{kind}-properties.png')

            if not args.quick_real:
                record('native-cancel-and-recover')
                before = revision()
                original = copy.deepcopy(layer()['operation'])
                choose('asset-mesh-map-resolution', 'asset-mesh-map-resolution-1024')
                for role in ['curvature', 'object_normal', 'position']:
                    controls.click('asset-mesh-map-role-'+role)
                choose('asset-mesh-map-quality', 'asset-mesh-map-quality-128')
                controls.click('asset-mesh-map-generate')
                controls.click('asset-mesh-map-cancel')
                controls.idle(timeout=180)
                assert revision() == before and layer()['operation'] == original
                controls.click('asset-mesh-map-role-ao')
                controls.click('asset-mesh-map-generate')
                controls.idle()
                assert revision() == before and layer()['operation'] == original
                assert client.view()['asset']['input']['notice']
                controls.capture('04-invalid-action-recovery.png')
                for role in ['ao', 'curvature', 'object_normal', 'position']:
                    controls.click('asset-mesh-map-role-'+role)
                choose('asset-mesh-map-resolution', f'asset-mesh-map-resolution-{args.resolution}')
                choose('asset-mesh-map-quality', f'asset-mesh-map-quality-{args.ao_samples}')

                record('native-import-and-history')
                choose('asset-mesh-map-inspect-role', 'asset-mesh-map-inspect-role-ao')
                controls.click('asset-mesh-map-path')
                client.send_input([dict(type='text', text='ao.png')])
                controls.consumed()
                controls.click('asset-mesh-map-import')
                controls.idle()
                assert revision() == before+1
                imported = inspection('ao')
                assert imported['resolution'] == [16, 16]
                assert abs(imported['minimum'][0]-64/255) < 1e-6
                client.call('history.undo', expected_revision=revision())
                assert layer()['operation'] == original
                client.call('history.redo', expected_revision=revision())
                assert inspection('ao')['resource'] == imported['resource']
                controls.click('asset-mesh-map-inspect')
                controls.idle()
                wait_until(lambda: draft()['preview_ready'])
                controls.capture('05-imported-map-properties.png')
                info = client.mesh()
                original_provider = copy.deepcopy(layer()['operation'])
                for kind in ['cli', 'call']:
                    serial += 1
                    params = dict(texture_set_id=set_id, layer_id=provider, kind='ao', preview=False,
                                  expected_revision=revision(), session_id=session_id,
                                  request_id='map-inspect-'+kind)
                    result = transport(executable, session_file, environment, kind, params,
                                       method='asset.mesh_map.inspect')
                    assert result['resource'] == imported['resource'] and 'preview' not in result
                    secondary = edit('asset.layer.add', texture_set_id=set_id,
                                     name='Independent '+kind+' maps', operation=dict(type='mesh_maps'))['selected_layer']
                    serial += 1
                    generated = dict(texture_set_id=set_id, layer_id=secondary, expected_revision=revision(),
                                     session_id=session_id, request_id='map-generate-'+kind,
                                     settings=dict(resolution=[64, 64], roles=['ao'], ao_distance=.05,
                                                   ao_samples=8, selection=None))
                    transport(executable, session_file, environment, kind, generated,
                              method='asset.mesh_map.generate')
                    source = dict(mesh_hash=info['mesh_hash'], bounds_min=info['bounds'][0],
                                  bounds_max=info['bounds'][1], encoding='unorm', curvature_scale=1.)
                    declared = dict(texture_set_id=set_id, layer_id=secondary, kind='ao', path='ao.png',
                                    source=source, expected_revision=revision(), session_id=session_id,
                                    request_id='map-import-'+kind)
                    transport(executable, session_file, environment, kind, declared,
                              method='asset.mesh_map.import')
                    assert layer()['operation'] == original_provider
                    stale = dict(generated, expected_revision=generated['expected_revision'],
                                 request_id='map-stale-'+kind)
                    snapshot = copy.deepcopy(client.project())
                    transport(executable, session_file, environment, kind, stale, succeeds=False,
                              method='asset.mesh_map.generate')
                    assert client.project() == snapshot
                controls.click(f'asset-layer-{provider}')
                evidence['native_cancel_invalid_recovery_import_history_cli_stream_call'] = True

            record('save-and-output-scale')
            stored = copy.deepcopy(layer()['operation'])
            request = client.export_asset(output/'native-export', preset='standard', bit_depth=16,
                texture_sets=[set_id], resolution=[args.export_resolution]*2, expected_revision=revision())
            client.wait_for_job(request['job_id'], timeout=900)
            manifest, expected_maps = maps(output/'native-export')
            assert expected_maps and all(entry['resolution'] == [args.export_resolution]*2
                                         for entry in manifest['materials'])
            evidence['export_resolution'] = [args.export_resolution]*2
            if baseline_maps is not None:
                assert expected_maps == baseline_maps, 'Geometry providers must add no beauty/PBR contribution'
                evidence['map_providers_do_not_change_beauty'] = True
            assert all(binding['resolution'] == [args.resolution]*2 for role, binding in
                       stored['bindings'].items() if args.quick_real or role != 'ao')
            if not args.quick_real:
                save_provider()
            controls.capture('06-saved-map-provider.png')
        except Exception:
            evidence['state'] = 'failed'
            evidence['failed_at'] = evidence['stage']
            (output/'failure.txt').write_text(traceback.format_exc(), encoding='utf-8')
            raise
        finally:
            record('failed' if evidence['state'] == 'failed' else 'native-ended')
            close_window(process)

    if mesh.exists():
        mesh.rename(mesh.with_suffix('.obj.held'))
    (output/'ao.png').rename(output/'ao.png.held')
    if copied_project.exists():
        copied_project.rename(output/'input.twproj.held')
    reopened_session = output/'reopened-session.json'
    record('headless-reopen-and-output')
    with (output/'reopened.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(executable), 'serve', '--headless', '--project', str(saved_project),
            '--workspace', str(output), '--session', str(reopened_session)], env=environment,
            stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(reopened_session.exists)
            client = Client(reopened_session)
            assert next(item for item in client.material_layers(set_id)['layers'] if item['id'] == provider)['operation'] == stored
            request = client.export_asset(output/'reopened-export', preset='standard', bit_depth=16,
                texture_sets=[set_id], resolution=[args.export_resolution]*2, expected_revision=client.project()['revision'])
            client.wait_for_job(request['job_id'], timeout=900)
            assert maps(output/'reopened-export')[1] == expected_maps
            client.call('session.close', expected_revision=client.project()['revision'])
            process.wait(timeout=30)
            if args.project:
                assert hashlib.sha256(args.project.read_bytes()).hexdigest() == evidence['source_project_sha256']
                evidence['source_project_unchanged'] = True
        except Exception:
            evidence['state'] = 'failed'
            (output/'failure.txt').write_text(traceback.format_exc(), encoding='utf-8')
            record('headless-reopen-failed')
            raise
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=30)
    evidence.update(state='complete', source_independent_reopen_export_equality=True,
                    seconds=time.time()-evidence['started'])
    record('complete')
    print(json.dumps(evidence, indent=2))


if __name__ == '__main__':
    main()
