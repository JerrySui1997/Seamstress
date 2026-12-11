"""Apply aligned object-space materials to copies of the accepted proof assets."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import struct
import subprocess
import time
import traceback
import zipfile
import zlib

import numpy as np

from native_asset_export import maps
from native_asset_workflow import Client, REPO, close_window, wait_until


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def png16(path, pixels):
    """Write aligned RGBA16 input with opaque coverage and no profile transform."""
    height, width, channels = pixels.shape
    assert channels == 4

    def chunk(name, body):
        return (struct.pack('>I', len(body)) + name + body +
                struct.pack('>I', zlib.crc32(name + body)))

    encoded = np.round(np.clip(pixels, 0, 1) * 65535).astype('>u2')
    rows = b''.join(b'\x00' + row.tobytes() for row in encoded)
    path.write_bytes(b'\x89PNG\r\n\x1a\n' +
        chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 16, 6, 0, 0, 0)) +
        chunk(b'IDAT', zlib.compress(rows, level=6)) + chunk(b'IEND', b''))


def build_inputs(root, name):
    size = 256
    coords = (np.arange(size) + 0.5) / size
    u, v = np.meshgrid(coords, 1 - coords)
    t = math.tau
    if name == 'swordgirl':
        # Alternating diagonal yarn floats. Low-frequency colour and roughness
        # variations share the crossing structure; height is only surface relief.
        warp = (0.5 + 0.5 * np.cos(t * (12 * u + 0.08 * np.sin(t * v)))) ** 4
        weft = (0.5 + 0.5 * np.cos(t * (12 * v + 0.06 * np.sin(t * u)))) ** 4
        diagonal = 0.5 + 0.5 * np.cos(t * (3 * u - 3 * v))
        weave = diagonal * warp + (1 - diagonal) * weft
        tile, depth = 0.115, 0.00016
        colour = 0.962 + 0.038 * weave
        roughness = 0.78 - 0.11 * weave + 0.015 * np.cos(t * (2 * u + v))
        values = 0.2 + 0.6 * weave
    else:
        # Gloss that shifts gently over the panel, plus shallow enamel relief.
        roll = np.cos(t * (2 * u + v) + 0.55 * np.cos(t * v))
        micro = 0.42 * np.cos(t * (13 * u + 7 * v)) + 0.33 * np.cos(t * (-9 * u + 16 * v))
        micro += 0.25 * np.cos(t * (11 * u - 13 * v) + np.cos(t * 2 * u))
        tile, depth = 0.27, 0.00018
        colour = 0.992 + 0.006 * roll
        roughness = 0.31 + 0.029 * roll + 0.009 * micro
        values = 0.5 + 0.33 * micro
    assert min(float(values.min()), float(roughness.min())) > 0
    assert max(float(values.max()), float(roughness.max())) < 1

    # UV right/up derivatives on the same physical-height field. Project the
    # companion micro normal mildly; Height contributes its own evaluated detail.
    du = (np.roll(values, -1, axis=1) - np.roll(values, 1, axis=1)) * .5 * size * depth / tile
    dv = (np.roll(values, 1, axis=0) - np.roll(values, -1, axis=0)) * .5 * size * depth / tile
    direction = np.stack((-du * .75, -dv * .75, np.ones_like(du)), axis=2)
    direction /= np.linalg.norm(direction, axis=2, keepdims=True)
    images = dict(base_color=colour, roughness=roughness, normal=0.5 + 0.5 * direction, height=values)
    paths = {}
    root.mkdir(parents=True, exist_ok=False)
    for channel, pixels in images.items():
        if pixels.ndim == 2:
            pixels = np.repeat(pixels[..., None], 3, axis=2)
        path = root/f'{channel}.png'
        png16(path, np.concatenate((pixels, np.ones((size, size, 1))), axis=2))
        paths[channel] = path
    return paths, tile, depth


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', required=True, type=Path)
    parser.add_argument('--asset', choices=['washer', 'swordgirl'], action='append')
    args = parser.parse_args()
    output, exe = args.output.resolve(), args.executable.resolve()
    output.mkdir(parents=True, exist_ok=False)
    projects = output/'projects'
    projects.mkdir()
    baseline = REPO/'outputs/artist-agent-object-projection-20261118-01/baseline-contract.json'
    contract = json.loads(baseline.read_text(encoding='utf-8'))
    original_paths = {Path(path): value for path, value in contract['original_sources'].items()}
    assert all(sha(path) == value for path, value in original_paths.items())
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    settings = Path(environment['APPDATA'])/'TextureWorkshop/settings.json'
    settings.parent.mkdir(parents=True)
    settings.write_text(json.dumps(dict(preview_max_side=1024)), encoding='utf-8')
    evidence = dict(state='in_progress', binary_sha256=sha(exe), baseline_sha256=sha(baseline),
                    artist_approval='open', preview_max_side=1024, assets={})
    started = time.monotonic()

    def record(stage):
        evidence.update(stage=stage, seconds=round(time.monotonic()-started, 2))
        (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')
        print(f'{evidence["seconds"]:.2f}s {stage}', flush=True)

    selected_assets = args.asset or ['washer', 'swordgirl']
    prepared = {}
    for name in selected_assets:
        directory = output/name
        directory.mkdir()
        entry = contract['assets'][name]
        source = Path(entry['project'])
        assert sha(source) == entry['project_sha256']
        copied = projects/f'{name}-baseline.twproj'
        shutil.copy2(source, copied)
        views = directory/'views.json'
        shutil.copy2(entry['views'], views)
        paths, tile, depth = build_inputs(directory/'sources', name)
        prepared[name] = (copied, views, paths, tile, depth)

    session = output/'author-session.json'
    record('editor-start')
    with (output/'editor.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(exe), '--workspace', str(output), '--session', str(session)],
           env=environment, stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists, timeout=180)
            client = Client(session)
            identity = client.capabilities()['session_id']
            assert 'twproj-v9' in client.capabilities()['supported_project_formats']
            serial = 0

            def revision():
                return client.project()['revision']

            def edit(method, **params):
                nonlocal serial
                serial += 1
                params.update(expected_revision=revision(), session_id=identity, request_id=f'object-proof-{serial}')
                try:
                    return client.call(method, **params)
                except (TimeoutError, RuntimeError) as error:
                    if not isinstance(error, TimeoutError) and str(error) != 'Editor did not answer in time':
                        raise
                    return client.wait_for_preparation(params['request_id'], session_id=identity,
                        timeout=420, original_method=method, original_parameters=params)

            def export(path):
                result = client.export_asset(path, preset='standard', resolution=(1024, 1024),
                    bit_depth=16, expected_revision=revision())
                client.wait_for_job(result['job_id'], timeout=600)
                return maps(path)

            def capture(path, views):
                result = client.capture_asset(path, views=views, size=(1024, 1024),
                                              expected_revision=revision())
                client.wait_for_job(result['job_id'], timeout=600)

            for name, prepared_asset in prepared.items():
                record(name+'-baseline-open')
                baseline_copy, view_path, inputs, tile, depth = prepared_asset
                entry = contract['assets'][name]
                target = entry['proof_texture_set']
                directory = output/name
                views = json.loads(view_path.read_text(encoding='utf-8'))
                edit('project.open', path=str(baseline_copy))
                client.wait_for_render(timeout=600)
                before_mesh = client.mesh()
                before_mesh.pop('revision')
                record(name+'-baseline-export')
                baseline_manifest, before_maps = export(directory/'baseline-export')
                capture(directory/'baseline-captures', views)
                record(name+'-embed-projected-material')
                resources = {channel: edit('asset.image.import', path=str(path))['resource']
                             for channel, path in inputs.items()}
                origin = [(a+b)*0.5 for a, b in zip(*before_mesh['bounds'])]
                op = dict(type='projection', images=resources, offset=[0, 0], scale=[1, 1], rotation=0,
                    repeat=True, mapping=dict(type='triplanar', blend_sharpness=5 if name == 'washer' else 4,
                        transform=dict(origin=origin, tile_size=[tile]*3,
                            rotation_degrees=[0, 0, 0] if name == 'washer' else [0, 0, -8]),
                        height=dict(scale_metres=depth, midlevel=.5)))
                title = 'Enamel / projected finish' if name == 'washer' else 'Cloth / projected weave'
                layer = edit('asset.layer.add', texture_set_id=target, name=title, operation=op,
                    channels={channel: [1]*4 for channel in inputs})['selected_layer']
                edit('asset.layer.update', texture_set_id=target, layer_id=layer,
                    channel_mixing=dict(base_color=dict(blend='multiply', opacity=.9),
                        roughness=dict(opacity=.8 if name == 'washer' else .42),
                        normal=dict(opacity=.72), height=dict(blend='add', opacity=1)))
                pack = edit('asset.preset.save', kind='material', name=title.replace(' / ', ' - '),
                    texture_set_id=target, layer_id=layer, tags=['object-space', 'projection', name])
                selection = None
                if 'proof_regions' in entry:
                    parts = [region['part_id'] for region in entry['proof_regions']]
                    assert all(before_mesh['parts'][region['part_id']] == region['name']
                               for region in entry['proof_regions'])
                    selection = edit('selection.create', kind='part', targets=parts,
                        mesh_hash=before_mesh['mesh_hash'], name='Eligible Cloth regions')['selection_id']
                    edit('asset.layer.mask.update', texture_set_id=target, layer_id=layer, selection=selection)
                projected = projects/f'{name}-projection.twproj'
                edit('project.save', path=str(projected))
                with zipfile.ZipFile(projected) as archive:
                    archive_manifest = json.loads(archive.read('manifest.json'))
                    assert archive_manifest['version'] == 9
                    assert set(resources.values()) <= archive_manifest['resources'].keys()
                client.wait_for_render(timeout=600)
                current = next(row for row in client.material_layers(target)['layers'] if row['id'] == layer)
                assert current['operation']['images'] == resources and current['operation']['mapping']['type'] == 'triplanar'
                after_mesh = client.mesh()
                after_mesh.pop('revision')
                assert after_mesh == before_mesh and sha(baseline_copy) == entry['project_sha256']
                record(name+'-projected-export')
                projected_manifest, after_maps = export(directory/'projected-export')
                assert baseline_manifest['normal_convention'] == projected_manifest['normal_convention'] == '+Y'
                assert sha(directory/'baseline-export/asset.obj') == sha(directory/'projected-export/asset.obj')
                assert before_maps.keys() == after_maps.keys()
                changed = {key for key in before_maps if before_maps[key] != after_maps[key]}
                projected_outputs = {*inputs, 'metallic_smoothness'}
                assert changed == {f'set_{target}/{channel}.png' for channel in projected_outputs}, changed

                def height_range(manifest):
                    material = next(item for item in manifest['materials'] if item['texture_set_id'] == target)
                    return [material['height_min_metres'], material['height_max_metres']]

                baseline_range, projected_range = map(height_range, (baseline_manifest, projected_manifest))
                assert all(abs(b-a) <= depth * .501 for a, b in zip(baseline_range, projected_range))
                if name == 'washer':
                    assert projected_range[0] < 0 < projected_range[1]
                record(name+'-fixed-comparisons')
                capture(directory/'captures', views)
                before_frames = json.loads((directory/'baseline-captures/observation.json').read_text(encoding='utf-8'))['images']
                after_frames = json.loads((directory/'captures/observation.json').read_text(encoding='utf-8'))['images']
                frame_contract = [dict(path=frame['path'], mesh=frame['mesh_hash'], size=frame['size'],
                                       settings=frame['settings']) for frame in before_frames]
                assert frame_contract == [dict(path=frame['path'], mesh=frame['mesh_hash'], size=frame['size'],
                                               settings=frame['settings']) for frame in after_frames]
                unchanged_geometry_passes = [frame['path'] for frame in before_frames
                    if frame['settings']['mode']['type'] in {'depth', 'uv', 'part_id'}]
                assert all(sha(directory/'baseline-captures'/frame) == sha(directory/'captures'/frame)
                           for frame in unchanged_geometry_passes)
                evidence['assets'][name] = dict(project=str(projected), project_sha256=sha(projected),
                    mesh_sha256=before_mesh['mesh_hash'], proof_set=target, layer=layer, selection=selection,
                    source_maps={channel: sha(path) for channel, path in inputs.items()},
                    material_preset=dict(id=pack['id'], preset_sha256=pack['preset_sha256']),
                    projection=op, matching_views_sha256=sha(view_path), changed_maps=sorted(changed),
                    unchanged_maps=sorted(before_maps.keys()-changed), baseline_project_sha256=sha(baseline_copy),
                    height_range_metres=dict(baseline=baseline_range, projected=projected_range),
                    captures=dict(baseline=str(directory/'baseline-captures'), projected=str(directory/'captures')),
                    fixed_camera_light_exposure_verified=True, unchanged_geometry_passes=unchanged_geometry_passes,
                    exports=dict(baseline=str(directory/'baseline-export'), projected=str(directory/'projected-export')))
                record(name+'-saved-and-verified')
            assert all(sha(path) == value for path, value in original_paths.items())
            evidence['state'] = 'complete'
            record('complete')
        except Exception:
            evidence['state'] = 'failed'
            record(evidence['stage'])
            (output/'failure.txt').write_text(traceback.format_exc(), encoding='utf-8')
            raise
        finally:
            close_window(process)


if __name__ == '__main__':
    main()
