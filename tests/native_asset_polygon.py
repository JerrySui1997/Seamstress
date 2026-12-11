"""Native filled-polygon acceptance. Output must be a fresh directory."""
import json, os, shutil, subprocess, sys, time, traceback
from pathlib import Path
from native_asset_workflow import REPO, Client, wait_until, close_window

out = Path(sys.argv[1]).resolve()
out.mkdir(parents=True, exist_ok=False)
exe = out / 'texture-workshop.exe'
shutil.copy2(Path(sys.argv[2]), exe)
env = os.environ.copy()
env.update(APPDATA=str(out/'profile/roaming'), LOCALAPPDATA=str(out/'profile/local'), WGPU_BACKEND='dx12', TEXTURE_WORKSHOP_TRACE='1')
mesh=out/'panel.obj'
mesh.write_text('v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n')
session=out/'session.json'
log=(out/'native.log').open('w')
process=subprocess.Popen([str(exe),'--workspace',str(out),'--session',str(session)],env=env,stdout=log,stderr=log)
client=None
try:
    wait_until(session.exists)
    client=Client(session)
    client.import_asset(mesh,resolution=(64,32))
    client.wait_for_render(timeout=90)
    def region(name): return wait_until(lambda: client.view()['regions'].get(name))
    def point(x,y,pressed):
        client.send_input([{'type':'move','x':x,'y':y},{'type':'button','x':x,'y':y,'button':'primary','pressed':pressed}]); time.sleep(.1)
    def click(x,y): point(x,y,True); point(x,y,False)
    def click_region(name):
        l,t,r,b=region(name); click((l+r)/2,(t+b)/2)
    click_region('asset-view-uv')
    click_region('asset-add-effect'); click_region('asset-add-paint')
    wait_until(lambda: len(client.material_layers(1)['layers']) == 1)
    layer=client.view()['asset']['selected_layer']
    click_region('asset-paint-tool'); click_region('asset-polygon-tool-option')
    l,t,r,b=region('asset-uv-canvas')
    # A crossing path is rejected atomically and can be cancelled.
    for x,y in ((.2,.2),(.8,.8),(.2,.8),(.8,.2)): click(l+(r-l)*x,t+(b-t)*y)
    revision=client.project()['revision']
    click_region('asset-polygon-apply')
    assert client.project()['revision']==revision
    assert client.paint_strokes(1,layer)['total']==0
    client.capture(out/'00-invalid.png')
    click_region('asset-polygon-cancel')
    for x,y in ((.2,.8),(.8,.8),(.2,.2)): click(l+(r-l)*x,t+(b-t)*y)
    # Viewing another surface leaves authored state untouched and retains the draft.
    click_region('asset-view-mesh'); click_region('asset-view-uv')
    assert client.project()['revision']==revision
    client.capture(out/'01-draft.png')
    click_region('asset-polygon-apply')
    wait_until(lambda: client.paint_strokes(1,layer)['total']==1)
    stroke=client.paint_strokes(1,layer)['strokes'][0]
    assert stroke['path']['space']=='uv_polygon' and len(stroke['path']['points'])==3
    client.wait_for_render(timeout=90)
    wait_until(lambda: client.view()['asset']['display_ready'])
    client.capture(out/'02-applied.png')
    client.undo(); assert client.paint_strokes(1,layer)['total']==0
    client.redo(); assert client.paint_strokes(1,layer)['total']==1
    # Any intervening authored edit discards the revision-bound draft.
    for x,y in ((.2,.8),(.8,.8),(.2,.2)): click(l+(r-l)*x,t+(b-t)*y)
    client.update_material_layer(1,layer,name='Renamed paint')
    click_region('asset-polygon-apply')
    assert client.paint_strokes(1,layer)['total']==1
    archive=out/'polygon.twproj'; client.save_asset_project(archive); client.open_asset_project(archive)
    assert client.paint_strokes(1,layer)['total']==1
    (out/'evidence.json').write_text(json.dumps({'native_polygon':True,'undo_redo':True,'save_reload':True,'invalid_cancel':True,'view_invariance':True,'revision_draft_discard':True},indent=2))
except Exception:
    (out/'failure.txt').write_text(traceback.format_exc())
    if client and process.poll() is None:
        try: client.capture(out/'failure.png'); (out/'failure-state.json').write_text(json.dumps(client.view(),indent=2))
        except Exception: pass
    raise
finally:
    close_window(process); log.close()
    session.unlink(missing_ok=True)
