"""Normal-app B08/B09 acceptance, then CLI stream/call and pack-independent replay."""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

from native_asset_workflow import Client, close_window, wait_until
from native_asset_stabilization import NativeControls
from native_asset_brush_presets import withhold_preset_packs
from cli_transport import request


def transport(executable, session, environment, kind, method, arguments):
    response = request(executable, session, method, arguments, env=environment, style=kind)
    assert response["ok"], response


def exported(client, path):
    client.wait_for_render(timeout=120)
    receipt = client.export_asset(path, bit_depth=16)
    client.wait_for_job(receipt['job_id'], timeout=120)
    files = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in (path/'set_1').glob('*.png')}
    assert len(files) == 9, files
    for p in (path/'set_1').glob('*.png'):
        raw = p.read_bytes()
        assert raw[24] == 16 and [int.from_bytes(raw[i:i+4], 'big') for i in (16, 20)] == [64, 64]
    return files


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', required=True, type=Path)
    args = parser.parse_args()
    output, executable = args.output.resolve(), args.executable.resolve()
    output.mkdir(parents=True, exist_ok=False)
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    mesh = output/'panel.obj'
    mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n', encoding='ascii')
    session, project = output/'native-session.json', output/'particles.twproj'
    evidence = dict(binary_sha256=hashlib.sha256(executable.read_bytes()).hexdigest(),
                    artist_approval='open', reference_machine_performance='open')
    with (output/'native.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(executable), '--workspace', str(output), '--session', str(session)],
                                  env=environment, stdout=log, stderr=log,
                                  creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            revision = lambda: client.project()['revision']
            client.set_view(window_size=[1400, 1000])
            client.import_asset(mesh, resolution=(64, 64))
            client.add_material_layer(1, 'Background', dict(type='fill'),
                                      channels=dict(base_color=[0.04, 0.08, 0.15, 1]), expected_revision=revision())
            controls = NativeControls(client, output)
            def capture(name):
                client.wait_for_render(timeout=120)
                wait_until(lambda: client.view()['asset']['display_ready'])
                controls.capture(name)
            controls.click('asset-add-effect'); controls.click('asset-add-paint'); controls.idle()
            layer = client.view()['asset']['selected_layer']
            controls.click('asset-view-uv')
            controls.click('asset-procedural-enabled'); controls.click('asset-procedural-stripes')
            controls.click('asset-procedural-frequency', 0.3)
            tool = client.brush_tool(1, layer)
            assert tool['settings']['brush']['procedural_alpha']['nodes'][0]['type'] == 'stripes'
            assert tool['settings']['brush']['procedural_alpha']['nodes'][0]['frequency'] != 6
            controls.drag('asset-uv-canvas', [(0.3, 0.4), (0.7, 0.4)])
            strokes = client.paint_strokes(1, layer, limit=100)['strokes']
            assert len(strokes) == 1 and strokes[-1]['evaluator_version'] == 2
            assert strokes[-1]['brush']['procedural_alpha'] == tool['settings']['brush']['procedural_alpha']
            capture('01-native-procedural.png')
            # Viewing valid imported settings must preserve values beyond convenient slider ranges.
            original = client.brush_tool(1, layer)
            imported = copy.deepcopy(original['settings'])
            imported['brush']['procedural_alpha']['nodes'][0].update(frequency=128, rotation_degrees=315, phase=3.5)
            imported['particles'] = dict(count=1, steps=1, duration=1, acceleration=[0, -0.4, 0], wind=[0, 0, 0],
                                         drag=70, initial_speed=50, spread_world=50, radius_world=50,
                                         fade=0.6, boundary='stop', restitution=0.5, seed=0)
            configured = client.set_brush_tool(1, layer, imported, expected_revision=revision(),
                                               expected_tool_generation=original['tool_generation'])
            controls.region('asset-procedural-frequency')
            observed = client.brush_tool(1, layer)
            assert observed['settings'] == configured['settings'], 'Inspector changed valid imported settings'
            # A contrasting next-stroke colour makes the physical trails visible over the white alpha study.
            original['settings']['brush']['channels']['base_color'] = [0.9, 0.12, 0.04, 1]
            client.set_brush_tool(1, layer, original['settings'], expected_revision=revision(),
                                  expected_tool_generation=observed['tool_generation'])
            controls.idle()
            evidence['inspector_preserves_precise_imported_values'] = True
            controls.click('asset-procedural-spot')
            controls.click('asset-particles-enabled')
            original_radius = client.brush_tool(1, layer)['settings']['particles']['radius_world']
            controls.click('asset-particles-radius', 0.22)
            assert client.brush_tool(1, layer)['settings']['particles']['radius_world'] != original_radius
            before = revision()
            controls.drag('asset-uv-canvas', [(0.4, 0.5), (0.6, 0.5)])
            assert revision() == before and client.paint_strokes(1, layer)['total'] == 1
            assert client.view()['asset']['input']['notice'].startswith('Particle flow needs a 3D brush')
            controls.click('asset-view-mesh')
            controls.region('asset-mesh-canvas')
            assert not client.view()['asset']['input']['notice'].startswith('Particle flow needs a 3D brush')
            evidence['uv_warning_clears_on_3d_recovery'] = True
            controls.drag('asset-mesh-canvas', [(0.47, 0.45), (0.53, 0.45)])
            strokes = client.paint_strokes(1, layer, limit=100)['strokes']
            assert len(strokes) == 2 and strokes[-1]['particles']['capture']['dabs']
            assert any(d['age'] > 0 for d in strokes[-1]['particles']['capture']['dabs'])
            summary = client.call('paint.strokes', texture_set_id=1, layer_id=layer, summary_only=True)
            assert summary['strokes'][-1]['dab_records'] == len(strokes[-1]['particles']['capture']['dabs'])
            capture('02-native-particles.png')
            client.call('history.undo', expected_revision=revision())
            assert client.paint_strokes(1, layer)['total'] == 1
            client.call('history.redo', expected_revision=revision())
            assert client.paint_strokes(1, layer, limit=100)['strokes'] == strokes
            controls.click('asset-brush-preset-name')
            client.send_input([dict(type='text', text='Surface stripes')]); controls.consumed()
            controls.click('asset-brush-preset-save')
            wait_until(lambda: not client.view()['asset']['preset_pending'])
            preset = wait_until(lambda: next((p for p in client.brush_presets()['assets'] if p['name'] == 'Surface stripes'), None))
            pack = Path(preset['manifest']).parent
            # Inspect the envelope without logging its embedded stroke/pixel payloads.
            assert json.loads((pack/'preset.json').read_text(encoding='utf-8'))['version'] == 4
            preset_settings = client.brush_tool(1, layer)['settings']
            evidence['native_controls_advanced_closed'] = True
            evidence['invalid_uv_recovery_and_undo'] = True
            times = {}
            for kind in ('cli', 'call'):
                current = client.brush_tool(1, layer)
                settings = copy.deepcopy(current['settings'])
                settings['particles']['seed'] += 1
                transport(executable, session, environment, kind, 'paint.tool.set', dict(
                    texture_set_id=1, layer_id=layer, settings=settings, expected_revision=revision(),
                    expected_tool_generation=current['tool_generation']))
                assert client.brush_tool(1, layer)['settings'] == settings
                stroke = copy.deepcopy(strokes[-1]); stroke['particles'].pop('capture')
                stroke['particles']['settings'].update(count=2, steps=8, seed=42)
                start = time.monotonic()
                transport(executable, session, environment, kind, 'paint.stroke', dict(
                    texture_set_id=1, layer_id=layer, stroke=stroke, expected_revision=revision(),
                    session_id=client.capabilities()['session_id'], request_id=f'{kind}-particles'))
                times[kind] = round(time.monotonic()-start, 3)
                actual = client.paint_strokes(1, layer, limit=100)['strokes']
                assert len(actual) == 3 and actual[-1]['particles']['capture']
                client.call('history.undo', expected_revision=revision())
                assert client.paint_strokes(1, layer, limit=100)['strokes'] == strokes
            evidence['cli_stream_call_seconds'] = times
            controls.click('asset-add-effect'); controls.click('asset-add-paint'); controls.idle()
            other = client.view()['asset']['selected_layer']
            assert other != layer
            assert not client.brush_tool(1, other)['settings'].get('particles')
            assert client.brush_tool(1, layer)['settings']['particles']
            controls.choose(preset['id'])
            assert client.brush_tool(1, other)['settings'] == preset_settings
            assert client.brush_tool(1, layer)['settings']['particles']['seed'] == 2
            evidence['native_v4_preset_apply_and_independent_targets'] = True
            client.save_project(project)
            before = exported(client, output/'export')
            evidence['before_maps'] = before
            close_window(process); process.wait(timeout=20)
        finally:
            if process.poll() is None:
                process.terminate(); process.wait(timeout=10)
    withhold_preset_packs(output, [pack])
    session = output/'reopen-session.json'
    with (output/'reopen.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(executable), 'serve', '--headless', '--workspace', str(output),
                                    '--session', str(session), '--project', str(project)], env=environment,
                                   stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            assert client.paint_strokes(1, layer, limit=100)['strokes'] == strokes
            assert not client.brush_tool(1, layer)['settings'].get('particles'), 'Reopen resets simulation draft'
            assert exported(client, output/'reopen-export') == before
            evidence['pack_independent_project_and_nine_png16_maps_equal'] = True
            evidence['cli_stream_call_seconds'] = times
            client.call('session.close', expected_revision=client.project()['revision'])
            process.wait(timeout=20)
        finally:
            if process.poll() is None:
                process.terminate(); process.wait(timeout=10)
    (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')


if __name__ == '__main__':
    main()
