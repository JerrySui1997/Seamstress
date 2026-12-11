"""Paint a flat kilim-and-round-rug study with Texture Workshop operations.

Only UV geometry and a grayscale brush alpha are input resources. Fill layers,
paint strokes, masks and blending author every visible color in the editor.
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


class CarpetPainter:
    def __init__(self, client, resolution):
        self.c=client
        self.res=resolution
        p=client.call('asset.import',edit=True,path='carpet.obj',resolution=[resolution]*2)
        self.sid=p['asset']['texture_sets'][0]['id']
        self.mesh=client.call('asset.mesh')
        self.alpha=client.call('asset.image.import',edit=True,path='dry-brush-alpha.png',
            provenance='Original generated grayscale bristle stamp, coverage only; no reference-image color projection.')['resource']
        self.layers=[]
        self.count=0
        self.mask_count=0
        self.rng=random.Random(6417)

    def data(self,points,color,radius,angle=0,dry=True,opacity=.94,hardness=.88,seed=None):
        return {'evaluator_version':1,'reference_resolution':[self.res]*2,'mode':'paint',
            'brush':{'radius':radius*self.res,'hardness':hardness,'opacity':opacity,
                'flow':1,'spacing':.8 if dry else .2,'angle':angle,'size_jitter':.15 if dry else 0,
                'angle_jitter':.06 if dry else 0,'seed':seed if seed is not None else 4000+self.count,
                'alpha':self.alpha if dry else None,'channels':{'base_color':[*color,1]}},
            'path':{'space':'uv','points':points}}

    def circle_mask(self,inside):
        stroke=self.data([[.53,.59,1]],(0,0,0),.315,dry=False,opacity=1,hardness=.99,seed=731)
        return {'selection':None,'image':None,'inverted':inside,'strokes':[stroke]}

    def layer(self,name,color,paint=True,inside=None,opacity=1):
        lid=self.c.call('asset.layer.add',edit=True,texture_set_id=self.sid,name=name,
            channels=channels(color,.94),operation={'type':'paint' if paint else 'fill'})['selected_layer']
        update={}
        if inside is not None:
            update['mask']=self.circle_mask(inside)
            self.mask_count+=1
        if opacity!=1: update['opacity']=opacity
        if update: self.c.call('asset.layer.update',edit=True,texture_set_id=self.sid,layer_id=lid,**update)
        record={'name':name,'id':lid,'strokes':0,'circle_mask':inside}
        self.layers.append(record)
        return record,color

    def stroke(self,layer,points,radius,angle=0,dry=True,opacity=.94,hardness=.88):
        record,color=layer
        self.c.call('paint.stroke',edit=True,texture_set_id=self.sid,layer_id=record['id'],
            stroke=self.data(points,color,radius,angle,dry,opacity,hardness))
        record['strokes']+=1
        self.count+=1
        if self.count%10==0: print(f'Painted {self.count} carpet strokes',flush=True)

    def mark(self,layer,u,v,du,dv,radius,angle=0,opacity=.94,dry=True):
        points=[[u,v,.72],[u+du*.45,v+dv*.45,1],[u+du,v+dv,.65]]
        # Brush coverage may cross the canvas edge, but authored sample points
        # remain inside the supported 0–1 UV tile.
        points=[[max(0,min(1,x)),max(0,min(1,y)),pressure] for x,y,pressure in points]
        self.stroke(layer,points,
            radius,angle,dry,opacity)

    def capture(self,path):
        views=[{'name':'top-unlit','settings':{
            'camera':{'eye':[0,3.4,0],'target':[0,0,0],'up':[0,0,-1],
                'vertical_fov_degrees':37,'near':.01,'far':100},
            'mode':{'type':'unlit'},'light_direction':[.4,1,.2],
            'light_color':[1,1,1],'light_intensity':2,'ambient':.4,'exposure':0}}]
        self.c.ready()
        self.c.job('asset.capture',path=path,size=[1200,1200],views=views)

    def author(self):
        self.layer('01 Muted russet brown kilim ground',(.36,.20,.145),False)
        self.capture('before')
        tones=[self.layer('02 Diagonal warm russet planes',(.46,.285,.18),inside=False),
            self.layer('03 Diagonal umber red planes',(.285,.165,.13),inside=False),
            self.layer('04 Cooler brown olive planes',(.34,.285,.18),inside=False)]
        for row,v in enumerate([.035,.16,.285,.41,.535,.66,.785,.91]):
            for col,u in enumerate([.015,.345,.675]):
                self.mark(tones[(row+col)%3],u+self.rng.uniform(-.01,.01),v+self.rng.uniform(-.025,.025),
                    self.rng.uniform(.27,.34),self.rng.uniform(.09,.15),self.rng.uniform(.085,.12),
                    self.rng.uniform(.25,.52),self.rng.uniform(.50,.70))
        seams=self.layer('05 Irregular dark edge binding',(.26,.15,.115),inside=False,opacity=.55)
        for u in [.025,.976]:
            for v in [.08,.51]: self.mark(seams,u,v,.003,.35,.017,math.pi/2,.75)
        for v in [.025,.976]:
            for u in [.07,.53]: self.mark(seams,u,v,.37,.004,.017,0,.75)
        borders=self.layer('06 Broken worn double cream border',(.64,.54,.38),inside=False,opacity=.48)
        for inset in [.055,.105]:
            lo,hi=inset,1-inset
            edges=[((lo,lo),(hi,lo)),((hi,lo),(hi,hi)),((hi,hi),(lo,hi)),((lo,hi),(lo,lo))]
            for edge,(start,end) in enumerate(edges):
                for section,(t0,t1) in enumerate([(.0,.43),(.48,1.)]):
                    x0=start[0]+(end[0]-start[0])*t0; y0=start[1]+(end[1]-start[1])*t0
                    x1=start[0]+(end[0]-start[0])*t1; y1=start[1]+(end[1]-start[1])*t1
                    dry=(edge+section)%2==0
                    self.stroke(borders,[[x0,y0,.5],[(x0+x1)/2+.004,(y0+y1)/2-.004,.92],
                        [x1,y1,.32]],.017 if dry else .0085,angle=math.pi/2 if edge%2 else 0,
                        dry=dry,opacity=.65 if dry else .70,hardness=.74)
        motifs=self.layer('07 Abraded kilim diamond fragments',(.68,.55,.35),inside=False,opacity=.48)
        positions=[(u,v,.024,.035) for u in [.155,.85] for v in [.19,.37,.55,.73,.87]]+[
            (u,.155,.03,.028) for u in [.27,.41,.55,.69]]
        for i,(u,v,w,h) in enumerate(positions):
            du=self.rng.uniform(-.006,.006)
            self.stroke(motifs,[[u,v-h,.45],[u+w,v+.005,.9],[u+du,v+h,.4],
                [u-w,v-.004,.8],[u+.002,v-h+.005,.35]],.009 if i%3==0 else .0055,
                dry=i%3==0,opacity=.72,hardness=.75)
        abrasion=self.layer('08 Russet scumbles wearing away pattern',(.365,.215,.15),inside=False)
        for u,v,du,dv,r in [(.02,.17,.15,.06,.045),(.045,.52,.13,.08,.045),(.05,.86,.17,.06,.04),
            (.75,.94,.16,-.045,.045),(.84,.39,.14,.06,.043),(.80,.72,.16,.08,.055),
            (.28,.07,.19,.05,.04),(.58,.12,.21,.035,.045)]:
            self.mark(abrasion,u,v,du,dv,r,.4,.85)
        loweredge=self.layer('09 Painted umber lower circular edge',(.245,.18,.125),opacity=.50)
        self.stroke(loweredge,[[.53+.318*math.cos(t),.585+.318*math.sin(t),pr]
            for t,pr in [(3.35,.25),(3.9,.55),(4.5,.75),(5.1,.6),(5.8,.2)]],
            .009,dry=False,opacity=.6,hardness=.65)
        self.layer('10 Muted ochre circular rug ground',(.55,.43,.22),False,inside=True)
        shadow=self.layer('11 Connected diagonal umber gold planes',(.425,.34,.195),inside=True)
        for u,v,du,dv,r in [(.24,.35,.44,.20,.135),(.28,.28,.42,.17,.13),(.55,.39,.30,.22,.12),(.29,.72,.37,.17,.11)]:
            self.mark(shadow,u,v,du,dv,r,.42,.82)
        straw=self.layer('12 Broad angular straw light planes',(.68,.555,.30),inside=True)
        for u,v,du,dv,r in [(.22,.48,.47,.24,.14),(.28,.56,.44,.23,.12),(.23,.68,.35,.17,.12),(.48,.32,.31,.16,.10)]:
            self.mark(straw,u,v,du,dv,r,.48,.88)
        olive=self.layer('13 Cooler olive brown woven notes',(.46,.43,.265),inside=True)
        for u,v,du,dv in [(.27,.38,.32,.15),(.57,.60,.22,.18),(.35,.78,.32,.08)]:
            self.mark(olive,u,v,du,dv,.08,.45,.65)
        bristles=self.layer('14 Narrow diagonal broken golden bristles',(.64,.52,.29),inside=True)
        for u,v,du,dv in [(.28,.36,.30,.15),(.30,.42,.31,.17),(.30,.49,.34,.17),(.27,.60,.29,.15),
            (.35,.68,.29,.14),(.43,.76,.25,.10),(.59,.43,.21,.14),(.57,.53,.23,.17)]:
            self.mark(bristles,u,v,du,dv,.035,.48,.80)
        compass=self.layer('15 Pale tapered woven compass wedges',(.70,.585,.345),inside=True,opacity=.70)
        for end in [[.53,.79],[.73,.59],[.53,.39],[.34,.59]]:
            dx,dy=end[0]-.53,end[1]-.59
            angle=math.atan2(dy,dx)
            for t0,t1,r in [(0,.45,.026),(.38,.77,.018),(.70,1,.007)]:
                self.stroke(compass,[[.53+dx*t0,.59+dy*t0,.85],[.53+dx*t1,.59+dy*t1,.30]],
                    r,angle=angle,dry=False,opacity=.65,hardness=.76)
        self.stroke(compass,[[.53,.66,.45],[.59,.59,.65],[.53,.52,.35],[.47,.59,.55],[.53,.66,.4]],
            .006,dry=True,opacity=.65)
        wear=self.layer('16 Broken ochre overpainting across compass',(.565,.455,.25),inside=True)
        for u,v,du,dv,r in [(.39,.43,.31,.14,.06),(.36,.60,.32,.12,.055),(.42,.72,.22,.10,.045),
            (.30,.52,.35,.15,.04),(.55,.39,.19,.15,.04),(.54,.61,.25,.12,.035)]:
            self.mark(wear,u,v,du,dv,r,.45,.75)
        binding=self.layer('17 Interrupted abraded circular rim',(.65,.54,.31),inside=True,opacity=.50)
        for i,(a,b) in enumerate([(.04,.31),(.63,.99),(1.22,1.44),(1.8,2.18),(2.6,2.91),
            (3.22,3.46),(3.8,4.24),(4.7,4.91),(5.28,5.64)]):
            points=[[.53+r*math.cos(t),.59+r*math.sin(t),pr]
                for t,r,pr in [(a,.302,.25),((a+b)/2,.307,.85),(b,.30,.35)]]
            self.stroke(binding,points,.015 if i%2 else .0065,angle=(a+b)/2+math.pi/2,
                dry=bool(i%2),opacity=.65,hardness=.7)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('output',type=Path)
    p.add_argument('--executable',type=Path,default=Path('target/release/texture-workshop.exe'))
    p.add_argument('--resolution',type=int,default=1024)
    p.add_argument('--export-size',type=int,default=2048)
    a=p.parse_args()
    out=a.output.resolve(); out.mkdir(parents=True,exist_ok=False)
    (out/'carpet.obj').write_text('''mtllib carpet.mtl
v -1 0 1
v 1 0 1
v 1 0 -1
v -1 0 -1
vt 0 0
vt 1 0
vt 1 1
vt 0 1
vn 0 1 0
o Flat_Carpet_Surface
usemtl Carpet
f 1/1/1 2/2/1 3/3/1
f 1/1/1 3/3/1 4/4/1
''',encoding='utf8')
    (out/'carpet.mtl').write_text('newmtl Carpet\nKd .36 .20 .145\n',encoding='utf8')
    shutil.copy2(Path(__file__).resolve().parents[1]/'painterly_chair/resources/dry-brush-alpha.png',
        out/'dry-brush-alpha.png')
    exe=out/'texture-workshop.exe'; shutil.copy2(a.executable.resolve(),exe)
    c=AgentSession(exe,out)
    try:
        painter=CarpetPainter(c,a.resolution); painter.author(); c.ready()
        c.call('project.save',edit=True,path='editable.twproj')
        painter.capture('after')
        c.job('asset.export',path='carpet-export',preset='unity_urp_unlit',resolution=[a.export_size]*2)
        evidence={'layers':painter.layers,'paint_strokes':painter.count,'mask_strokes':painter.mask_count,
            'revision':c.revision,'mesh_hash':painter.mesh['mesh_hash'],'alpha_resource':painter.alpha,
            'authoring_resolution':a.resolution,'export_resolution':a.export_size,
            'diagnostics':c.call('asset.diagnostics'),
            'appearance':'All colors and motifs authored as editor fills, masks and paint strokes; alpha resource supplies coverage only.',
            'limitations':['A flat material study, without thickness, deformation or a height bake.',
                'CLI results do not establish native artist workflow or artist approval.']}
        (out/'evidence.json').write_text(json.dumps(evidence,indent=2),encoding='utf8')
        print(json.dumps({'paint_strokes':painter.count,'layers':len(painter.layers),'output':str(out)}),flush=True)
    finally:
        try: c.call('project.save',edit=True,path='checkpoint.twproj')
        finally: c.close()

if __name__=='__main__': main()
