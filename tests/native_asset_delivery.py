"""D07-D09: native controls, real transports and independent integer/PSD decoding.

Use one explicitly built normal executable and a fresh, isolated evidence folder.
"""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
from PIL import Image

from native_asset_workflow import Client, close_window, wait_until
from native_asset_stabilization import NativeControls
from native_asset_export import transport


def files(path):
    manifest = json.loads((path/'texture-workshop.json').read_text(encoding='utf-8'))
    hashes = {}
    for entry in manifest['materials']:
        folder = path/entry['directory']
        assert sorted(p.name for p in folder.iterdir()) == sorted(entry['maps'])
        for name in entry['maps']:
            hashes[entry['directory']+'/'+name] = hashlib.sha256((folder/name).read_bytes()).hexdigest()
    for line in (path/'asset.mtl').read_text(encoding='utf-8').splitlines():
        if line.startswith('map_Kd '):
            assert (path/line[7:]).is_file()
    return manifest, hashes


def verify_psd(path, depth):
    # The isolated reader is verification tooling, not an application dependency.
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'.tools/psd-reader'))
    from psd_tools import PSDImage
    psd = PSDImage.open(path)
    assert psd.size == (7, 5) and psd.depth == depth
    assert [layer.name for layer in psd] == ['颜色 🧵', 'Gray + alpha']
    maximum = (1 << depth)-1
    expected = [[0.2, 0.4, 0.6, 0.8], [0.3, 0.3, 0.3, 0.7]]
    def unpack(raw):
        return list(raw) if depth == 8 else [int.from_bytes(raw[i:i+2], 'big') for i in range(0, len(raw), 2)]
    for layer, values in zip(psd, expected):
        assert layer.bbox == (0, 0, 7, 5)
        for channel, value in zip(layer._channels, values):
            samples = unpack(channel.get_data(7, 5, depth))
            assert len(samples) == 35 and all(abs(v-round(value*maximum)) <= 1 for v in samples)
    assert psd[0].visible and not psd[1].visible
    merged = psd._record.image_data.get_data(psd._record.header)
    for raw, value in zip(merged, expected[0]):
        assert all(abs(v-round(value*maximum)) <= 1 for v in unpack(raw))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', type=Path, required=True)
    args = parser.parse_args()
    output, exe = args.output.resolve(), args.executable.resolve()
    output.mkdir(parents=True, exist_ok=False)
    environment = dict(os.environ, APPDATA=str(output/'profile/roaming'),
        LOCALAPPDATA=str(output/'profile/local'), WGPU_BACKEND='dx12')
    mesh = output/'island.obj'
    mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n'
        'vt .25 .25\nvt .75 .25\nvt .75 .75\nvt .25 .75\n'
        'f 1/1 2/2 3/3\nf 1/1 3/3 4/4\n', encoding='ascii')
    session, project = output/'native-session.json', output/'delivery.twproj'
    evidence = dict(state='in_progress', binary_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
        artist_approval='open', photoshop_acceptance='open')
    def record():
        (output/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')
    record()
    with (output/'native.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(exe), '--workspace', str(output), '--session', str(session)],
            env=environment, stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
        client = None
        try:
            wait_until(session.exists)
            client = Client(session)
            client.set_view(window_size=[1400, 1000])
            client.import_asset(mesh, resolution=(32, 16))
            client.add_material_layer(1, 'Material', dict(type='fill'),
                channels=dict(base_color=[0.2, 0.4, 0.6, 1], roughness=[0.25]*4, metallic=[0.7]*4,
                    opacity=[0.4]*4), expected_revision=client.project()['revision'])
            client.wait_for_render(timeout=120)
            revision = client.project()['revision']
            baseline = client.export_asset(output/'source-maps',preset='standard',bit_depth=16,
                maps=['occlusion','roughness','metallic'],expected_revision=revision)
            client.wait_for_job(baseline['job_id'],timeout=120)
            source=[]
            for name in ('occlusion','roughness','metallic'):
                with Image.open(output/'source-maps/set_1'/(name+'.png')) as image:
                    source.append(image.getpixel((10,8)))
            expected_pixel=(round(source[0]/257),round((65535-source[1])/257),round(source[2]/257))
            controls = NativeControls(client, output)
            controls.click('asset-export-menu'); controls.click('asset-export-configure')
            controls.click('asset-export-template-orm')
            controls.click('asset-export-filename-pattern', fraction=0.95)
            client.send_input([dict(type='text', text='../')]); controls.consumed()
            assert '/' in client.view()['asset']['export_options']['template']['filename']
            controls.capture('01-invalid-name.png')
            # Recover through normal controls, without replacing drafts by API.
            controls.click('asset-export-template-standard'); controls.click('asset-export-template-orm')
            controls.click('asset-export-edit-map'); controls.click('asset-export-edit-map-3')
            controls.click('asset-export-component-invert-1')
            controls.click('asset-export-format'); controls.click('asset-export-format-tif')
            controls.click('asset-export-default-bits-16')
            controls.click('asset-export-padding'); controls.click('asset-export-padding-infinite')
            request = copy.deepcopy(client.view()['asset']['export_options'])
            assert request['format'] == 'tiff' and request['bit_depth'] == 16
            assert request['padding']['mode'] == 'infinite'
            assert request['template']['outputs'][-1]['channels'][1]['invert']
            controls.capture('02-packing-controls.png')
            controls.click('asset-export-destination')
            client.send_input([dict(type='text', text=str(output/'native-export'))]); controls.consumed()
            controls.capture('03-publication-controls.png')
            controls.click('asset-export-publish')
            wait_until(lambda: (output/'native-export/texture-workshop.json').exists(), timeout=120)
            manifest, expected_hashes = files(output/'native-export')
            with Image.open(output/'native-export/set_1/orm.tif') as image:
                assert image.size == (32,16) and image.tag_v2[258] == (16,16,16)
                pixel = image.convert('RGB').getpixel((10,8))
                assert all(abs(a-b) <= 1 for a,b in zip(pixel,expected_pixel)), (pixel,expected_pixel)
            assert manifest['materials'][0]['padding']['mode'] == 'infinite'
            assert client.project()['revision'] == revision
            evidence['native_controls_packing_format_padding_recovery'] = True
            record()
            client.save_asset_project(project, expected_revision=revision)
            for kind in ('cli', 'call'):
                template_path = output/(kind+'-template.json')
                saved = transport(exe,session,environment,kind,dict(path=str(template_path),
                    template=request['template'],expected_revision=revision),method='asset.export.template.save')
                assert saved['revision']==revision
                loaded = transport(exe,session,environment,kind,dict(path=str(template_path)),method='asset.export.template.get')
                assert loaded['template']==request['template']
                options = {k:v for k,v in request.items() if k!='template'}
                options.update(template_file=str(template_path), expected_revision=revision)
                plan = transport(exe,session,environment,kind,options,method='asset.export.plan')
                assert plan['total_sets']==1 and plan['sets'][0]['outputs'][-1]['filename']=='orm.tif'
                receipt = transport(exe,session,environment,kind,dict(options,path=str(output/kind)))
                client.wait_for_job(receipt['job_id'],timeout=120)
                assert files(output/kind)[1]==expected_hashes
                transport(exe,session,environment,kind,dict(options,expected_revision=revision-1),False,method='asset.export.plan')
            for format in ('tga','jpeg'):
                receipt = client.export_asset(output/format,preset='standard',format=format,expected_revision=revision)
                client.wait_for_job(receipt['job_id'],timeout=120)
                raster_manifest,_ = files(output/format)
                outputs = {o['id']:o for o in raster_manifest['materials'][0]['outputs']}
                assert outputs['height']['format']=='png' and outputs['height']['bit_depth']==16
            template = dict(version=1,name='Reader fixture',filename='{map}',outputs=[
                dict(id='colour',label='颜色 🧵',semantic='colour',binding='base_color',
                    channels=[dict(source='constant',value=v) for v in (0.2,0.4,0.6,0.8)]),
                dict(id='gray',label='Gray + alpha',semantic='data',
                    channels=[dict(source='constant',value=v) for v in (0.3,0.7)])])
            for depth in (8,16):
                folder = output/f'psd{depth}'
                receipt = client.export_asset(folder,preset='standard',format='psd',resolution=(7,5),
                    template=template,bit_depth=depth,expected_revision=revision)
                client.wait_for_job(receipt['job_id'],timeout=120)
                files(folder); verify_psd(folder/'set_1/maps.psd',depth)
            evidence['cli_stream_call_templates_plans_exports_and_stale_guards'] = True
            evidence['independent_psd_8_16_unicode_odd_dimensions_and_samples'] = True
            record()
        finally:
            close_window(process)
    with (output/'headless.log').open('w',encoding='utf-8') as log:
        session = output/'headless-session.json'
        process = subprocess.Popen([str(exe),'serve','--headless','--project',str(project),
            '--workspace',str(output),'--session',str(session)],env=environment,
            stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            wait_until(session.exists)
            client = Client(session)
            receipt = client.export_asset(output/'reopened',expected_revision=client.project()['revision'],**request)
            client.wait_for_job(receipt['job_id'],timeout=120)
            assert files(output/'reopened')[1]==expected_hashes
            evidence['reopen_custom_export_byte_equality'] = True
            client.call('session.close',expected_revision=client.project()['revision'])
            process.wait(timeout=30)
        finally:
            if process.poll() is None:
                process.terminate(); process.wait(timeout=30)
    evidence['state']='complete'; record()
    print(json.dumps(evidence,indent=2))


if __name__=='__main__':
    main()
