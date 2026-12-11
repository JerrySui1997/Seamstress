"""Editable chair study authored only with Texture Workshop CLI operations.

The mesh and brush stamp are inputs; all material appearance is authored by the
running editor. No reference-image projection or external material bake is used.
"""
import argparse
import json
import math
from pathlib import Path
import random
import shutil
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'laundromat'))
from texture_assets import AgentSession, channels


class ChairPainter:
    def __init__(self, client, resolution):
        self.c = client
        self.res = resolution
        p = client.call('asset.import', edit=True, path='painterly_chair.obj', resolution=[resolution]*2)
        self.mesh = client.call('asset.mesh')
        self.sets = {s['name']: s['id'] for s in p['asset']['texture_sets']}
        self.materials = {s['material']: s['id'] for s in p['asset']['texture_sets']}
        self.layers = []
        self.count = 0
        self.skipped = 0
        self.rng = random.Random(82251)
        self.alpha = client.call('asset.image.import', edit=True, path='dry-brush-alpha.png',
            provenance='Original imagegen grayscale dry-brush bristle stamp, sampled red channel.')['resource']

    def layer(self, material, name, color, paint=True, parts=()):
        sid = self.sets[material]
        values = channels(color, .94)
        lid = self.c.call('asset.layer.add', edit=True, texture_set_id=sid, name=name,
            channels=values, operation={'type':'paint' if paint else 'fill'})['selected_layer']
        if parts:
            targets = [i for i,p in enumerate(self.mesh['parts']) if p.startswith(parts)]
            if not targets: raise ValueError(parts)
            selection = self.c.call('selection.create', edit=True, name=name,
                mesh_hash=self.mesh['mesh_hash'], kind='part', targets=targets)['selection_id']
            self.c.call('asset.layer.update', edit=True, texture_set_id=sid, layer_id=lid,
                mask={'selection':selection,'image':None,'inverted':False,'strokes':[]})
        self.layers.append({'material':material,'name':name,'id':lid,'strokes':0})
        return sid,lid,values

    def stroke(self, layer, points, radius, angle=0, uv=False, dry=True, opacity=.96):
        sid,lid,values = layer
        if uv:
            path={'space':'uv','points':points}
            pxradius=radius*self.res
        else:
            samples=[]
            for axis,x,y,pressure in points:
                if axis=='front': origin,direction=[x,y,3],[0,0,-1]
                elif axis=='top': origin,direction=[x,3,-y],[0,-1,0]
                elif axis=='right': origin,direction=[3,y,-x],[-1,0,0]
                else: origin,direction=[-3,y,-x],[1,0,0]
                # Imported bevel edges can produce a tiny negative barycentric
                # from the read-only ray picker. Move only that ray off the edge.
                for attempt in range(3):
                    try:
                        hit=self.c.call('asset.pick',origin=origin,direction=direction)['hit']
                        break
                    except RuntimeError as error:
                        if 'Barycentric coordinates' not in str(error) or attempt==2:
                            raise
                        origin[0 if axis in ('front','top') else 2]+=.00013
                if hit is not None and self.materials[hit['material']]==sid:
                    samples.append({'triangle':hit['triangle'],'barycentric':hit['barycentric'],'pressure':pressure})
            if not samples:
                self.skipped+=1
                return
            path={'space':'surface','mesh_hash':self.mesh['mesh_hash'],'points':samples,'radius_world':radius}
            pxradius=radius*self.res
        stroke={'evaluator_version':1,'reference_resolution':[self.res]*2,'mode':'paint',
            'brush':{'radius':pxradius,'hardness':.88 if dry else .65,'opacity':opacity,'flow':.98,
            'spacing':.7 if dry else .22,'angle':angle,'size_jitter':.18,'angle_jitter':.07,
            'seed':1000+self.count,'alpha':self.alpha if dry else None,'channels':values},'path':path}
        self.c.call('paint.stroke',edit=True,texture_set_id=sid,layer_id=lid,stroke=stroke)
        self.count+=1
        next(layer for layer in self.layers if layer['id']==lid)['strokes']+=1
        if self.count%10==0: print(f'Authored {self.count} brush strokes',flush=True)

    def mark(self,layer,axis,x,y,dx,dy,radius,angle=0,opacity=.96,dry=True):
        self.stroke(layer,[(axis,x,y,.68),(axis,x+dx*.5,y+dy*.5,1),
                          (axis,x+dx,y+dy,.75)],radius,angle,opacity=opacity,dry=dry)

    def author(self):
        self.layer('Upholstery','01 Rust red woven upholstery',(.57,.20,.12),False)
        self.layer('Upholstery','02 Dark walnut feet',(.075,.043,.028),False,('Chair_Foot_',))
        self.layer('Throw','01 Olive green cloth',(.22,.30,.11),False)
        self.c.ready()
        self.c.job('asset.capture',path='before',size=[1200,1200],views=[{
            'name':'front-unlit','settings':{
                'camera':{'eye':[3,2.3,4],'target':[0,1,0],'up':[0,1,0],
                          'vertical_fov_degrees':37,'near':.01,'far':100},
                'mode':{'type':'unlit'},'light_direction':[-.5,1,.7],
                'light_color':[1,.94,.83],'light_intensity':2.1,'ambient':.42,'exposure':0}}])
        parts=('Chair_Base','Chair_Back','Chair_Seat','Chair_Arm')
        planes=self.layer('Upholstery','03 Broad burgundy shadow planes',(.34,.095,.085),parts=parts)
        for x in [-.64,-.12,.40]: self.mark(planes,'front',x,.30,.32,.015,.25,math.pi/2,dry=False)
        for x in [-.93,.87]: self.mark(planes,'front',x,.52,.03,.34,.23,0,dry=False)
        self.mark(planes,'right',.30,.68,.20,.12,.27,.1,dry=False)
        self.mark(planes,'front',.59,.93,.01,.40,.18,0,dry=False)
        lightplanes=self.layer('Upholstery','04 Broad terracotta light planes',(.71,.285,.135),parts=parts)
        for x in [-.88,.88]: self.mark(lightplanes,'top',x,-.62,.02,.75,.23,0,dry=False)
        for x in [-.48,-.08,.32]: self.mark(lightplanes,'top',x,-.65,.27,.12,.20,math.pi/2,dry=False)
        self.mark(lightplanes,'front',.64,1.30,.06,.38,.23,0,dry=False)
        shadow=self.layer('Upholstery','05 Burgundy cavities and undercuts',(.37,.10,.09),parts=parts)
        # Deliberate broad, opaque purple-red marks beneath seat, arms and back.
        for x in [-.78,-.45,-.12,.22,.54,.79]: self.mark(shadow,'front',x,.28,.17,.02,.12,.1)
        for x in [-.95,.86]:
            for z in [.50,.68,.87]: self.mark(shadow,'front',x,z,.06,.09,.105,1.3)
        for x in [-.61,.48]: self.mark(shadow,'front',x,1.24,.04,.40,.13,1.6)
        for side in ['right','left']:
            self.mark(shadow,side,-.35,.40,.6,.02,.13,.1)
            self.mark(shadow,side,.58,1.12,.03,.45,.14,1.5)
        warm=self.layer('Upholstery','06 Orange dry brush on lit planes',(.73,.30,.145),parts=parts)
        for x in [-.97,-.86,.79,.94]:
            for y in [-.69,-.28,.15]: self.mark(warm,'top',x,y,.05,.26,.16,0)
        for x in [-.55,-.22,.15,.48]: self.mark(warm,'top',x,-.64,.21,.16,.12,-.2)
        for x in [-.84,.57,.83]: self.mark(warm,'front',x,1.55,.10,.20,.16,0)
        self.mark(warm,'top',.74,.60,.15,.04,.15)
        variations=self.layer('Upholstery','07 Broken terracotta dry brush',(.64,.235,.145),parts=parts)
        for x in [-.99,.86]:
            for z in [.59,.82,1.03]: self.mark(variations,'front',x,z,.10,.06,.11,.4)
        for x in [-.55,-.18,.23,.58]: self.mark(variations,'front',x,.42,.18,.025,.105,.05)
        for side in ['right','left']:
            for y,z in [(-.55,.68),(-.12,.89),(.32,1.05),(.63,1.54)]:
                self.mark(variations,side,y,z,.20,.10,.17,.4)
        edge=self.layer('Upholstery','08 Sparse peach broken edges',(.79,.37,.19),parts=parts)
        for x in [-1.02,.99]:
            for y in [-.65,-.08]: self.mark(edge,'top',x,y,.025,.16,.055,1.4,.85)
        for x in [-.52,-.05,.42]: self.mark(edge,'top',x,-.735,.13,.01,.055,0,.85)
        for x in [-.87,.66]: self.mark(edge,'front',x,1.73,.14,.03,.06,.1,.85)
        folds=self.layer('Throw','02 Deep green fold brushwork',(.115,.19,.065))
        for i,u in enumerate([.12,.27,.44,.61,.79,.91]):
            for v in [.22,.57]:
                self.stroke(folds,[[u,v,.7],[u+.025,v+.13,1],[u-.015,v+.27,.55]],.032,1.5,uv=True)
        light=self.layer('Throw','03 Olive fold ridge paint',(.33,.40,.15))
        for u in [.18,.38,.56,.73]:
            self.stroke(light,[[u,.30,.6],[u+.025,.48,1],[u+.01,.67,.65]],.035,1.5,uv=True)
        pattern=self.layer('Throw','04 Ochre irregular diamond outlines',(.70,.59,.24))
        # Sparse, independently pressured woven diamonds; rows follow cloth UVs.
        for row,v in enumerate([.16,.36,.56,.76,.91]):
            for col,u in enumerate([.18,.43,.68,.88]):
                u+=.018*math.sin(row*3+col)
                w=.060 if col==3 else .083
                h=.068
                self.stroke(pattern,[[u,v-h,.62],[u+w,v+.008,.9],[u+.012,v+h,.7],
                    [u-w,v-.008,1],[u,v-h,.6]],.0065,0,uv=True,dry=False,opacity=.92)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('geometry',type=Path)
    p.add_argument('output',type=Path)
    p.add_argument('--executable',type=Path,default=Path('target/release/texture-workshop.exe'))
    p.add_argument('--resolution',type=int,default=1024)
    p.add_argument('--export-size',type=int,default=2048)
    a=p.parse_args()
    out=a.output.resolve(); out.mkdir(parents=True,exist_ok=False)
    for ext in ['obj','mtl']:
        path=a.geometry/f'painterly_chair.{ext}'
        if path.exists(): shutil.copy2(path,out/path.name)
    shutil.copy2(Path(__file__).parent/'resources/dry-brush-alpha.png',out/'dry-brush-alpha.png')
    exe=out/'texture-workshop.exe'; shutil.copy2(a.executable.resolve(),exe)
    c=AgentSession(exe,out)
    try:
        painter=ChairPainter(c,a.resolution); painter.author(); c.ready()
        c.call('project.save',edit=True,path='painterly_chair.twproj')
        views=[]
        for name,eye in [('front',[3,2.3,4]),('reverse',[-3,2.2,-4])]:
            for mode in ['lit','unlit']:
                views.append({'name':f'{name}-{mode}','settings':{
                    'camera':{'eye':eye,'target':[0,1,0],'up':[0,1,0],'vertical_fov_degrees':37,'near':.01,'far':100},
                    'mode':{'type':mode},'light_direction':[-.5,1,.7],'light_color':[1,.94,.83],
                    'light_intensity':2.1,'ambient':.42,'exposure':0}})
        c.job('asset.capture',path='observations',size=[1200,1200],views=views)
        c.job('asset.export',path='chair-export',preset='unity_urp_lit',resolution=[a.export_size]*2)
        evidence={'layers':painter.layers,'brush_strokes':painter.count,'skipped_rays':painter.skipped,
            'revision':c.revision,'authoring_resolution':a.resolution,'export_resolution':a.export_size,
            'alpha_resource':painter.alpha,'diagnostics':c.call('asset.diagnostics'),
            'limitations':['CLI authoring; native artist workflow and artist approval not established.',
              'Light and cavity accents are authored brush marks; no external bake or reference projection.']}
        (out/'evidence.json').write_text(json.dumps(evidence,indent=2),encoding='utf8')
        print(json.dumps({'brush_strokes':painter.count,'layers':len(painter.layers),'output':str(out)}),flush=True)
    finally:
        try:
            c.call('project.save',edit=True,path='checkpoint.twproj')
        finally:
            c.close()

if __name__=='__main__': main()
