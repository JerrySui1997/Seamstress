"""Asset SDK adapters must preserve explicit targeting and revision contracts."""
import unittest
import copy
from reconstruction_stack_sdk import Peer


class AssetSdkTests(unittest.TestCase):
    def test_convert_to_paint_keeps_target_guard_and_receipt(self):
        with Peer() as peer:
            peer.client.convert_to_paint(3, 7, expected_revision=8, session_id="session",
                                         request_id="convert-1")
            self.assertEqual(peer.requests[-1]["method"], "asset.layer.convert_to_paint")
            self.assertEqual(peer.requests[-1]["params"], dict(texture_set_id=3, layer_id=7,
                expected_revision=8, session_id="session", request_id="convert-1"))

    def test_mixing_and_portable_stack_adapters_keep_targets_guards_and_caller_data(self):
        mixing = dict(roughness=dict(opacity=0.3, blend="multiply"))
        original = copy.deepcopy(mixing)
        with Peer() as peer:
            peer.client.update_material_layer(3, 7, channel_mixing=mixing, expected_revision=8)
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=7,channel_mixing=original,expected_revision=8))
            peer.client.material_presets(kind="mask",query="edge",limit=20)
            self.assertEqual(peer.requests[-1]["method"],"asset.preset.list")
            peer.client.material_preset("pack/preset")
            self.assertEqual(peer.requests[-1]["params"],dict(id="pack/preset"))
            peer.client.save_material_preset(3,7,"Reusable",kind="mask",expected_revision=8)
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=7,name="Reusable",kind="mask",expected_revision=8))
            peer.client.apply_material_preset(3,"pack/preset","a"*64,layer_id=7,expected_revision=8,session_id="session",request_id="apply-1")
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,id="pack/preset",preset_sha256="a"*64,layer_id=7,expected_revision=8,session_id="session",request_id="apply-1"))
        self.assertEqual(mixing,original)

    def test_owned_effect_adapters_preserve_scope_identity_order_and_revision(self):
        operation = dict(type="levels", input=[0.1, 0.9], gamma=2)
        original = copy.deepcopy(operation)
        with Peer() as peer:
            peer.client.add_layer_effect(3, 7, "mask", operation, expected_revision=8)
            self.assertEqual(peer.requests[-1]["method"], "asset.effect.add")
            self.assertEqual(peer.requests[-1]["params"], dict(texture_set_id=3, layer_id=7,
                scope="mask", operation=original, expected_revision=8))
            peer.client.move_layer_effect(3, 7, "mask", 11, 0, expected_revision=9)
            self.assertEqual(peer.requests[-1]["params"]["destination"], 0)
            self.assertEqual(peer.requests[-1]["params"]["effect_id"], 11)
            peer.client.layer_effects(3, 7, "content")
            self.assertEqual(peer.requests[-1]["params"], dict(texture_set_id=3, layer_id=7, scope="content"))
        self.assertEqual(operation, original)

    def test_compact_protection_is_forwarded_to_all_stroke_adapters(self):
        identity = dict(expected_revision=8, session_id="protection-session", request_id="protected-stroke")
        settings = dict(enabled=True, selection=12, excluded_parts=[0])
        original = copy.deepcopy(settings)
        with Peer() as peer:
            peer.client.paint_stroke(3, 7, {}, protection_settings=settings, **identity)
            self.assertEqual(peer.requests[-1]["params"]["protection_settings"], settings)
            peer.client.paint_stabilized_stroke(3, 7, {}, protection_settings=settings, **identity)
            self.assertEqual(peer.requests[-1]["params"]["protection_settings"], settings)
            peer.client.paint_stroke_file(3, 7, "stroke.json", prepare=True, stroke_sha256="a"*64,
                protection_settings=settings, **identity)
            self.assertEqual(peer.requests[-1]["params"]["protection_settings"], settings)
            count = len(peer.requests)
            with self.assertRaises(ValueError):
                peer.client.paint_stroke_file(3, 7, "stroke.json", protection_settings=settings, **identity)
            self.assertEqual(len(peer.requests), count)
            self.assertEqual(settings, original)

    def test_polygon_loop_adapter_keeps_guarded_geometry_intent(self):
        with Peer() as peer:
            peer.client.create_polygon_loop_selection("Trim loop", "a"*64, 12, direction=1,
                expected_revision=8, session_id="loop-session", request_id="loop-request")
            self.assertEqual(peer.requests[-1]["method"], "selection.create")
            self.assertEqual(peer.requests[-1]["params"], dict(name="Trim loop", mesh_hash="a"*64,
                polygon_loop=dict(triangle=12, direction=1), expected_revision=8,
                session_id="loop-session", request_id="loop-request"))

    def test_geometry_exclusion_keeps_explicit_target_and_generation(self):
        with Peer() as peer:
            peer.client.set_geometry_exclusion(3, 7, [0, 2], selection_id=12,
                expected_revision=8, expected_tool_generation=4)
            self.assertEqual(peer.requests[-1]["method"], "paint.exclusion.set")
            self.assertEqual(peer.requests[-1]["params"], dict(texture_set_id=3, layer_id=7,
                parts=[0, 2], selection_id=12, expected_revision=8, expected_tool_generation=4))

    def test_quick_mask_preserves_target_and_revision_generation_guards(self):
        settings = dict(enabled=True, selection=12, image=None, inverted=False)
        original = copy.deepcopy(settings)
        with Peer() as peer:
            peer.client.set_quick_mask(3, 7, settings, expected_revision=8, expected_tool_generation=4)
            self.assertEqual(peer.requests[-1]["method"], "paint.quick_mask.set")
            self.assertEqual(peer.requests[-1]["params"], dict(texture_set_id=3, layer_id=7,
                settings=settings, expected_revision=8, expected_tool_generation=4))
            self.assertEqual(settings, original)
            with self.assertRaises(TypeError):
                peer.client.set_quick_mask(3, 7, settings, expected_revision=8)

    def test_image_dependencies_and_replacement_preserve_explicit_guards(self):
        identity = dict(session_id="resource-session", request_id="resource-request")
        with Peer() as peer:
            peer.client.image_resources(expected_revision=8, texture_set_id=3, layer_id=7,
                                        offset=4, limit=16, **identity)
            self.assertEqual(peer.requests[-1]["method"], "asset.resource.list")
            self.assertEqual(peer.requests[-1]["params"], dict(expected_revision=8,
                texture_set_id=3, layer_id=7, offset=4, limit=16, **identity))
            peer.client.image_uses("a"*64, expected_revision=8, offset=2, limit=0,
                                   session_id="resource-session", request_id="inspect-image")
            self.assertEqual(peer.requests[-1]["method"], "asset.resource.uses")
            self.assertEqual(peer.requests[-1]["params"], dict(resource="a"*64,
                expected_revision=8, offset=2, limit=0, session_id="resource-session", request_id="inspect-image"))
            peer.client.replace_image_resource("a"*64, "b"*64, expected_revision=8, **identity)
            self.assertEqual(peer.requests[-1]["method"], "asset.resource.replace")
            self.assertEqual(peer.requests[-1]["params"], dict(resource="a"*64,
                replacement="b"*64, expected_revision=8, **identity))
            with self.assertRaises(TypeError):
                peer.client.replace_image_resource("a"*64, "b"*64)
            with self.assertRaises(TypeError):
                peer.client.image_uses("a"*64)
            with self.assertRaises(TypeError):
                peer.client.image_resources()

    def test_tracked_sources_keep_descriptors_and_reviewed_hash_without_processing(self):
        identity = dict(session_id="resource-session", request_id="resource-request")
        source = dict(kind="workspace", path="textures/paint.png")
        original = copy.deepcopy(source)
        with Peer() as peer:
            peer.client.track_image_source("a"*64, source, expected_revision=8, **identity)
            self.assertEqual(peer.requests[-1]["method"], "asset.resource.source.track")
            self.assertEqual(peer.requests[-1]["params"],
                dict(resource="a"*64, source=source, expected_revision=8, **identity))
            peer.client.check_image_sources("a"*64, expected_revision=9, source_id="c"*64, **identity)
            self.assertEqual(peer.requests[-1]["method"], "asset.resource.source.check")
            self.assertEqual(peer.requests[-1]["params"],
                dict(resource="a"*64, source_id="c"*64, expected_revision=9, **identity))
            peer.client.update_image_source("a"*64, "c"*64, "b"*64, expected_revision=9, **identity)
            self.assertEqual(peer.requests[-1]["method"], "asset.resource.source.update")
            self.assertEqual(peer.requests[-1]["params"], dict(resource="a"*64, source_id="c"*64,
                expected_source_sha256="b"*64, expected_revision=9, **identity))
            peer.client.remove_image_source("a"*64, "c"*64, expected_revision=10, **identity)
            self.assertEqual(peer.requests[-1]["method"], "asset.resource.source.remove")
            self.assertEqual(peer.requests[-1]["params"],
                dict(resource="a"*64, source_id="c"*64, expected_revision=10, **identity))
            with self.assertRaises(TypeError):
                peer.client.update_image_source("a"*64, "c"*64)
        self.assertEqual(source, original)

    def test_resource_commands_require_recovery_identity_before_transport(self):
        with Peer() as peer:
            for call in (
                lambda: peer.client.image_resources(expected_revision=8),
                lambda: peer.client.image_uses("a"*64, expected_revision=8),
                lambda: peer.client.replace_image_resource("a"*64,"b"*64,expected_revision=8),
                lambda: peer.client.track_image_source("a"*64,{},expected_revision=8),
                lambda: peer.client.check_image_sources("a"*64,expected_revision=8),
                lambda: peer.client.update_image_source("a"*64,"c"*64,"b"*64,expected_revision=8),
                lambda: peer.client.remove_image_source("a"*64,"c"*64,expected_revision=8),
            ):
                with self.assertRaises(TypeError):
                    call()
            self.assertEqual(peer.requests, [])

    def test_saved_selection_reads_explicit_pages_without_an_edit_guard(self):
        with Peer() as peer:
            peer.client.selection(9, offset=256, limit=0)
            self.assertEqual(peer.requests[-1]['method'], 'selection.get')
            self.assertEqual(peer.requests[-1]['params'], dict(selection_id=9, offset=256, limit=0))

    def test_screen_selection_keeps_capture_and_explicit_revision_without_processing(self):
        camera = dict(eye=[0,0,2],target=[0,0,0],up=[0,1,0],vertical_fov_degrees=90,near=.1,far=10)
        region = dict(shape="lasso", points=[[1,1],[20,1],[10,20]])
        original = copy.deepcopy((camera,region))
        with Peer() as peer:
            peer.client.create_screen_selection("Visible", "observed-mesh", camera, (32,24),region,
                expected_revision=8, materials=(0,2), request_id="screen-region")
            request=peer.requests[-1]
            self.assertEqual(request['method'],'selection.create')
            self.assertEqual(request['params'],dict(name="Visible",mesh_hash="observed-mesh",expected_revision=8,
                request_id="screen-region",screen=dict(camera=camera,viewport=[32,24],region=region,
                visible_only=True,respect_opacity=True,include_backfaces=True,materials=[0,2])))
            with self.assertRaises(TypeError):
                peer.client.create_screen_selection("Visible","mesh",camera,(32,24),region)
        self.assertEqual((camera,region),original)

    def test_export_templates_and_preflight_keep_guards_and_caller_data(self):
        template = dict(version=1, name='Packed', filename='{set}_{map}', outputs=[
            dict(id='orm', label='ORM', semantic='data', channels=[dict(source='constant', value=1)])])
        padding = dict(mode='dilate', width=12)
        original = copy.deepcopy((template, padding))
        with Peer() as peer:
            peer.client.export_asset('packed', preset='standard', template=template,
                                     format='tiff', jpeg_quality=88, padding=padding, expected_revision=8)
            self.assertEqual(peer.requests[-1]['params'], dict(path='packed', preset='standard',
                template=template, format='tiff', jpeg_quality=88, padding=padding, expected_revision=8))
            peer.client.plan_asset_export(expected_revision=8, preset='standard', template_file='packed.json',
                                          resolution=(64, 32), offset=2, limit=1, summary_only=False)
            self.assertEqual(peer.requests[-1]['method'], 'asset.export.plan')
            self.assertEqual(peer.requests[-1]['params'], dict(expected_revision=8, preset='standard',
                template_file='packed.json', resolution=[64, 32], offset=2, limit=1, summary_only=False))
            peer.client.save_export_template('packed.json', template, expected_revision=8)
            self.assertEqual(peer.requests[-1]['params'], dict(path='packed.json', template=template, expected_revision=8))
            peer.client.export_template('packed.json')
            self.assertEqual(peer.requests[-1]['method'], 'asset.export.template.get')
            self.assertEqual(peer.requests[-1]['params'], dict(path='packed.json'))
            with self.assertRaises(TypeError):
                peer.client.plan_asset_export()
            with self.assertRaises(TypeError):
                peer.client.save_export_template('packed.json', template)
            peer.client.export_asset('default', expected_revision=8)
            for field in ('template', 'template_file', 'format', 'jpeg_quality', 'padding'):
                self.assertNotIn(field, peer.requests[-1]['params'])
        self.assertEqual((template, padding), original)

    def test_export_selection_and_overrides_are_thin_and_preserve_caller_data(self):
        overrides = [dict(texture_set_id=4, resolution=[128, 64], bit_depth=16, maps=['height'])]
        original = copy.deepcopy(overrides)
        with Peer() as peer:
            peer.client.export_asset('selected', texture_sets=(3, 4), maps=('normal', 'base_color'),
                                     set_overrides=overrides, expected_revision=8, request_id='select')
            self.assertEqual(peer.requests[-1]['params'], dict(path='selected', preset='unity_urp_lit',
                texture_sets=[3, 4], maps=['normal', 'base_color'], set_overrides=original,
                expected_revision=8, request_id='select'))
            self.assertEqual(overrides, original)
            peer.client.export_asset('defaults', expected_revision=8)
            for field in ('texture_sets', 'maps', 'set_overrides'):
                self.assertNotIn(field, peer.requests[-1]['params'])

    def test_complete_tool_adapter_preserves_procedural_particles_and_guards(self):
        settings = dict(brush=dict(procedural_alpha=dict(version=1, nodes=[dict(type='constant', value=0.5)], output=0)),
                        particles=dict(count=5, seed=42))
        original = copy.deepcopy(settings)
        with Peer() as peer:
            peer.client.set_brush_tool(3, 21, settings, expected_revision=8, expected_tool_generation=12, request_id="tool-config")
            self.assertEqual(peer.requests[-1]['method'], 'paint.tool.set')
            self.assertEqual(peer.requests[-1]['params'], dict(texture_set_id=3, layer_id=21, settings=original,
                             expected_revision=8, expected_tool_generation=12, request_id="tool-config"))
            self.assertEqual(settings, original)

    def test_sampling_adapter_preserves_target_guards_and_explicit_stroke_intent(self):
        settings = {"blur_radius_texels": 3.5, "smudge_pull": 0.7}
        with Peer() as peer:
            peer.client.set_brush_sampling(3, 21, settings, expected_revision=8, expected_tool_generation=12)
            self.assertEqual(peer.requests[-1]["method"], "paint.sampling.set")
            self.assertEqual(peer.requests[-1]["params"], dict(texture_set_id=3, layer_id=21,
                             settings=settings, expected_revision=8, expected_tool_generation=12))
            for mode in ("clone_below", "smudge", "blur"):
                stroke = dict(evaluator_version=2, mode=mode, sampling=dict(settings=settings))
                original = copy.deepcopy(stroke)
                peer.client.paint_stroke(3, 21, stroke, expected_revision=8)
                self.assertEqual(peer.requests[-1]["params"]["stroke"], original)
                self.assertEqual(stroke, original)

    def test_brush_preset_adapters_preserve_all_explicit_guards(self):
        settings = {"brush": {"radius": 12}, "surface_reach": {"depth_radius": 0.5}}
        original = copy.deepcopy(settings)
        with Peer() as peer:
            peer.client.brush_tool(3, 21)
            self.assertEqual(peer.requests[-1]["method"], "paint.tool.get")
            peer.client.brush_presets("rake", root="presets", offset=2, limit=4)
            self.assertEqual(peer.requests[-1]["params"], {"query": "rake", "root": "presets", "offset": 2, "limit": 4})
            peer.client.brush_preset("pack/preset", root="presets")
            self.assertEqual(peer.requests[-1]["method"], "paint.preset.get")
            peer.client.save_brush_preset(3, 21, "Rake", settings, expected_revision=8)
            self.assertEqual(peer.requests[-1]["params"]["settings"], original)
            peer.client.apply_brush_preset(3, 21, "pack/preset", expected_revision=8,
                                           expected_tool_generation=12, preset_sha256="a" * 64, root="presets")
            self.assertEqual(peer.requests[-1]["params"], {
                "texture_set_id": 3, "layer_id": 21, "id": "pack/preset", "expected_revision": 8,
                "expected_tool_generation": 12, "preset_sha256": "a" * 64, "root": "presets"})
            with self.assertRaises(TypeError):
                peer.client.save_brush_preset(3, 21, "Rake", settings)
            with self.assertRaises(TypeError):
                peer.client.apply_brush_preset(3, 21, "pack/preset", expected_revision=8)
            self.assertEqual(settings, original)

    def test_native_contact_input_retains_order_force_identity_without_mutating_caller(self):
        events = [{"type": "contact", "device_id": 4, "id": 12,
                   "phase": phase, "x": x, "y": 30, "force": force}
                  for phase, x, force in [("start", 20, 0), ("move", 30, 0.7), ("end", 30, None)]]
        events.append({"type": "text", "text": "Native 笔刷"})
        original = copy.deepcopy(events)
        with Peer() as peer:
            peer.client.send_input(events)
            self.assertEqual(peer.requests[-1]["method"], "input.send")
            self.assertEqual(peer.requests[-1]["params"], {"events": original, "expected_revision": 17})
            self.assertEqual(events, original)

    def test_surface_reach_is_preserved_for_targeted_mask_strokes(self):
        stroke = {"evaluator_version": 2, "reference_resolution": [64, 32],
                  "mode": "paint", "brush": {"radius": 8},
                  "path": {"space": "surface_brush", "mesh_hash": "observed-hash",
                           "radius_world": 0.01,
                           "points": [{"triangle": 4, "barycentric": [0.2, 0.3, 0.5], "pressure": 0.6}],
                           "reach": {"same_component": False, "normal_min_dot": -1, "depth_radius": 2}}}
        original = copy.deepcopy(stroke)
        with Peer() as peer:
            peer.client.paint_stroke(3, 21, stroke, mask=True, expected_revision=8)
            request = peer.requests[-1]
            self.assertEqual(request["method"], "paint.stroke")
            self.assertEqual(request["params"], {"texture_set_id": 3, "layer_id": 21,
                                               "stroke": original, "mask": True,
                                               "expected_revision": 8})
            self.assertEqual(stroke, original)

    def test_agent_preflight_uses_observed_revision_and_preserves_alias_references(self):
        commands = [{"as": "paint", "method": "asset.layer.add", "params": {"texture_set_id": 3, "name": "Paint", "operation": {"type": "paint"}}},
                    {"method": "asset.layer.update", "params": {"texture_set_id": 3, "layer_id": {"$ref": "paint.selected_layer"}, "opacity": 0.5}}]
        with Peer() as peer:
            peer.client.validate_transaction(commands, expected_revision=8)
            self.assertEqual(peer.requests[-1]["method"], "transaction.validate")
            self.assertEqual(peer.requests[-1]["params"], {"commands": commands, "expected_revision": 8})
            with self.assertRaises(TypeError):
                peer.client.validate_transaction(commands)

    def test_library_adapters_preserve_explicit_query_target_and_import_revision(self):
        with Peer() as peer:
            peer.client.search_library("rake", kind="brush", root="assets", limit=5)
            self.assertEqual(peer.requests[-1]["method"], "library.search")
            self.assertEqual(peer.requests[-1]["params"]["root"], "assets")
            peer.client.library_asset("marks/rake", root="assets")
            self.assertEqual(peer.requests[-1]["method"], "library.get")
            peer.client.import_library_image("marks/rake", expected_revision=8, root="assets")
            self.assertEqual(peer.requests[-1]["method"], "library.import")
            self.assertEqual(peer.requests[-1]["params"]["expected_revision"], 8)

    def test_export_precision_is_optional_and_explicit(self):
        with Peer() as peer:
            peer.client.export_asset("legacy", preset="standard", expected_revision=17)
            self.assertNotIn("bit_depth", peer.requests[-1]["params"])
            peer.client.export_asset("master", preset="standard", bit_depth=16, expected_revision=17)
            self.assertEqual(peer.requests[-1]["params"]["bit_depth"], 16)
            self.assertEqual(peer.requests[-1]["params"]["expected_revision"], 17)

    def test_targeted_asset_commands_use_the_shared_transport(self):
        with Peer() as peer:
            client = peer.client
            client.import_asset("washer.obj", resolution=(64, 32))
            self.assertEqual(peer.requests[-1]["method"], "asset.import")
            self.assertEqual(peer.requests[-1]["params"]["expected_revision"], 17)
            client.add_material_layer(3, "Paint", {"type": "paint"}, expected_revision=8)
            self.assertEqual(peer.requests[-1]["params"]["texture_set_id"], 3)
            self.assertEqual(peer.requests[-1]["params"]["expected_revision"], 8)
            client.paint_stroke(3, 21, {"path": "test-payload"}, expected_revision=8)
            self.assertEqual(peer.requests[-1]["method"], "paint.stroke")
            self.assertEqual(peer.requests[-1]["params"]["layer_id"], 21)
            self.assertEqual(peer.requests[-1]["params"]["stroke"], {"path": "test-payload"})

    def test_cancelled_jobs_finish_waiting(self):
        with Peer(lambda method, params: {"state": "cancelled", "error": "Cancelled by caller"}) as peer:
            from texture_workshop import WorkshopError
            with self.assertRaisesRegex(WorkshopError, "Cancelled"):
                peer.client.wait_for_job(7, timeout=0.1)


if __name__ == "__main__":
    unittest.main()
