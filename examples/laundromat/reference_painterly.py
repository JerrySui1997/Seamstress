"""Add editable hand-placed graphic marks to the existing washer archive."""
import argparse
import json
import shutil
import time
from pathlib import Path
from texture_assets import AgentSession

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('source', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--executable', type=Path, default=Path('target/release/texture-workshop.exe'))
    parser.add_argument('--resolution', type=int, default=2048)
    args = parser.parse_args()
    OUT = args.output.resolve()
    OUT.mkdir(parents=True, exist_ok=False)
    exe = OUT / 'texture-workshop.exe'
    shutil.copy2(args.executable, exe)
    shutil.copy2(args.source, OUT / 'source.twproj')
    c = AgentSession(exe, OUT)
    start = time.monotonic()
    try:
        project = c.call('project.open', edit=True, path='source.twproj')
        c.ready()
        c.job('asset.capture', path='before', size=[1024, 1024])
        obs = json.loads((OUT/'before/observation.json').read_text(encoding='utf-8'))
        camera = obs['images'][0]['settings']['camera']
        sets = {s['material']: s for s in project['asset']['texture_sets']}
        # Coordinates are deliberately hand-placed on the captured frontal view.
        groups = [
            ('Bold broken ink contours', [0.025,0.022,0.018,1], 0.004, 0.95, [
                [(222,358),(244,360),(263,362)], [(610,375),(632,378),(654,379)],
                [(224,402),(226,428),(229,449)], [(240,704),(243,729),(248,748)],
                [(614,790),(628,793),(642,796)], [(651,435),(650,456),(649,478)],
                [(280,401),(294,390),(310,384)], [(603,478),(609,496),(611,510)],
                [(590,687),(581,704),(569,719)], [(314,724),(329,735),(345,742)],
                [(226,350),(247,351),(264,352)], [(614,365),(636,368),(653,370)]]),
            ('Dark angled paint strokes', [0.16,0.14,0.11,1], 0.012, 0.67, [
                [(228,454),(241,469),(252,477)], [(614,438),(626,451),(637,459)],
                [(264,764),(281,775),(299,783)], [(562,778),(582,790),(602,797)],
                [(238,565),(245,584),(250,597)], [(626,580),(632,599),(635,616)],
                [(244,389),(254,397),(262,402)]]),
            ('Pale enamel brush accents', [0.97,0.90,0.73,1], 0.009, 0.65, [
                [(238,479),(249,490),(258,495)], [(606,458),(616,470),(625,478)],
                [(270,748),(284,755),(296,761)], [(577,758),(592,766),(605,772)],
                [(233,535),(239,551),(243,561)], [(640,632),(644,644),(646,655)]]),
            ('Control fascia painterly marks', [0.88,0.49,0.30,1], 0.005, 0.75, [
                [(222,332),(240,334),(256,335)], [(225,338),(239,339),(248,340)],
                [(501,341),(517,343),(532,344)], [(505,349),(519,350),(531,351)],
                [(626,308),(642,309),(655,310)], [(626,313),(639,314),(650,315)]])]
        # Pick against one coherent pre-edit evaluation before any layer mutation.
        resolved = []
        for name, color, radius, opacity, paths in groups:
            resolved.append((name, color, radius, opacity, [
                [c.call('asset.pick_view', camera=camera, size=[1024,1024], pixel=list(p))['hit'] for p in path]
                for path in paths]))
        layers = {}
        counts = {}
        for name, color, radius, opacity, paths in resolved:
            values = {'base_color': color}
            # All marked surfaces belong to the painted set; determine it from the first hit.
            layer = None
            count = 0
            for n, hits in enumerate(paths):
                if any(h is None for h in hits) or len({h['material'] for h in hits}) != 1:
                    continue
                s = sets[hits[0]['material']]
                if layer is None:
                    layer = c.call('asset.layer.add', edit=True, texture_set_id=s['id'], name=name,
                                   channels=values, operation={'type':'paint'})['selected_layer']
                    layers[name] = {'id':layer, 'texture_set':s['id']}
                if s['id'] != layers[name]['texture_set']:
                    continue
                stroke = {'evaluator_version':1, 'reference_resolution':s['resolution'], 'mode':'paint',
                    'brush':{'radius':radius*2048, 'hardness':0.65, 'opacity':opacity, 'flow':0.9,
                             'spacing':0.25, 'angle':0, 'size_jitter':0.15, 'angle_jitter':0,
                             'seed':100+n, 'alpha':None, 'channels':values},
                    'path':{'space':'surface', 'mesh_hash':hits[0]['mesh_hash'], 'radius_world':radius,
                            'points':[{'triangle':h['triangle'], 'barycentric':h['barycentric'],
                                       'pressure':p} for h,p in zip(hits,[0.20,1.0,0.15])]}}
                c.call('paint.stroke', edit=True, texture_set_id=s['id'], layer_id=layer, stroke=stroke)
                count += 1
            counts[name] = count
        c.ready()
        c.job('asset.capture', path='after', size=[1024,1024])
        c.call('project.save', edit=True, path='washer-painterly.twproj')
        export_start = time.monotonic()
        c.job('asset.export', path='washer-export', preset='unity_urp_lit', resolution=[args.resolution,args.resolution])
        evidence = {'layers':layers, 'strokes':counts, 'export_seconds':time.monotonic()-export_start,
                    'total_seconds':time.monotonic()-start, 'revision':c.revision, 'export_resolution':[args.resolution,args.resolution]}
        (OUT/'evidence.json').write_text(json.dumps(evidence, indent=2), encoding='utf-8')
        print(json.dumps(evidence), flush=True)
    finally:
        c.close()
        # Session credentials are transient and must not be retained in evidence.
        (OUT/'session.json').unlink(missing_ok=True)

if __name__ == '__main__':
    main()
