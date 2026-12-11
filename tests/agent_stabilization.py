"""B14 real adapter acceptance. Caller owns serialized release/GPU execution.

Usage: python tests/agent_stabilization.py <executable> <fresh-output>
All filtering, picking, validation and compilation execute in the Rust editor.
"""
import copy
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import traceback
import zipfile

from agent_brush_presets import Host, fixture_path
from agent_brush_frames import MESH, ready
from native_asset_brush_presets import withhold_preset_packs
from texture_workshop import Client, WorkshopError, PreparedRequestTimeout
from cli_transport import request


class PreparedHost(Host):
    """Persistent real CLI errors retain codes for same-identity recovery."""
    def call(self,method,expect_error=False,**params):
        self.sequence+=1
        self.stream.stdin.write(json.dumps(dict(id=self.sequence,method=method,params=params))+"\n")
        self.stream.stdin.flush()
        response=self.responses.get(timeout=60)
        assert isinstance(response,dict) and response["id"]==self.sequence
        if expect_error:
            assert not response["ok"]; return response
        if not response["ok"]:
            raise WorkshopError(response.get("error","CLI request failed"),response.get("error_code"))
        return response["result"]


def uv_fixture(axis, finish):
    points = [dict(position=[.25,.25],pressure=0),dict(position=[.25,.25],pressure=1)]
    points[1]["position"][axis] += 10/[64,32][axis]
    offsets = [0,3,6] if finish=="stop" else [0,3,6,9,10]
    expected=[]
    for x in offsets:
        position=[.25,.25]; position[axis] += x/[64,32][axis]
        if x==0: source,pressure=dict(type="initial",index=0),0
        elif x<=6:
            source,pressure=dict(type="input",segment=0,fraction=(x+2)/10),(x+2)/10
        else:
            source,pressure=dict(type="finish_tail",fraction=(x-8)/2),1
        # Saved UV differential per unit reference-texel travel. A completed
        # drag supplies its first outgoing direction to the initial dab too.
        direction=[1/64,0] if axis==0 else [0,1/32]
        expected.append(dict(point=position+[pressure],direction=direction,source=source))
    return points,expected


def assert_uv_dabs(actual, expected):
    assert len(actual)==len(expected),(len(actual),len(expected))
    for found,wanted in zip(actual,expected):
        for field in ("point","direction"):
            assert len(found[field])==len(wanted[field])
            assert all(math.isclose(a,b,rel_tol=0,abs_tol=2e-6)
                       for a,b in zip(found[field],wanted[field])),(field,found,wanted)
        assert found["source"].keys()==wanted["source"].keys()
        for field,value in wanted["source"].items():
            assert (math.isclose(found["source"][field],value,rel_tol=0,abs_tol=2e-6)
                    if field=="fraction" else found["source"][field]==value),(field,found,wanted)


def assert_saved_value(actual, expected):
    """Compare recorded wire context, allowing only f32 storage roundoff."""
    if isinstance(expected,dict):
        assert isinstance(actual,dict) and actual.keys()==expected.keys(),(actual,expected)
        for key,value in expected.items(): assert_saved_value(actual[key],value)
    elif isinstance(expected,list):
        assert isinstance(actual,list) and len(actual)==len(expected),(actual,expected)
        for a,b in zip(actual,expected): assert_saved_value(a,b)
    elif isinstance(expected,bool) or expected is None or isinstance(expected,str):
        assert actual==expected and type(actual) is type(expected),(actual,expected)
    else:
        assert isinstance(actual,(int,float)) and not isinstance(actual,bool)
        assert math.isclose(actual,expected,rel_tol=1e-6,abs_tol=1e-7),(actual,expected)


def assert_surface_context(stroke, request):
    """Observed metadata must identify the requested matrix cell, not its label."""
    assert stroke["evaluator_version"]==2
    for key in ("reference_resolution","mode","brush","clone_offset"):
        assert_saved_value(stroke[key],request[key])
    path=stroke["path"]; source=request["input"]
    assert path["space"]=="surface_stabilized" and source["space"]=="screen"
    for key in ("mesh_hash","view"): assert_saved_value(path[key],source[key])
    assert_saved_value(path["input"],source["points"])
    assert_saved_value(path["settings"],request["settings"])
    footprint=copy.deepcopy(source["footprint"])
    if footprint["type"]=="explicit" and footprint["alignment"]["type"]=="fixed_plane":
        # This fixture's first hit faces +Z. Its specified right-handed tangent
        # convention is +Y, then -X; derive independently from known geometry.
        footprint["alignment"]["frame"]=dict(tangent=[0,1,0],bitangent=[-1,0,0],normal=[0,0,1])
    assert_saved_value(path["footprint"],footprint)
    observed=path["footprint"]
    return dict(alignment=observed["alignment"]["type"] if observed["type"]=="explicit" else "legacy",
                units=observed["sizing"]["units"] if observed["type"]=="explicit" else None,
                footprint=copy.deepcopy(observed),view=copy.deepcopy(path["view"]),
                mesh_hash=path["mesh_hash"],reference_resolution=list(stroke["reference_resolution"]),
                evaluator_version=stroke["evaluator_version"],input_context_verified=True)


def assert_cursor_replacement(stroke, original, request, receipt, expected_revision):
    assert receipt["revision"]==expected_revision+1
    assert receipt["replaced_index"]==0 and receipt["stroke_count"]==1
    assert receipt["generated_in_this_session"] and not receipt["no_hit"]
    assert stroke!=original
    assert stroke["evaluator_version"]==2
    for key in ("reference_resolution","mode","brush","clone_offset"):
        assert_saved_value(stroke[key],request[key])
    assert request["settings"]["finish"]=="cursor"
    path=stroke["path"]; assert path["space"]=="uv_stabilized"
    assert_saved_value(path["settings"],request["settings"])
    points,expected=uv_fixture(0,"cursor")
    assert_saved_value(request["input"],dict(space="uv",points=points))
    assert_saved_value(path["input"],points)
    assert_uv_dabs(path["dabs"],expected)


def assert_applied_draft(before, after, desired, authored_before, authored_after):
    assert after["revision"]==before["revision"]
    assert after["tool_generation"]>before["tool_generation"]
    assert_saved_value(after["settings"],desired)
    old_unrelated={key:value for key,value in before["settings"].items() if key!="stabilization"}
    new_unrelated={key:value for key,value in after["settings"].items() if key!="stabilization"}
    assert_saved_value(new_unrelated,old_unrelated)
    assert authored_after==authored_before


def assert_alpha_payload(pack, descriptor, expected):
    source=(pack/descriptor["file"]).resolve()
    assert source.is_relative_to(pack.resolve()) and source.is_file(),source
    actual=source.read_bytes()
    assert actual==expected
    assert descriptor["encoded_bytes"]==len(expected)==len(actual)
    assert descriptor["sha256"]==hashlib.sha256(expected).hexdigest()==hashlib.sha256(actual).hexdigest()


def assert_summary_page(page, expected, offset, total, digests=None):
    assert page["result_format"]=="summary"
    assert page["offset"]==offset and page["total"]==total
    assert len(page["strokes"])==len(expected)==len(page["stroke_sha256"])
    keys={"index","evaluator_version","mode","space","reference_resolution","input_records",
          "dab_records","source_reprepare_available"}
    for index,(actual,wanted,digest) in enumerate(zip(page["strokes"],expected,page["stroke_sha256"])):
        assert actual.keys()==keys and actual["index"]==offset+index
        assert_saved_value(actual,wanted)
        assert isinstance(digest,str) and len(digest)==64 and all(c in "0123456789abcdef" for c in digest)
    if digests is not None: assert page["stroke_sha256"]==digests


def summary_entry(index,space,reference,inputs,dabs,available):
    return dict(index=index,evaluator_version=2,mode="paint",space=space,
                reference_resolution=reference,input_records=inputs,dab_records=dabs,
                source_reprepare_available=available)


def assert_uv_coverage(path, dabs, radius):
    """Independent binary union in saved-reference texels; dynamics disabled.

    Pillow RGB proves support only. Host.export separately verifies nine PNG16
    headers and byte replay, not color precision from this decode.
    """
    from PIL import Image
    with Image.open(path) as image:
        assert image.size==(64,32)
        pixels=image.convert("RGB")
    margin,white=math.inf,0
    for y in range(32):
        for x in range(64):
            distance=min(math.hypot(x+.5-d["point"][0]*64,
                31.5-y-d["point"][1]*32) for d in dabs)
            margin=min(margin,abs(distance-radius))
            expected=(255,255,255) if distance<radius else (0,0,0)
            assert pixels.getpixel((x,y))==expected,((x,y),distance,expected,pixels.getpixel((x,y)))
            white+=int(distance<radius)
    assert margin>1e-4,margin
    return dict(checked_texels=2048,white_texels=white,minimum_boundary_margin_texels=margin)


def assert_surface_dabs(path, step):
    """Known square triangles and pinhole differential, independent of picking."""
    expected=list(range(400,415,step))
    assert len(path["dabs"])==len(expected)
    for i,(dab,x) in enumerate(zip(path["dabs"],expected)):
        assert len(dab["pixel"])==2 and all(math.isclose(a,b,rel_tol=0,abs_tol=2e-5)
                                               for a,b in zip(dab["pixel"],[x,200]))
        point=dab["point"]; triangle=point["triangle"]
        assert triangle in (0,1),triangle  # Other sheet must never supply anchors.
        b=point["barycentric"]
        assert len(b)==3 and all(-2e-6<=a<=1+2e-6 for a in b) and math.isclose(sum(b),1,abs_tol=2e-6)
        world=[b[1]+b[2],b[2],0] if triangle==0 else [b[1],b[1]+b[2],0]
        assert all(math.isclose(a,v,rel_tol=0,abs_tol=2e-5) for a,v in zip(world,[.5+(x-400)/200,.5,0]))
        assert math.isclose(point["pressure"],1,rel_tol=0,abs_tol=2e-6)
        assert len(dab["direction"])==3 and all(math.isclose(a,v,rel_tol=0,abs_tol=2e-6)
                                                for a,v in zip(dab["direction"],[.005,0,0]))
        assert dab["component_restart"]==(i==0)
        if i==0: assert dab["source"]==dict(type="initial",index=0)
        else:
            assert dab["source"]["type"]=="input" and dab["source"]["segment"]==0
            assert math.isclose(dab["source"]["fraction"],(x-398)/16,rel_tol=0,abs_tol=2e-6)


def assert_surface_coverage(path, step, axes):
    """Known disjoint half-UV unit squares and union of analytic world ellipses."""
    from PIL import Image
    with Image.open(path) as image:
        assert image.size==(64,32)
        pixels=image.convert("RGB")
    margin,white=math.inf,0
    for y in range(32):
        for x in range(64):
            wx=(x%32+.5)/32; wy=1-(y+.5)/32
            distance=min(math.hypot((wx-(.5+(p-400)/200))/axes[0],(wy-.5)/axes[1])
                         for p in range(400,415,step))
            margin=min(margin,abs(distance-1))
            inside=x<32 and distance<1
            expected=(255,255,255) if inside else (0,0,0)
            assert pixels.getpixel((x,y))==expected,((x,y),distance,expected,pixels.getpixel((x,y)))
            white+=int(inside)
    assert margin>1e-5,margin
    return dict(checked_texels=2048,white_texels=white,minimum_normalized_boundary_margin=margin)


def assert_discovery(host):
    methods=("paint.stabilized_stroke","paint.preparation.status","paint.preparation.cancel","asset.layer.mask.update")
    assert set(methods)<=set(host.call("capabilities.get")["methods"])
    schemas={name:host.call("capabilities.schema",command=name) for name in methods+("paint.stroke_file","paint.stroke","paint.strokes")}
    for name in methods:
        value=schemas[name]
        assert value["method"]==name and value["metadata_version"]==1
        assert value["output_schema_status"]=="complete"
    raw=schemas[methods[0]]["input_schema"]
    assert {"session_id","request_id","expected_revision","texture_set_id","layer_id","request"}<=set(raw["required"])
    assert {"replace_index","replace_stroke_sha256"}<=set(raw["properties"])
    assert {"session_id","target_request_id"}<=set(schemas[methods[1]]["input_schema"]["required"])
    assert {"session_id","target_request_id","expected_revision"}<=set(schemas[methods[2]]["input_schema"]["required"])
    assert {"prepare","stroke_sha256"}<=set(schemas["paint.stroke_file"]["input_schema"]["properties"])
    assert {"mask","summary_only"}<=set(schemas["paint.strokes"]["input_schema"]["properties"])
    def tags(node):
        found=set()
        if isinstance(node,dict):
            if isinstance(node.get("const"),str): found.add(node["const"])
            for child in node.values(): found.update(tags(child))
        elif isinstance(node,list):
            for child in node: found.update(tags(child))
        return found
    assert {"uv_stabilized","surface_stabilized"}<=tags(schemas["paint.stroke"]["input_schema"])
    assert {"full","summary"}<=tags(schemas["paint.strokes"]["output_schema"])
    mask=schemas["asset.layer.mask.update"]["input_schema"]
    assert {"expected_revision","texture_set_id","layer_id"}<=set(mask["required"])
    assert {"selection","image","inverted"}<=set(mask["properties"])
    assert "strokes" not in mask["properties"] and mask["additionalProperties"] is False
    return list(schemas)


def off_goldens(host,sdk,target,workspace):
    """Save canonical old packs through the current codec and compare exact bytes."""
    root=Path(__file__).resolve().parent/"fixtures"
    packs=[]
    for version,folder in ((1,"brush_preset_v1"),(2,"brush_preset_v2_object")):
        expected=(root/folder/"preset.json").read_bytes()
        fixture=json.loads(expected); settings=copy.deepcopy(fixture["settings"])
        if version==1:
            shutil.copy2(root/folder/"alpha16.png",workspace/"off-alpha16.png")
            imported=sdk.import_asset_image("off-alpha16.png",expected_revision=host.revision())
            settings["brush"]["alpha"]=imported["resource"]
        saved=host.call("paint.preset.save",**target,expected_revision=host.revision(),
                        name=fixture["name"],tags=fixture["tags"],settings=settings)
        pack=fixture_path(saved["path"]); assert pack.is_relative_to(workspace.resolve())
        assert (pack/"preset.json").read_bytes()==expected
        assert saved["preset_sha256"]==hashlib.sha256(expected).hexdigest()
        if version==1:
            assert_alpha_payload(pack,json.loads((pack/"preset.json").read_text(encoding="utf-8"))["alpha"],
                                 (root/folder/"alpha16.png").read_bytes())
        packs.append(pack)
        if version==1:
            host.call("history.undo",expected_revision=host.revision()); ready(host)
    return packs


def cli_call(executable, host, environment, method, params):
    response = request(executable, host.session, method, params, env=environment, timeout=40)
    if not response["ok"]:
        raise WorkshopError(response["error"], response.get("error_code"))
    return response["result"]


def invoke_sdk_submission(sdk,method,params,wire):
    """Capture actual adapter parameters once, before authentication is added.

    Keep this in memory for exact receipt recovery, including defaults and
    omissions. Never log raw request envelopes or reconstruct SDK defaults.
    """
    original_call=sdk.call
    had_override="call" in sdk.__dict__
    old_override=sdk.__dict__.get("call")
    def record(actual_method,**actual_params):
        assert not wire,"An explicitly guarded submission must issue one command"
        assert actual_method==method,"An adapter must not auto-read a new revision"
        wire.update(method=actual_method,params=copy.deepcopy(actual_params))
        return original_call(actual_method,**actual_params)
    sdk.call=record
    try:
        if method=="paint.stabilized_stroke":
            args=dict(params); set_id=args.pop("texture_set_id"); layer=args.pop("layer_id"); request=args.pop("request")
            return sdk.paint_stabilized_stroke(set_id,layer,request,**args)
        if method=="paint.stroke_file":
            args=dict(params); set_id=args.pop("texture_set_id"); layer=args.pop("layer_id"); path=args.pop("path")
            return sdk.paint_stroke_file(set_id,layer,path,**args)
        if method=="asset.layer.mask.update":
            args=dict(params); set_id=args.pop("texture_set_id"); layer=args.pop("layer_id")
            return sdk.update_material_layer_mask(set_id,layer,**args)
        return sdk.call(method,**params)
    finally:
        if had_override: sdk.call=old_override
        else: del sdk.call


def mask_metadata_acceptance(host,sdk,workspace,set_id,layer_id,identity,submit,compact,undo):
    """Observe actual archives and shared hashes; never infer unreturned settings."""
    target=dict(texture_set_id=set_id,layer_id=layer_id)
    observations=[]
    def archived(label, wanted_layer=layer_id):
        path=workspace/f"mask-metadata-{label}.twproj"
        host.call("project.save",path=path.name,expected_revision=host.revision())
        with zipfile.ZipFile(path) as archive:
            manifest=json.loads(archive.read("manifest.json"))
        layers=next(s for s in manifest["document"]["asset"]["texture_sets"] if s["id"]==set_id)["layers"]
        found=next(item for item in layers if item["id"]==wanted_layer)
        observations.append(dict(phase=label,archive=path.name,
            archive_sha256=hashlib.sha256(path.read_bytes()).hexdigest()))
        return found
    baseline=archived("before")
    digests=compact(layer_id,mask=True)["stroke_sha256"]
    assert len(digests)==1 and len(baseline["mask"]["strokes"][0]["path"]["dabs"])==47501
    def retained():
        assert compact(layer_id,mask=True)["stroke_sha256"]==digests
    def edit(changes,route):
        params=dict(identity(),**target,**changes)
        result=submit("asset.layer.mask.update",params,route)
        assert result==dict(revision=params["expected_revision"]+1,selected_layer=layer_id),result
        retained()
    selection=submit("selection.create",dict(identity(),name="Mask metadata region",
        mesh_hash=host.call("asset.mesh")["mesh_hash"],triangles=[0]),"cli")["selection_id"]
    before_import=host.revision()
    image=submit("asset.image.import",dict(identity(),path="off-alpha16.png"),"sdk")["resource"]
    imported=host.revision()!=before_import
    edit(dict(selection=selection,image=image,inverted=True),"cli")
    expected=copy.deepcopy(baseline); expected["mask"].update(selection=selection,image=image,inverted=True)
    assert archived("assigned")==expected
    edit(dict(inverted=False),"sdk")
    expected["mask"]["inverted"]=False
    assert archived("omitted-references-retained")==expected
    edit(dict(selection=None,image=None),"call")
    assert archived("cleared")==baseline
    undo(); undo(); undo(); retained()
    assert archived("undo-restored")==baseline

    invalid=[{},dict(strokes=[]),dict(inverted=None),dict(inverted=1),dict(selection=0),
        dict(selection=True),dict(selection=999999),dict(image="A"*64),dict(image="0"*64),dict(extra=True)]
    for index,changes in enumerate(invalid):
        before=host.call("project.get")
        try: submit("asset.layer.mask.update",dict(identity(),**target,**changes),("cli","sdk","call")[index%3])
        except WorkshopError: pass
        else: raise AssertionError(("Invalid compact metadata edit succeeded",changes))
        assert host.call("project.get")==before
        retained()
    for changed in (dict(expected_revision=host.revision()-1),dict(texture_set_id=999999),dict(layer_id=999999)):
        before=host.call("project.get"); params=dict(identity(),**target,inverted=True); params.update(changed)
        try: submit("asset.layer.mask.update",params,"sdk")
        except WorkshopError: pass
        else: raise AssertionError(("Stale or wrong mask target succeeded",changed))
        assert host.call("project.get")==before
        retained()
    params=dict(identity(),**target,inverted=True); params.pop("expected_revision")
    before=host.call("project.get")
    try: sdk.call("asset.layer.mask.update",**params)
    except WorkshopError: pass
    else: raise AssertionError("Unguarded mask metadata edit succeeded")
    assert host.call("project.get")==before
    assert archived("rejections-unchanged")==baseline

    commands=[dict(method="asset.layer.mask.update",params=dict(**target,inverted=True)),
        dict(method="asset.layer.mask.update",params=dict(**target,selection=selection,image=image))]
    before=host.call("project.get")
    checked=submit("transaction.validate",dict(identity(),commands=commands),"sdk")
    assert checked["valid"] and checked["provisional"] and host.call("project.get")==before
    assert archived("validate-unchanged")==baseline
    params=dict(identity(),commands=commands)
    result=submit("transaction.apply",params,"call")
    assert result["revision"]==params["expected_revision"]+1
    expected=copy.deepcopy(baseline); expected["mask"].update(selection=selection,image=image,inverted=True)
    assert archived("transaction-applied")==expected
    retained(); undo()
    assert archived("transaction-one-undo")==baseline
    retained()
    bad=copy.deepcopy(commands); bad[-1]["params"]["layer_id"]=999999
    for method in ("transaction.validate","transaction.apply"):
        before=host.call("project.get")
        try: submit(method,dict(identity(),commands=bad),"sdk")
        except WorkshopError: pass
        else: raise AssertionError("Invalid later metadata transaction member succeeded")
        assert host.call("project.get")==before
        retained()
    assert archived("rollback-unchanged")==baseline

    aliases=[dict(method="asset.layer.add",**{"as":"mask_target"},params=dict(texture_set_id=set_id,
        name="Metadata alias",operation=dict(type="paint"))),dict(method="asset.layer.mask.update",params=dict(
        texture_set_id=set_id,layer_id={"$ref":"mask_target.selected_layer"},inverted=True,selection=selection,image=image))]
    before_layers=host.call("asset.layers",texture_set_id=set_id)["layers"]
    before=host.call("project.get")
    checked=submit("transaction.validate",dict(identity(),commands=aliases),"cli")
    assert checked["valid"] and host.call("project.get")==before
    result=submit("transaction.apply",dict(identity(),commands=aliases),"sdk")
    alias_id=result["results"][0]["selected_layer"]
    assert result["results"][1]["selected_layer"]==alias_id
    assert archived("alias-applied",alias_id)["mask"]==dict(selection=selection,image=image,inverted=True,strokes=[])
    undo()
    assert host.call("asset.layers",texture_set_id=set_id)["layers"]==before_layers
    retained()
    if imported: undo()
    undo()  # Owned selection creation; all metadata transactions were undone.
    assert archived("after")==baseline
    retained()
    return dict(routes=["cli","sdk","call"],strict_rejections=len(invalid)+4,
        exact_retained_stroke_sha256=digests,archive_observations=observations,
        omitted_preserves=True,null_clears=True,false_preserved=True,transaction_one_undo=True,
        alias_validate_apply=True,later_member_rollback=True,large_mask_dab_records=47501)


def main():
    executable,output=(Path(x).resolve() for x in sys.argv[1:3])
    output.mkdir(parents=True,exist_ok=False)
    copied=output/"texture-workshop.exe"; shutil.copy2(executable,copied)
    workspace=output/"workspace"; workspace.mkdir()
    (workspace/"plane.obj").write_text(MESH,encoding="ascii")
    environment=dict(os.environ,APPDATA=str(output/"profile/roaming"),
                     LOCALAPPDATA=str(output/"profile/local"),WGPU_BACKEND="dx12")
    host=None
    evidence=dict(binary_sha256=hashlib.sha256(copied.read_bytes()).hexdigest(),
                  native_acceptance=False,physical_pen_acceptance=False)
    try:
        host=PreparedHost(copied,workspace,environment); sdk=Client(host.session)
        evidence["discovery"]=assert_discovery(host)
        session_id=host.call("project.get")["session_id"]
        sequence=0
        def identity():
            nonlocal sequence
            sequence+=1
            return dict(session_id=session_id,request_id=f"stabilization-{sequence}",expected_revision=host.revision())

        def submit(method,params,route="cli"):
            wire=dict(method=method,params=copy.deepcopy(params)) if route in ("cli","call") else {}
            try:
                if route=="cli": result=host.call(method,**params)
                elif route=="call": result=cli_call(copied,host,environment,method,params)
                else: result=invoke_sdk_submission(sdk,method,params,wire)
            except (TimeoutError,WorkshopError) as error:
                if isinstance(error,WorkshopError) and not (error.code=="timeout" or
                        (error.code=="command_error" and str(error)=="Editor did not answer in time")): raise
                assert wire,"Cannot recover without captured transmitted parameters"
                result=sdk.wait_for_preparation(wire["params"]["request_id"],session_id=wire["params"]["session_id"],
                    original_method=wire["method"],original_parameters=wire["params"])
            status=sdk.preparation_status(wire["params"]["request_id"],session_id=wire["params"]["session_id"])
            assert status["state"]=="complete" and status["receipt_available"] and not status["receipt_evicted"],status
            assert status["result"]==result
            assert sdk.call(wire["method"],**wire["params"])==result  # Exact actual wire; no second commit.
            return result

        host.call("asset.import",path="plane.obj",resolution=[64,32],expected_revision=host.revision())
        set_id=host.call("project.get")["asset"]["texture_sets"][0]["id"]
        ground=host.call("asset.layer.add",texture_set_id=set_id,name="Black",operation=dict(type="fill"),
                  channels=dict(base_color=[0,0,0,1]),expected_revision=host.revision())["selected_layer"]
        layer=host.call("asset.layer.add",texture_set_id=set_id,name="Lazy",operation=dict(type="paint"),
                        expected_revision=host.revision())["selected_layer"]
        target=dict(texture_set_id=set_id,layer_id=layer)
        golden_packs=off_goldens(host,sdk,target,workspace)
        brush=host.call("paint.tool.get",**target)["settings"]["brush"]
        brush.update(radius=12,spacing=.25,hardness=1,opacity=1,flow=1,alpha=None,seed=73,
                     channels=dict(base_color=[1,1,1,1]))
        brush["dynamics"]=dict(size_pressure=dict(enabled=False,minimum=0,exponent=1),
            flow_pressure=dict(enabled=False,minimum=0,exponent=1),follow_direction=False,flow_jitter=0,position_jitter=0)
        def raw(points,finish="stop"):
            return dict(reference_resolution=[64,32],mode="paint",clone_offset=[0,0],brush=copy.deepcopy(brush),
                settings=dict(algorithm="lazy_mouse_v1",distance=2,finish=finish),input=dict(space="uv",points=points))
        def strokes(mask=False):
            page=host.call("paint.strokes",**target,mask=mask,limit=100)
            assert page["result_format"]=="full"
            return page
        def compact(layer_id=layer,mask=False,offset=0,limit=100,route="sdk"):
            params=dict(texture_set_id=set_id,layer_id=layer_id,mask=mask,offset=offset,limit=limit,summary_only=True)
            if route=="cli": return host.call("paint.strokes",**params)
            if route=="call": return cli_call(copied,host,environment,"paint.strokes",params)
            return sdk.paint_strokes(set_id,layer_id,mask=mask,offset=offset,limit=limit,summary_only=True)
        def undo():
            host.call("history.undo",expected_revision=host.revision()); ready(host)
        def empty(): assert strokes()["total"]==0

        unknown=sdk.preparation_status("not-admitted",session_id=session_id)
        assert unknown["state"]=="unknown" and not unknown["receipt_available"] and not unknown["receipt_evicted"]
        # Admission/domain errors must preserve document, identifiers and history.
        valid=raw(uv_fixture(0,"stop")[0]); invalid=[]
        value=copy.deepcopy(valid); value["settings"]["distance"]=.1; invalid.append(value)
        value=copy.deepcopy(valid); value["settings"]["algorithm"]="unknown"; invalid.append(value)
        value=copy.deepcopy(valid); value["evaluator_version"]=2; invalid.append(value)
        value=copy.deepcopy(valid); value["input"]["points"][0]["pressure"]=2; invalid.append(value)
        value=copy.deepcopy(valid); value["input"]["extra"]=1; invalid.append(value)
        for value in invalid:
            before=host.call("project.get")
            try: sdk.paint_stabilized_stroke(set_id,layer,value,**identity())
            except WorkshopError: pass
            else: raise AssertionError("Invalid raw preparation was admitted as a mutation")
            assert host.call("project.get")==before
        for omission in ("session_id","request_id"):
            params=dict(identity(),**target,request=valid); params.pop(omission)
            before=host.call("project.get")
            try: sdk.call("paint.stabilized_stroke",**params)
            except WorkshopError: pass
            else: raise AssertionError("Prepared raw request without identity succeeded")
            assert host.call("project.get")==before
        params=dict(identity(),**target,request=valid); params["expected_revision"]-=1
        before=host.call("project.get")
        try: sdk.call("paint.stabilized_stroke",**params)
        except WorkshopError: pass
        else: raise AssertionError("Stale preparation succeeded")
        assert host.call("project.get")==before
        old=dict(evaluator_version=2,reference_resolution=[64,32],mode="paint",clone_offset=[0,0],
                 brush=copy.deepcopy(brush),path=dict(space="uv",points=[[.5,.5,1]]))
        old_bytes=json.dumps(old).encode("utf-8")
        (workspace/"old.json").write_bytes(old_bytes)
        before=host.revision()
        sdk.paint_stroke_file(set_id,layer,"old.json",expected_revision=before)
        assert host.revision()==before+1 and strokes()["total"]==1
        assert_summary_page(compact(route="cli"),[summary_entry(0,"uv",[64,32],1,0,False)],0,1,strokes()["stroke_sha256"])
        undo(); empty()
        submit("paint.stroke_file",dict(identity(),**target,path="old.json",prepare=True,
               stroke_sha256=hashlib.sha256(old_bytes).hexdigest()),"sdk")
        assert strokes()["total"]==1
        undo(); empty()

        # A valid large generated mask stroke must remain inspectable and replaceable
        # even when its full response exceeds the cap. Disable only this owned
        # layer so dense rendering cannot dominate the protocol fixture.
        hidden=host.call("asset.layer.add",texture_set_id=set_id,name="Hidden dense protocol fixture",
            operation=dict(type="paint"),expected_revision=host.revision())["selected_layer"]
        host.call("asset.layer.update",texture_set_id=set_id,layer_id=hidden,enabled=False,expected_revision=host.revision())
        assert not next(x for x in host.call("asset.layers",texture_set_id=set_id)["layers"] if x["id"]==hidden)["enabled"]
        dense=raw([dict(position=[.25,.5],pressure=1),dict(position=[.328125,.5],pressure=1)])
        dense["brush"].update(radius=.01,spacing=.01); dense["settings"]["distance"]=.25
        generated=submit("paint.stabilized_stroke",dict(identity(),texture_set_id=set_id,layer_id=hidden,request=dense,mask=True),"sdk")
        assert generated["stroke_count"]==1 and not generated["no_hit"]
        revision=host.revision()
        try: sdk.paint_strokes(set_id,hidden,limit=1,mask=True,summary_only=False)
        except WorkshopError as error: assert "summary_only" in str(error)
        else: raise AssertionError("A 47501-dab full stroke escaped the response cap")
        assert host.revision()==revision
        # UV span5 reference texels minus .25 trail =4.75; first dab plus
        # floor(4.75/(f32(.01)*f32(.01))) =47501, independently frozen in CPU proof.
        large=compact(hidden,mask=True,limit=1)
        large_expected=[summary_entry(0,"uv_stabilized",[64,32],2,47501,True)]
        assert_summary_page(large,large_expected,0,1)
        assert len(json.dumps(large).encode("utf-8"))<2048
        assert_summary_page(compact(hidden,mask=True,limit=0,route="cli"),[],0,1,[])
        evidence["compact_mask_metadata"]=mask_metadata_acceptance(host,sdk,workspace,set_id,hidden,
            identity,submit,compact,undo)
        revision=host.revision()
        small=raw(uv_fixture(0,"cursor")[0],"cursor")
        replaced=submit("paint.stabilized_stroke",dict(identity(),texture_set_id=set_id,layer_id=hidden,request=small,mask=True,
            replace_index=0,replace_stroke_sha256=large["stroke_sha256"][0]),"sdk")
        assert replaced["revision"]==revision+1 and replaced["replaced_index"]==0 and replaced["stroke_count"]==1
        small_page=sdk.paint_strokes(set_id,hidden,limit=1,mask=True)
        assert small_page["result_format"]=="full" and len(small_page["strokes"])==1
        small_stroke=small_page["strokes"][0]
        assert small_stroke["evaluator_version"]==2 and small_stroke["path"]["space"]=="uv_stabilized"
        for key in ("reference_resolution","mode","brush","clone_offset"):
            assert_saved_value(small_stroke[key],small[key])
        assert_saved_value(small_stroke["path"]["settings"],small["settings"])
        assert_saved_value(small_stroke["path"]["input"],small["input"]["points"])
        assert_uv_dabs(small_stroke["path"]["dabs"],uv_fixture(0,"cursor")[1])
        assert small_page["stroke_sha256"]!=large["stroke_sha256"]
        assert_summary_page(compact(hidden,mask=True,limit=1,route="call"),
            [summary_entry(0,"uv_stabilized",[64,32],2,5,True)],0,1,small_page["stroke_sha256"])
        undo()
        assert_summary_page(compact(hidden,mask=True,limit=1),large_expected,0,1,large["stroke_sha256"])
        undo()
        assert_summary_page(compact(hidden,mask=True,limit=1),[],0,0,[])
        undo(); undo()  # Remove the owned disabled flag and test layer.
        assert all(x["id"]!=hidden for x in host.call("asset.layers",texture_set_id=set_id)["layers"])
        evidence["compact_large_generated"] = dict(dab_records=47501,input_records=2,full_page_rejected=True,
            disabled_layer=True,mask_target=True,digest_guarded_small_replacement=True,undo_restored_large=True)
        uv_results={}; saved_uv=None
        for axis,finish,route in [(0,"stop","cli"),(1,"stop","sdk"),(0,"cursor","call"),(1,"cursor","sdk")]:
            empty(); points,expected=uv_fixture(axis,finish); request=raw(points,finish)
            params=dict(identity(),**target,request=request)
            receipt=submit("paint.stabilized_stroke",params,route)
            assert receipt["revision"]==params["expected_revision"]+1
            assert receipt["generated_in_this_session"] and not receipt["no_hit"]
            page=strokes(); assert page["total"]==1
            summary_route={"cli":"sdk","sdk":"call","call":"cli"}[route]
            assert_summary_page(compact(route=summary_route),
                [summary_entry(0,"uv_stabilized",[64,32],2,len(expected),True)],0,1,page["stroke_sha256"])
            value=page["strokes"][0]; path=value["path"]
            assert value["evaluator_version"]==2 and path["space"]=="uv_stabilized"
            assert path["input"]==points
            assert_uv_dabs(path["dabs"],expected)
            ready(host); label=f"uv-{axis}-{finish}"; host.export(label)
            coverage=assert_uv_coverage(workspace/label/"set_1/base_color.png",expected,12)
            uv_results[label]=dict(dabs=len(expected),route=route,provenance=True,one_history_entry=True,coverage=coverage)
            saved_uv=copy.deepcopy(value)
            undo(); empty()

        # Stationary pressure updates retain source segment association without
        # becoming extra movement dabs. Quarter-reference-texel brush spacing.
        points=[dict(position=[.25,.25],pressure=1),dict(position=[.25,.25],pressure=.25),
                dict(position=[.3125,.25],pressure=1)]
        request=raw(points); request["brush"].update(radius=1,spacing=.25)
        submit("paint.stabilized_stroke",dict(identity(),**target,request=request),"sdk")
        dabs=strokes()["strokes"][0]["path"]["dabs"]
        assert len(dabs)==9
        assert math.isclose(dabs[1]["point"][0],.25+.25/64,abs_tol=2e-6)
        assert math.isclose(dabs[1]["point"][2],43/64,abs_tol=2e-6)
        assert dabs[1]["source"]["segment"]==1
        assert math.isclose(dabs[1]["source"]["fraction"],9/16,abs_tol=2e-6)
        undo(); empty()

        request=raw([dict(position=[.25,.25],pressure=1),dict(position=[.2578125,.25],pressure=1)])
        request["settings"]["distance"]=.25
        request["brush"].update(radius=.01,spacing=.01)
        submit("paint.stabilized_stroke",dict(identity(),**target,request=request),"cli")
        tiny=strokes()["strokes"][0]["path"]["dabs"]
        assert len(tiny)==2501  # Actual f32 product is slightly below .0001.
        assert math.isclose(tiny[-1]["point"][0],.25+.25/64,abs_tol=2e-6)
        undo(); empty()

        # Baked imports retain authoritative dabs: inline, prepared file, mask,
        # operation creation/update, complete ordered transaction and validation.
        for route in ("inline","file","mask"):
            empty(); params=dict(identity(),**target,mask=route=="mask")
            baked=copy.deepcopy(saved_uv)
            if route=="mask": baked["brush"]["channels"]=dict(base_color=[0,0,0,1])
            if route=="file":
                data=(json.dumps(saved_uv,indent=2)+"\n").encode("utf-8")
                (workspace/"resolved.json").write_bytes(data)
                params.update(path="resolved.json",prepare=True,stroke_sha256=hashlib.sha256(data).hexdigest())
                method="paint.stroke_file"
            else: params["stroke"]=baked; method="paint.stroke"
            submit(method,params,"sdk")
            assert strokes(route=="mask")["strokes"]==[baked]
            if route=="file":
                before=host.revision()
                (workspace/"resolved.json").write_bytes(data+b"\n")
                recovered=sdk.call(method,**params)
                assert recovered["revision"]==before and host.revision()==before
                changed=dict(params,stroke_sha256=hashlib.sha256(data+b"\n").hexdigest())
                try: sdk.call(method,**changed)
                except WorkshopError: pass
                else: raise AssertionError("Same-ID changed file digest was accepted")
                assert host.revision()==before
                (workspace/"resolved.json").write_bytes(data)
            undo(); empty()

        # A failed later transaction member must not expose provisional IDs or edits.
        commands=[dict(method="paint.stroke",params=dict(**target,stroke=saved_uv)),
                  dict(method="asset.layer.update",params=dict(**target,opacity=.5))]
        checked=submit("transaction.validate",dict(identity(),commands=commands),"sdk")
        assert checked["valid"] and checked["provisional"]; empty()
        submit("transaction.apply",dict(identity(),commands=commands),"call")
        assert strokes()["strokes"]==[saved_uv]; undo(); empty()
        bad=copy.deepcopy(commands); bad[-1]["params"]["layer_id"]=999999
        before=host.call("project.get")
        try: sdk.call("transaction.apply",**dict(identity(),commands=bad))
        except WorkshopError: pass
        else: raise AssertionError("Invalid later transaction member committed")
        assert host.call("project.get")==before

        alias=[{"method":"asset.layer.add","as":"baked","params":dict(texture_set_id=set_id,name="Imported",
                  operation=dict(type="paint",strokes=[saved_uv]))},
               dict(method="asset.layer.update",params=dict(texture_set_id=set_id,
                    layer_id={"$ref":"baked.selected_layer"},operation=dict(type="paint",strokes=[saved_uv,saved_uv])))]
        result=submit("transaction.apply",dict(identity(),commands=alias),"sdk")
        imported=result["results"][0]["selected_layer"]
        assert host.call("paint.strokes",texture_set_id=set_id,layer_id=imported)["strokes"]==[saved_uv,saved_uv]
        full=host.call("paint.strokes",texture_set_id=set_id,layer_id=imported,offset=1,limit=1)
        assert full["result_format"]=="full"
        assert_summary_page(compact(imported,offset=1,limit=1),
            [summary_entry(1,"uv_stabilized",[64,32],2,5,False)],1,2,full["stroke_sha256"])
        undo(); empty()

        # Screen first-hit pinhole oracle: at depth1/FOV90/height400, world
        # differential is .005 metres/pixel. All dabs stay on the front sheet.
        camera=dict(eye=[.5,.5,1],target=[.5,.5,0],up=[0,1,0],vertical_fov_degrees=90,near=.125,far=10)
        reach=dict(same_component=False,normal_min_dot=.1,depth_radius=.25)
        mesh_hash=host.call("asset.mesh")["mesh_hash"]
        screen_results=[]; saved_screen=None
        for index,(mode,unit) in enumerate([(None,None)]+[(m,u) for m in
                ("tangent_plane","fixed_plane","camera_plane") for u in ("object","viewport","texture")]):
            empty(); request=raw([dict(position=[400,200],pressure=1),dict(position=[416,200],pressure=1)])
            request["reference_resolution"]=[100,100]
            if mode is None:
                footprint=dict(type="legacy",radius_world=.08,reach=reach); radius=16; step=4
            else:
                footprint=dict(type="explicit",alignment=dict(type=mode),sizing=dict(units=unit),reach=reach)
                radius={"object":.08,"viewport":16,"texture":10}[unit]; step=5 if unit=="texture" else 4
            request["brush"]["radius"]=radius
            request["input"]=dict(space="screen",points=request["input"]["points"],mesh_hash=mesh_hash,
                view=dict(camera=camera,viewport=[800,400]),footprint=footprint)
            receipt=submit("paint.stabilized_stroke",dict(identity(),**target,request=request),
                           ("cli","sdk","call")[index%3])
            assert not receipt["no_hit"]
            value=strokes()["strokes"][0]; path=value["path"]
            assert path["space"]=="surface_stabilized" and math.isclose(path["spacing_pixels"],step,abs_tol=2e-5)
            observed=assert_surface_context(value,request)
            assert_surface_dabs(path,step)
            ready(host); host.export(f"screen-{index}")
            coverage=assert_surface_coverage(workspace/f"screen-{index}"/"set_1/base_color.png",step,
                                            (.2,.1) if unit=="texture" else (.08,.08))
            screen_results.append(dict(**observed,spacing_pixels=path["spacing_pixels"],
                                       dabs=len(path["dabs"]),coverage=coverage))
            saved_screen=copy.deepcopy(value); undo(); empty()

        # Baked anchors are authoritative even when the current scene is fully
        # transparent; importing must not repick against the new opacity.
        host.call("asset.layer.update",texture_set_id=set_id,layer_id=ground,
            channels=dict(base_color=[0,0,0,1],opacity=[0,0,0,1]),expected_revision=host.revision())
        ready(host)
        submit("paint.stroke",dict(identity(),**target,stroke=saved_screen),"sdk")
        assert strokes()["strokes"]==[saved_screen]
        undo(); undo(); empty()

        # No-hit is successful but nonmutating; a miss after a valid hit rejects
        # the entire candidate rather than connecting a synthetic world chord.
        screen_request=copy.deepcopy(request)
        screen_request["input"]["points"]=[dict(position=[0,0],pressure=1),dict(position=[1,0],pressure=1)]
        before=host.revision()
        no_hit=submit("paint.stabilized_stroke",dict(identity(),**target,request=screen_request),"sdk")
        assert no_hit["no_hit"] and no_hit["revision"]==before and no_hit["stroke_count"]==0
        assert host.revision()==before; empty()
        screen_request["input"]["points"]=[dict(position=[400,200],pressure=1),dict(position=[700,200],pressure=1)]
        try: sdk.paint_stabilized_stroke(set_id,layer,screen_request,**identity())
        except WorkshopError: pass
        else: raise AssertionError("A miss after the initial valid hit was accepted")
        assert host.revision()==before; empty()

        # Generated-only replacement uses the shared digest, never Python JSON hashing.
        points,_=uv_fixture(0,"stop"); params=dict(identity(),**target,request=raw(points))
        submit("paint.stabilized_stroke",params,"sdk")
        page=strokes(); digest=page["stroke_sha256"][0]
        replacement=dict(identity(),**target,request=raw(points,"cursor"),replace_index=0,replace_stroke_sha256=digest)
        replaced=submit("paint.stabilized_stroke",replacement,"sdk")
        assert replaced["replaced_index"]==0 and strokes()["total"]==1
        assert_cursor_replacement(strokes()["strokes"][0],page["strokes"][0],
                                  replacement["request"],replaced,replacement["expected_revision"])
        undo(); assert strokes()["strokes"]==page["strokes"]
        before=host.revision()
        try: sdk.paint_stabilized_stroke(set_id,layer,raw(points),**identity(),replace_index=0,replace_stroke_sha256="0"*64)
        except WorkshopError: pass
        else: raise AssertionError("Stale replacement digest accepted")
        assert host.revision()==before; undo(); empty()

        # A terminal cancel cannot relabel an already committed result. Local
        # zero-timeout waiting also leaves that accepted identity untouched.
        try: sdk.wait_for_preparation(params["request_id"],session_id=session_id,timeout=0)
        except PreparedRequestTimeout as error:
            assert error.session_id==session_id and error.target_request_id==params["request_id"]
        else: raise AssertionError("Zero-timeout wait did not expose recoverable identity")
        terminal=sdk.cancel_preparation(params["request_id"],session_id=session_id,expected_revision=host.revision())
        assert terminal["state"]=="complete"

        # Exact prepared-file checksum and required prepare flag reject atomically.
        for extra in (dict(prepare=True,stroke_sha256="0"*64),dict()):
            before=host.revision()
            try: sdk.paint_stroke_file(set_id,layer,"resolved.json",**identity(),**extra)
            except WorkshopError: pass
            else: raise AssertionError("Unbound resolved file accepted")
            assert host.revision()==before; empty()

        before_mask=None
        for value,is_mask in [(saved_uv,False),(saved_screen,False),(saved_screen,True)]:
            value=copy.deepcopy(value)
            if is_mask:
                ready(host); before_mask=host.export("maps-before-mask")
                value["brush"]["channels"]=dict(base_color=[0,0,0,1])
            submit("paint.stroke",dict(identity(),**target,stroke=value,mask=is_mask),"sdk")
        # Enabled portable intent is v3; default Off retains the original envelope.
        settings=host.call("paint.tool.get",**target)["settings"]
        settings["stabilization"]=dict(algorithm="lazy_mouse_v1",uv_distance=2,screen_distance=16,finish="cursor")
        saved=host.call("paint.preset.save",expected_revision=host.revision(),**target,name="Lazy v3",settings=settings)
        pack=fixture_path(saved["path"]); assert pack.is_relative_to(workspace.resolve())
        encoded=json.loads((pack/"preset.json").read_text(encoding="utf-8")); assert encoded["version"]==3
        assert encoded["settings"]["stabilization"]==settings["stabilization"]
        assert not {"view","frame","reference_resolution","radius_memory"}&set(encoded["settings"])
        tool=host.call("paint.tool.get",**target)
        authored_before=dict(project=host.call("project.get"),content=strokes()["strokes"],mask=strokes(True)["strokes"])
        applied=host.call("paint.preset.apply",**identity(),**target,id=saved["id"],
            preset_sha256=saved["preset_sha256"],expected_tool_generation=tool["tool_generation"])
        assert not applied["resource_imported"] and applied["revision"]==tool["revision"]
        readback=host.call("paint.tool.get",**target)
        authored_after=dict(project=host.call("project.get"),content=strokes()["strokes"],mask=strokes(True)["strokes"])
        assert_applied_draft(tool,readback,settings,authored_before,authored_after)
        project=workspace/"stabilized.twproj"
        host.call("project.save",path=project.name,expected_revision=host.revision())
        with zipfile.ZipFile(project) as archive: assert json.loads(archive.read("manifest.json"))["version"]==5
        captured=strokes()["strokes"]; captured_mask=strokes(True)["strokes"]
        ready(host); maps=host.export("maps-before")
        assert maps["base_color.png"]!=before_mask["base_color.png"]
        withhold_preset_packs(workspace,[pack]+golden_packs); (workspace/"resolved.json").rename(workspace/"resolved.withheld")
        host.call("project.open",path=project.name,expected_revision=host.revision())
        assert strokes()["strokes"]==captured and strokes(True)["strokes"]==captured_mask
        assert_summary_page(compact(route="cli"),[summary_entry(0,"uv_stabilized",[64,32],2,5,False),
            summary_entry(1,"surface_stabilized",[100,100],2,3,False)],0,2,strokes()["stroke_sha256"])
        assert_summary_page(compact(mask=True,route="call"),
            [summary_entry(0,"surface_stabilized",[100,100],2,3,False)],0,1,strokes(True)["stroke_sha256"])
        assert host.export("maps-reopened")==maps
        evidence.update(passed=True,uv=uv_results,screen=screen_results,prepared_imports=True,
            atomic_transaction=True,generated_replacement=True,checksum_guards=True,pack3=True,
            archive5=True,mask=True,pack_independent_maps=9,png_bit_depth=16,
            stationary_pressure=True,sub_lattice_uv_dabs=2501,no_hit_nonmutating=True,
            later_miss_atomic=True,terminal_cancel_preserved=True)
        evidence["off_v1_v2_canonical_bytes"]=True
        evidence["compact_pagination_mask_and_loaded_provenance"]=True
        evidence.update(old_file_sync_and_prepared=True,baked_anchors_ignore_current_opacity=True,
                        raw_atomic_rejections=len(invalid)+3,captured_file_receipt_recovery=True)
        host.close(); host.stop(); host=None
        (output/"result.json").write_text(json.dumps(evidence,indent=2),encoding="utf-8")
        print(json.dumps(evidence))
    except Exception:
        (output/"failure.txt").write_text(traceback.format_exc(),encoding="utf-8")
        raise
    finally:
        if host is not None: host.stop()


if __name__=="__main__": main()
