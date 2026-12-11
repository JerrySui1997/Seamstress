"""Normal-application recovery acceptance using an owned Rust-seeded v5 snapshot."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import traceback
import zipfile

from native_asset_workflow import Client, close_window, wait_until
from native_asset_stabilization import NativeControls


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--fixture', required=True, type=Path)
    parser.add_argument('--executable', required=True, type=Path)
    args = parser.parse_args()
    fixture = args.fixture.resolve()
    expected = json.loads((fixture/'fixture.json').read_text(encoding='utf-8'))
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    executable = output/'texture-workshop.exe'
    shutil.copy2(args.executable.resolve(), executable)
    recovery_source = fixture/'recovery'
    for path in [recovery_source, *recovery_source.rglob('*')]:
        metadata = path.lstat()
        if path.is_symlink() or getattr(metadata, 'st_file_attributes', 0) & 0x400:
            raise ValueError(f'Recovery fixture must use plain owned paths: {path}')
    original_hashes = {str(path.relative_to(fixture)): hashlib.sha256(path.read_bytes()).hexdigest()
                       for path in recovery_source.rglob('*') if path.is_file()}
    shutil.copytree(recovery_source, output/'profile/local/TextureWorkshop/recovery')
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    session = output/'native-session.json'
    project = output/'recovered.twproj'
    evidence = {'binary_sha256': hashlib.sha256(executable.read_bytes()).hexdigest(),
                'configuration': 'normal recovery dialog',
                'artist_approval': 'open', 'fixture': str(fixture)}
    client = None
    with (output/'native.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(executable), '--workspace', str(output),
                                    '--session', str(session)], env=environment,
                                   stdout=log, stderr=log)
        try:
            wait_until(session.exists)
            client = Client(session)
            controls = NativeControls(client, output)
            client.set_view(window_size=[1400, 1000])
            before = client.project()
            wait_until(lambda: client.view()['recovery']['visible'])
            controls.capture('01-recovery-offer.png')
            controls.click('recovery-prepare-0')
            observed = client.view()
            evidence['pending_observed'] = observed['recovery']['pending']
            evidence['cancel_attempted'] = False
            evidence['cancel_won'] = False
            cancel = observed['regions'].get('recovery-cancel-preparation')
            if observed['recovery']['pending'] and cancel is not None:
                evidence['cancel_attempted'] = True
                x, y = (cancel[0]+cancel[2])/2, (cancel[1]+cancel[3])/2
                controls.pointer(x, y, True)
                controls.pointer(x, y, False)
                wait_until(lambda: not client.view()['recovery']['pending'], timeout=120)
                if not client.view()['recovery']['unsaved_recovery']:
                    evidence['cancel_won'] = True
                    assert client.project()['revision'] == before['revision']
                    assert client.project()['name'] == before['name']
                    controls.capture('02-cancelled-recovery.png')
                    controls.click('recovery-prepare-0')
            wait_until(lambda: client.view()['recovery']['unsaved_recovery'], timeout=120)
            state = client.view()['recovery']
            assert not state['pending'] and not state['visible']
            assert state['source_revision'] == expected['recovered_revision']
            assert f"Recovered revision {expected['recovered_revision']}" in state['message']
            assert client.project()['name'] == expected['name']
            assert client.project()['revision'] == before['revision']+1
            page = client.paint_strokes(expected['texture_set_id'], expected['layer_id'], limit=1)
            assert page['total'] == 1 and page['stroke_sha256'] == [expected['stroke_sha256']]
            assert page['strokes'][0]['path']['space'] == 'uv_stabilized'
            assert len(page['strokes'][0]['path']['dabs']) == expected['dab_count']
            client.wait_for_render(timeout=120)
            controls.capture('03-recovered-unsaved.png')
            client.undo()
            assert client.project()['name'] == before['name']
            assert client.project()['revision'] == before['revision']+2
            client.redo()
            page = client.paint_strokes(expected['texture_set_id'], expected['layer_id'], limit=1)
            assert page['stroke_sha256'] == [expected['stroke_sha256']]
            assert client.view()['recovery']['unsaved_recovery']
            client.save_asset_project(project)
            assert not client.view()['recovery']['unsaved_recovery']
            with zipfile.ZipFile(project) as archive:
                manifest = json.loads(archive.read('manifest.json'))
                layer = next(layer for layer in manifest['document']['asset']['texture_sets'][0]['layers']
                             if layer['id'] == expected['layer_id'])
                assert layer['operation']['strokes'] == page['strokes']
            client.open_asset_project(project)
            assert client.paint_strokes(expected['texture_set_id'], expected['layer_id'], limit=1)[
                'stroke_sha256'] == [expected['stroke_sha256']]
            client.wait_for_render(timeout=120)
            controls.capture('04-saved-recovery-replay.png')
            evidence.update(actual_recover_click=True, unsaved_recovery=True,
                            actual_revision_message=True, one_undo=True, redo_preserves_dabs=True,
                            saved_dabs_equal=True, saved_reopen_equal=True)
            if not evidence['cancel_won']:
                evidence['cancel_limit'] = 'Preparation completed before the ordinary visible Cancel click could win.'
        except Exception:
            (output/'failure.txt').write_text(traceback.format_exc(), encoding='utf-8')
            if client is not None and process.poll() is None:
                try:
                    (output/'failure-state.json').write_text(json.dumps(client.view(), indent=2), encoding='utf-8')
                    client.capture(output/'failure.png')
                    wait_until((output/'failure.png').exists, timeout=20)
                except Exception:
                    pass
            raise
        finally:
            close_window(process)
    assert original_hashes == {str(path.relative_to(fixture)): hashlib.sha256(path.read_bytes()).hexdigest()
                               for path in recovery_source.rglob('*') if path.is_file()}
    evidence['source_fixture_preserved'] = True
    (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')


if __name__ == '__main__':
    main()
