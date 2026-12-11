//! Additive discovery metadata. Dispatch/serde/domain validation remain authoritative.
//! Output sources: commands.rs, observations.rs, library.rs, jobs.rs and asset model/inspection.
use super::CommandSchema;
use serde_json::{Value, json};

fn object(fields: &[(&str, Value)]) -> Value {
    let properties: serde_json::Map<String, Value> = fields
        .iter()
        .map(|(key, value)| ((*key).into(), value.clone()))
        .collect();
    json!({"type":"object","properties":properties,"required":fields.iter().map(|(key,_)|key).collect::<Vec<_>>(),"additionalProperties":true})
}
fn array(items: Value) -> Value {
    json!({"type":"array","items":items})
}
fn text() -> Value {
    json!({"type":"string"})
}
fn uint() -> Value {
    json!({"type":"integer","minimum":0})
}
fn boolean() -> Value {
    json!({"type":"boolean"})
}
fn number() -> Value {
    json!({"type":"number"})
}
fn vector(n: usize) -> Value {
    json!({"type":"array","minItems":n,"maxItems":n,"items":number()})
}
fn reference(name: &str) -> Value {
    json!({"$ref":format!("#/$defs/{name}")})
}
fn nullable(schema: Value) -> Value {
    json!({"anyOf":[schema,{"type":"null"}]})
}
fn revision(fields: &[(&str, Value)]) -> Value {
    let mut fields = fields.to_vec();
    fields.push(("revision", uint()));
    object(&fields)
}
fn dictionary(values: Value) -> Value {
    json!({"type":"object","additionalProperties":values})
}

pub(super) fn input_schema(command: &CommandSchema) -> Value {
    let mut input = command.input.clone();
    annotate_input(command.method, &mut input);
    let available = input.as_object_mut().unwrap().remove("$defs").unwrap();
    let mut reachable = serde_json::Map::new();
    collect_definitions(&input, &available, &mut reachable);
    if !reachable.is_empty() {
        input["$defs"] = Value::Object(reachable);
    }
    input["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    input
}

pub(super) fn describe(command: &CommandSchema) -> Value {
    let input = input_schema(command);
    let output = output_schema(command);
    json!({
        "method":command.method,"description":command.description,"read_only":command.read_only,
        "input_schema":input,"metadata_version":1,
        "output_schema_status":if output.is_null(){"undescribed"}else{"complete"},
        "output_schema":output,"availability":availability(command),
        "examples":examples(command),
        "notes":["Schemas describe the successful shared EditorSession result, before the CLI envelope. Additional response fields may be introduced.","Annotations do not apply missing fields. Required fields, dispatch/serde defaults and domain validation remain authoritative."]
    })
}

pub(super) fn examples(command: &CommandSchema) -> Vec<Value> {
    let mut examples = vec![
        json!({"name":if command.method == "paint.stroke" { "basic-uv" } else { "default" },"title":"Illustrative request","context":example_context(command.method),"params":example(command.method)}),
    ];
    if command.method == "selection.create" {
        examples.push(json!({"name":"screen-rectangle","title":"Visible screen rectangle","context":"Use a captured camera and logical viewport, the current mesh hash and expected revision. Pixel edges start at top-left. The region resolves to saved face IDs; other materials still occlude before the optional material filter.","params":{
            "expected_revision":0,"session_id":"replace-with-current-session-id","request_id":"screen-selection-01","name":"Visible panel","mesh_hash":"replace-with-current-mesh-sha256",
            "screen":{"camera":{"eye":[0,0,2],"target":[0,0,0],"up":[0,1,0],"vertical_fov_degrees":60,"near":0.01,"far":100},"viewport":[640,480],"region":{"shape":"rectangle","bounds":[120,80,520,400]},"visible_only":true,"respect_opacity":true,"include_backfaces":true}
        }}));
    }
    if command.method == "paint.stroke" {
        let mut params = example(command.method);
        params["stroke"]["path"] = json!({"space":"surface_brush","mesh_hash":"replace-with-current-mesh-sha256",
            "radius_world":0.01,"points":[{"triangle":0,"barycentric":[0.3,0.3,0.4],"pressure":1}],
            "reach":{"same_component":true,"normal_min_dot":0.1,"depth_radius":1}});
        examples.push(json!({"name":"surface-reach","title":"Surface brush reach","context":"Replace mesh hash, texture-set/layer IDs, surface sample and expected revision with current inspected values. Evaluator version 2 is required.","params":params}));
        let mut params = example(command.method);
        params["stroke"]["brush"]["radius"] = json!(0.001);
        params["stroke"]["path"] = json!({"space":"surface_brush_frame","mesh_hash":"replace-with-current-mesh-sha256",
            "points":[{"triangle":0,"barycentric":[0.3,0.3,0.4],"pressure":1}],
            "reach":{"same_component":true,"normal_min_dot":0.1,"depth_radius":0.25},
            "alignment":{"type":"tangent_plane"},"sizing":{"units":"object"}});
        examples.push(json!({"name":"object-tangent","title":"Object-sized tangent plane","context":"Replace mesh hash, target IDs, sample and revision with inspected values. Radius is 0.001 metres. Fixed-plane supplies an object frame; camera-plane supplies a captured camera and logical viewport.","params":params}));
    }
    if command.method == "asset.export" {
        examples.push(json!({
            "name":"normal-map","title":"Export the normal map",
            "context":"Use the observed revision and a fresh output folder. The job receipt identifies the published revision.",
            "params":{"expected_revision":0,"path":"normal-export","preset":"standard","maps":["normal"],"bit_depth":16}
        }));
    }
    if command.method == "asset.layer.update" {
        examples.push(json!({
            "name":"visibility","title":"Hide a layer",
            "context":"Use the observed revision, texture set and layer IDs.",
            "params":{"expected_revision":0,"texture_set_id":1,"layer_id":2,"enabled":false}
        }));
        examples.push(json!({
            "name":"channel-mixing","title":"Set a channel override",
            "context":"Use the observed revision and target IDs. Merge this override into the layer's current channel_mixing map before sending the entire map.",
            "params":{"expected_revision":0,"texture_set_id":1,"layer_id":2,"channel_mixing":{"roughness":{"opacity":0.5,"blend":"multiply"}}}
        }));
    }
    examples
}

fn annotate(input: &mut Value, pointer: &str, annotations: Value) {
    if let Some(field) = input.pointer_mut(pointer).and_then(Value::as_object_mut) {
        field.extend(annotations.as_object().expect("annotation object").clone());
    }
}
fn annotate_input(method: &str, input: &mut Value) {
    for (name, description) in [
        (
            "expected_revision",
            "Current revision from project.get; reread and reconcile a conflict.",
        ),
        (
            "session_id",
            "Current session identity from project.get; required when using request_id.",
        ),
        (
            "request_id",
            "Caller-chosen receipt identity; retry only identical parameters with the same session_id.",
        ),
        (
            "texture_set_id",
            "Stable texture-set ID from project.get; not an array index.",
        ),
        (
            "layer_id",
            "Stable layer ID from project.get or a creation result; not an array index.",
        ),
        (
            "mesh_hash",
            "Mesh SHA-256 from project.get or asset.mesh; stale bindings are rejected.",
        ),
        (
            "path",
            "Workspace path; reads require an existing input, new exports require a fresh output path.",
        ),
        (
            "root",
            "Optional existing library root inside the workspace; omitted uses bundled assets.",
        ),
        (
            "resolution",
            "Width and height in texels, at most 8192 per axis and 40 million pixels total. Hardware capacity can impose a lower limit.",
        ),
        (
            "destination",
            "Zero-based destination in bottom-to-top layer array order.",
        ),
        ("index", "Zero-based stroke array index."),
        ("triangle", "Zero-based mesh triangle index."),
        ("uv", "Lower-left UV coordinates in the 0–1 tile."),
        (
            "pixel",
            "Top-left capture pixel coordinates; use the captured camera and size.",
        ),
        (
            "commands",
            "1–64 authored edits only; jobs, file operations and nested transactions are excluded. Members omit expected_revision/session_id/request_id; optional as aliases resolve prior result fields.",
        ),
    ] {
        annotate(
            input,
            &format!("/properties/{name}"),
            json!({"description":description}),
        );
    }
    for (name, unit) in [
        ("resolution", "texels"),
        ("size", "pixels"),
        ("uv", "normalized_uv"),
        ("pixel", "pixels"),
        ("origin", "metres"),
        ("barycentric", "barycentric_weights"),
    ] {
        annotate(
            input,
            &format!("/properties/{name}"),
            json!({"x-unit":unit}),
        );
    }
    for camera in [
        "/properties/camera",
        "/properties/views/items/properties/settings/properties/camera",
    ] {
        for (field, unit) in [
            ("eye", "metres"),
            ("target", "metres"),
            ("vertical_fov_degrees", "degrees"),
            ("near", "metres"),
            ("far", "metres"),
        ] {
            annotate(
                input,
                &format!("{camera}/properties/{field}"),
                json!({"x-unit":unit}),
            );
        }
    }
    if let Some(variants) = input
        .pointer_mut("/$defs/stroke/oneOf")
        .and_then(Value::as_array_mut)
    {
        for variant in variants.iter_mut() {
            let mut context_value = json!({"$defs":{"stroke":variant}});
            let context = &mut context_value;
            if let Some(paths) = context
                .pointer_mut("/$defs/stroke/properties/path/oneOf")
                .and_then(Value::as_array_mut)
            {
                for path in paths {
                    annotate(path, "/properties/radius_world", json!({"x-unit":"metres"}));
                    annotate(
                        path,
                        "/properties/view/properties/viewport",
                        json!({"x-unit":"logical_viewport_pixels"}),
                    );
                    for field in ["eye", "target", "near", "far"] {
                        annotate(
                            path,
                            &format!("/properties/view/properties/camera/properties/{field}"),
                            json!({"x-unit":"metres"}),
                        );
                    }

                    if matches!(
                        path["properties"]["space"]["const"].as_str(),
                        Some("surface_brush" | "surface_brush_frame")
                    ) {
                        annotate(
                            path,
                            "/properties/reach",
                            json!({"description":"Requires evaluator version 2. Culls by source surface normal and measures depth along the stamp plane normal. Exactly -1 disables normal culling; otherwise normal dot must exceed the threshold."}),
                        );
                        annotate(
                            path,
                            "/properties/reach/properties/normal_min_dot",
                            json!({"x-unit":"normal_dot"}),
                        );
                        annotate(
                            path,
                            "/properties/reach/properties/depth_radius",
                            json!({"x-unit":"effective_radius_multiple","description":"Absolute stamp-normal depth, relative to jittered pressure-sized radius."}),
                        );
                        annotate(
                            path,
                            "/properties/reach/properties/same_component",
                            json!({"description":"Require the same geometrically welded, part-local connected component as the stamp."}),
                        );
                    }
                    let description = match path["properties"]["space"]["const"].as_str() {
                        Some("uv") => {
                            "Each point is [u,v,pressure]; UV origin is lower-left and pressure is 0–1."
                        }
                        Some("uv_polygon") => {
                            "Each corner is [u,v] in the 0–1 tile; a simple polygon with nonzero area is required."
                        }
                        _ => {
                            "Mesh-bound samples contain zero-based triangle, barycentric weights and 0–1 pressure."
                        }
                    };
                    annotate(
                        path,
                        "/properties/points",
                        json!({"description":description}),
                    );
                }
            }
            let radius_unit = variant["properties"]["brush"]["properties"]["radius"]["x-unit"]
                .as_str()
                .unwrap_or("reference_texels")
                .to_string();
            for (pointer, unit) in [
                ("/properties/reference_resolution", "texels"),
                ("/properties/clone_offset", "normalized_uv"),
                ("/properties/brush/properties/radius", "reference_texels"),
                ("/properties/brush/properties/spacing", "radius_multiple"),
                ("/properties/brush/properties/angle", "radians"),
                (
                    "/properties/brush/properties/angle_jitter",
                    "half_turn_fraction",
                ),
                ("/properties/brush/properties/size_jitter", "fraction"),
                ("/properties/brush/properties/hardness", "fraction"),
                ("/properties/brush/properties/opacity", "fraction"),
                ("/properties/brush/properties/flow", "fraction"),
                (
                    "/properties/brush/properties/dynamics/properties/position_jitter",
                    "radius_fraction",
                ),
                (
                    "/properties/brush/properties/dynamics/properties/flow_jitter",
                    "fraction",
                ),
            ] {
                annotate(
                    context,
                    &format!("/$defs/stroke{pointer}"),
                    json!({"x-unit":unit}),
                );
            }
            annotate(
                context,
                "/$defs/stroke/properties/clone_offset",
                json!({"default":[0,0]}),
            );
            annotate(
                context,
                "/$defs/stroke/properties/brush/properties/dynamics",
                json!({"default":crate::asset::BrushDynamics::default()}),
            );
            annotate(
                context,
                "/$defs/stroke/properties/path",
                json!({"description":"UV points are [u,v,pressure], lower-left origin; polygons are [u,v] corners. Surface radius_world and position coordinates use metres; barycentric components sum to one."}),
            );
            annotate(
                context,
                "/$defs/stroke/properties/brush/properties/radius",
                json!({"x-unit":radius_unit}),
            );
            *variant = context_value["$defs"]["stroke"].take();
        }
    }
    annotate(
        input,
        "/$defs/channels",
        json!({"description":"Four-component channel values: base_color/emission use sRGB; scalar data is linear; normal is signed tangent +Y; height is signed metres."}),
    );
    if let Some(variants) = input
        .pointer_mut("/$defs/operation/oneOf")
        .and_then(Value::as_array_mut)
    {
        for variant in variants {
            if variant["properties"]["type"]["const"] == "projection" {
                annotate(variant, "/properties/rotation", json!({"x-unit":"radians"}));
                for name in ["offset", "scale"] {
                    annotate(
                        variant,
                        &format!("/properties/{name}"),
                        json!({"x-unit":"normalized_uv"}),
                    );
                }
            } else if variant["properties"]["type"]["const"] == "paint" {
                annotate(variant, "/properties/strokes", json!({"default":[]}));
            } else if variant["properties"]["type"]["const"] == "adjustment" {
                annotate(variant, "/properties/exposure", json!({"x-unit":"stops"}));
                annotate(
                    variant,
                    "/properties/saturation",
                    json!({"x-unit":"multiplier"}),
                );
            }
        }
    }
    let defaults: &[(&str, Value)] = match method {
        "library.search" | "paint.preset.list" => &[("limit", json!(20)), ("offset", json!(0))],
        "paint.strokes" => &[
            ("limit", json!(16)),
            ("offset", json!(0)),
            ("summary_only", json!(false)),
        ],
        "paint.stroke" | "paint.stroke_file" | "paint.stabilized_stroke" => {
            &[("mask", json!(false))]
        }
        "asset.import" => &[("resolution", json!([2048, 2048]))],
        "asset.capture" => &[("size", json!([1024, 1024]))],
        "asset.export" | "asset.export.plan" => &[
            ("preset", json!("unity_urp_lit")),
            ("bit_depth", json!(8)),
            ("format", json!("png")),
            ("jpeg_quality", json!(95)),
            ("padding", json!({"mode":"disabled","width":16})),
        ],
        "project.open" => &[("read_only", json!(false))],
        "project.save" => &[("replace", json!(false))],
        "asset.layer.add" => &[("parent", Value::Null)],
        _ => &[],
    };
    for (field, default) in defaults {
        annotate(
            input,
            &format!("/properties/{field}"),
            json!({"default":default}),
        );
    }
    if method == "library.search" {
        annotate(
            input,
            "/properties/query",
            json!({"description":"Omitted matches all entries; a supplied query must be nonempty."}),
        );
    }
    if method == "asset.layer.add" {
        let values: std::collections::BTreeMap<_, _> = crate::asset::Channel::ALL
            .into_iter()
            .map(|channel| (channel, channel.default_value()))
            .collect();
        annotate(input, "/properties/channels", json!({"default":values}));
    }
    if method == "asset.layer.update" {
        input["description"] = json!(
            "Omitted fields retain existing layer values; supplied fields replace those values atomically. channel_mixing replaces the complete override map; {} resets inheritance. Its opacity multiplies layer opacity. Scalar blend modes operate on linear colour/data/signed Height; Normal uses normal_blend (reoriented, whiteout, linear, replace) and rejects scalar blend overrides. Extended/per-channel mixing requires twproj-v8."
        );
    }
    if method == "asset.layer.mask.update" {
        for field in ["selection", "image", "inverted"] {
            annotate(
                input,
                &format!("/properties/{field}"),
                json!({
                    "description": if field == "inverted" { "Omitted preserves current inversion." } else { "Omitted preserves the current value; null clears it." }
                }),
            );
        }
        input["description"] = json!(
            "Omitted mask metadata retains its value. Null clears selection or image. At least one edit is required; saved strokes are preserved. Resolved documents prepare off owner and require explicit session/request identity."
        );
    }
    if method == "asset.capture" {
        annotate(
            input,
            "/properties/views",
            json!({"description":"Omitted uses one named front view framed from the mesh with ViewSettings::framed defaults."}),
        );
    }
    if matches!(method, "asset.export" | "asset.export.plan") {
        for (field, description) in [
            (
                "texture_sets",
                "Omitted exports all texture sets. Otherwise supply unique existing IDs; an empty list is rejected. Unselected sets are not evaluated.",
            ),
            (
                "maps",
                "Omitted selects all outputs in the active template. Otherwise supply unique exact output keys. Without a template the nine standard keys remain available. Packed outputs read all dependencies. Physical height stays 16-bit.",
            ),
            (
                "set_overrides",
                "Optional per-selected-set resolution, bit_depth and maps replace the shared defaults. Unique texture_set_id targets must belong to the export selection. Export configuration never changes authored settings.",
            ),
        ] {
            annotate(
                input,
                &format!("/properties/{field}"),
                json!({"description":description}),
            );
        }
    }
    if matches!(method, "asset.export" | "asset.export.plan") {
        annotate(
            input,
            "/properties/resolution",
            json!({"description":"Omitted exports each texture set's authored resolution; explicit size is width/height in texels, at most 40 million pixels total."}),
        );
    }
}

pub(super) fn availability(command: &CommandSchema) -> Value {
    let method = command.method;
    let discovery = method.starts_with("capabilities.")
        || (method.starts_with("library.") && method != "library.import")
        || matches!(method, "paint.preset.list" | "paint.preset.get");
    let shared_tile = matches!(
        method,
        "project.get"
            | "project.open"
            | "history.undo"
            | "history.redo"
            | "render.status"
            | "job.status"
            | "job.cancel"
    );
    let bootstrap = matches!(method, "asset.import" | "project.open");
    let portable_export = method.starts_with("asset.export.template.");
    let native_kinds = if discovery || bootstrap || portable_export {
        json!(["asset", "tile"])
    } else {
        json!(["asset"])
    };
    let unattended_kinds = if discovery || bootstrap || shared_tile || portable_export {
        json!(["asset", "tile"])
    } else {
        json!(["asset"])
    };
    let allowed_read_only = command.read_only && method != "transaction.validate"
        || matches!(
            method,
            "project.open"
                | "job.cancel"
                | "asset.capture"
                | "asset.export"
                | "asset.export.template.save"
        );
    let mut notes = vec![
        "These are shared EditorSession contracts. Native tile project/history/render/job routes use legacy handlers with different contracts; native project.open enters this route for .twproj paths.",
        "Availability describes prerequisites, not current permission or readiness. Inspect project.get, capabilities.get and render.status; workspace paths, exclusive writer ownership and hardware capacity are still validated.",
        "Unattended serve startup requires a hardware GPU even for commands whose execution is CPU-only.",
    ];
    if method == "selection.create" {
        notes.push("Screen selection is CPU-only for geometry. Respect opacity requires a GPU when authored layers can change material opacity; it evaluates the guarded candidate at authored resolution.");
    }
    if method == "selection.split" {
        notes.push("CPU prepared edit with revision, session and request identity. A separating edge path creates one new mask and retains the original ID on the larger side.");
    }
    json!({
        "hosts":["native","unattended"],"native_project_kinds":native_kinds,"unattended_project_kinds":unattended_kinds,
        "requires_gpu":matches!(method,"asset.capture"|"asset.export"),
        "requires_current_material":matches!(method,"asset.capture"|"asset.sample"|"asset.pick_view"),
        "allowed_read_only":allowed_read_only,"transaction_member":authored_methods().contains(&method),
        "notes":notes
    })
}

fn authored_methods() -> &'static [&'static str] {
    &[
        "asset.resource.replace",
        "asset.resource.source.remove",
        "asset.layer.add",
        "asset.effect.add",
        "asset.effect.update",
        "asset.effect.remove",
        "asset.effect.move",
        "asset.effect.duplicate",
        "asset.layer.update",
        "asset.layer.mask.update",
        "asset.layer.remove",
        "asset.layer.duplicate",
        "asset.layer.move",
        "asset.resolution",
        "paint.stroke",
        "paint.remove_stroke",
        "selection.create",
        "selection.split",
        "selection.update",
        "selection.remove",
    ]
}

fn example_context(method: &str) -> &'static str {
    if method.starts_with("asset.effect.") {
        "Inspect asset.effect.list for the explicit texture set, layer and mask/content scope. Substitute its stable effect ID for update/move/duplicate/remove; move uses the final bottom-to-top index. Mutations need the observed revision. Use session/request identity for resolved-document preparation and recover through paint.preparation.status/cancel. Changes are undoable; invalid or stale edits are atomic. Normal vectors reject tonal/spatial filters; HSL needs base colour/emission, and spatial content needs Fill/Paint/Projection. Image/selection mask sources stay live."
    } else if method.starts_with("asset.resource.") {
        "Inspect resource hashes in project.get and page asset.resource.uses at the observed revision. These CPU/I/O commands use the existing cancellable preparation service; supply session_id/request_id to recover via paint.preparation.status/cancel. Checking sources never edits artwork. Update requires the observed source checksum and current revision; a changed file must be checked again. Only replace and source.remove may be transaction members. Embedded images remain usable when source files disappear."
    } else if method == "paint.tool.set" {
        "Inspect paint.tool.get first. Submit complete settings with observed revision and tool generation, outside transactions. This configures a target-local transient next-stroke draft without document history; explicit agent strokes carry brush.procedural_alpha and particles.settings themselves. Particle painting requires evaluator 2, a surface brush and Paint/Erase. Omit particles.capture to prepare deterministic trails at the guarded revision."
    } else if method == "paint.sampling.set" {
        "Inspect paint.tool.get first and supply its revision and tool generation. This configures the transient native next-stroke draft. Explicit agent strokes use evaluator_version 2, mode clone_below/smudge/blur and optional sampling.settings; omit capture/knots to capture automatically at the guarded revision. Mask sampling is unsupported."
    } else if method == "paint.projector.set" {
        "Inspect paint.tool.get first. Set imports by their resource SHA-256 with the observed revision and tool generation. This configures a transient native next-stroke draft; explicit agent strokes must include projector mesh_hash, captured view and settings. Execute outside transactions."
    } else if method.starts_with("paint.preset.") || method == "paint.tool.get" {
        "Inspect the explicit Paint target and selected preset first. Apply requires the observed revision, tool generation and preset checksum. Save and apply execute outside transactions, with deferred file preparation and normal request receipts."
    } else if method.starts_with("library.") {
        "Use a real qualified ID from library.search; paths and IDs here are illustrative. Import additionally requires an editable asset project and current revision."
    } else {
        "Illustrative revision 0, texture set 1 and layer 2: substitute identities from project.get, mesh hashes from asset.mesh and existing workspace input paths. Job IDs come from accepted receipts. Export paths must be fresh. Examples show payload shape, not a runnable sequence."
    }
}
fn example(method: &str) -> Value {
    let mut params = match method {
        "paint.stabilized_stroke" => {
            json!({"session_id":"example-session","request_id":"lazy-1","texture_set_id":1,"layer_id":2,"request":crate::asset::stabilization::StabilizedStrokeRequest { protection: None, particles: None, sampling: None, projector: None,
            reference_resolution:[128,128],mode:crate::asset::PaintMode::Paint,brush:crate::asset::Brush::default(),clone_offset:[0.;2],settings:Default::default(),
            input:crate::asset::stabilization::RawStrokeInput::Uv { points:vec![crate::asset::stabilization::InputPoint {position:[0.5,0.5],pressure:1.}] } }})
        }
        "paint.preparation.status" | "paint.preparation.cancel" => {
            json!({"session_id":"example-session","target_request_id":"lazy-1"})
        }
        "paint.tool.get" => json!({"texture_set_id":1,"layer_id":2}),
        "paint.tool.set" => {
            json!({"texture_set_id":1,"layer_id":2,"expected_tool_generation":1,"settings":crate::asset::brush_presets::BrushToolSettings::default()})
        }
        "paint.sampling.set" => {
            json!({"texture_set_id":1,"layer_id":2,"expected_tool_generation":1,"settings":crate::asset::sampling::SamplingSettings::default()})
        }
        "paint.quick_mask.set" => {
            json!({"texture_set_id":1,"layer_id":2,"expected_tool_generation":1,
                "settings":{"enabled":false,"selection":null,"image":null,"inverted":false}})
        }
        "paint.exclusion.set" => {
            json!({"texture_set_id":1,"layer_id":2,"expected_tool_generation":1,"parts":[],"selection_id":null})
        }
        "paint.projector.set" => {
            json!({"texture_set_id":1,"layer_id":2,"expected_tool_generation":1,"settings":crate::asset::projector::ProjectorSettings::default()})
        }
        "paint.preset.list" => json!({"query":"rake","offset":0,"limit":20}),
        "paint.preset.get" => json!({"id":"example-pack/preset"}),
        "paint.preset.save" => {
            json!({"texture_set_id":1,"layer_id":2,"name":"Round","settings":crate::asset::brush_presets::BrushToolSettings::default()})
        }
        "paint.preset.apply" => {
            json!({"texture_set_id":1,"layer_id":2,"id":"example-pack/preset","preset_sha256":"0".repeat(64),"expected_tool_generation":1})
        }
        "library.list" => json!({}),
        "library.search" => json!({"query":"stone","limit":20,"offset":0}),
        "library.get" | "library.import" => json!({"id":"example-pack/stone"}),
        "capabilities.schema" => json!({"command":"paint.stroke"}),
        "capabilities.find" => json!({"query":"change layer opacity"}),
        "capabilities.explain" => json!({"command":"asset.layer.update","field":"opacity"}),
        "asset.import" => json!({"path":"mesh.obj","resolution":[2048,2048]}),
        "project.open" => json!({"path":"material.twproj","read_only":false}),
        "project.save" => json!({"path":"material-new.twproj","replace":false}),
        "asset.capture" => json!({"path":"capture-new","size":[1024,1024]}),
        "asset.export" => json!({"path":"export-new","preset":"unity_urp_lit","bit_depth":8}),
        "asset.export.plan" => {
            json!({"expected_revision":0,"preset":"standard","maps":["base_color","normal"]})
        }
        "asset.export.template.get" => json!({"path":"output-template.json"}),
        "asset.export.template.save" => {
            json!({"path":"output-template-new.json","template":crate::asset::export::template::OutputTemplate::default()})
        }
        "asset.image.import" => json!({"path":"alpha.png","provenance":"Authored alpha"}),
        "asset.resource.list" => json!({"texture_set_id":1,"layer_id":2,"offset":0,"limit":128}),
        "asset.resource.uses" => json!({"resource":"a".repeat(64),"offset":0,"limit":128}),
        "asset.resource.replace" => json!({"resource":"a".repeat(64),"replacement":"b".repeat(64)}),
        "asset.resource.source.track" => {
            json!({"resource":"a".repeat(64),"source":{"kind":"workspace","path":"textures/paint.png"}})
        }
        "asset.resource.source.check" => json!({"resource":"a".repeat(64)}),
        "asset.resource.source.remove" => {
            json!({"resource":"a".repeat(64),"source_id":"c".repeat(64)})
        }
        "asset.resource.source.update" => {
            json!({"resource":"a".repeat(64),"source_id":"c".repeat(64),"expected_source_sha256":"b".repeat(64)})
        }
        "asset.layers" => json!({"texture_set_id":1}),
        "asset.preset.list" => json!({"kind":"material","offset":0,"limit":20}),
        "asset.preset.get" => json!({"id":"material-pack/preset"}),
        "asset.preset.save" => {
            json!({"kind":"material","texture_set_id":1,"layer_id":2,"name":"Reusable material","tags":["wood"]})
        }
        "asset.preset.apply" => {
            json!({"texture_set_id":1,"layer_id":2,"id":"material-pack/preset","preset_sha256":"a".repeat(64),"session_id":"replace-with-current-session-id","request_id":"apply-material-01"})
        }
        "asset.sample" => json!({"texture_set_id":1,"uv":[0.5,0.5]}),
        "asset.pick" => json!({"origin":[0,0,1],"direction":[0,0,-1]}),
        "asset.surface" => {
            json!({"mesh_hash":"replace-with-current-mesh-sha256","triangle":0,"barycentric":[0.5,0.25,0.25]})
        }
        "asset.pick_view" => {
            json!({"camera":{"eye":[0,0,2],"target":[0,0,0],"up":[0,1,0],"vertical_fov_degrees":45,"near":0.01,"far":100},"pixel":[512,512],"size":[1024,1024]})
        }
        "asset.layer.add" => {
            json!({"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}})
        }
        "asset.layer.convert_to_paint" => {
            json!({"texture_set_id":1,"layer_id":2,"session_id":"replace-with-current-session-id","request_id":"convert-layer-02"})
        }
        "asset.mesh_map.generate" => {
            json!({"texture_set_id":1,"layer_id":2,"session_id":"example-session","request_id":"generate-maps-01"})
        }
        "asset.mesh_map.import" => {
            json!({"texture_set_id":1,"layer_id":2,"session_id":"example-session","request_id":"import-map-01",
                "kind":"ao","path":"ao.twmap","source":{"mesh_hash":"a".repeat(64),"bounds_min":[0,0,0],
                    "bounds_max":[1,1,1],"encoding":"canonical","curvature_scale":1}})
        }
        "asset.mesh_map.inspect" => {
            json!({"texture_set_id":1,"layer_id":2,"session_id":"example-session","request_id":"inspect-map-01",
                "kind":"ao","preview":false})
        }
        "asset.layer.update" => {
            json!({"texture_set_id":1,"layer_id":2,"opacity":0.75})
        }
        "asset.layer.mask.update" => json!({"texture_set_id":1,"layer_id":2,"inverted":true}),
        "asset.effect.list" => json!({"texture_set_id":1,"layer_id":2,"scope":"content"}),
        "asset.effect.add" => {
            json!({"texture_set_id":1,"layer_id":2,"scope":"content","channels":["base_color"],"operation":{"type":"levels","gamma":2}})
        }
        "asset.effect.update" => {
            json!({"texture_set_id":1,"layer_id":2,"scope":"content","effect_id":3,"opacity":0.5})
        }
        "asset.effect.move" => {
            json!({"texture_set_id":1,"layer_id":2,"scope":"content","effect_id":3,"destination":0})
        }
        "asset.effect.remove" | "asset.effect.duplicate" => {
            json!({"texture_set_id":1,"layer_id":2,"scope":"content","effect_id":3})
        }
        "asset.layer.remove" | "asset.layer.duplicate" | "paint.strokes" => {
            json!({"texture_set_id":1,"layer_id":2})
        }
        "asset.layer.move" => json!({"texture_set_id":1,"layer_id":2,"destination":0}),
        "asset.resolution" => json!({"texture_set_id":1,"resolution":[1024,1024]}),
        "paint.remove_stroke" => json!({"texture_set_id":1,"layer_id":2,"index":0}),
        "paint.stroke_file" => {
            json!({"texture_set_id":1,"layer_id":2,"path":"stroke.json","mask":false})
        }
        "paint.stroke" => {
            json!({"texture_set_id":1,"layer_id":2,"stroke":crate::asset::Stroke{ protection: None, particles: None, sampling: None, projector: None,evaluator_version:2,reference_resolution:[2048,2048],mode:crate::asset::PaintMode::Paint,brush:crate::asset::Brush::default(),path:crate::asset::StrokePath::Uv{points:vec![[0.5,0.5,1.]]},clone_offset:[0.,0.]}})
        }
        "selection.create" => {
            json!({"name":"Part","mesh_hash":"replace-with-current-mesh-sha256","kind":"part","target":0})
        }
        "selection.split" => json!({"selection_id":2,"name":"Trim","mesh_hash":"replace-with-current-mesh-sha256","path":{"type":"edges","edges":[[0,1]]}}),
        "selection.update" => json!({"selection_id":2,"name":"Upper lip"}),
        "selection.remove" => json!({"selection_id":2}),
        "selection.get" => json!({"selection_id":2,"offset":0,"limit":128}),
        "job.status" | "job.cancel" => json!({"id":1}),
        "transaction.apply" | "transaction.validate" => {
            json!({"commands":[{"as":"paint","method":"asset.layer.add","params":{"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}},{"method":"asset.layer.update","params":{"texture_set_id":1,"layer_id":{"$ref":"paint.selected_layer"},"opacity":0.75}}]})
        }
        _ => json!({}),
    };
    if let Some(command) = super::definitions()
        .iter()
        .find(|command| command.method == method)
        && command.input["required"]
            .as_array()
            .is_some_and(|required| required.contains(&json!("expected_revision")))
    {
        params["expected_revision"] = json!(0);
    }
    if method.starts_with("asset.resource.") {
        params["session_id"] = json!("example-session");
        params["request_id"] = json!("resource-1");
    } else if method.starts_with("asset.effect.") {
        params["session_id"] = json!("example-session");
        params["request_id"] = json!(method.replace('.', "-"));
    }
    params
}

pub(super) fn output_schema(command: &CommandSchema) -> Value {
    let method = command.method;
    let mut shape = match method {
        "project.get" | "project.open" | "asset.import" | "history.undo" | "history.redo" => {
            reference("project")
        }
        "capabilities.get" => object(&[
            ("api_version", uint()),
            ("asset_texturing", uint()),
            ("session_id", text()),
            ("channels", array(text())),
            ("mesh_formats", array(text())),
            ("project_format", text()),
            ("supported_project_formats", array(text())),
            ("stroke_evaluator_versions", array(uint())),
            ("brush_preset_versions", array(uint())),
            ("brush_alignment_modes", array(text())),
            ("explicit_brush_size_units", array(text())),
            ("uv_origin", text()),
            ("height_units", text()),
            ("normal_convention", text()),
            (
                "limits",
                object(&[
                    ("message_bytes", uint()),
                    ("layers_per_set", uint()),
                    ("transaction_commands", uint()),
                ]),
            ),
            ("methods", array(text())),
            ("schema_method", text()),
            (
                "gpu",
                nullable(object(&[
                    ("name", text()),
                    ("backend", text()),
                    ("device_type", text()),
                    ("max_texture_dimension_2d", uint()),
                    ("max_storage_buffer_bytes", uint()),
                ])),
            ),
        ]),
        // JSON Schema documents are data here: never recursively expand discovery output.
        "capabilities.find" => json!({
            "type":"object","required":["matches"],"properties":{
                "matches":{"type":"array","maxItems":5,"items":object(&[
                    ("method",text()),("description",text()),("read_only",boolean()),
                    ("native",array(text())),("unattended",array(text()))
                ])},
                "families":array(text())
            }
        }),
        "capabilities.explain" => object(&[("method", text()), ("routes", array(json!({"type":"object"})))]),
        "capabilities.schema" => object(&[
            ("method", text()),
            ("description", text()),
            ("read_only", boolean()),
            ("input_schema", json!({"type":"object"})),
            ("metadata_version", uint()),
            (
                "output_schema_status",
                json!({"enum":["complete","partial","undescribed"]}),
            ),
            ("output_schema", json!({"type":["object","null"]})),
            (
                "availability",
                object(&[
                    ("hosts", array(text())),
                    ("native_project_kinds", array(text())),
                    ("unattended_project_kinds", array(text())),
                    ("requires_gpu", boolean()),
                    ("requires_current_material", boolean()),
                    ("allowed_read_only", boolean()),
                    ("transaction_member", boolean()),
                    ("notes", array(text())),
                ]),
            ),
            (
                "examples",
                array(object(&[
                    ("title", text()),
                    ("context", text()),
                    ("params", json!({"type":"object"})),
                ])),
            ),
            ("notes", array(text())),
        ]),
        "render.status" => revision(&[
            ("ready", boolean()),
            ("material_ready", boolean()),
            ("rendered_revision", nullable(uint())),
            (
                "evaluation_stats",
                nullable(object(&[
                    ("tile_submissions", uint()),
                    ("reused_sets", uint()),
                    ("reused_channels", uint()),
                    ("retained_map_bytes", uint()),
                ])),
            ),
            ("error", nullable(text())),
            ("gpu_available", boolean()),
        ]),
        "job.status" => object(&[
            ("id", uint()),
            (
                "state",
                json!({"enum":["running","complete","error","cancelled"]}),
            ),
            ("source_revision", uint()),
            ("path", text()),
            ("error", nullable(text())),
        ]),
        "job.cancel" => revision(&[("cancellation_requested", json!({"const":true}))]),
        "project.save" => revision(&[("saved", text())]),
        "asset.export.template.save" => revision(&[("saved", text())]),
        "asset.export.template.get" => revision(&[("template", reference("export_template"))]),
        "asset.export.plan" => export_plan_schema(),
        "asset.capture" | "asset.export" => {
            revision(&[("job_id", uint()), ("state", json!({"const":"accepted"}))])
        }
        "library.import" | "asset.image.import" => revision(&[("resource", text())]),
        "asset.resource.list" => revision(&[
            ("total", uint()),
            ("offset", uint()),
            ("next_offset", nullable(uint())),
            (
                "images",
                array(object(&[
                    ("resource", text()),
                    ("name", text()),
                    ("byte_length", uint()),
                    ("uses", uint()),
                    ("tracked_sources", uint()),
                ])),
            ),
        ]),
        "asset.resource.uses" => revision(&[
            ("resource", text()),
            ("total_uses", uint()),
            ("offset", uint()),
            ("next_offset", nullable(uint())),
            ("uses", array(super::resources::usage())),
        ]),
        "asset.resource.replace" => revision(&[
            ("resource", text()),
            ("previous_resource", text()),
            ("replaced_uses", uint()),
        ]),
        "asset.resource.source.track" => revision(&[
            ("resource", text()),
            ("source_id", text()),
            ("tracked", boolean()),
        ]),
        "asset.resource.source.remove" => revision(&[
            ("resource", text()),
            ("source_id", text()),
            ("removed", boolean()),
        ]),
        "asset.resource.source.update" => revision(&[
            ("resource", text()),
            ("previous_resource", text()),
            ("source_id", text()),
            ("replaced_uses", uint()),
        ]),
        "asset.resource.source.check" => revision(&[
            ("resource", text()),
            (
                "sources",
                array(object(&[
                    ("source_id", text()),
                    ("source", super::resources::source()),
                    (
                        "state",
                        json!({"enum":["unchanged","changed","missing","unavailable"]}),
                    ),
                    ("observed_sha256", nullable(text())),
                    ("message", nullable(text())),
                ])),
            ),
        ]),
        "asset.mesh" => revision(&[
            ("mesh_hash", text()),
            ("name", text()),
            (
                "bounds",
                json!({"type":"array","minItems":2,"maxItems":2,"items":vector(3)}),
            ),
            ("parts", array(text())),
            ("materials", array(text())),
            ("vertex_count", uint()),
            ("triangle_count", uint()),
            (
                "source_polygon_count",
                json!({"type":"integer","minimum":0,"maximum":1000000,
                "description":"Retained source polygons. Zero means triangle-only, legacy or capacity-limited topology; loop seeds must be source quads."}),
            ),
        ]),
        "asset.pick" | "asset.pick_view" => revision(&[("hit", nullable(reference("surface")))]),
        "asset.surface" => revision(&[("surface", reference("surface"))]),
        "asset.layers" => revision(&[("layers", array(reference("layer")))]),
        "asset.effect.list" => {
            revision(&[("scope", text()), ("effects", array(reference("effect")))])
        }
        "selection.list" => revision(&[(
            "selections",
            array(object(&[
                ("id", uint()),
                ("name", text()),
                ("mesh_hash", text()),
                ("triangle_count", uint()),
            ])),
        )]),
        "selection.get" => revision(&[
            ("selection_id", uint()),
            ("name", text()),
            ("mesh_hash", text()),
            ("total_triangles", uint()),
            ("offset", uint()),
            ("next_offset", nullable(uint())),
            ("triangles", array(uint())),
        ]),
        "paint.strokes" => {
            let summary = object(&[
                ("index", uint()),
                ("evaluator_version", json!({"enum":[1,2]})),
                (
                    "mode",
                    json!({"enum":["paint","erase","clone","clone_below","smudge","blur"]}),
                ),
                (
                    "space",
                    json!({"enum":["uv","uv_polygon","surface","surface_brush","surface_brush_frame","uv_stabilized","surface_stabilized"]}),
                ),
                (
                    "reference_resolution",
                    json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":1,"maximum":8192}}),
                ),
                ("input_records", uint()),
                ("dab_records", uint()),
                ("source_reprepare_available", boolean()),
            ]);
            let full = revision(&[
                ("total", uint()),
                ("offset", uint()),
                ("result_format", json!({"const":"full"})),
                ("strokes", array(reference("stroke"))),
                ("stroke_sha256", array(text())),
            ]);
            let compact = revision(&[
                ("total", uint()),
                ("offset", uint()),
                ("result_format", json!({"const":"summary"})),
                ("strokes", array(summary)),
                ("stroke_sha256", array(text())),
            ]);
            json!({"oneOf":[full,compact]})
        }
        "paint.stabilized_stroke" => {
            let mut output = revision(&[
                ("selected_layer", uint()),
                ("stroke_count", uint()),
                ("generated_in_this_session", boolean()),
                ("no_hit", boolean()),
            ]);
            output["properties"]["replaced_index"] = uint();
            output
        }
        "paint.preparation.status" | "paint.preparation.cancel" => {
            let mut output = object(&[
                ("session_id", text()),
                ("target_request_id", text()),
                (
                    "state",
                    json!({"enum":["unknown","preparing","ready_to_commit","retiring","complete","error","cancelled","conflict"]}),
                ),
                ("receipt_available", boolean()),
                ("receipt_evicted", boolean()),
            ]);
            for (key, schema) in [
                ("method", text()),
                ("source_revision", uint()),
                ("committed_revision", uint()),
                ("cancel_requested", boolean()),
                ("error", text()),
                ("result", json!({"type":"object"})),
                (
                    "progress",
                    object(&[
                        ("phase", text()),
                        ("input_records", uint()),
                        ("canonical_operations", uint()),
                        ("rays", uint()),
                        ("validated_dabs", uint()),
                    ]),
                ),
            ] {
                output["properties"][key] = schema;
            }
            output
        }
        "paint.stroke" | "paint.stroke_file" => {
            revision(&[("selected_layer", uint()), ("stroke_count", uint())])
        }
        "asset.layer.add" => revision(&[("selected_layer", uint()), ("texture_set_id", uint())]),
        "asset.layer.convert_to_paint" => revision(&[
            ("selected_layer", uint()),
            ("texture_set_id", uint()),
            ("base_resolution", vector(2)),
            ("stroke_count", uint()),
        ]),
        "asset.effect.add"
        | "asset.effect.update"
        | "asset.effect.remove"
        | "asset.effect.move"
        | "asset.effect.duplicate" => revision(&[
            ("selected_layer", uint()),
            ("effect_id", uint()),
            ("scope", text()),
        ]),
        "asset.layer.update"
        | "asset.layer.mask.update"
        | "asset.layer.move"
        | "asset.layer.duplicate"
        | "paint.remove_stroke" => revision(&[("selected_layer", uint())]),
        "asset.layer.remove" | "selection.remove" => revision(&[("removed", uint())]),
        "asset.resolution" => revision(&[("resolution", vector(2))]),
        "selection.create" | "selection.update" => revision(&[("selection_id", uint())]),
        "selection.split" => revision(&[("selection_id", uint()), ("source_selection_id", uint())]),
        "transaction.apply" => revision(&[("results", array(transaction_result(false)))]),
        "transaction.validate" => revision(&[
            ("valid", json!({"const":true})),
            ("provisional", json!({"const":true})),
            ("results", array(transaction_result(true))),
        ]),
        "paint.tool.get"
        | "paint.tool.set"
        | "paint.projector.set"
        | "paint.sampling.set"
        | "paint.quick_mask.set"
        | "paint.exclusion.set" => revision(&[
            ("document_epoch", uint()),
            ("texture_set_id", uint()),
            ("layer_id", uint()),
            ("tool_generation", uint()),
            ("settings", reference("brush_tool_settings")),
            (
                "projector",
                crate::session::schema::projector_settings_schema(),
            ),
            ("ready", boolean()),
            (
                "quick_mask",
                crate::session::schema::quick_mask_settings_schema(),
            ),
            (
                "sampling",
                crate::session::schema::sampling_settings_schema(),
            ),
            ("unavailable_inputs", array(text())),
        ]),
        "paint.preset.list" => library_result("library.search"),
        "paint.preset.get" => object(&[
            ("id", text()),
            ("name", text()),
            ("tags", array(text())),
            ("settings", reference("brush_tool_settings")),
            ("alpha", nullable(reference("brush_preset_alpha"))),
            ("preset_sha256", text()),
            ("available", boolean()),
            ("verified", json!({"const":false})),
        ]),
        "asset.preset.list" => library_result("library.search"),
        "asset.preset.get" => object(&[
            ("id", text()),
            ("kind", text()),
            ("name", text()),
            ("tags", array(text())),
            ("required_mesh", nullable(text())),
            ("layer_count", uint()),
            ("preset_sha256", text()),
            ("verified", json!({"const":false})),
        ]),
        "asset.preset.apply" => revision(&[
            ("selected_layer", uint()),
            ("kind", text()),
            ("preset_sha256", text()),
            ("ready", json!({"const":true})),
        ]),
        "paint.preset.save" | "asset.preset.save" => revision(&[
            ("source_revision", uint()),
            ("id", text()),
            ("preset_sha256", text()),
            ("path", text()),
            ("reused", boolean()),
        ]),
        "paint.preset.apply" => revision(&[
            ("texture_set_id", uint()),
            ("layer_id", uint()),
            ("tool_generation", uint()),
            ("settings", reference("brush_tool_settings")),
            ("preset_sha256", text()),
            ("resource", nullable(text())),
            ("resource_imported", boolean()),
            ("ready", json!({"const":true})),
        ]),
        "library.list" | "library.search" | "library.get" => library_result(method),
        "asset.sample" => revision(&[
            ("texture_set_id", uint()),
            ("uv", vector(2)),
            ("texel", vector(2)),
            ("evaluated_resolution", vector(2)),
            ("channels", dictionary(vector(4))),
            ("normal_encoding", text()),
            ("height_units", text()),
        ]),
        "asset.diagnostics" => revision(&[
            ("evaluated_revision", nullable(uint())),
            (
                "diagnostics",
                object(&[
                    (
                        "texture_sets",
                        array(object(&[
                            ("texture_set_id", uint()),
                            ("sample_grid", vector(2)),
                            ("sampled_coverage_fraction", number()),
                            ("sampled_overlap_fraction", number()),
                            ("degenerate_uv_triangles", uint()),
                            (
                                "channel_ranges",
                                nullable(dictionary(object(&[
                                    ("minimum", vector(4)),
                                    ("maximum", vector(4)),
                                ]))),
                            ),
                        ])),
                    ),
                    ("overlap_sampling", text()),
                    ("shared_texel_behavior", text()),
                    ("embedded_resources", uint()),
                ]),
            ),
        ]),
        _ => return Value::Null,
    };
    if method.starts_with("paint.preset.")
        || matches!(
            method,
            "paint.tool.get" | "paint.tool.set" | "paint.projector.set" | "paint.sampling.set"
        )
    {
        shape["additionalProperties"] = json!(false);
    }
    let mut defs = serde_json::Map::new();
    // Reuse only the reachable definitions to keep single and full discovery bounded.
    let definitions = output_definitions(command);
    collect_definitions(&shape, &definitions, &mut defs);
    if !defs.is_empty() {
        shape["$defs"] = Value::Object(defs);
    }
    shape["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    shape
}

fn collect_definitions(
    shape: &Value,
    available: &Value,
    collected: &mut serde_json::Map<String, Value>,
) {
    match shape {
        Value::Object(fields) => {
            if let Some(name) = fields
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|s| s.strip_prefix("#/$defs/"))
                && !collected.contains_key(name)
            {
                let definition = available[name].clone();
                assert!(!definition.is_null(), "Missing response definition {name}");
                collected.insert(name.into(), definition.clone());
                collect_definitions(&definition, available, collected);
            }
            for value in fields.values() {
                collect_definitions(value, available, collected);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_definitions(value, available, collected);
            }
        }
        _ => {}
    }
}

fn transaction_result(provisional: bool) -> Value {
    let variants = [
        object(&[("selected_layer", uint()), ("texture_set_id", uint())]),
        object(&[("selected_layer", uint())]),
        object(&[("removed", uint())]),
        object(&[("resolution", vector(2))]),
        object(&[("selected_layer", uint()), ("stroke_count", uint())]),
        object(&[("selection_id", uint())]),
    ]
    .map(|mut result| {
        if provisional {
            result["properties"]["provisional"] = json!({"const":true});
            result["required"]
                .as_array_mut()
                .unwrap()
                .push(json!("provisional"));
        }
        result
    });
    // Results deliberately omit outer revision and alias names; their fields are
    // returned in command order. anyOf permits additive creation-result fields.
    json!({"anyOf":variants})
}

fn library_result(method: &str) -> Value {
    let mut fields = vec![
        ("complete", boolean()),
        ("roots", array(text())),
        ("asset_count", uint()),
        (
            "errors",
            array(
                json!({"type":"object","properties":{"path":text(),"pack_id":text(),"error":text()},"required":["error"],"additionalProperties":true}),
            ),
        ),
    ];
    match method {
        "library.list" => fields.push(("packs", array(reference("pack")))),
        "library.search" => fields.extend([
            ("total", uint()),
            ("offset", uint()),
            ("limit", uint()),
            ("assets", array(reference("library_search_asset"))),
        ]),
        _ => fields.push(("asset", reference("library_asset"))),
    }
    object(&fields)
}

fn output_definitions(command: &CommandSchema) -> Value {
    let mut defs = command.input["$defs"].clone();
    // serde emits the exact promoted f32 value. Draft JSON Schema compares f64
    // JSON numbers, unlike the input validator's native-f32 bound comparison.
    // Normalize only response copies so accepted boundary values remain valid.
    normalize_output_float_bounds(&mut defs);
    defs["brush_tool_settings"] =
        crate::session::schema::brush_tool_settings_schema(&defs["stroke"]);
    defs["brush_preset_alpha"] = object(&[
        ("file", text()),
        ("sha256", text()),
        ("encoded_bytes", uint()),
        ("semantics", json!({"const":"linear_coverage"})),
    ]);
    defs["brush_preset_alpha"]["additionalProperties"] = json!(false);
    let mut summary_operation = defs["operation"].clone();
    let paint_summary = summary_operation["oneOf"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|operation| operation["properties"]["type"]["const"] == "paint")
        .expect("Paint operation schema");
    *paint_summary = object(&[("type", json!({"const":"paint"})), ("stroke_count", uint())]);
    paint_summary["properties"]["base_resolution"] = vector(2);
    defs["layer"] = object(&[
        ("id", uint()),
        ("name", text()),
        ("enabled", boolean()),
        ("parent", nullable(uint())),
        ("opacity", number()),
        (
            "blend",
            json!({"enum":["normal","multiply","add","screen","overlay"]}),
        ),
        ("channels", dictionary(vector(4))),
        ("operation", summary_operation),
        ("effects", array(reference("effect"))),
        (
            "mask",
            object(&[
                ("selection", nullable(uint())),
                ("image", nullable(text())),
                ("inverted", boolean()),
                ("stroke_count", uint()),
                ("effects", array(reference("effect"))),
            ]),
        ),
    ]);
    defs["surface"] = object(&[
        ("mesh_hash", text()),
        ("triangle", uint()),
        ("barycentric", vector(3)),
        ("position", vector(3)),
        ("normal", vector(3)),
        ("uv", vector(2)),
        ("material", uint()),
        ("part", uint()),
    ]);
    defs["project"] = object(&[
        ("api_version", uint()),
        ("session_id", text()),
        ("revision", uint()),
        ("read_only", boolean()),
        ("name", text()),
        ("kind", json!({"enum":["asset","tile"]})),
        (
            "asset",
            nullable(object(&[
                (
                    "mesh",
                    object(&[
                        ("name", text()),
                        ("sha256", text()),
                        ("triangles", uint()),
                        ("parts", array(text())),
                        ("materials", array(text())),
                    ]),
                ),
                (
                    "texture_sets",
                    array(object(&[
                        ("id", uint()),
                        ("name", text()),
                        ("material", uint()),
                        ("resolution", vector(2)),
                        ("layers", array(reference("layer"))),
                    ])),
                ),
                (
                    "resources",
                    array(object(&[
                        ("name", text()),
                        ("sha256", text()),
                        ("provenance", nullable(text())),
                    ])),
                ),
            ])),
        ),
    ]);
    let mut asset = object(&[
        ("id", text()),
        ("asset_id", text()),
        ("name", text()),
        ("kind", text()),
        ("pack_id", text()),
        ("pack_name", text()),
        ("manifest", text()),
        ("tags", array(text())),
        ("file", text()),
        (
            "metadata",
            json!({"type":"object","additionalProperties":true}),
        ),
    ]);
    asset["properties"]["preview"] = text();
    asset["properties"]["master"] = text();
    defs["library_asset"] = asset.clone();
    asset["properties"]["relevance"] = uint();
    asset["required"]
        .as_array_mut()
        .unwrap()
        .push(json!("relevance"));
    defs["library_search_asset"] = asset;
    let mut pack = object(&[
        ("id", text()),
        ("name", text()),
        ("manifest", text()),
        ("asset_count", uint()),
        ("matching_asset_count", uint()),
        ("kinds", dictionary(uint())),
        ("tags", array(text())),
        ("projects", array(text())),
    ]);
    pack["properties"]["readme"] = text();
    pack["properties"]["catalog"] = text();
    defs["pack"] = pack;
    defs
}

fn normalize_output_float_bounds(schema: &mut Value) {
    match schema {
        Value::Object(fields) => {
            if fields.get("format").and_then(Value::as_str) == Some("float") {
                for keyword in ["minimum", "maximum", "exclusiveMinimum", "exclusiveMaximum"] {
                    if let Some(bound) = fields.get(keyword).and_then(Value::as_f64) {
                        fields.insert(keyword.into(), json!(f64::from(bound as f32)));
                    }
                }
            }
            for value in fields.values_mut() {
                normalize_output_float_bounds(value);
            }
        }
        Value::Array(values) => {
            for value in values {
                normalize_output_float_bounds(value);
            }
        }
        _ => {}
    }
}

fn export_plan_schema() -> Value {
    let format = json!({"enum":["png","tga","tiff","jpeg","psd"]});
    let summary = object(&[
        ("id", text()),
        ("filename", text()),
        ("format", format.clone()),
        ("bit_depth", json!({"enum":[8,16]})),
        ("binding", nullable(text())),
        (
            "semantic",
            json!({"enum":["colour","data","normal","height"]}),
        ),
    ]);
    let detailed = object(&[
        ("definition", reference("export_output")),
        ("filename", text()),
        ("format", format),
        ("bit_depth", json!({"enum":[8,16]})),
    ]);
    revision(&[
        ("preset", text()),
        ("total_sets", uint()),
        ("offset", uint()),
        ("next_offset", nullable(uint())),
        (
            "sets",
            array(object(&[
                ("texture_set_id", uint()),
                ("name", text()),
                ("resolution", vector(2)),
                ("bit_depth", json!({"enum":[8,16]})),
                ("container", nullable(text())),
                (
                    "padding",
                    object(&[
                        ("mode", json!({"enum":["disabled","dilate","infinite"]})),
                        ("width", uint()),
                    ]),
                ),
                ("outputs", array(json!({"oneOf":[summary,detailed]}))),
            ])),
        ),
    ])
}
