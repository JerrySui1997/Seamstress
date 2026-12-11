"""Author two editable painterly rug materials through Texture Workshop."""
import argparse, json, math, random, shutil
from pathlib import Path
from paint_carpet import CarpetPainter, AgentSession, channels

class Rugs(CarpetPainter):
    def __init__(self,c,res,mesh):
        self.c=c; self.res=res
        p=c.call('asset.import',edit=True,path=mesh,resolution=[res,res])
        self.sets={x['name']:x['id'] for x in p['asset']['texture_sets']}
        self.mesh=c.call('asset.mesh')
        self.alpha=c.call('asset.image.import',edit=True,path='dry-brush-alpha.png',provenance='Grayscale bristle coverage only')['resource']
        self.layers=[]; self.count=0; self.mask_count=0; self.rng=random.Random(6417)
    def capture(self,path):
        views=[{'name':'top-unlit','settings':{'camera':{'eye':[0,6.3,0],'target':[0,0,0],'up':[0,0,-1],'vertical_fov_degrees':37,'near':.01,'far':100},'mode':{'type':'unlit'},'light_direction':[.4,1,.2],'light_color':[1,1,1],'light_intensity':2,'ambient':.4,'exposure':0}}]
        self.c.ready(); self.c.job('asset.capture',path=path,size=[1200,1200],views=views)
    def select(self,name): self.sid=self.sets[name]
    def line(self,layer,a,b,r=.005,op=.7):
        self.stroke(layer,[[*a,1],[*b,1]],r,dry=False,opacity=op,hardness=1)
    def field(self,palette,n):
        layers=[self.layer(name,col) for name,col in palette]
        for i in range(n):
            u=self.rng.uniform(.02,.92); v=self.rng.uniform(.02,.92)
            angle=self.rng.choice([.20,.35,.5,-.12]); length=self.rng.uniform(.07,.28)
            self.mark(layers[i%len(layers)],u,v,length*math.cos(angle),length*math.sin(angle),self.rng.uniform(.025,.09),angle,self.rng.uniform(.3,.72))
    def author(self):
        self.select('Red_Kilim')
        self.layer('Wine red ground',(.35,.21,.18),False)
        red=[self.layer('Front russet plane',(.60,.35,.22)),self.layer('Right cool brown plane',(.40,.32,.24)),self.layer('Deep burgundy edge',(.30,.16,.15))]
        for layer,u,v,du,dv,r,ang in [(red[0],.13,.17,.38,.03,.105,.05),(red[0],.23,.29,.30,.03,.085,.08),(red[1],.66,.17,.22,.04,.095,.1),(red[2],.05,.30,.02,.32,.065,1.5),(red[2],.92,.38,-.02,.30,.065,1.6)]: self.mark(layer,u,v,du,dv,r,ang,.8)
        for i in range(12):
            u=self.rng.uniform(.15,.8); v=self.rng.uniform(.13,.34)
            self.mark(red[i%2],u,v,.10,.01,.018,.05,.45)
        border=self.layer('Worn flax border',(.62,.46,.34),opacity=.7)
        for inset in [.035,.060]:
            for a,b in [((inset,inset),(1-inset,inset)),((1-inset,inset),(1-inset,1-inset)),((1-inset,1-inset),(inset,1-inset)),((inset,1-inset),(inset,inset))]: self.line(border,a,b,.004,.75)
        motif=self.layer('Faded edge diamonds',(.66,.46,.33),opacity=.66)
        for x in [.14,.20,.26,.32,.38,.44,.56,.62,.68,.74,.80,.86]:
            for y in [.09,.91]:
                pts=[(x,y-.015),(x+.015,y),(x,y+.015),(x-.015,y),(x,y-.015)]
                self.stroke(motif,[[x,y,.75] for x,y in pts],.0035,dry=False,opacity=.8,hardness=.85)
        self.select('Gold_Round')
        self.layer('Golden woven ground',(.62,.53,.30),False)
        self.field([('Honey light',(.73,.63,.40)),('Earth ochre',(.50,.46,.31)),('Olive shade',(.49,.43,.25)),('Straw glaze',(.69,.55,.30)),('Warm amber',(.68,.45,.18))],18)
        masses=[self.layer('Broad light ochre plane',(.73,.63,.40)), self.layer('Broad olive shadow plane',(.50,.46,.31)), self.layer('Broad warm gold plane',(.68,.52,.27))]
        for layer,u,v,du,dv,r,ang in [(masses[0],.18,.25,.32,.16,.12,.3),(masses[0],.23,.46,.28,.12,.10,.3),(masses[1],.55,.58,.27,.10,.12,-.2),(masses[2],.20,.72,.32,-.08,.10,-.3)]: self.mark(layer,u,v,du,dv,r,ang,.8)
        rim=self.layer('Broken golden binding',(.76,.60,.32),opacity=.7)
        for start in [0,.7,1.5,2.3,3.2,4,4.9,5.6]:
            pts=[[.5+.47*math.cos(start+i*.065),.5+.47*math.sin(start+i*.065),.65] for i in range(8)]
            self.stroke(rim,pts,.006,dry=False,opacity=.65)
        facet=self.layer('Compass pale filled facets',(.76,.65,.43),opacity=.77)
        facet_dark=self.layer('Compass ochre shadow facets',(.65,.53,.32),opacity=.75)
        # Construct triangular facets with adjacent narrow brush strokes in UV space.
        center=(.49,.5)
        for ang in [i*math.pi/4 for i in range(8)]:
            ca,sa=math.cos(ang),math.sin(ang)
            for j in range(48):
                t=j/47; along=t*(.30 if (round(ang/(math.pi/4))%2)==0 else .23); half=.09*(1-t)
                a=(center[0]+ca*along-sa*half,center[1]+sa*along+ca*half)
                b=(center[0]+ca*along+sa*half,center[1]+sa*along-ca*half)
                mid=(center[0]+ca*along,center[1]+sa*along)
                self.line(facet,a,mid,.006,.95)
                self.line(facet_dark,mid,b,.006,.95)
        wear=self.layer('Broken ochre scumbling on ornament',(.61,.47,.24),opacity=.55)
        for i in range(8):
            u=self.rng.uniform(.23,.68); v=self.rng.uniform(.25,.7)
            self.mark(wear,u,v,.13,.055,self.rng.uniform(.018,.04),.4,.5)

def legacy_main():
    p=argparse.ArgumentParser(); p.add_argument('output',type=Path); p.add_argument('mesh',type=Path); p.add_argument('--executable',type=Path,default=Path('target/release/texture-workshop.exe')); p.add_argument('--resolution',type=int,default=1024); p.add_argument('--export-size',type=int,default=2048); a=p.parse_args()
    out=a.output.resolve(); out.mkdir(parents=True,exist_ok=False)
    shutil.copy2(a.mesh,out/a.mesh.name)
    mtl=a.mesh.with_suffix('.mtl')
    if mtl.exists(): shutil.copy2(mtl,out/mtl.name)
    shutil.copy2(Path(__file__).resolve().parents[1]/'painterly_chair/resources/dry-brush-alpha.png',out/'dry-brush-alpha.png')
    exe=out/'texture-workshop.exe'; shutil.copy2(a.executable.resolve(),exe)
    c=AgentSession(exe,out)
    try:
        painter=Rugs(c,a.resolution,a.mesh.name); painter.author(); c.ready(); c.call('project.save',edit=True,path='editable.twproj'); painter.capture('after'); c.job('asset.export',path='rug-export',preset='unity_urp_unlit',resolution=[a.export_size]*2)
        (out/'evidence.json').write_text(json.dumps({'layers':painter.layers,'paint_strokes':painter.count,'revision':c.revision,'sets':painter.sets,'diagnostics':c.call('asset.diagnostics')},indent=2))
    finally: c.close()












def revise(source, output):
    output=output.resolve(); output.mkdir(parents=True,exist_ok=False)
    shutil.copy2(source,output/'source.twproj')
    shutil.copy2(Path(__file__).resolve().parent/'resources/woven-pigment-coverage.png',output/'pigment.png')
    exe=output/'texture-workshop.exe'; shutil.copy2('target/release/texture-workshop.exe',exe)
    c=AgentSession(exe,output)
    try:
        p=c.call('project.open',edit=True,path='source.twproj')
        sets={x['name']:x['id'] for x in p['asset']['texture_sets']}
        r=Rugs.__new__(Rugs); r.c=c; r.res=1024; r.sets=sets; r.layers=[]; r.count=0; r.mask_count=0; r.rng=random.Random(25)
        r.alpha=c.call('asset.image.import',edit=True,path='pigment.png',provenance='Grayscale pigment coverage, no design or color')['resource']
        for name,planes in [('Gold_Round',[(.73,.63,.40,.18,.26,.33,.11,.16),(.50,.46,.31,.52,.65,.27,-.08,.14),(.48,.39,.24,.61,.22,.17,.14,.12)]),('Red_Kilim',[(.55,.28,.18,.14,.18,.42,.015,.10),(.42,.30,.23,.66,.16,.20,.08,.10)])]:
            r.select(name)
            for i,(red,green,blue,u,v,du,dv,rad) in enumerate(planes):
                layer=r.layer('Opaque regional pigment plane '+str(i+1),(red,green,blue))
                r.mark(layer,u,v,du,dv,rad,0,1,dry=False)
                c.call('asset.layer.move',edit=True,texture_set_id=r.sid,layer_id=layer[0]['id'],destination=1+i)
            for i,(color,inverted) in enumerate([((.72,.62,.45),False),((.28,.22,.15),True)]):
                layer=r.layer('Woven pigment glaze '+str(i+1),color,paint=False,opacity=.13)
                c.call('asset.layer.update',edit=True,texture_set_id=r.sid,layer_id=layer[0]['id'],mask={'selection':None,'image':r.alpha,'inverted':inverted,'strokes':[]})
        r.select('Gold_Round'); hem=r.layer('Cool worn edge hem',(.62,.60,.53),opacity=.6)
        for start,end in [(3.8,4.25),(4.38,4.8),(4.95,5.35),(5.5,5.9)]:
            pts=[[.5+.465*math.cos(start+(end-start)*i/8),.5+.465*math.sin(start+(end-start)*i/8),.85] for i in range(9)]
            r.stroke(hem,pts,.008,dry=False,opacity=.65)
        c.ready(); c.call('project.save',edit=True,path='editable.twproj'); r.capture('after'); c.job('asset.export',path='rug-export',preset='unity_urp_unlit',resolution=[2048,2048])
        (output/'evidence.json').write_text(json.dumps({'revision':c.revision,'source':'04 editable project','layers':r.layers,'diagnostics':c.call('asset.diagnostics')},indent=2))
    finally: c.close()

def revise_underlays(source, output, red_image, gold_image):
    output=output.resolve(); output.mkdir(parents=True,exist_ok=False)
    shutil.copy2(source,output/'source.twproj')
    for image,name in [(red_image,'red.png'),(gold_image,'gold.png')]: shutil.copy2(image,output/name)
    exe=output/'texture-workshop.exe'; shutil.copy2('target/release/texture-workshop.exe',exe)
    c=AgentSession(exe,output)
    try:
        p=c.call('project.open',edit=True,path='source.twproj')
        sets={x['name']:x for x in p['asset']['texture_sets']}
        for name,path in [('Red_Kilim','red.png'),('Gold_Round','gold.png')]:
            s=sets[name]; sid=s['id']
            resource=c.call('asset.image.import',edit=True,path=path,provenance='Original generated painterly pigment field; no ornament or reference projection')['resource']
            layer=c.call('asset.layer.add',edit=True,texture_set_id=sid,name='Painted pigment field',channels={'base_color':[1,1,1,1]},operation={'type':'projection','images':{'base_color':resource},'offset':[0,0],'scale':[1,1],'rotation':0,'repeat':False})['selected_layer']
            c.call('asset.layer.move',edit=True,texture_set_id=sid,layer_id=layer,destination=1)
            for old in s['layers']:
                if any(term in old['name'] for term in ['plane','glaze','compass','Compass','Honey','Earth ochre','Olive shade','Straw glaze','Warm amber','Rust light','Burgundy','Muted warm','Cool faded','ochre scumbling']):
                    c.call('asset.layer.update',edit=True,texture_set_id=sid,layer_id=old['id'],enabled=False)
        r=Rugs.__new__(Rugs); r.c=c; r.res=1024; r.sets={k:v['id'] for k,v in sets.items()}; r.layers=[]; r.count=0; r.mask_count=0; r.rng=random.Random(25); r.alpha=None; r.select('Gold_Round')
        facets=[r.layer('Compass light triangular facets',(.76,.65,.43),opacity=.85),r.layer('Compass shadow triangular facets',(.56,.47,.30),opacity=.85)]
        center=(.49,.5); vertices=[]
        for i in range(16):
            ang=i*math.pi/8
            radius=(.24 if i%4==0 else .184) if i%2==0 else .09
            vertices.append((center[0]+radius*math.cos(ang),center[1]+radius*math.sin(ang)))
        for i in range(16):
            a,b=vertices[i],vertices[(i+1)%16]
            for j in range(41):
                t=j/40
                x=(center[0]+t*(a[0]-center[0]),center[1]+t*(a[1]-center[1]))
                y=(center[0]+t*(b[0]-center[0]),center[1]+t*(b[1]-center[1]))
                r.line(facets[i%2],x,y,.0065,.9)
        c.ready(); c.call('project.save',edit=True,path='editable.twproj'); r.capture('after'); c.job('asset.export',path='rug-export',preset='unity_urp_unlit',resolution=[2048,2048])
        (output/'evidence.json').write_text(json.dumps({'revision':c.revision,'source':'copied editable rug project','layers':r.layers,'diagnostics':c.call('asset.diagnostics')},indent=2))
    finally: c.close()

def revise_polygon(source, output, executable):
    """Replace hatched star with sixteen editable polygon paint strokes."""
    output=output.resolve(); output.mkdir(parents=True,exist_ok=False)
    shutil.copy2(source,output/'source.twproj')
    exe=output/'texture-workshop.exe'; shutil.copy2(executable,exe)
    c=AgentSession(exe,output)
    try:
        p=c.call('project.open',edit=True,path='source.twproj')
        s=next(x for x in p['asset']['texture_sets'] if x['name']=='Gold_Round'); sid=s['id']
        coverage=next(x['sha256'] for x in p['asset']['resources'] if x['name']=='pigment.png')
        glaze=c.call('asset.layer.add',edit=True,texture_set_id=sid,name='Muted ochre textile glaze',channels={'base_color':[.616,.557,.4,1]},operation={'type':'fill'})['selected_layer']
        c.call('asset.layer.update',edit=True,texture_set_id=sid,layer_id=glaze,opacity=.17)
        c.call('asset.layer.move',edit=True,texture_set_id=sid,layer_id=glaze,destination=2)
        red=next(x for x in p['asset']['texture_sets'] if x['name']=='Red_Kilim')
        for old in red['layers']:
            if old['name'] in ('Worn flax border','Faded edge diamonds'):
                c.call('asset.layer.update',edit=True,texture_set_id=red['id'],layer_id=old['id'],mask={'selection':None,'image':coverage,'inverted':False,'strokes':[]})
        for old in s['layers']:
            if old['name'].startswith('Compass light triangular') or old['name'].startswith('Compass shadow triangular'):
                c.call('asset.layer.update',edit=True,texture_set_id=sid,layer_id=old['id'],enabled=False)
        center=[.49,.5]; vertices=[]
        for i in range(16):
            ang=i*math.pi/8; radius=(.24 if i%4==0 else .184) if i%2==0 else .09
            vertices.append([center[0]+radius*math.cos(ang),center[1]+radius*math.sin(ang)])
        layers=[]
        for name,color in [('Compass pale facets',(.76,.65,.43)),('Compass shadow facets',(.62,.53,.35))]:
            lid=c.call('asset.layer.add',edit=True,texture_set_id=sid,name=name,channels=channels(color,.94),operation={'type':'paint'})['selected_layer']; layers.append((lid,color)); c.call('asset.layer.update',edit=True,texture_set_id=sid,layer_id=lid,mask={'selection':None,'image':coverage,'inverted':False,'strokes':[]})
        for i in range(16):
            lid,color=layers[i%2]
            brush={'radius':1,'hardness':1,'opacity':.85,'flow':1,'spacing':.2,'angle':0,'size_jitter':0,'angle_jitter':0,'seed':i+123,'alpha':None,'channels':{'base_color':[*color,1]}}
            c.call('paint.stroke',edit=True,texture_set_id=sid,layer_id=lid,stroke={'evaluator_version':1,'reference_resolution':[1024,1024],'mode':'paint','brush':brush,'path':{'space':'uv_polygon','points':[center,vertices[i],vertices[(i+1)%16]]}})
        for target,filename,opacity in [(s,'gold.png',.22),(red,'red.png',.17)]:
            resource=next(x['sha256'] for x in p['asset']['resources'] if x['name']==filename)
            overlay=c.call('asset.layer.add',edit=True,texture_set_id=target['id'],name='Paint wear over ornament',channels={'base_color':[1,1,1,1]},operation={'type':'projection','images':{'base_color':resource},'offset':[0,0],'scale':[1,1],'rotation':0,'repeat':False})['selected_layer']
            c.call('asset.layer.update',edit=True,texture_set_id=target['id'],layer_id=overlay,opacity=opacity)
        r=Rugs.__new__(Rugs); r.c=c
        c.ready(); c.call('project.save',edit=True,path='editable.twproj'); r.capture('after'); c.job('asset.export',path='rug-export',preset='unity_urp_unlit',resolution=[2048,2048])
    finally:
        c.close(); (output/'session.json').unlink(missing_ok=True)





def reference_main():
    parser=argparse.ArgumentParser(description='Create a clean editable painterly rug project.')
    parser.add_argument('output',type=Path); parser.add_argument('mesh',type=Path)
    parser.add_argument('--executable',type=Path,default=Path('target/release/texture-workshop.exe'))
    parser.add_argument('--resolution',type=int,default=1024); parser.add_argument('--export-size',type=int,default=2048)
    parser.add_argument('--mode',choices=['reference'],default='reference'); a=parser.parse_args()
    out=a.output.resolve(); out.mkdir(parents=True,exist_ok=False)
    shutil.copy2(a.mesh,out/a.mesh.name)
    if a.mesh.with_suffix('.mtl').exists(): shutil.copy2(a.mesh.with_suffix('.mtl'),out/a.mesh.with_suffix('.mtl').name)
    resources=Path(__file__).resolve().parent/'resources'
    for name in ['russet-painted-underlay.png','ochre-painted-underlay.png','woven-pigment-coverage.png']:
        shutil.copy2(resources/name,out/name)
    shutil.copy2(Path(__file__).resolve().parents[1]/'painterly_chair/resources/dry-brush-alpha.png',out/'dry-brush-alpha.png')
    exe=out/'texture-workshop.exe'; shutil.copy2(a.executable,exe); c=AgentSession(exe,out)
    try:
        r=Rugs(c,a.resolution,a.mesh.name)
        images={name:c.call('asset.image.import',edit=True,path=name,provenance='Original generated pigment field or grayscale coverage; never a reference projection')['resource'] for name in ['russet-painted-underlay.png','ochre-painted-underlay.png','woven-pigment-coverage.png']}
        coverage=images['woven-pigment-coverage.png']; image_for={'Red_Kilim':'russet-painted-underlay.png','Gold_Round':'ochre-painted-underlay.png'}
        def project(name,opacity=1):
            res=images[image_for[name]]
            lid=c.call('asset.layer.add',edit=True,texture_set_id=r.sid,name='Painterly field' if opacity==1 else 'Paint wear over ornament',channels={'base_color':[1,1,1,1]},operation={'type':'projection','images':{'base_color':res},'offset':[0,0],'scale':[1,1],'rotation':0,'repeat':False})['selected_layer']
            if opacity!=1: c.call('asset.layer.update',edit=True,texture_set_id=r.sid,layer_id=lid,opacity=opacity)
        def masked(layer): c.call('asset.layer.update',edit=True,texture_set_id=r.sid,layer_id=layer[0]['id'],mask={'selection':None,'image':coverage,'inverted':False,'strokes':[]})
        r.select('Red_Kilim'); r.layer('Wine red ground',(.35,.21,.18),False); project('Red_Kilim')
        c.call('asset.layer.add',edit=True,texture_set_id=r.sid,name='Soften russet saturation',channels={'base_color':[1,1,1,1]},operation={'type':'adjustment','exposure':0,'saturation':.75})
        r.layer('Warm brown textile glaze',(.39,.27,.19),False,opacity=.15)
        border=r.layer('Worn flax double border',(.62,.46,.34),opacity=.70); masked(border)
        for inset in [.035,.060]:
            for a0,b0 in [((inset,inset),(1-inset,inset)),((1-inset,inset),(1-inset,1-inset)),((1-inset,1-inset),(inset,1-inset)),((inset,1-inset),(inset,inset))]:
                dx,dy=b0[0]-a0[0],b0[1]-a0[1]; length=math.hypot(dx,dy)
                points=[]
                for i in range(9):
                    t=i/8; jitter=0 if i in (0,8) else r.rng.uniform(-.0015,.0015)
                    points.append([a0[0]+dx*t-dy/length*jitter,a0[1]+dy*t+dx/length*jitter,r.rng.uniform(.45,.95)])
                r.stroke(border,points,.003,dry=False,opacity=.8,hardness=.85)
        diamonds=r.layer('Faded border diamonds',(.66,.46,.33),opacity=.66); masked(diamonds)
        index=0
        for x in [.14,.20,.26,.32,.38,.44,.56,.62,.68,.74,.80,.86]:
            for y in [.09,.91]:
                cx=x+r.rng.uniform(-.0025,.0025); cy=y+r.rng.uniform(-.0025,.0025)
                w=r.rng.uniform(.012,.017); h=r.rng.uniform(.012,.017); angle=r.rng.uniform(-.10,.10)
                ca,sa=math.cos(angle),math.sin(angle)
                corners=[(0,-h),(w,0),(0,h),(-w,0),(0,-h)]
                if index%6==0: corners=corners[:4]
                pts=[[cx+u*ca-v*sa,cy+u*sa+v*ca,r.rng.uniform(.45,.9)] for u,v in corners]
                r.stroke(diamonds,pts,.0035,dry=False,opacity=.8,hardness=.85); index+=1
        project('Red_Kilim',.17)
        r.select('Gold_Round'); r.layer('Golden woven ground',(.62,.53,.30),False); project('Gold_Round')
        c.call('asset.layer.add',edit=True,texture_set_id=r.sid,name='Temper gold field',channels={'base_color':[1,1,1,1]},operation={'type':'adjustment','exposure':-.25,'saturation':.85})
        r.layer('Muted ochre textile glaze',(.616,.557,.4),False,opacity=.17)
        facet=[r.layer('Compass light facets',(.76,.65,.43),opacity=.85),r.layer('Compass shadow facets',(.62,.53,.35),opacity=.85)]

        center=[.49,.5]; vertices=[]
        for i in range(16):
            angle=i*math.pi/8; radius=(.24 if i%4==0 else .184) if i%2==0 else .09
            vertices.append([center[0]+radius*math.cos(angle),center[1]+radius*math.sin(angle)])
        for i in range(16):
            record,color=facet[i%2]; brush={'radius':1,'hardness':1,'opacity':.85,'flow':1,'spacing':.2,'angle':0,'size_jitter':0,'angle_jitter':0,'seed':100+i,'alpha':None,'channels':{'base_color':[*color,1]}}
            c.call('paint.stroke',edit=True,texture_set_id=r.sid,layer_id=record['id'],stroke={'evaluator_version':1,'reference_resolution':[a.resolution,a.resolution],'mode':'paint','brush':brush,'path':{'space':'uv_polygon','points':[center,vertices[i],vertices[(i+1)%16]]}}); record['strokes']+=1; r.count+=1
        hem=r.layer('Broken cool woven hem',(.62,.60,.53),opacity=.6); masked(hem)
        for start,end in [(3.8,4.25),(4.38,4.8),(4.95,5.35),(5.5,5.9)]:
            pts=[[.5+.465*math.cos(start+(end-start)*i/8),.5+.465*math.sin(start+(end-start)*i/8),.85] for i in range(9)]
            r.stroke(hem,pts,.008,dry=False,opacity=.65)
        project('Gold_Round',.22)
        c.ready(); c.call('project.save',edit=True,path='editable.twproj'); r.capture('after'); c.job('asset.export',path='rug-export',preset='unity_urp_unlit',resolution=[a.export_size]*2)
        (out/'evidence.json').write_text(json.dumps({'revision':c.revision,'layers':r.layers,'native_paint_strokes':r.count,'generated_fields':'Editable original generated pigment projections, without ornament or reference-image projection','authoring_resolution':a.resolution,'export_resolution':a.export_size,'diagnostics':c.call('asset.diagnostics')},indent=2),encoding='utf8')
    finally:
        c.close(); (out/'session.json').unlink(missing_ok=True)

if __name__=='__main__': reference_main()


