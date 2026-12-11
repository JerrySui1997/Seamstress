"""Normal-application B14 acceptance through visible controls and raw input."""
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
import zipfile

from native_asset_workflow import Client, close_window, wait_until
from native_asset_brush_frames import control_scroll, preset_popup_scroll
from native_asset_brush_presets import withhold_preset_packs


class NativeControls:
    def __init__(self, client, output):
        self.client = client
        self.output = output

    def consumed(self):
        wait_until(lambda: self.client.view()['asset']['input']['events_pending'] == 0)

    def idle(self, timeout=120):
        def ready():
            state = self.client.view()['asset']['input']
            return not (state['events_pending'] or state['active'] or state['pending_gestures']
                        or state['queued_gestures'] or state['pick_running'] or state['preparation']
                        or state['command_pending'])
        wait_until(ready, timeout=timeout)

    def region(self, name, fraction=0.5):
        deadline = time.monotonic() + 90
        previous = None
        stable = 0
        while time.monotonic() < deadline:
            view = self.client.view()
            rect = view['regions'].get(name)
            if rect is None or view['asset']['input']['events_pending']:
                time.sleep(0.05)
                continue
            viewport = view['settings']['viewport_size']
            if name.startswith('asset-brush-preset-option-'):
                clip = view['regions'].get('asset-brush-preset-options-viewport')
                if clip is None:
                    time.sleep(0.05)
                    continue
                scroll = preset_popup_scroll(rect, viewport, clip, fraction)
            elif name.startswith('asset-export-') and view['asset'].get('export_options') is not None:
                clip = view['regions'].get('asset-export-options-viewport')
                if clip is None:
                    time.sleep(0.05)
                    continue
                scroll = preset_popup_scroll(rect, viewport, clip, fraction)
            else:
                popup = name in ('asset-brush-stabilization-off', 'asset-brush-stabilization-lazy') or name.startswith((
                    'asset-quick-mask-selection-', 'asset-quick-mask-image-',
                    'asset-exclusion-part-', 'asset-exclusion-selection-'))
                if name.startswith('asset-effect-'):
                    popup = any(token in name for token in ('-add-', '-type-', '-source-image-',
                        '-source-selection-', '-combine-mode-', '-channel-', '-warp-image-')) or name.endswith(
                        ('-curve-linear', '-curve-smooth', '-warp-noise'))
                    popup = popup or name.rsplit('-', 1)[0].endswith(
                        ('-generator-direction', '-generator-axis', '-generator-position-mode'))
                if name.startswith(('asset-mixing-channel-', 'asset-mixing-blend-', 'asset-mixing-normal-')):
                    popup = True
                if name.startswith(('asset-mesh-map-resolution-', 'asset-mesh-map-quality-',
                                    'asset-mesh-map-region-', 'asset-mesh-map-inspect-role-',
                                    'asset-mesh-map-encoding-', 'asset-material-mapping-')):
                    popup = True
                observed = 'popup-option' if popup else name
                if not popup and (name.startswith('asset-mesh-map-')
                                  or (name.startswith('asset-material-') and '-handle' not in name)):
                    observed = 'asset-brush-property'
                if not popup and (name in ('asset-layer-opacity', 'asset-mask-inverted', 'asset-channel-mixing') or name.startswith(('asset-projector-', 'asset-sampling-', 'asset-procedural-', 'asset-particles-', 'asset-selection-', 'asset-resource-', 'asset-quick-mask-', 'asset-exclusion-', 'asset-effect-', 'asset-mixing-', 'asset-stack-'))):
                    observed = 'asset-brush-property'
                scroll = control_scroll(observed, rect, viewport,
                                        view['regions'].get('asset-properties-viewport'), fraction)
            if scroll is not None:
                x, y, delta = scroll
                self.client.send_input([{'type':'move', 'x':x, 'y':y}, {'type':'scroll', 'delta':delta}])
                self.consumed()
                previous, stable = None, 0
                continue
            stable = stable + 1 if rect == previous else 0
            previous = rect
            if stable >= 2:
                return rect
            time.sleep(0.05)
        raise TimeoutError(f'Visible stable native control unavailable: {name}')

    def pointer(self, x, y, pressed):
        self.client.send_input([{'type':'move', 'x':x, 'y':y},
                                {'type':'button', 'x':x, 'y':y, 'button':'primary', 'pressed':pressed}])
        self.consumed()

    def click(self, name, fraction=0.5):
        left, top, right, bottom = self.region(name, fraction)
        point = (left + (right-left)*fraction, (top+bottom)/2)
        self.pointer(*point, True)
        self.pointer(*point, False)

    def choose(self, preset_id):
        self.click('asset-brush-preset-refresh')
        wait_until(lambda: not self.client.view()['asset']['preset_pending'])
        entries = self.client.brush_presets(limit=100)['assets']
        index = next(index for index, entry in enumerate(entries) if entry['id'] == preset_id)
        self.click('asset-brush-preset-choose')
        self.click(f'asset-brush-preset-option-{index}')
        wait_until(lambda: self.client.view()['asset']['preset_selected'] == preset_id)
        self.click('asset-brush-preset-apply')
        wait_until(lambda: not self.client.view()['asset']['preset_pending'])

    def capture(self, name):
        path = self.output / name
        self.client.capture(path)
        wait_until(path.exists)

    def drag(self, canvas, fractions, tether=False):
        self.client.wait_for_render(timeout=120)
        left, top, right, bottom = self.region(canvas)
        points = [(left+(right-left)*x, top+(bottom-top)*y) for x, y in fractions]
        self.pointer(*points[0], True)
        for x, y in points[1:]:
            self.client.send_input([{'type':'move','x':x,'y':y}])
            self.consumed()
        if tether:
            wait_until(lambda: 'asset-stabilization-tether' in self.client.view()['regions'])
            self.capture('02-live-tether.png')
        self.pointer(*points[-1], False)
        self.idle()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', required=True, type=Path)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    executable = output / 'texture-workshop.exe'
    shutil.copy2(args.executable.resolve(), executable)
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    session = output / 'native-session.json'
    mesh = output / 'panel.obj'
    mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n'
                    'vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n', encoding='ascii')
    evidence = {'binary_sha256':hashlib.sha256(executable.read_bytes()).hexdigest(),
                'configuration':'normal native Workbench', 'artist_approval':'open',
                'physical_pen_acceptance':'open'}
    client = None
    project = output / 'stabilization.twproj'
    with (output/'native.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(executable),'--workspace',str(output),'--session',str(session)],
                                   env=environment, stdout=log, stderr=log)
        try:
            wait_until(session.exists)
            client = Client(session)
            client.set_view(window_size=[1400,1000])
            client.import_asset(mesh, resolution=(128,128))
            client.add_material_layer(1, 'Contrasting background', {'type':'fill'},
                                      channels={'base_color':[0.05,0.1,0.2,1.]},
                                      expected_revision=client.project()['revision'])
            controls = NativeControls(client, output)
            def add_paint():
                previous = len(client.material_layers(1)['layers'])
                controls.click('asset-add-effect')
                controls.click('asset-add-paint')
                wait_until(lambda: len(client.material_layers(1)['layers']) == previous+1)
                controls.idle()
                return client.view()['asset']['selected_layer']
            layer = add_paint()
            def tool():
                return client.brush_tool(1, layer)
            def strokes():
                return client.paint_strokes(1, layer, limit=100)['strokes']
            def alignment(mode):
                controls.click('asset-brush-alignment')
                controls.click(f'asset-brush-alignment-{mode}')
            def units(unit):
                controls.click('asset-brush-size-units')
                controls.click(f'asset-brush-size-units-{unit}')
            assert 'stabilization' not in tool()['settings']
            old_preset = client.save_brush_preset(1,layer,'Native old round',copy.deepcopy(tool()['settings']),
                                                 expected_revision=client.project()['revision'])
            controls.click('asset-view-uv')
            controls.drag('asset-uv-canvas', [(0.25,0.5),(0.65,0.5)])
            assert strokes()[0]['path']['space'] == 'uv'
            old = copy.deepcopy(strokes())
            controls.click('asset-brush-stabilization')
            controls.click('asset-brush-stabilization-lazy')
            wait_until(lambda: 'stabilization' in tool()['settings'])
            before = tool()
            revision = client.project()['revision']
            controls.click('asset-brush-stabilization-distance-uv', fraction=0.12)
            wait_until(lambda: tool()['tool_generation'] > before['tool_generation'])
            assert tool()['settings']['stabilization']['uv_distance'] != 16
            assert client.project()['revision'] == revision and strokes() == old
            uv_memory = tool()['settings']['stabilization']['uv_distance']
            controls.click('asset-view-mesh')
            assert tool()['settings']['stabilization']['screen_distance'] == 16
            controls.click('asset-brush-stabilization-distance-screen', fraction=0.12)
            screen_memory = tool()['settings']['stabilization']['screen_distance']
            assert screen_memory != 16
            controls.click('asset-view-uv')
            assert tool()['settings']['stabilization']['uv_distance'] == uv_memory
            controls.capture('01-primary-controls.png')
            settings = copy.deepcopy(tool()['settings'])
            settings['stabilization'].update(uv_distance=2, screen_distance=8, finish='stop')
            portable = client.save_brush_preset(1,layer,'Native lazy intent',settings,
                                               expected_revision=client.project()['revision'])
            controls.choose(portable['id'])
            assert tool()['settings'] == settings
            controls.drag('asset-uv-canvas', [(0.2,0.6),(0.4,0.4),(0.7,0.6)], tether=True)
            stopped = strokes()[-1]
            assert stopped['path']['space'] == 'uv_stabilized'
            assert stopped['path']['settings']['finish'] == 'stop'
            controls.click('asset-brush-stabilization-finish')
            count_before_finish = len(strokes())
            controls.drag('asset-uv-canvas', [(0.2,0.55),(0.45,0.4),(0.7,0.55)])
            assert len(strokes()) == count_before_finish + 1, client.view()['asset']['input']['notice']
            finished = strokes()[-1]
            assert finished['path']['settings']['finish'] == 'cursor'
            assert all(abs(a-b) < 1e-5 for a,b in zip(finished['path']['dabs'][-1]['point'][:2],
                                                     finished['path']['input'][-1]['position']))
            count = len(strokes())
            client.undo()
            wait_until(lambda: len(strokes()) == count-1)
            client.redo()
            wait_until(lambda: len(strokes()) == count)
            controls.choose(old_preset['id'])
            assert 'stabilization' not in tool()['settings']
            controls.click('asset-brush-stabilization')
            controls.click('asset-brush-stabilization-lazy')
            assert tool()['settings']['stabilization'] == {
                'algorithm':'lazy_mouse_v1','uv_distance':2,'screen_distance':8,'finish':'cursor'}
            controls.choose(portable['id'])
            controls.click('asset-view-mesh')
            cells = []
            for mode in ['legacy','tangent','fixed','camera']:
                alignment(mode)
                for unit in (['legacy'] if mode == 'legacy' else ['object','viewport','texture']):
                    if unit != 'legacy':
                        units(unit)
                    controls.drag('asset-mesh-canvas', [(0.48,0.5),(0.50,0.5),(0.52,0.5)])
                    path = strokes()[-1]['path']
                    assert path['space'] == 'surface_stabilized'
                    assert path['view']['camera'] == client.view()['asset']['view']['camera']
                    assert path['dabs'] and path['spacing_pixels'] >= 0.25
                    assert path['footprint']['type'] == ('legacy' if unit == 'legacy' else 'explicit')
                    if unit != 'legacy':
                        assert path['footprint']['sizing'] == {'units':unit}
                    cells.append([mode,unit])
            for mode in ['erase','clone','paint']:
                controls.click(f'asset-brush-mode-{mode}')
                controls.drag('asset-mesh-canvas', [(0.49,0.48),(0.51,0.48)])
                assert strokes()[-1]['mode'] == mode
            controls.click('asset-paint-mask')
            controls.drag('asset-mesh-canvas', [(0.49,0.52),(0.51,0.52)])
            masked = next(item for item in client.material_layers(1)['layers'] if item['id'] == layer)
            assert masked['mask']['stroke_count'] == 1
            controls.click('asset-paint-mask')
            saved_mask = copy.deepcopy(client.paint_strokes(1, layer, mask=True)['strokes'])
            revision = client.project()['revision']
            controls.click('asset-mask-inverted')
            controls.idle()
            assert client.project()['revision'] == revision + 1
            assert next(item for item in client.material_layers(1)['layers']
                        if item['id'] == layer)['mask']['inverted']
            assert client.paint_strokes(1, layer, mask=True)['strokes'] == saved_mask
            client.undo()
            assert not next(item for item in client.material_layers(1)['layers']
                            if item['id'] == layer)['mask']['inverted']
            client.redo()
            assert client.paint_strokes(1, layer, mask=True)['strokes'] == saved_mask
            controls.capture('03-ten-mesh-cells.png')
            controls.click('asset-view-uv')
            count = len(strokes())
            revision = client.project()['revision']
            draft = copy.deepcopy(tool())
            controls.drag('asset-uv-canvas', [(0.3,0.4),(0.6,0.4)])
            assert len(strokes()) == count and client.project()['revision'] == revision
            assert tool() == draft
            alignment('legacy')
            controls.drag('asset-uv-canvas', [(0.3,0.4),(0.6,0.4)])
            assert strokes()[-1]['path']['space'] == 'uv_stabilized'
            controls.click('asset-paint-tool')
            controls.click('asset-polygon-tool-option')
            count = len(strokes())
            left, top, right, bottom = controls.region('asset-uv-canvas')
            polygon = [(0.2,0.2),(0.3,0.2),(0.25,0.3)]
            for x,y in polygon:
                point = (left+(right-left)*x, top+(bottom-top)*y)
                controls.pointer(*point, True)
                controls.pointer(*point, False)
            assert len(strokes()) == count
            controls.click('asset-brush-stabilization')
            controls.click('asset-brush-stabilization-off')
            for x,y in polygon:
                point = (left+(right-left)*x, top+(bottom-top)*y)
                controls.pointer(*point, True)
                controls.pointer(*point, False)
            controls.click('asset-view-mesh')
            controls.click('asset-polygon-apply')
            wait_until(lambda: len(strokes()) == count+1)
            assert strokes()[-1]['path']['space'] == 'uv_polygon'
            controls.click('asset-paint-tool')
            controls.click('asset-brush-tool-option')
            controls.choose(portable['id'])
            controls.capture('04-polygon-off-recovery.png')
            before_reset = copy.deepcopy(tool()['settings'])
            controls.click('asset-brush-stabilization-reset')
            assert 'stabilization' not in tool()['settings']
            assert tool()['settings']['brush'] == before_reset['brush']
            assert tool()['settings'].get('alignment') == before_reset.get('alignment')
            controls.click('asset-brush-stabilization')
            controls.click('asset-brush-stabilization-lazy')
            assert tool()['settings']['stabilization'] == {
                'algorithm':'lazy_mouse_v1','uv_distance':16,'screen_distance':16,'finish':'stop'}
            controls.click('asset-view-mesh')
            alignment('camera')
            units('viewport')
            invalid_settings = copy.deepcopy(tool()['settings'])
            invalid_settings['brush'].update(radius=0.01, spacing=0.01)
            invalid = client.save_brush_preset(1,layer,'Invalid projected spacing',invalid_settings,
                                              expected_revision=client.project()['revision'])
            controls.choose(invalid['id'])
            revision = client.project()['revision']
            before_failure = copy.deepcopy(strokes())
            controls.drag('asset-mesh-canvas', [(0.48,0.5),(0.52,0.5)])
            assert client.project()['revision'] == revision and strokes() == before_failure
            notice = client.view()['asset']['input']['notice'].lower()
            assert 'spacing' in notice or 'radius' in notice
            controls.choose(portable['id'])
            controls.drag('asset-mesh-canvas', [(0.48,0.5),(0.52,0.5)])
            assert strokes()[-1]['path']['space'] == 'surface_stabilized'
            controls.capture('05-invalid-spacing-recovery.png')
            first = layer
            first_settings = copy.deepcopy(tool()['settings'])
            second = add_paint()
            assert 'stabilization' not in client.brush_tool(1,second)['settings']
            assert client.brush_tool(1,first)['settings'] == first_settings
            controls.click(f'asset-layer-{first}')
            controls.idle()
            assert 'asset-brush-follow-direction' not in client.view()['regions']
            frozen = copy.deepcopy(strokes())
            revision = client.project()['revision']
            camera_before = copy.deepcopy(client.view()['asset']['view']['camera'])
            left, top, right, bottom = controls.region('asset-mesh-canvas')
            x, y = (left+right)/2, (top+bottom)/2
            for event in [
                [{'type':'move','x':x,'y':y}, {'type':'button','x':x,'y':y,'button':'secondary','pressed':True}],
                [{'type':'move','x':x+24,'y':y+8}],
                [{'type':'button','x':x+24,'y':y+8,'button':'secondary','pressed':False}],
            ]:
                client.send_input(event)
                controls.consumed()
            wait_until(lambda: client.view()['asset']['view']['camera'] != camera_before)
            assert strokes() == frozen and client.project()['revision'] == revision
            background = next(item['id'] for item in client.material_layers(1)['layers']
                              if item['name'] == 'Contrasting background')
            controls.click(f'asset-layer-{background}')
            controls.click('asset-layer-opacity', fraction=0.12)
            controls.idle()
            assert next(item for item in client.material_layers(1)['layers']
                        if item['id'] == background)['opacity'] < 1
            assert strokes() == frozen
            controls.click(f'asset-layer-{first}')
            client.save_asset_project(project)
            with zipfile.ZipFile(project) as archive:
                stored = json.loads(archive.read('manifest.json'))
                saved = next(item for item in stored['document']['asset']['texture_sets'][0]['layers'] if item['id'] == first)
                assert saved['operation']['strokes'] == strokes()
                assert saved['mask']['strokes'][0]['path']['space'] == 'surface_stabilized'
            withheld = withhold_preset_packs(output, [portable['path'], invalid['path'], old_preset['path']])
            client.open_asset_project(project)
            assert strokes() == frozen
            client.wait_for_render(timeout=120)
            controls.capture('06-pack-independent-replay.png')
            export = client.export_asset(output/'export', resolution=(128,128))
            client.wait_for_job(export['job_id'], timeout=120)
            evidence.update(advanced_closed=True, visual_distance_adjustment=True,
                            context_memories=[uv_memory,screen_memory], per_layer_draft=True,
                            preset3_native_apply=True, reset_only_stabilization=True,
                            old_preset_off_retains_distance_and_finish=True,
                            off_stroke_preserved=True, uv_stop_and_cursor=True,
                            native_tether=True, mesh_cells=cells, erase_clone_paint=True,
                            native_mask=True, native_mask_settings_preserve_dabs=True,
                            uv_legacy_recovery=True, polygon_off_recovery=True,
                            polygon_apply_in_mesh_view=True,
                            invalid_spacing_recovery=True,
                            one_undo_per_gesture=True, pack_independent_replay=True,
                            camera_and_upstream_opacity_preserve_saved_geometry=True,
                            withheld_packs=[str(path) for path in withheld])
        except Exception:
            (output/'failure.txt').write_text(traceback.format_exc(), encoding='utf-8')
            if client is not None and process.poll() is None:
                try:
                    (output/'failure-state.json').write_text(json.dumps(client.view(),indent=2),encoding='utf-8')
                    client.capture(output/'failure.png')
                    wait_until((output/'failure.png').exists, timeout=20)
                except Exception:
                    pass
            raise
        finally:
            close_window(process)
    headless = output/'headless-session.json'
    with (output/'headless.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(executable),'serve','--headless','--workspace',str(output),
                                    '--session',str(headless),'--project',str(project)], env=environment,
                                   stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(headless.exists)
            client = Client(headless)
            client.wait_for_render(timeout=120)
            export = client.export_asset(output/'headless-export', resolution=(128,128))
            client.wait_for_job(export['job_id'], timeout=120)
            native_maps = {path.name:path for path in (output/'export/set_1').glob('*.png')}
            other_maps = {path.name:path for path in (output/'headless-export/set_1').glob('*.png')}
            assert len(native_maps) == 9 and native_maps.keys() == other_maps.keys()
            for name,path in native_maps.items():
                assert path.read_bytes() == other_maps[name].read_bytes(), name
            evidence['native_headless_maps_equal'] = sorted(native_maps)
            client.call('session.close', expected_revision=client.project()['revision'])
            process.wait(timeout=20)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
    (output/'evidence.json').write_text(json.dumps(evidence,indent=2),encoding='utf-8')


if __name__ == '__main__':
    main()
