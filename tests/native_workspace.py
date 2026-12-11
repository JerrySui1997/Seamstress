"""Exercise the actual editor and its own input/screenshot APIs, without OS automation."""
from pathlib import Path
import hashlib, json, math, shutil, subprocess, sys, time
import numpy as np
from PIL import Image

ROOT=Path(__file__).resolve().parents[1]
sys.dont_write_bytecode=True
sys.path.insert(0,str(ROOT/'python'))
from texture_workshop import Client

def main():
    exe=Path(sys.argv[1]).resolve();out=Path(sys.argv[2]).resolve();out.mkdir(parents=True,exist_ok=False)
    session=out/'session.json';startup=subprocess.STARTUPINFO();startup.dwFlags|=subprocess.STARTF_USESHOWWINDOW;startup.wShowWindow=0
    evidence={};screens=[]
    shutil.copyfile(ROOT/'assets/kit/Roof.png',out/'roof.png')
    size=512;y,x=np.mgrid[0:size,0:size];a=x/size*math.tau*8;b=y/size*math.tau*8
    nx=.5*np.cos(a);ny=.4*np.sin(b);nz=np.ones_like(nx);length=np.sqrt(nx*nx+ny*ny+nz*nz)
    normal=np.stack([nx/length,ny/length,nz/length],axis=-1)
    Image.fromarray(np.uint8(np.clip(normal*.5+.5,0,1)*255)).save(out/'normal.png')
    Image.fromarray(np.uint8((np.sin(a)*np.sin(b)*.5+.5)*255)).save(out/'height.png')
    Image.fromarray(np.uint8((np.cos(a)*.25+.5)*255)).save(out/'roughness.png')
    gradient=np.zeros((256,256,3),dtype=np.uint8);gradient[:,:,0]=np.arange(256,dtype=np.uint8);gradient[:,:,1:]=32;Image.fromarray(gradient).save(out/'gradient.png')
    checker=np.uint8((x+y)%2*255);Image.fromarray(np.stack([checker]*3,axis=-1)).save(out/'checker.png')
    with (out/'native.log').open('w',encoding='utf8') as log:
        app=subprocess.Popen([str(exe),'--workspace',str(out),'--session',str(session)],cwd=out,stdout=log,stderr=log,startupinfo=startup)
        try:
            deadline=time.monotonic()+20
            while not session.exists():
                if app.poll() is not None:raise RuntimeError((out/'native.log').read_text())
                if time.monotonic()>deadline:raise TimeoutError('Native bridge')
                time.sleep(.05)
            c=Client(session)
            def view(**kwargs):c.set_view(**kwargs);c.wait_for_render();time.sleep(.08)
            def state():return c.call('view.get')
            def capture(name):
                path=out/(name+'.png');c.capture(path);deadline=time.monotonic()+20
                while not path.exists():
                    if time.monotonic()>deadline:raise TimeoutError(name)
                    time.sleep(.03)
                screens.append(str(path));return np.array(Image.open(path).convert('RGB'))
            def box(name,image):
                r=state()['regions'][name];scale=image.shape[1]/1560
                return tuple(round(v*scale) for v in r)
            def input_events(events):c._edit('input.send',events=events);time.sleep(.09)
            def move(x,y):input_events([{'type':'move','x':x,'y':y}])
            def drag(p,q,button='primary'):
                move(*p);input_events([{'type':'button','button':button,'pressed':True,'x':p[0],'y':p[1]}]);move((p[0]+q[0])/2,(p[1]+q[1])/2);move(*q);input_events([{'type':'button','button':button,'pressed':False,'x':q[0],'y':q[1]}])
            c.wait_for_render();assert state()['gpu_available'] and not state()['gpu_error']
            evidence['graphics_device']=state().get('gpu_device')
            c.import_source('roof.png');c.apply_preset('roof');view(category=5,inspector=1,mode='split',shape='sphere',tiling=2)
            before=capture('01-material-workspace')
            r=state()['regions']['action-duplicate'];p=((r[0]+r[2])/2,(r[1]+r[3])/2);count=len(c.project()['layers'])
            move(*p);time.sleep(.9);capture('00-icon-tooltip')
            move(*p);input_events([{'type':'button','button':'primary','pressed':True,'x':p[0],'y':p[1]}]);input_events([{'type':'button','button':'primary','pressed':False,'x':p[0],'y':p[1]}]);assert len(c.project()['layers'])==count+1;evidence['native_header_duplicate']=True
            c.apply_preset('roof');c.wait_for_render();time.sleep(.1)
            layers=c.project()['layers'];regions=state()['regions'];r=regions['layer-'+str(layers[0]['id'])];t=regions['layer-'+str(layers[-1]['id'])]
            drag(((r[0]+r[2])/2,(r[1]+r[3])/2),((t[0]+t[2])/2,t[1]+4));c.wait_for_render();assert c.project()['layers'][-1]['id']==layers[0]['id'];evidence['native_drag_reorder']=True
            c.apply_preset('roof');view(category=5,inspector=1)
            r=state()['regions']['material-canvas'];p=((r[0]+r[2])/2,(r[1]+r[3])/2);yaw=state()['preview']['yaw'];drag(p,(p[0]+65,p[1]+20));assert abs(state()['preview']['yaw']-yaw)>.1;evidence['native_orbit']=True
            move(*p);distance=state()['preview']['distance'];input_events([{'type':'scroll','delta':100}]);assert state()['preview']['distance']<distance;evidence['native_zoom']=True
            view(yaw=.4,pitch=.22,distance=3.5)
            c.export('before-preview-maps.png')
            baseline=capture('02-colour-only-sphere');baseline_box=box('material-canvas',baseline);texture_box=box('texture-canvas',baseline)
            for slot in ['normal','roughness','height']:c._edit('material.import',slot=slot,path=slot+'.png')
            view(normal_strength=1,height_strength=.015,roughness=.5)
            mapped=capture('03-explicit-material-maps')
            x0,y0,x1,y1=baseline_box;evidence['material_map_pixel_delta']=float(np.abs(mapped[y0:y1,x0:x1].astype(float)-baseline[y0:y1,x0:x1]).mean());assert evidence['material_map_pixel_delta']>1
            x0,y0,x1,y1=texture_box;assert np.array_equal(mapped[y0:y1,x0:x1],baseline[y0:y1,x0:x1]);evidence['maps_do_not_modify_2d_base_colour']=True
            c.export('after-preview-maps.png');assert (out/'before-preview-maps.png').read_bytes()==(out/'after-preview-maps.png').read_bytes();evidence['preview_does_not_change_export']=True
            view(shape='plane',lighting=2,light_angle=-1.2);capture('04-plane-raking-light')
            view(shape='cube',lighting=0,yaw=.6,pitch=.35);capture('05-cube-preview')
            c.save_project('with-material-maps.json');c.open_project('with-material-maps.json');c.wait_for_render();assert len(state()['maps'])==3;evidence['map_project_roundtrip']=True
            # Check a real crop-handle drag through the native egui input hook.
            c.apply_preset('diagnosis');c.wait_for_render();c._edit('workspace.action',add_effect=1);view(mode='texture',target='input',category=2,inspector=0)
            r=state()['regions']['texture-image'];drag((r[0],r[1]),(r[0]+35,r[1]+25));c.wait_for_render();rect=c.project()['layers'][-1]['operation']['rect'];assert rect[0]>10 and rect[1]>10;evidence['native_crop_handle_drag']=rect
            capture('06-crop-editing')
            c.apply_preset('diagnosis');view(mode='compare',target='final',category=1,inspector=2);capture('07-diagnostic-comparison')
            view(mode='split',browser=False,window_size=[1150,760],inspector=0);time.sleep(.25);capture('08-minimum-window')
            view(window_size=[1560,960],browser=True);time.sleep(.25)
            # Orientation and colour-filtering fixtures are validation images, not art assets.
            c.import_source('gradient.png');c.apply_preset('diagnosis');view(mode='material',shape='sphere',yaw=0,pitch=0,tiling=1,unlit=True,browser=False)
            for slot in ['normal','roughness','height']:c._edit('material.remove',slot=slot)
            image=capture('09-sphere-orientation-fixture');r=box('material-canvas',image);cx=(r[0]+r[2])//2;cy=(r[1]+r[3])//2;d=round((r[2]-r[0])*.08)
            evidence['sphere_red_left_right']=[int(image[cy,cx-d,0]),int(image[cy,cx+d,0])]
            evidence['sphere_orientation_correct']=evidence['sphere_red_left_right'][0]<evidence['sphere_red_left_right'][1]
            c.import_source('checker.png');c.apply_preset('diagnosis');view(shape='plane',tiling=12,unlit=True)
            image=capture('10-linear-filtering-fixture');r=box('material-canvas',image);cx=(r[0]+r[2])//2;cy=(r[1]+r[3])//2
            evidence['checker_filtered_median']=float(np.median(image[cy-25:cy+25,cx-25:cx+25,0]));evidence['gamma_correct_filtering']=175<evidence['checker_filtered_median']<200
            evidence['gpu_error']=state()['gpu_error'];evidence['screenshots']=screens
            (out/'evidence.json').write_text(json.dumps(evidence,indent=2),encoding='utf8')
            print(json.dumps(evidence,indent=2))
            assert evidence['sphere_orientation_correct'];assert evidence['gamma_correct_filtering'];assert evidence['gpu_error'] is None
        finally:
            if app.poll() is None:app.terminate();app.wait(timeout=10)

if __name__=='__main__':main()
