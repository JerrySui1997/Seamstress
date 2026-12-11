"""D10: normal native Export controls, CLI stream/call jobs and portable replay."""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import subprocess
import traceback

from native_asset_workflow import Client, close_window, wait_until
from native_asset_stabilization import NativeControls
from cli_transport import request


def transport(exe, session, environment, kind, params, succeeds=True, method='asset.export'):
    response = request(exe, session, method, params, env=environment, style=kind)
    assert response["ok"] == succeeds, response
    return response.get("result")


def maps(path):
    manifest = json.loads((path/'texture-workshop.json').read_text(encoding='utf-8'))
    hashes = {}
    for entry in manifest['materials']:
        folder = path/entry['directory']
        assert sorted(p.name for p in folder.glob('*.png')) == sorted(entry['maps'])
        for name in entry['maps']:
            raw = (folder/name).read_bytes()
            assert raw[24] == entry['map_bit_depths'][name]
            assert [int.from_bytes(raw[i:i+4], 'big') for i in (16, 20)] == entry['resolution']
            hashes[entry['directory']+'/'+name] = hashlib.sha256(raw).hexdigest()
    for line in (path/'asset.mtl').read_text(encoding='utf-8').splitlines():
        if line.startswith('map_Kd '):
            assert (path/line[7:]).is_file(), line
    return manifest, hashes


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', type=Path, required=True)
    parser.add_argument('--legacy-executable', type=Path)
    args = parser.parse_args()
    output, exe = args.output.resolve(), args.executable.resolve()
    output.mkdir(parents=True, exist_ok=False)
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    mesh = output/'panel.obj'
    mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n'
                    'usemtl first\nf 1/1 2/2 3/3\nusemtl second\nf 1/1 3/3 4/4\n', encoding='ascii')
    project = output/'selected.twproj'
    evidence = dict(binary_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(), artist_approval='open')
    request = None
    full_hashes = None
    legacy_expected = None
    for host in ('native', 'headless'):
        session = output/(host+'-session.json')
        command = [str(exe)] + (['serve', '--headless', '--project', str(project)] if host == 'headless' else [])
        command += ['--workspace', str(output), '--session', str(session)]
        with (output/(host+'.log')).open('w', encoding='utf-8') as log:
            process = subprocess.Popen(command, env=environment, stdout=log, stderr=log,
                                       creationflags=subprocess.CREATE_NO_WINDOW)
            client = None
            try:
                wait_until(session.exists)
                client = Client(session)
                if host == 'native':
                    client.set_view(window_size=[1400, 1000])
                    client.import_asset(mesh, resolution=(64, 32))
                    for set_id, color in ((1, [0.8, 0.2, 0.1, 1]), (2, [0.1, 0.3, 0.7, 1])):
                        client.add_material_layer(set_id, 'Material', dict(type='fill'),
                            channels=dict(base_color=color, roughness=[0.25]*4, metallic=[0.7]*4),
                            expected_revision=client.project()['revision'])
                    client.wait_for_render(timeout=120)
                    revision = client.project()['revision']
                    controls = NativeControls(client, output)
                    controls.click('asset-export-menu'); controls.click('asset-export-configure')
                    controls.click('asset-export-set-1'); controls.click('asset-export-set-2')
                    assert client.view()['asset']['export_options']['texture_sets'] == []
                    controls.capture('01-empty-selection.png')
                    controls.click('asset-export-set-2')
                    for name in ('base_color', 'roughness', 'metallic', 'height', 'occlusion', 'emission', 'opacity', 'metallic_smoothness'):
                        controls.click('asset-export-map-'+name)
                    controls.click('asset-export-override-2'); controls.click('asset-export-resize-2')
                    # Edit width with the native DragValue, keeping a non-square output.
                    rect = controls.region('asset-export-size-2-0')
                    x, y = (rect[0]+rect[2])/2, (rect[1]+rect[3])/2
                    controls.pointer(x, y, True)
                    client.send_input([dict(type='move', x=x-16, y=y)])
                    controls.consumed(); controls.pointer(x-16, y, False)
                    controls.click('asset-export-precision-2'); controls.click('asset-export-set-bits-2-16')
                    controls.click('asset-export-own-maps-2'); controls.click('asset-export-set-map-2-height')
                    request = copy.deepcopy(client.view()['asset']['export_options'])
                    assert request['texture_sets'] == [2] and request['maps'] == ['normal'], request
                    override = request['set_overrides'][0]
                    if sorted(override['maps']) != ['height', 'normal']:
                        controls.capture('failure-map-selection.png')
                        observed=client.view()
                        (output/'failure-regions.json').write_text(json.dumps(dict(
                            regions={k:v for k,v in observed['regions'].items() if k.startswith('asset-export-')},
                            viewport=observed['settings']['viewport_size'],request=request),indent=2),encoding='utf-8')
                    assert override['bit_depth'] == 16 and sorted(override['maps']) == ['height', 'normal'], request
                    assert override['resolution'][0] != 64 and override['resolution'][1] == 32, request
                    assert client.project()['revision'] == revision
                    controls.click('asset-export-destination')
                    client.send_input([dict(type='text', text=str(output/'native-export'))]); controls.consumed()
                    controls.capture('02-selective-export-controls.png')
                    controls.click('asset-export-publish')
                    wait_until(lambda: (output/'native-export/texture-workshop.json').exists(), timeout=120)
                    manifest, native_hashes = maps(output/'native-export')
                    assert manifest['partial'] and len(manifest['materials']) == 1
                    assert manifest['materials'][0]['texture_set_id'] == 2
                    assert not (output/'native-export/set_1').exists()
                    assert client.project()['revision'] == revision
                    client.save_asset_project(project, expected_revision=revision)
                    evidence['native_configuration_and_publication'] = True
                    evidence['native_request'] = request
                    for kind in ('cli', 'call'):
                        params = dict(request, path=str(output/(kind+'-export')), expected_revision=revision)
                        receipt = transport(exe, session, environment, kind, params)
                        status = client.wait_for_job(receipt['job_id'], timeout=120)
                        assert status['source_revision'] == revision
                        assert maps(output/(kind+'-export'))[1] == native_hashes
                        transport(exe, session, environment, kind,
                            dict(params, path=str(output/(kind+'-stale')), expected_revision=revision-1), False)
                        transport(exe, session, environment, kind,
                            dict(params, path=str(output/(kind+'-invalid')), texture_sets=[1]), False)
                        assert not (output/(kind+'-invalid')).exists()
                        evidence[kind+'_maps_and_guards'] = True
                else:
                    receipt = client.export_asset(output/'reopen-selected', expected_revision=client.project()['revision'], **request)
                    client.wait_for_job(receipt['job_id'], timeout=120)
                    assert maps(output/'reopen-selected')[1] == native_hashes
                    evidence['portable_selected_replay'] = True
                receipt = client.export_asset(output/(host+'-full'), bit_depth=16)
                client.wait_for_job(receipt['job_id'], timeout=120)
                manifest, actual = maps(output/(host+'-full'))
                assert not manifest['partial'] and len(actual) == 18
                if host == 'native':
                    full_hashes = actual
                else:
                    assert actual == full_hashes
                    evidence['all_eighteen_maps_reopen_equal'] = True
                    if args.legacy_executable:
                        receipt = client.export_asset(output/'current-defaults', preset='standard')
                        client.wait_for_job(receipt['job_id'], timeout=120)
                        legacy_expected = maps(output/'current-defaults')[1]
                    client.call('session.close', expected_revision=client.project()['revision'])
                    process.wait(timeout=30)
            except Exception:
                (output/'failure.txt').write_text(traceback.format_exc(), encoding='utf-8')
                if client is not None and process.poll() is None:
                    try:
                        client.capture(output/'failure.png')
                        (output/'failure-state.json').write_text(json.dumps(client.view(), indent=2), encoding='utf-8')
                    except Exception:
                        pass
                raise
            finally:
                close_window(process)
    evidence['state'] = 'in_progress'
    (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')
    if args.legacy_executable:
        legacy = args.legacy_executable.resolve()
        session = output/'legacy-session.json'
        with (output/'legacy.log').open('w', encoding='utf-8') as log:
            process = subprocess.Popen([str(legacy), 'serve', '--headless', '--project', str(project),
                '--workspace', str(output), '--session', str(session)], env=environment,
                stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
            try:
                wait_until(session.exists)
                client = Client(session)
                receipt = client.export_asset(output/'legacy-defaults', preset='standard')
                client.wait_for_job(receipt['job_id'], timeout=120)
                assert maps(output/'legacy-defaults')[1] == legacy_expected
                evidence['legacy_binary_default_pixels_equal'] = True
                evidence['legacy_binary_sha256'] = hashlib.sha256(legacy.read_bytes()).hexdigest()
                client.call('session.close', expected_revision=client.project()['revision'])
                process.wait(timeout=30)
            finally:
                close_window(process)
    evidence['state'] = 'complete'
    (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')
    print(json.dumps(evidence, indent=2))


if __name__ == '__main__':
    main()
