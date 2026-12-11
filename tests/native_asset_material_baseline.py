"""Shared fixed-view material baseline on the current normal editor, without a build."""
import argparse
import copy
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import time
import traceback
import zipfile

from native_asset_workflow import Client, REPO, close_window, wait_until
from native_asset_stabilization import NativeControls


EDITOR_SHA = 'ca7027df9203cf3ff149887191f4e54476a3df6f2579eec8947e9d28917372ae'


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def framed_detail(settings, positions):
    settings = copy.deepcopy(settings)
    low = [min(p[i] for p in positions) for i in range(3)]
    high = [max(p[i] for p in positions) for i in range(3)]
    center = [(a+b)*.5 for a,b in zip(low, high)]
    radius = max(.01, math.dist(low, high)*.5)
    camera = settings['camera']
    direction = [a-b for a,b in zip(camera['eye'], camera['target'])]
    magnitude = math.sqrt(sum(v*v for v in direction))
    camera.update(eye=[c+d/magnitude*radius*3. for c,d in zip(center,direction)],
                  target=center, near=max(1e-6,radius*.01), far=radius*10.)
    return settings


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', type=Path, default=REPO/'target/debug/texture-workshop.exe')
    parser.add_argument('--washer-only', action='store_true')
    args = parser.parse_args()
    output, executable = args.output.resolve(), args.executable.resolve()
    assert sha(executable) == EDITOR_SHA, 'Baseline must use the agreed existing editor snapshot'
    output.mkdir(parents=True, exist_ok=False)
    source01 = REPO/'outputs/laundromat-20261114-01/washer.obj'
    source03 = REPO/'outputs/laundromat-20261114-03/washer.obj'
    character = REPO/'outputs/swordgirl-quality-proof-20261115-01/project/23-native-material-paint.twproj'
    originals = {str(path): sha(path) for path in [source01,source03,character]}
    projects = output/'projects'; projects.mkdir()
    character_copy = projects/'swordgirl-baseline.twproj'
    if not args.washer_only: shutil.copy2(character, character_copy)
    washer_inputs = {}
    for suffix,source in [('01',source01),('03',source03)]:
        directory = output/'inputs'/suffix; directory.mkdir(parents=True)
        shutil.copy2(source,directory/'washer.obj')
        shutil.copy2(source.with_suffix('.mtl'),directory/'washer.mtl')
        washer_inputs[suffix] = directory/'washer.obj'
    jacket_positions=[]
    if not args.washer_only:
        with zipfile.ZipFile(character) as archive:
            manifest = json.loads(archive.read('manifest.json'))
            mesh = json.loads(archive.read('assets/'+manifest['mesh_blob']))
            jacket = {i for i,name in enumerate(mesh['parts']) if name=='Jacket_low'}
            jacket_positions = [mesh['vertices'][index]['position'] for triangle in mesh['triangles']
                                if triangle['part'] in jacket for index in triangle['vertices']]
    evidence = dict(state='in_progress',started=time.time(),editor_sha256=EDITOR_SHA,
        original_sources=originals,preview_limit=1024,assets={},artist_approval='open')
    def record(stage=None):
        if stage: evidence['stage']=stage
        (output/'evidence.json').write_text(json.dumps(evidence,indent=2),encoding='utf-8')
        if stage: print(json.dumps(dict(stage=stage,seconds=round(time.time()-evidence['started'],2))),flush=True)
    record('startup')
    environment = dict(os.environ,APPDATA=str(output/'profile/roaming'),
                       LOCALAPPDATA=str(output/'profile/local'),WGPU_BACKEND='dx12')
    session = output/'native-session.json'
    with (output/'native.log').open('w',encoding='utf-8') as log:
        process = subprocess.Popen([str(executable),'--workspace',str(output),'--session',str(session)],
            env=environment,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
        evidence['owned_pid']=process.pid
        try:
            wait_until(session.exists); client=Client(session); controls=NativeControls(client,output)
            client.set_view(window_size=[1400,1000])
            def revision(): return client.project()['revision']
            def ready():
                controls.idle();client.wait_for_render(timeout=600)
                wait_until(lambda:client.view()['asset']['display_ready'],timeout=600)
            def capture_case(name, positions=None):
                ready(); controls.click('asset-view-material');controls.idle()
                settings = copy.deepcopy(client.view()['asset']['view'])
                settings.update(mode=dict(type='lit'),light_direction=[.4,.8,.6],
                    light_color=[1.,1.,1.],light_intensity=3.,ambient=.2,exposure=0.)
                detail = framed_detail(settings,positions) if positions else copy.deepcopy(settings)
                # The observation bundle already supplies unlit/normal/UV/data
                # passes for each view; do not request duplicate colour views.
                views=[dict(name='full-material',settings=settings),dict(name='detail-material',settings=detail)]
                case = output/name;case.mkdir()
                (case/'views.json').write_text(json.dumps(views,indent=2),encoding='utf-8')
                diagnostics=client.asset_diagnostics()
                (case/'uv-diagnostics.json').write_text(json.dumps(diagnostics,indent=2),encoding='utf-8')
                if name=='washer':
                    by_set={item['texture_set_id']:item for item in diagnostics.get('diagnostics',diagnostics)['texture_sets']}
                    for target in sets:
                        result=by_set[target['id']]; hardware='hardware' in target['name'].lower()
                        assert result['sampled_overlap_fraction']==0 and result['degenerate_uv_triangles']==0
                        ranges=result['channel_ranges']
                        expected=[(.24,.85),(0.,1.)] if hardware and rubber else [(.32,.32),(0.,0.)]
                        for channel,(minimum,maximum) in zip(['roughness','metallic'],expected):
                            assert abs(ranges[channel]['minimum'][0]-minimum)<1e-5,(channel,ranges[channel],expected)
                            assert abs(ranges[channel]['maximum'][0]-maximum)<1e-5,(channel,ranges[channel],expected)
                    evidence['washer_scalar_values_and_uv_coverage_verified']=True
                record(name+'-capturing')
                job=client.capture_asset(case/'captures',size=(1024,1024),views=views,expected_revision=revision())
                client.wait_for_job(job['job_id'],timeout=600)
                controls.capture(name+'-native.png')
                evidence['assets'][name]=dict(views=str(case/'views.json'),diagnostics=str(case/'uv-diagnostics.json'),
                    captures=str(case/'captures'),revision=revision(),mesh=client.mesh(),
                    texture_sets=client.project()['asset']['texture_sets'])
                record(name+'-complete')
            if not args.washer_only:
                record('washer-03-uv-diagnostics')
                client.import_asset(washer_inputs['03'],resolution=(1024,1024))
                diagnostics03=client.asset_diagnostics()
                (output/'washer-03-uv-diagnostics.json').write_text(json.dumps(diagnostics03,indent=2),encoding='utf-8')
            record('washer-01-material-baseline')
            client.import_asset(washer_inputs['01'],resolution=(1024,1024))
            mesh_info=client.mesh();sets=client.project()['asset']['texture_sets']
            def scalar(value): return [value,value,value,1.]
            for texture_set in sets:
                hardware='hardware' in texture_set['name'].lower()
                client.add_material_layer(texture_set['id'],'Baseline / '+('metal hardware' if hardware else 'painted enamel'),
                    dict(type='fill'),channels=dict(base_color=[.8,.8,.8,1.],roughness=scalar(.24 if hardware else .32),
                        metallic=scalar(1. if hardware else 0.),normal=[0.,0.,1.,1.],height=scalar(0.),opacity=[1.]*4),
                    expected_revision=revision())
            rubber=[i for i,name in enumerate(mesh_info['parts']) if 'rubberseal' in name.lower().replace('_','')]
            if rubber:
                selected=client.create_selection('Baseline / rubber seal',mesh_info['mesh_hash'],kind='part',targets=rubber,expected_revision=revision())
                hardware=next(s for s in sets if 'hardware' in s['name'].lower())
                layer=client.add_material_layer(hardware['id'],'Baseline / rubber seal',dict(type='fill'),
                    channels=dict(base_color=[.025,.025,.025,1.],roughness=scalar(.85),metallic=scalar(0.)),
                    expected_revision=revision())['selected_layer']
                client.update_material_layer_mask(hardware['id'],layer,expected_revision=revision(),selection=selected['selection_id'])
            client.save_project(projects/'washer-baseline.twproj')
            low,high=mesh_info['bounds'];extent=[b-a for a,b in zip(low,high)]
            corner=[high[0]-.12*extent[0],low[1]+.8*extent[1],high[2]-.12*extent[2]]
            detail_positions=[[c-sign*.175*span for c,span in zip(corner,extent)] for sign in [-1,1]]
            capture_case('washer',detail_positions)
            evidence['assets']['washer']['project']=str(projects/'washer-baseline.twproj')
            evidence['assets']['washer']['baseline_material_setup']='Neutral source-Kd enamel/metal with explicit named rubber-seal part; no projection or wear.'
            if args.washer_only:
                assert all(sha(Path(path))==checksum for path,checksum in originals.items())
                evidence.update(state='complete',seconds=time.time()-evidence['started']);record('complete')
                return
            record('swordgirl-open')
            identity=client.capabilities()['session_id']; request='shared-baseline-character-open'
            parameters=dict(path=str(character_copy),expected_revision=revision(),session_id=identity,request_id=request)
            try: client.call('project.open',**parameters)
            except (TimeoutError,RuntimeError) as error:
                if isinstance(error,TimeoutError) or 'time' in str(error).lower():
                    client.wait_for_preparation(request,session_id=identity,timeout=180,
                        original_method='project.open',original_parameters=parameters)
                else: raise
            before=client.project()
            capture_case('swordgirl',jacket_positions)
            assert client.project()==before,'Baseline inspection changed authored character state'
            assert sha(character_copy)==originals[str(character)],'Portable baseline must preserve authored source bytes'
            evidence['assets']['swordgirl'].update(project=str(character_copy),authored_source_unchanged=True,
                proof_texture_set=2,proof_regions=['Jacket_low','UnderSuit_low','BackDressCloth_low','sideDressCloth_low'],
                excluded_new_authoring=['Cornea','Eyes','RobotArm_RobotLeg'])
            assert all(sha(Path(path))==checksum for path,checksum in originals.items())
            evidence.update(state='complete',seconds=time.time()-evidence['started']);record('complete')
        except Exception:
            evidence.update(state='failed',seconds=time.time()-evidence['started'])
            (output/'failure.txt').write_text(traceback.format_exc(),encoding='utf-8')
            try: controls.capture('failure.png')
            except Exception: pass
            raise
        finally: record();close_window(process)


if __name__=='__main__': main()
