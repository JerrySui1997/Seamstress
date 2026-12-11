"""Thin asset-texturing command adapters for visible and unattended sessions."""


def _export_options(request, **options):
    """Keep omitted options absent; leave validation and processing to Rust."""
    for key, value in options.items():
        if value is not None:
            request[key] = value
    for key in ('resolution', 'texture_sets', 'maps', 'set_overrides'):
        if key in request:
            request[key] = list(request[key])
    if 'template_file' in request:
        request['template_file'] = str(request['template_file'])
    return request


class AssetCommands:
    def image_resources(self, *, expected_revision, session_id, request_id, texture_set_id=None, layer_id=None,
                        offset=0, limit=128, **request):
        """Page embedded images or the images used by one explicit layer."""
        if texture_set_id is not None:
            request["texture_set_id"] = texture_set_id
        if layer_id is not None:
            request["layer_id"] = layer_id
        return self.call("asset.resource.list", expected_revision=expected_revision,
                         session_id=session_id, request_id=request_id,
                         offset=offset, limit=limit, **request)

    def image_uses(self, resource, *, expected_revision, session_id, request_id, offset=0, limit=128, **request):
        """Inspect a revision-bound page of authored image bindings; limit=0 counts only."""
        return self.call("asset.resource.uses", resource=resource, offset=offset, limit=limit,
                         expected_revision=expected_revision, session_id=session_id, request_id=request_id, **request)

    def replace_image_resource(self, resource, replacement, *, expected_revision, session_id, request_id, **request):
        """Replace editable bindings to an embedded image in one undoable edit."""
        return self._edit("asset.resource.replace", resource=resource, replacement=replacement,
                          expected_revision=expected_revision, session_id=session_id, request_id=request_id, **request)

    def track_image_source(self, resource, source, *, expected_revision, session_id, request_id, **request):
        """Track a matching workspace/library source; embedded bytes remain authoritative."""
        return self._edit("asset.resource.source.track", resource=resource, source=source,
                          expected_revision=expected_revision, session_id=session_id, request_id=request_id, **request)

    def check_image_sources(self, resource, *, expected_revision, session_id, request_id, source_id=None, **request):
        """Check sources without editing artwork; use the observed hash to guard an update."""
        if source_id is not None:
            request["source_id"] = source_id
        return self.call("asset.resource.source.check", resource=resource,
                         expected_revision=expected_revision, session_id=session_id, request_id=request_id, **request)

    def update_image_source(self, resource, source_id, expected_source_sha256, *,
                            expected_revision, session_id, request_id, **request):
        """Import reviewed source bytes and replace authored bindings as one edit."""
        return self._edit("asset.resource.source.update", resource=resource, source_id=source_id,
                          expected_source_sha256=expected_source_sha256,
                          expected_revision=expected_revision, session_id=session_id, request_id=request_id, **request)

    def remove_image_source(self, resource, source_id, *, expected_revision, session_id, request_id, **request):
        """Stop tracking one source; keep the embedded resource and artwork."""
        return self._edit("asset.resource.source.remove", resource=resource, source_id=source_id,
                          expected_revision=expected_revision, session_id=session_id, request_id=request_id, **request)

    def selection(self, selection_id, *, offset=0, limit=128):
        """Read bounded saved face IDs; limit=0 returns metadata without faces."""
        return self.call("selection.get", selection_id=selection_id, offset=offset, limit=limit)

    def create_screen_selection(self, name, mesh_hash, camera, viewport, region, *,
                                expected_revision, visible_only=True, respect_opacity=True,
                                include_backfaces=True, materials=None, hidden_parts=None,
                                hidden_faces=None, **request):
        """Resolve a captured pixel-edge rectangle/lasso to saved mesh face IDs."""
        screen = dict(camera=camera, viewport=list(viewport), region=region,
                      visible_only=visible_only, respect_opacity=respect_opacity,
                      include_backfaces=include_backfaces)
        if materials is not None:
            screen["materials"] = list(materials)
        if hidden_parts is not None:
            screen["hidden_parts"] = list(hidden_parts)
        if hidden_faces is not None:
            screen["hidden_faces"] = list(hidden_faces)
        return self._edit("selection.create", name=name, mesh_hash=mesh_hash,
                          screen=screen, expected_revision=expected_revision, **request)

    def create_polygon_loop_selection(self, name, mesh_hash, triangle, *, direction=0,
                                      expected_revision, **request):
        """Resolve a source-quad edge pair to a saved, mesh-bound face selection."""
        return self._edit("selection.create", name=name, mesh_hash=mesh_hash,
                          polygon_loop=dict(triangle=triangle, direction=direction),
                          expected_revision=expected_revision, **request)

    def set_brush_tool(self, texture_set_id, layer_id, settings, *, expected_revision,
                       expected_tool_generation, **request):
        """Configure the native next-stroke draft with observed revision/generation guards."""
        return self._edit("paint.tool.set", texture_set_id=texture_set_id, layer_id=layer_id,
                          settings=settings, expected_revision=expected_revision,
                          expected_tool_generation=expected_tool_generation, **request)

    def set_geometry_exclusion(self, texture_set_id, layer_id, parts, *, expected_revision,
                               expected_tool_generation, selection_id=None, **request):
        """Exclude parts/a face selection from future marks, independently of the quick mask."""
        return self._edit("paint.exclusion.set", texture_set_id=texture_set_id, layer_id=layer_id,
                          parts=parts, selection_id=selection_id, expected_revision=expected_revision,
                          expected_tool_generation=expected_tool_generation, **request)

    def set_quick_mask(self, texture_set_id, layer_id, settings, *, expected_revision,
                       expected_tool_generation, **request):
        """Set a temporary, target-local protection draft; saved marks keep snapshots."""
        return self._edit("paint.quick_mask.set", texture_set_id=texture_set_id, layer_id=layer_id,
                          settings=settings, expected_revision=expected_revision,
                          expected_tool_generation=expected_tool_generation, **request)

    def set_brush_sampling(self, texture_set_id, layer_id, settings, *, expected_revision,
                           expected_tool_generation, **request):
        """Set guarded target-local blur/smudge controls; captured strokes remain unchanged."""
        return self._edit("paint.sampling.set", texture_set_id=texture_set_id, layer_id=layer_id,
                          settings=settings, expected_revision=expected_revision,
                          expected_tool_generation=expected_tool_generation, **request)

    def set_brush_projector(self, texture_set_id, layer_id, settings, *, expected_revision,
                            expected_tool_generation, **request):
        """Configure an independent next-stroke projector with explicit revision/generation guards."""
        return self._edit("paint.projector.set", texture_set_id=texture_set_id, layer_id=layer_id,
                          settings=settings, expected_revision=expected_revision,
                          expected_tool_generation=expected_tool_generation, **request)

    def capabilities(self):
        return self.call("capabilities.get")

    def command_schema(self, method):
        return self.call("capabilities.schema", command=method)

    def import_asset(self, path, resolution=(2048, 2048), **request):
        return self._edit("asset.import", path=str(path), resolution=list(resolution), **request)

    def mesh(self):
        return self.call("asset.mesh")

    def pick_surface(self, origin, direction):
        return self.call("asset.pick", origin=list(origin), direction=list(direction))

    def surface(self, mesh_hash, triangle, barycentric):
        return self.call("asset.surface", mesh_hash=mesh_hash, triangle=triangle, barycentric=list(barycentric))

    def sample_material(self, texture_set_id, uv):
        return self.call("asset.sample", texture_set_id=texture_set_id, uv=list(uv))

    def asset_diagnostics(self):
        return self.call("asset.diagnostics")

    def pick_view(self, camera, pixel, size):
        return self.call("asset.pick_view", camera=camera, pixel=list(pixel), size=list(size))

    def capture_asset(self, path, size=(1024, 1024), views=None, **request):
        if views is not None:
            request["views"] = views
        return self._edit("asset.capture", path=str(path), size=list(size), **request)

    def import_asset_image(self, path, provenance=None, **request):
        if provenance is not None:
            request["provenance"] = provenance
        return self._edit("asset.image.import", path=str(path), **request)

    def material_layers(self, texture_set_id):
        return self.call("asset.layers", texture_set_id=texture_set_id)

    def convert_to_paint(self, texture_set_id, layer_id, *, expected_revision, session_id, request_id):
        """Convert the selected UV Projection in place, preserving its layer ID."""
        return self._edit("asset.layer.convert_to_paint", texture_set_id=texture_set_id,
                          layer_id=layer_id, expected_revision=expected_revision,
                          session_id=session_id, request_id=request_id)

    def generate_mesh_maps(self, texture_set_id, layer_id, *, expected_revision, session_id, request_id,
                           settings=None, **request):
        """Prepare typed current-mesh data on the selected provider; use the normal receipt protocol."""
        if settings is not None:
            request["settings"] = settings
        return self._edit("asset.mesh_map.generate", texture_set_id=texture_set_id, layer_id=layer_id,
                          expected_revision=expected_revision, session_id=session_id, request_id=request_id, **request)

    def import_mesh_map(self, texture_set_id, layer_id, kind, path, source, *,
                        expected_revision, session_id, request_id, **request):
        return self._edit("asset.mesh_map.import", texture_set_id=texture_set_id, layer_id=layer_id,
                          kind=kind, path=str(path), source=source, expected_revision=expected_revision,
                          session_id=session_id, request_id=request_id, **request)

    def inspect_mesh_map(self, texture_set_id, layer_id, kind, *, expected_revision, session_id,
                         request_id, preview=False, **request):
        """Default to bounded metadata, omitting display pixel payloads from agent responses."""
        return self.call("asset.mesh_map.inspect", texture_set_id=texture_set_id, layer_id=layer_id,
                         kind=kind, preview=preview, expected_revision=expected_revision,
                         session_id=session_id, request_id=request_id, **request)

    def add_material_layer(self, texture_set_id, name, operation, **settings):
        return self._edit("asset.layer.add", texture_set_id=texture_set_id, name=name,
                          operation=operation, **settings)

    def update_material_layer(self, texture_set_id, layer_id, **settings):
        return self._edit("asset.layer.update", texture_set_id=texture_set_id,
                          layer_id=layer_id, **settings)

    def material_presets(self, kind="material", **filters):
        return self.call("asset.preset.list", kind=kind, **filters)

    def material_preset(self, preset_id, **filters):
        return self.call("asset.preset.get", id=preset_id, **filters)

    def save_material_preset(self, texture_set_id, layer_id, name, kind="material", **request):
        return self._edit("asset.preset.save", texture_set_id=texture_set_id,
                          layer_id=layer_id, name=name, kind=kind, **request)

    def apply_material_preset(self, texture_set_id, preset_id, preset_sha256, **request):
        return self._edit("asset.preset.apply", texture_set_id=texture_set_id,
                          id=preset_id, preset_sha256=preset_sha256, **request)

    def update_material_layer_mask(self, texture_set_id, layer_id, *, expected_revision, **changes):
        """Edit mask metadata; omitted fields preserve values and None clears references."""
        return self._edit("asset.layer.mask.update", texture_set_id=texture_set_id,
                          layer_id=layer_id, expected_revision=expected_revision, **changes)

    def layer_effects(self, texture_set_id, layer_id, scope):
        return self.call("asset.effect.list", texture_set_id=texture_set_id, layer_id=layer_id, scope=scope)

    def add_layer_effect(self, texture_set_id, layer_id, scope, operation, **request):
        return self._edit("asset.effect.add", texture_set_id=texture_set_id, layer_id=layer_id,
                          scope=scope, operation=operation, **request)

    def update_layer_effect(self, texture_set_id, layer_id, scope, effect_id, **changes):
        return self._edit("asset.effect.update", texture_set_id=texture_set_id, layer_id=layer_id,
                          scope=scope, effect_id=effect_id, **changes)

    def remove_layer_effect(self, texture_set_id, layer_id, scope, effect_id, **request):
        return self._edit("asset.effect.remove", texture_set_id=texture_set_id, layer_id=layer_id,
                          scope=scope, effect_id=effect_id, **request)

    def move_layer_effect(self, texture_set_id, layer_id, scope, effect_id, destination, **request):
        return self._edit("asset.effect.move", texture_set_id=texture_set_id, layer_id=layer_id,
                          scope=scope, effect_id=effect_id, destination=destination, **request)

    def duplicate_layer_effect(self, texture_set_id, layer_id, scope, effect_id, **request):
        return self._edit("asset.effect.duplicate", texture_set_id=texture_set_id, layer_id=layer_id,
                          scope=scope, effect_id=effect_id, **request)

    def duplicate_material_layer(self, texture_set_id, layer_id, **request):
        return self._edit("asset.layer.duplicate", texture_set_id=texture_set_id,
                          layer_id=layer_id, **request)

    def remove_material_layer(self, texture_set_id, layer_id, **request):
        return self._edit("asset.layer.remove", texture_set_id=texture_set_id,
                          layer_id=layer_id, **request)

    def move_material_layer(self, texture_set_id, layer_id, destination, **request):
        return self._edit("asset.layer.move", texture_set_id=texture_set_id,
                          layer_id=layer_id, destination=destination, **request)

    def set_texture_resolution(self, texture_set_id, resolution, **request):
        return self._edit("asset.resolution", texture_set_id=texture_set_id,
                          resolution=list(resolution), **request)

    def paint_stroke(self, texture_set_id, layer_id, stroke, mask=False, *, protection_settings=None, **request):
        if protection_settings is not None:
            request["protection_settings"] = protection_settings
        return self._edit("paint.stroke", texture_set_id=texture_set_id, layer_id=layer_id,
                          stroke=stroke, mask=mask, **request)

    def paint_stroke_file(self, texture_set_id, layer_id, path, mask=False, *,
                          prepare=None, stroke_sha256=None, protection_settings=None, **request):
        if protection_settings is not None:
            if prepare is not True:
                raise ValueError("Compact protection files require prepare=True and a checksum")
            request["protection_settings"] = protection_settings
        if prepare is not None:
            request["prepare"] = prepare
        if stroke_sha256 is not None:
            request["stroke_sha256"] = stroke_sha256
        if prepare is True:
            if stroke_sha256 is None or any(key not in request for key in
                    ("expected_revision", "session_id", "request_id")):
                raise ValueError("Prepared files require checksum, observed revision and explicit request identity")
            return self.call("paint.stroke_file", texture_set_id=texture_set_id, layer_id=layer_id,
                             path=str(path), mask=mask, **request)
        return self._edit("paint.stroke_file", texture_set_id=texture_set_id, layer_id=layer_id,
                          path=str(path), mask=mask, **request)

    def paint_stabilized_stroke(self, texture_set_id, layer_id, request, *, expected_revision,
                                session_id, request_id, mask=False, replace_index=None,
                                replace_stroke_sha256=None, protection_settings=None):
        params = dict(texture_set_id=texture_set_id, layer_id=layer_id, request=request,
                      expected_revision=expected_revision, session_id=session_id,
                      request_id=request_id, mask=mask)
        if replace_index is not None:
            params["replace_index"] = replace_index
        if replace_stroke_sha256 is not None:
            params["replace_stroke_sha256"] = replace_stroke_sha256
        if protection_settings is not None:
            params["protection_settings"] = protection_settings
        return self.call("paint.stabilized_stroke", **params)

    def preparation_status(self, target_request_id, *, session_id):
        return self.call("paint.preparation.status", session_id=session_id,
                         target_request_id=target_request_id)

    def cancel_preparation(self, target_request_id, *, session_id, expected_revision, request_id=None):
        params = dict(session_id=session_id, target_request_id=target_request_id,
                      expected_revision=expected_revision)
        if request_id is not None:
            params["request_id"] = request_id
        return self.call("paint.preparation.cancel", **params)

    def paint_strokes(self, texture_set_id, layer_id, offset=0, limit=16, *, mask=None, summary_only=None):
        params = {} if mask is None else {"mask": mask}
        if summary_only is not None:
            params["summary_only"] = summary_only
        return self.call("paint.strokes", texture_set_id=texture_set_id, layer_id=layer_id,
                         offset=offset, limit=limit, **params)

    def remove_paint_stroke(self, texture_set_id, layer_id, index, **request):
        return self._edit("paint.remove_stroke", texture_set_id=texture_set_id,
                          layer_id=layer_id, index=index, **request)

    def create_selection(self, name, mesh_hash, **selection):
        return self._edit("selection.create", name=name, mesh_hash=mesh_hash, **selection)

    def selections(self):
        return self.call("selection.list")

    def update_selection(self, selection_id, **changes):
        """Rename a saved selection or replace its triangles with the current mesh hash."""
        return self._edit("selection.update", selection_id=selection_id, **changes)

    def split_selection(self, selection_id, mesh_hash, name, path, *, expected_revision, **request):
        """Split a saved polygroup along exact or screen-resolved mesh edges."""
        return self._edit("selection.split", selection_id=selection_id, mesh_hash=mesh_hash,
                          name=name, path=path, expected_revision=expected_revision, **request)

    def remove_selection(self, selection_id, **request):
        return self._edit("selection.remove", selection_id=selection_id, **request)

    def transaction(self, commands, **request):
        return self._edit("transaction.apply", commands=list(commands), **request)

    def validate_transaction(self, commands, *, expected_revision, **request):
        """Validate a candidate batch; returned provisional IDs are not reservations."""
        return self.call("transaction.validate", commands=list(commands),
                         expected_revision=expected_revision, **request)

    def brush_tool(self, texture_set_id, layer_id):
        return self.call("paint.tool.get", texture_set_id=texture_set_id, layer_id=layer_id)

    def brush_presets(self, query="", *, root=None, pack=None, offset=0, limit=20):
        params = {k: v for k, v in dict(root=root, pack=pack).items() if v is not None}
        if query:
            params["query"] = query
        return self.call("paint.preset.list", offset=offset, limit=limit, **params)

    def brush_preset(self, preset_id, *, root=None):
        params = {} if root is None else {"root": root}
        return self.call("paint.preset.get", id=preset_id, **params)

    def save_brush_preset(self, texture_set_id, layer_id, name, settings, *, expected_revision,
                          tags=None, **request):
        if tags is not None:
            request["tags"] = tags
        return self._edit("paint.preset.save", texture_set_id=texture_set_id, layer_id=layer_id,
                          name=name, settings=settings, expected_revision=expected_revision, **request)

    def apply_brush_preset(self, texture_set_id, layer_id, preset_id, *, expected_revision,
                           expected_tool_generation, preset_sha256, root=None, **request):
        if root is not None:
            request["root"] = root
        return self._edit("paint.preset.apply", texture_set_id=texture_set_id, layer_id=layer_id,
                          id=preset_id, expected_revision=expected_revision,
                          expected_tool_generation=expected_tool_generation,
                          preset_sha256=preset_sha256, **request)

    def library_packs(self, *, root=None, kind=None, pack=None):
        params = {k: v for k, v in dict(root=root, kind=kind, pack=pack).items() if v is not None}
        return self.call("library.list", **params)

    def search_library(self, query="", *, root=None, kind=None, pack=None, offset=0, limit=20):
        params = {k: v for k, v in dict(root=root, kind=kind, pack=pack).items() if v is not None}
        if query:
            params["query"] = query
        return self.call("library.search", offset=offset, limit=limit, **params)

    def library_asset(self, asset_id, *, root=None):
        params = {} if root is None else {"root": root}
        return self.call("library.get", id=asset_id, **params)

    def import_library_image(self, asset_id, *, expected_revision, root=None, **request):
        """Embed an image chosen by qualified ID, targeting the observed revision."""
        if root is not None:
            request["root"] = root
        return self._edit("library.import", id=asset_id,
                          expected_revision=expected_revision, **request)

    def undo(self, **request):
        return self._edit("history.undo", **request)

    def redo(self, **request):
        return self._edit("history.redo", **request)

    def open_asset_project(self, path, read_only=False, **request):
        return self._edit("project.open", path=str(path), read_only=read_only, **request)

    def save_asset_project(self, path, replace=False, **request):
        return self._edit("project.save", path=str(path), replace=replace, **request)

    def export_asset(self, path, preset="unity_urp_lit", resolution=None, bit_depth=None,
                     texture_sets=None, maps=None, set_overrides=None, template=None,
                     template_file=None, format=None, jpeg_quality=None, padding=None, **request):
        """Export selected sets/maps with optional per-set overrides; return a job receipt.

        Map keys belong to the active template. Omission keeps standard PNG maps.
        Use an inline template or template_file, and plan_asset_export to preflight.
        Set overrides can replace resolution, bit_depth and maps. Padding affects
        only exports. Use wait_for_job to await publication.
        """
        request = _export_options(request, resolution=resolution, bit_depth=bit_depth,
            texture_sets=texture_sets, maps=maps, set_overrides=set_overrides,
            template=template, template_file=template_file, format=format,
            jpeg_quality=jpeg_quality, padding=padding)
        return self._edit("asset.export", path=str(path), preset=preset, **request)

    def plan_asset_export(self, *, expected_revision, preset="unity_urp_lit", **options):
        """Read a paged export plan without GPU work, output files or authored edits."""
        return self.call("asset.export.plan", expected_revision=expected_revision,
                         preset=preset, **_export_options(options))

    def export_template(self, path, **request):
        """Read a bounded, validated portable template inside the workspace."""
        return self.call("asset.export.template.get", path=str(path), **request)

    def save_export_template(self, path, template, *, expected_revision, **request):
        """Publish a portable template to a fresh path without editing the project."""
        return self._edit("asset.export.template.save", path=str(path), template=template,
                          expected_revision=expected_revision, **request)

    def cancel_job(self, job_id, **request):
        return self._edit("job.cancel", id=job_id, **request)
