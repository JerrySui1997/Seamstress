"""Convert, paint and erase a real SwordGirl texture through native controls."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import traceback

from native_asset_stabilization import NativeControls
from native_asset_workflow import Client, close_window, wait_until
from native_asset_export import transport
from texture_workshop import WorkshopError


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', type=Path, required=True)
    parser.add_argument('--source', type=Path, required=True)
    parser.add_argument('--preview-limit', type=int, choices=(512, 1024, 2048), default=1024)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    source, saved, session = (output / name for name in
                              ('swordgirl-source.twproj', 'swordgirl-direct-paint.twproj', 'session.json'))
    shutil.copyfile(args.source, source)
    env = dict(os.environ, APPDATA=str(output / 'profile/roaming'),
               LOCALAPPDATA=str(output / 'profile/local'), WGPU_BACKEND='dx12')
    settings = Path(env['APPDATA']) / 'TextureWorkshop/settings.json'
    settings.parent.mkdir(parents=True)
    settings.write_text(json.dumps({'preview_max_side': args.preview_limit}), encoding='utf-8')
    executable = args.executable.resolve()
    evidence = {'binary_sha256': hashlib.sha256(executable.read_bytes()).hexdigest(),
                'preview_limit': args.preview_limit}

    def record(stage, **values):
        evidence.update(stage=stage, **values)
        (output / 'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')
        print(stage, flush=True)

    with (output / 'native.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(executable), '--workspace', str(output), '--session', str(session)],
                                   env=env, stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            controls = NativeControls(client, output)
            client.set_view(window_size=[1580, 1050])
            client.open_asset_project(source)
            set_id, layer_id = 1, 520

            def layer():
                return next(item for item in client.material_layers(set_id)['layers']
                            if item['id'] == layer_id)

            def ready():
                controls.idle(timeout=180)
                client.wait_for_render(timeout=240)
                wait_until(lambda: client.view()['asset']['display_ready'], timeout=240)

            record('opened-copy')
            ready()
            controls.click(f'asset-texture-set-{set_id}')
            controls.click(f'asset-layer-{layer_id}')
            controls.click('asset-view-uv')
            ready()
            before = layer()
            assert before['operation']['type'] == 'projection'
            controls.capture('01-projection.png')
            revision = client.project()['revision']
            controls.click('asset-convert-to-paint')
            wait_until(lambda: client.project()['revision'] == revision + 1)
            converted = layer()
            assert converted['operation'] == dict(type='paint', stroke_count=0, base_resolution=[4096, 4096])
            assert {**converted, 'operation': before['operation']} == before
            assert client.view()['asset']['selected_layer'] == layer_id
            record('converted-4k', layer=layer_id, resolution=[4096, 4096])
            ready()
            controls.capture('02-converted.png')

            for mode, count in [('paint', 1), ('erase', 2)]:
                controls.click(f'asset-brush-mode-{mode}')
                controls.drag('asset-uv-canvas', [(0.315, 0.209), (0.320, 0.210), (0.325, 0.211)])
                assert client.paint_strokes(set_id, layer_id)['total'] == count
                ready()
                controls.capture(f'0{count + 2}-{mode}.png')
                record(f'native-{mode}')

            client.undo()
            client.undo()
            client.undo()
            assert layer() == before
            client.redo()
            client.redo()
            client.redo()
            assert client.paint_strokes(set_id, layer_id)['total'] == 2
            try:
                client.save_asset_project(saved)
            except WorkshopError as error:
                if str(error) != 'Editor did not answer in time':
                    raise
                # Large native saves can publish after the bridge's wait window.
                # Wait for the fresh path rather than issue a second save.
                wait_until(saved.is_file, timeout=120)
                record('save-published-after-timeout')
            client.open_asset_project(saved)
            assert layer()['operation']['base_resolution'] == [4096, 4096]
            assert client.paint_strokes(set_id, layer_id)['total'] == 2
            assert client.capabilities()['project_format'] == 'twproj-v10'
            ready()
            controls.capture('05-reopened.png')
            controls.click(f'asset-texture-set-{set_id}')
            controls.click(f'asset-layer-{layer_id}')
            for kind, target_set, target_layer in [('cli', 4, 527), ('call', 5, 526)]:
                info = client.project()
                reply = transport(executable, session, env, kind, dict(
                    texture_set_id=target_set, layer_id=target_layer,
                    expected_revision=info['revision'], session_id=info['session_id'],
                    request_id=f'{kind}-convert'), method='asset.layer.convert_to_paint')
                assert reply['selected_layer'] == target_layer
                assert reply['revision'] == info['revision'] + 1
                assert client.view()['asset']['selected_layer'] == layer_id
                client.undo()
            record('passed', native_conversion=True, direct_paint=True, direct_erase=True,
                   undo_redo=True, save_reopen=True, cli=True, cli_call=True)
        except Exception:
            record('failed', error=traceback.format_exc())
            raise
        finally:
            close_window(process)
            session.unlink(missing_ok=True)


if __name__ == '__main__':
    main()
