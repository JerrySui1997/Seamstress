"""Mesh-aware masks in the normal editor, with isolated native/CLI stream/call evidence."""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time
import traceback

from native_asset_workflow import Client, close_window, wait_until
from native_asset_stabilization import NativeControls
from native_asset_export import maps, transport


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
    mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n'
                    'vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n'
                    'f 1/1 2/2 3/3\nf 1/1 3/3 4/4\n', encoding='ascii')
    destination_mesh = output/'destination.obj'
    destination_mesh.write_text('v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\n'
                                'vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n'
                                'f 1/1 2/2 3/3\nf 1/1 3/3 4/4\n', encoding='ascii')
    evidence = dict(state='in_progress', started=time.time(), artist_approval='open',
                    binary_sha256=hashlib.sha256(executable.read_bytes()).hexdigest(),
                    map_resolution=[32, 32], native_action_seconds={})

    def record(stage):
        evidence['stage'] = stage
        (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')

    session = output/'session.json'
    project_path = output/'mesh-masks.twproj'
    record('startup')
    with (output/'native.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(executable), '--workspace', str(output), '--session', str(session)],
            env=environment, stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            client.set_view(window_size=[1400, 1000])
            client.import_asset(mesh, resolution=(64, 64))
            session_id = client.capabilities()['session_id']
            controls = NativeControls(client, output)
            serial = 0

            def revision():
                return client.project()['revision']

            def edit(method, **params):
                nonlocal serial
                serial += 1
                return client.call(method, expected_revision=revision(), session_id=session_id,
                                   request_id=f'mesh-generator-{serial}', **params)

            def ready():
                client.wait_for_render(timeout=180)
                wait_until(lambda: client.view()['asset']['display_ready'], timeout=180)

            def effects():
                return client.layer_effects(1, layer, 'mask')['effects']

            def add(kind, global_menu=False):
                before = revision()
                if global_menu:
                    controls.click('asset-add-effect')
                    controls.click('asset-add-mask-filters')
                    controls.click(f'asset-add-{kind}-mask')
                else:
                    controls.click('asset-effect-mask-add')
                    controls.click('asset-effect-mask-add-'+kind)
                controls.idle()
                assert revision() == before+1
                current = effects()[-1]
                assert current['operation']['source']['generator']['kind'] == kind
                assert current['operation']['source']['generator']['breakup']['amount'] == 0
                return current['id']

            def apply(label):
                before = revision()
                start = time.monotonic()
                controls.click('asset-effect-mask-apply')
                controls.idle()
                evidence['native_action_seconds'][label] = time.monotonic()-start
                assert revision() == before+1

            def set_slider(key, fraction):
                name = 'asset-effect-mask-generator-'+key
                left, top, _, bottom = controls.region(name, .3)
                # Egui's 100-point rail precedes the value and label in this region.
                y = (top+bottom)/2
                x = left+8+84*fraction
                controls.pointer(left+8, y, True)
                client.send_input([{'type':'move', 'x':x, 'y':y}])
                controls.consumed()
                controls.pointer(x, y, False)

            provider = edit('asset.layer.add', texture_set_id=1, name='Geometry inputs',
                            operation=dict(type='mesh_maps'))['selected_layer']
            edit('asset.mesh_map.generate', texture_set_id=1, layer_id=provider,
                 settings=dict(resolution=[32, 32], roles=['ao', 'curvature', 'object_normal', 'position'],
                               ao_distance=.05, ao_samples=8, selection=None))
            layer = edit('asset.layer.add', texture_set_id=1, name='Controlled finish',
                         operation=dict(type='fill'), channels=dict(base_color=[.08, .3, .25, 1],
                                                                    roughness=[.4, .4, .4, 1]))['selected_layer']
            controls.click('asset-view-uv')
            ready()
            record('native-main-controls')
            cavity = add('cavity_dirt', global_menu=True)
            saved = copy.deepcopy(effects())
            before = revision()
            set_slider('threshold', .35)
            assert revision() == before and effects() == saved
            apply('cavity-threshold')
            assert effects()[-1]['operation']['source']['generator']['threshold'] > .2
            ready()
            controls.capture('01-cavity-properties.png')

            for kind in ['convex_edges', 'direction', 'position']:
                add(kind)
            before = revision()
            saved = copy.deepcopy(effects())
            set_slider('range-low', .95)
            assert revision() == before and effects() == saved
            controls.click('asset-effect-mask-apply')
            controls.idle()
            assert revision() == before, 'invalid position range must not commit'
            controls.capture('02-invalid-range.png')
            controls.click('asset-effect-mask-reset')
            set_slider('range-high', .85)
            apply('position-range')
            assert effects()[-1]['operation']['source']['generator']['range'][1] > .6
            ready()
            controls.capture('03-position-properties.png')
            evidence['native_drafts_invalid_recovery_all_four_kinds'] = True

            record('native-ownership-history')
            controls.click(f'asset-effect-mask-row-{cavity}')
            before = copy.deepcopy(effects())
            controls.click('asset-effect-mask-duplicate')
            controls.idle()
            duplicate = next(item['id'] for item in effects() if item['id'] not in {e['id'] for e in before})
            controls.click(f'asset-effect-mask-row-{duplicate}')
            set_slider('breakup', .15)
            apply('optional-breakup')
            assert next(item for item in effects() if item['id'] == duplicate)['operation']['source']['generator']['breakup']['amount'] > 0
            assert next(item for item in effects() if item['id'] == cavity)['operation']['source']['generator']['breakup']['amount'] == 0
            snapshot = copy.deepcopy(effects())
            controls.click('asset-effect-mask-enabled')
            apply('enabled')
            client.call('history.undo', expected_revision=revision())
            assert effects() == snapshot
            controls.click(f'asset-effect-mask-row-{duplicate}')
            start = time.monotonic()
            controls.click('asset-effect-mask-down')
            controls.idle()
            evidence['native_action_seconds']['reorder'] = time.monotonic()-start
            assert effects() != snapshot
            controls.click('asset-effect-mask-remove')
            controls.idle()
            assert len(effects()) == len(before)
            evidence['native_independent_duplicate_enable_reorder_remove_undo'] = True

            record('native-visible-facing-adjustment')
            for item in effects():
                if item['operation']['source']['generator']['kind'] != 'direction':
                    edit('asset.effect.update', texture_set_id=1, layer_id=layer, scope='mask',
                         effect_id=item['id'], enabled=False)
            direction = next(item['id'] for item in effects()
                             if item['operation']['source']['generator']['kind'] == 'direction')
            controls.click(f'asset-effect-mask-row-{direction}')
            ready()
            controls.capture('04-before-facing-adjustment.png')
            request = client.export_asset(output/'before-facing-export', preset='standard', bit_depth=16,
                                          expected_revision=revision())
            client.wait_for_job(request['job_id'], timeout=180)
            before_facing_maps = maps(output/'before-facing-export')[1]
            before = revision()
            controls.click('asset-effect-mask-generator-direction')
            controls.click('asset-effect-mask-generator-direction-2')
            assert revision() == before
            apply('facing-direction')
            ready()
            controls.capture('05-after-facing-adjustment.png')
            request = client.export_asset(output/'after-facing-export', preset='standard', bit_depth=16,
                                          expected_revision=revision())
            client.wait_for_job(request['job_id'], timeout=180)
            after_facing_maps = maps(output/'after-facing-export')[1]
            changed = {
                name.rsplit('/', 1)[-1]
                for name, value in after_facing_maps.items()
                if before_facing_maps[name] != value
            }
            assert changed == {'base_color.png', 'roughness.png', 'metallic_smoothness.png'}, changed
            evidence['native_visible_adjustment_changed_only_authored_channels'] = True

            record('consumer-preset-destination-resolution')
            saved_material = edit('asset.preset.save', kind='material', texture_set_id=1,
                                  layer_id=layer, name='Mesh-aware finish')
            saved_mask = edit('asset.preset.save', kind='mask', texture_set_id=1,
                              layer_id=layer, name='Mesh-aware coverage')
            snapshot = copy.deepcopy(client.project())
            try:
                edit('asset.preset.save', kind='material', texture_set_id=1,
                     layer_id=provider, name='Not a material')
                raise AssertionError('Standalone map source must not become an empty preset')
            except RuntimeError as error:
                assert 'mesh map' in str(error).lower(), str(error)
            assert client.project() == snapshot
            source_mesh_hash = client.mesh()['mesh_hash']
            client.import_asset(destination_mesh, resolution=(64, 64))
            assert client.mesh()['mesh_hash'] != source_mesh_hash
            snapshot = copy.deepcopy(client.project())
            try:
                edit('asset.preset.apply', texture_set_id=1, id=saved_material['id'],
                     preset_sha256=saved_material['preset_sha256'])
                raise AssertionError('Missing destination maps must reject atomically')
            except RuntimeError as error:
                assert 'map' in str(error).lower(), str(error)
            assert client.project() == snapshot
            provider = edit('asset.layer.add', texture_set_id=1, name='Destination geometry inputs',
                            operation=dict(type='mesh_maps'))['selected_layer']
            edit('asset.mesh_map.generate', texture_set_id=1, layer_id=provider,
                 settings=dict(resolution=[32, 32], roles=['ao', 'curvature', 'object_normal', 'position'],
                               ao_distance=.05, ao_samples=8, selection=None))
            layer = edit('asset.preset.apply', texture_set_id=1, id=saved_material['id'],
                         preset_sha256=saved_material['preset_sha256'])['selected_layer']
            original_effect_ids = {item['id'] for item in effects()}
            edit('asset.preset.apply', texture_set_id=1, layer_id=layer, id=saved_mask['id'],
                 preset_sha256=saved_mask['preset_sha256'])
            assert original_effect_ids.isdisjoint({item['id'] for item in effects()})
            assert sum(item['operation']['type'] == 'mesh_maps'
                       for item in client.material_layers(1)['layers']) == 1
            evidence['consumer_presets_resolved_new_mesh_and_missing_map_rejection'] = True

            record('cli-stream-call-revision-receipts')
            for kind in ['cli', 'call']:
                observed = revision()
                params = dict(texture_set_id=1, layer_id=layer, scope='mask',
                              expected_revision=observed, session_id=session_id,
                              request_id='generator-'+kind,
                              operation=dict(type='combine', source=dict(type='mesh_generator',
                                  generator=dict(kind='direction', direction=[0, 0, 1]))))
                result = transport(executable, session, environment, kind, params, method='asset.effect.add')
                assert revision() == observed+1
                snapshot = copy.deepcopy(effects())
                assert transport(executable, session, environment, kind, params, method='asset.effect.add') == result
                transport(executable, session, environment, kind,
                          dict(params, expected_revision=observed, request_id='stale-'+kind),
                          succeeds=False, method='asset.effect.add')
                assert revision() == observed+1 and effects() == snapshot
            evidence['cli_stream_call_revision_atomicity_and_receipt_replay'] = True
            client.save_asset_project(project_path, expected_revision=revision())
            saved_effects = copy.deepcopy(effects())
            request = client.export_asset(output/'native-export', preset='standard', bit_depth=16,
                                          expected_revision=revision())
            client.wait_for_job(request['job_id'], timeout=180)
            expected_maps = maps(output/'native-export')[1]
            ready()
            controls.capture('06-authored-native.png')
        except Exception:
            evidence['state'] = 'failed'
            (output/'failure.txt').write_text(traceback.format_exc(), encoding='utf-8')
            try:
                controls.capture('failure-native.png')
            except Exception:
                pass
            raise
        finally:
            record('failed' if evidence['state'] == 'failed' else 'native-ended')
            close_window(process)

    mesh.rename(mesh.with_suffix('.obj.held'))
    destination_mesh.rename(destination_mesh.with_suffix('.obj.held'))
    reopened_session = output/'reopened-session.json'
    with (output/'reopened.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(executable), 'serve', '--headless', '--project', str(project_path),
            '--workspace', str(output), '--session', str(reopened_session)], env=environment,
            stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(reopened_session.exists)
            client = Client(reopened_session)
            assert client.layer_effects(1, layer, 'mask')['effects'] == saved_effects
            observed = client.project()['revision']
            request = client.export_asset(output/'reopened-export', preset='standard', bit_depth=16,
                                          expected_revision=observed)
            client.wait_for_job(request['job_id'], timeout=180)
            assert maps(output/'reopened-export')[1] == expected_maps
            client.call('session.close', expected_revision=client.project()['revision'])
            process.wait(timeout=30)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=30)
    evidence.update(state='complete', portable_nine_map_equality=True,
                    seconds=time.time()-evidence['started'])
    record('complete')
    print(json.dumps(evidence, indent=2))


if __name__ == '__main__':
    main()
