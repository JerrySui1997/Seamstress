"""Finish the Cloth proof in a fresh editor after its saved stack exceeded retained preview residency."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import time
import traceback
import zipfile

from native_asset_workflow import Client, close_window, wait_until
from prove_object_projection_materials import maps, sha


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('workspace', type=Path)
    parser.add_argument('--executable', required=True, type=Path)
    args = parser.parse_args()
    workspace, exe = args.workspace.resolve(), args.executable.resolve()
    source = workspace/'swordgirl'
    output = source/'fresh-open-proof'
    output.mkdir(exist_ok=False)
    baseline = workspace/'projects/swordgirl-baseline.twproj'
    project = workspace/'projects/swordgirl-projection.twproj'
    source_hashes = {str(path): sha(path) for path in (baseline, project)}
    with zipfile.ZipFile(baseline) as before, zipfile.ZipFile(project) as after:
        baseline_archive = json.loads(before.read('manifest.json'))
        projected_archive = json.loads(after.read('manifest.json'))
        assert projected_archive['version'] == 9
        assert baseline_archive['mesh_blob'] == projected_archive['mesh_blob']
        assert before.read('assets/'+baseline_archive['mesh_blob']) == after.read('assets/'+projected_archive['mesh_blob'])
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    session = output/'session.json'
    started = time.monotonic()

    def status(stage):
        print(f'{time.monotonic()-started:.2f}s {stage}', flush=True)

    baseline_manifest, baseline_maps = maps(source/'baseline-export')
    views = json.loads((source/'views.json').read_text(encoding='utf-8'))
    status('fresh-editor-start')
    with (output/'native.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(exe), '--workspace', str(workspace), '--session', str(session)],
            env=environment, stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists, timeout=180)
            client = Client(session)
            identity = client.capabilities()['session_id']
            params = dict(path=str(project), read_only=True, expected_revision=client.project()['revision'],
                          session_id=identity, request_id='verify-saved-cloth')
            try:
                client.call('project.open', **params)
            except (TimeoutError, RuntimeError) as error:
                if not isinstance(error, TimeoutError) and str(error) != 'Editor did not answer in time':
                    raise
                client.wait_for_preparation(params['request_id'], session_id=identity, timeout=420,
                    original_method='project.open', original_parameters=params)
            client.wait_for_render(timeout=600)
            wait_until(lambda: client.view()['asset']['display_ready'], timeout=180)
            status('saved-material-visible')
            before = client.project()
            mesh = client.mesh()
            assert mesh['mesh_hash'] == baseline_manifest['mesh_hash']
            layer = next(layer for layer in client.material_layers(2)['layers'] if layer['name'] == 'Cloth / projected weave')
            operation = layer['operation']
            assert operation['mapping']['type'] == 'triplanar'
            assert layer['mask']['selection'] is not None
            input_paths = {name: source/f'sources/{name}.png' for name in operation['images']}
            assert {name: sha(path) for name, path in input_paths.items()} == operation['images']
            revision = before['revision']
            projected_export = output/'projected-export'
            result = client.export_asset(projected_export, preset='standard', resolution=(1024,1024),
                                         bit_depth=16, expected_revision=revision)
            client.wait_for_job(result['job_id'], timeout=600)
            projected_manifest, projected_maps = maps(projected_export)
            assert baseline_manifest['normal_convention'] == projected_manifest['normal_convention'] == '+Y'
            assert baseline_maps.keys() == projected_maps.keys()
            assert sha(source/'baseline-export/asset.obj') == sha(projected_export/'asset.obj')
            changed = {key for key in baseline_maps if baseline_maps[key] != projected_maps[key]}
            assert changed == {f'set_2/{name}.png' for name in (*operation['images'], 'metallic_smoothness')}, changed
            ranges = []
            for manifest in (baseline_manifest, projected_manifest):
                cloth = next(item for item in manifest['materials'] if item['texture_set_id'] == 2)
                ranges.append([cloth[key] for key in ('height_min_metres', 'height_max_metres')])
            depth = operation['mapping']['height']['scale_metres']
            assert all(abs(b - a) <= depth * .501 for a, b in zip(*ranges))
            assert ranges[1][0] < 0 < ranges[1][1], ranges
            status('png16-and-physical-height-verified')
            captures = output/'captures'
            result = client.capture_asset(captures, views=views, size=(1024,1024), expected_revision=revision)
            client.wait_for_job(result['job_id'], timeout=600)
            earlier = json.loads((source/'baseline-captures/observation.json').read_text(encoding='utf-8'))['images']
            actual = json.loads((captures/'observation.json').read_text(encoding='utf-8'))['images']
            for a, b in zip(earlier, actual, strict=True):
                assert {k:v for k,v in a.items() if k != 'revision'} == {k:v for k,v in b.items() if k != 'revision'}
                if a['settings']['mode']['type'] in {'depth','uv','part_id'}:
                    assert sha(source/'baseline-captures'/a['path']) == sha(captures/b['path'])
            assert before == client.project()
            assert all(sha(Path(path)) == digest for path, digest in source_hashes.items())
            evidence = dict(state='complete', recovery='fresh isolated editor, saved archive opened read-only',
                            binary_sha256=sha(exe), mesh_sha256=mesh['mesh_hash'],
                            project=str(project), project_sha256=source_hashes[str(project)],
                            baseline_project_sha256=source_hashes[str(baseline)],
                            views=str(source/'views.json'), fixed_camera_light_exposure_verified=True,
                            captures=dict(baseline=str(source/'baseline-captures'), projected=str(captures)),
                            exports=dict(baseline=str(source/'baseline-export'), projected=str(projected_export)),
                            projection=operation, changed_maps=sorted(changed),
                            unchanged_maps=sorted(baseline_maps.keys()-changed),
                            height_range_metres=dict(baseline=ranges[0], projected=ranges[1]),
                            seconds=time.monotonic()-started, artist_approval='open')
            (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')
            status('complete')
        except Exception:
            (output/'failure.txt').write_text(traceback.format_exc(), encoding='utf-8')
            raise
        finally:
            close_window(process)


if __name__ == '__main__':
    main()
