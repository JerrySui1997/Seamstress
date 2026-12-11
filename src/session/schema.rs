//! Discoverable command contracts for CLI and scripting clients.
use serde_json::{Value, json};
#[path = "contracts.rs"]
mod contracts;
pub(crate) mod discovery;
mod effects;
mod legacy;
mod mesh_maps;
mod object_projection;
mod resources;
mod stabilization;

pub struct CommandSchema {
    pub method: &'static str,
    pub description: &'static str,
    pub read_only: bool,
    pub input: Value,
}

impl CommandSchema {
    /// Self-contained discovery schema with only locally reachable definitions.
    pub fn input_schema(&self) -> Value {
        contracts::input_schema(self)
    }

    /// Agent-facing annotations only. Validation continues to use `input`.
    pub fn describe(&self) -> Value {
        contracts::describe(self)
    }
}

fn vector(length: usize) -> Value {
    json!({"type":"array","minItems":length,"maxItems":length,"items":{"type":"number","format":"float"}})
}
fn identity() -> Value {
    json!({"type":"integer","minimum":1})
}
fn string() -> Value {
    json!({"type":"string"})
}
fn reference(name: &str) -> Value {
    json!({"$ref":format!("#/$defs/{name}")})
}

pub fn definitions() -> &'static [CommandSchema] {
    static SCHEMAS: std::sync::OnceLock<Vec<CommandSchema>> = std::sync::OnceLock::new();
    SCHEMAS.get_or_init(build_definitions)
}

pub fn validate_parameters(method: &str, params: &Value, transaction: bool) -> Result<(), String> {
    validate_parameter_keys(method, params, transaction)?;
    let schema = definitions()
        .iter()
        .find(|schema| schema.method == method)
        .ok_or("Unknown command schema")?;
    let fields = params
        .as_object()
        .ok_or("Command parameters must be an object")?;
    for (key, value) in fields {
        validate_supplied_value(value, &schema.input["properties"][key], &schema.input, key)?;
    }
    Ok(())
}
pub(super) fn validate_parameter_keys(
    method: &str,
    params: &Value,
    transaction: bool,
) -> Result<(), String> {
    let schema = definitions()
        .iter()
        .find(|schema| schema.method == method)
        .ok_or_else(|| format!("Unknown asset command {method}"))?;
    let fields = params
        .as_object()
        .ok_or("Command parameters must be an object")?;
    if method == "asset.layer.mask.update"
        && !["selection", "image", "inverted"]
            .iter()
            .any(|key| fields.contains_key(*key))
    {
        return Err("Mask metadata update requires selection, image or inverted".into());
    }
    let properties = schema.input["properties"]
        .as_object()
        .ok_or("Invalid command schema")?;
    for key in fields.keys() {
        if !properties.contains_key(key)
            || (transaction
                && matches!(
                    key.as_str(),
                    "expected_revision" | "session_id" | "request_id"
                ))
        {
            return Err(format!("Unexpected parameter '{key}' for {method}"));
        }
    }
    if let Some(required) = schema.input["required"].as_array() {
        for key in required.iter().filter_map(Value::as_str) {
            if !(fields.contains_key(key)
                || (transaction
                    && matches!(key, "expected_revision" | "session_id" | "request_id")))
            {
                return Err(format!("Missing {key} for {method}"));
            }
        }
    }
    Ok(())
}

// Validate supplied values only. Nested omission remains governed by serde
// defaults and domain validation, including older supported command inputs.
fn validate_supplied_value(
    value: &Value,
    schema: &Value,
    root: &Value,
    path: &str,
) -> Result<(), String> {
    if let Some(reference) = schema["$ref"].as_str() {
        let target = reference
            .strip_prefix('#')
            .and_then(|pointer| root.pointer(pointer))
            .ok_or("Invalid command schema reference")?;
        return validate_supplied_value(value, target, root, path);
    }
    if let Some(variants) = schema["oneOf"].as_array() {
        if variants
            .iter()
            .any(|variant| validate_supplied_value(value, variant, root, path).is_ok())
        {
            return Ok(());
        }
        return Err(format!("Invalid parameter '{path}': no matching variant"));
    }
    let matches_type = |kind: &str| match kind {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        _ => false,
    };
    let valid_type = match schema.get("type") {
        Some(Value::String(kind)) => matches_type(kind),
        Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).any(matches_type),
        None => true,
        _ => false,
    };
    if !valid_type {
        return Err(format!(
            "Invalid parameter '{path}': expected {}",
            schema["type"]
        ));
    }
    if schema
        .get("const")
        .is_some_and(|constant| constant != value)
        || schema["enum"]
            .as_array()
            .is_some_and(|choices| !choices.contains(value))
    {
        return Err(format!("Invalid parameter '{path}': unsupported value"));
    }
    if let Some(number) = value.as_f64() {
        // `format: float` denotes fields deserialized into native f32 values.
        // json!(native_f32) promotes their exact binary value to f64; compare
        // both value and decimal bounds in the stored representation, without
        // an epsilon that could admit the adjacent out-of-range f32 value.
        // Integer fields and unannotated number schemas are never rounded to f32.
        let stored = |value: f64| {
            if schema["format"] == "float" {
                f64::from(value as f32)
            } else {
                value
            }
        };
        let number = stored(number);
        if !number.is_finite()
            || schema["minimum"]
                .as_f64()
                .is_some_and(|min| number < stored(min))
            || schema["maximum"]
                .as_f64()
                .is_some_and(|max| number > stored(max))
            || schema["exclusiveMinimum"]
                .as_f64()
                .is_some_and(|min| number <= stored(min))
            || schema["exclusiveMaximum"]
                .as_f64()
                .is_some_and(|max| number >= stored(max))
        {
            return Err(format!(
                "Invalid parameter '{path}': outside numeric bounds"
            ));
        }
    }
    let check_count = |count: usize, minimum: &str, maximum: &str| -> Result<(), String> {
        if schema[minimum]
            .as_u64()
            .is_some_and(|min| (count as u64) < min)
            || schema[maximum]
                .as_u64()
                .is_some_and(|max| (count as u64) > max)
        {
            return Err(format!("Invalid parameter '{path}': outside size bounds"));
        }
        Ok(())
    };
    if let Some(text) = value.as_str() {
        check_count(text.chars().count(), "minLength", "maxLength")?;
    }
    if let Some(fields) = value.as_object() {
        check_count(fields.len(), "minProperties", "maxProperties")?;
        for (key, field) in fields {
            if let Some(names) = schema.get("propertyNames") {
                validate_supplied_value(&Value::String(key.clone()), names, root, path)?;
            }
            let field_schema = schema["properties"]
                .get(key)
                .or_else(|| schema.get("additionalProperties").filter(|s| s.is_object()));
            if let Some(field_schema) = field_schema {
                validate_supplied_value(field, field_schema, root, &format!("{path}.{key}"))?;
            } else if schema["additionalProperties"] == false {
                return Err(format!("Unexpected parameter '{path}.{key}'"));
            }
        }
    }
    if let (Some(items), Some(item_schema)) = (value.as_array(), schema.get("items")) {
        check_count(items.len(), "minItems", "maxItems")?;
        for (index, item) in items.iter().enumerate() {
            validate_supplied_value(item, item_schema, root, &format!("{path}[{index}]"))?;
        }
    }
    Ok(())
}

pub(crate) fn brush_tool_settings_schema(stroke: &Value) -> Value {
    let reach = json!({"type":"object","additionalProperties":false,"required":["same_component","normal_min_dot","depth_radius"],"properties":{
        "same_component":{"type":"boolean"},"normal_min_dot":{"type":"number","format":"float","minimum":-1,"exclusiveMaximum":1},"depth_radius":{"type":"number","format":"float","minimum":0,"maximum":8}
    }});
    let legacy = json!({"type":"object","additionalProperties":false,"required":["brush","surface_reach"],"properties":{"brush":stroke["oneOf"][0]["properties"]["brush"],"surface_reach":reach}});
    let mut explicit = legacy.clone();
    explicit["required"] = json!(["brush", "surface_reach", "alignment", "sizing"]);
    explicit["properties"]["brush"] = stroke["oneOf"][1]["properties"]["brush"].clone();
    explicit["properties"]["alignment"] = json!({"type":"object","additionalProperties":false,"required":["type"],"properties":{"type":{"enum":["tangent_plane","fixed_plane","camera_plane"]}}});
    explicit["properties"]["sizing"] = json!({"type":"object","additionalProperties":false,"required":["units"],"properties":{"units":{"const":"object"}}});
    let mut variants = vec![legacy, explicit.clone()];
    for (index, unit) in [(2, "viewport"), (3, "texture")] {
        let mut settings = explicit.clone();
        settings["properties"]["brush"] = stroke["oneOf"][index]["properties"]["brush"].clone();
        settings["properties"]["sizing"]["properties"]["units"] = json!({"const":unit});
        variants.push(settings);
    }
    procedural::tool(stabilization::tool_settings(json!({"oneOf":variants})))
}

fn build_definitions() -> Vec<CommandSchema> {
    let channels = crate::asset::Channel::ALL.map(|c| c.key());
    let resolution = json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":1,"maximum":8192}});
    let channel_values =
        json!({"type":"object","propertyNames":{"enum":channels},"additionalProperties":vector(4)});
    let camera = json!({
        "type":"object", "additionalProperties":false,
        "required":["eye","target","up","vertical_fov_degrees","near","far"],
        "properties":{
            "eye":vector(3),"target":vector(3),"up":vector(3),
            "vertical_fov_degrees":{"type":"number","format":"float","minimum":1,"maximum":170},
            "near":{"type":"number","format":"float","minimum":0.000001},
            "far":{"type":"number","format":"float","maximum":1000000000000.0}
        }
    });
    let screen_selection = selection::screen(&camera);
    let view = json!({
        "type":"object", "additionalProperties":false,
        "required":["camera","mode","light_direction","light_color","light_intensity","ambient","exposure"],
        "properties":{
            "camera":camera,
            "mode":{"oneOf":[
                {"type":"object","required":["type"],"additionalProperties":false,"properties":{"type":{"enum":["lit","unlit","part_id","normal","depth","uv","polygroups"]}}},
                {"type":"object","required":["type","channel"],"additionalProperties":false,"properties":{"type":{"const":"channel"},"channel":{"enum":channels}}}
            ]},
            "light_direction":vector(3),"light_color":vector(3),
            "hidden_parts":{"type":"array","maxItems":4096,"uniqueItems":true,"items":{"type":"integer","minimum":0},"default":[]},
            "hidden_faces":{"type":"array","maxItems":4096,"uniqueItems":true,"items":{"type":"integer","minimum":0},"default":[]},
            "light_intensity":{"type":"number","format":"float","minimum":0,"maximum":64},
            "ambient":{"type":"number","format":"float","minimum":0,"maximum":4},
            "exposure":{"type":"number","format":"float","minimum":-16,"maximum":16}
        }
    });
    let pressure_response = json!({"type":"object","additionalProperties":false,"properties":{
        "enabled":{"type":"boolean","default":true},
        "minimum":{"type":"number","format":"float","minimum":0,"maximum":1,"default":0},
        "exponent":{"type":"number","format":"float","minimum":0.1,"maximum":8,"default":1}
    }});
    let dynamics = json!({"type":"object","additionalProperties":false,"properties":{
        "size_pressure":pressure_response,"flow_pressure":pressure_response,
        "follow_direction":{"type":"boolean","default":false},
        "flow_jitter":{"type":"number","format":"float","minimum":0,"maximum":1,"default":0},
        "position_jitter":{"type":"number","format":"float","minimum":0,"maximum":1,"default":0}
    }});
    let stroke = json!({
        "type":"object","additionalProperties":false,"required":["evaluator_version","reference_resolution","mode","brush","path"],
        "properties":{
            "evaluator_version":{"type":"integer","enum":[1,2]},"reference_resolution":resolution,
            "mode":{"enum":["paint","erase","clone"]},"clone_offset":vector(2),
            "brush":{"type":"object","additionalProperties":false,"required":["radius","hardness","opacity","flow","spacing","angle","size_jitter","angle_jitter","seed","alpha","channels"],"properties":{
                "radius":{"type":"number","format":"float","minimum":0.01,"maximum":8192,"x-unit":"reference_texels"},
                "hardness":{"type":"number","format":"float","minimum":0,"maximum":1},"opacity":{"type":"number","format":"float","minimum":0,"maximum":1},
                "flow":{"type":"number","format":"float","minimum":0,"maximum":1},"spacing":{"type":"number","format":"float","minimum":0.01,"maximum":4},
                "angle":{"type":"number","format":"float"},"size_jitter":{"type":"number","format":"float","minimum":0,"maximum":1},"angle_jitter":{"type":"number","format":"float","minimum":0,"maximum":1},
                "seed":{"type":"integer","minimum":0},"alpha":{"type":["string","null"]},"channels":channel_values,"dynamics":dynamics
            }},
            "path":{"oneOf":[
                {"type":"object","additionalProperties":false,"required":["space","points"],"properties":{"space":{"const":"uv_polygon"},"points":{"type":"array","minItems":3,"maxItems":256,"items":vector(2)}}},
                {"type":"object","additionalProperties":false,"required":["space","points"],"properties":{"space":{"const":"uv"},"points":{"type":"array","minItems":1,"maxItems":100000,"items":vector(3)}}},
                {"type":"object","additionalProperties":false,"required":["space","mesh_hash","points","radius_world"],"properties":{"space":{"const":"surface"},"mesh_hash":string(),"radius_world":{"type":"number","format":"float","exclusiveMinimum":0},"points":{"type":"array","minItems":1,"maxItems":100000,"items":{"type":"object","additionalProperties":false,"required":["triangle","barycentric","pressure"],"properties":{"triangle":{"type":"integer","minimum":0},"barycentric":vector(3),"pressure":{"type":"number","format":"float","minimum":0,"maximum":1}}}}}},
                {"type":"object","additionalProperties":false,"required":["space","mesh_hash","points","radius_world","reach"],"properties":{"space":{"const":"surface_brush"},"mesh_hash":string(),"radius_world":{"type":"number","format":"float","exclusiveMinimum":0},"points":{"type":"array","minItems":1,"maxItems":100000,"items":{"type":"object","additionalProperties":false,"required":["triangle","barycentric","pressure"],"properties":{"triangle":{"type":"integer","minimum":0},"barycentric":vector(3),"pressure":{"type":"number","format":"float","minimum":0,"maximum":1}}}},"reach":{"type":"object","additionalProperties":false,"properties":{"same_component":{"type":"boolean","default":true},"normal_min_dot":{"type":"number","format":"float","minimum":-1,"exclusiveMaximum":1,"default":0.1},"depth_radius":{"type":"number","format":"float","minimum":0,"maximum":8,"default":0.25}}}}}
            ]}
        }
    });
    let legacy = stroke;
    let mut frame_paths = Vec::new();
    for mode in ["tangent_plane", "fixed_plane", "camera_plane"] {
        let mut path = legacy["properties"]["path"]["oneOf"][3].clone();
        path["properties"]
            .as_object_mut()
            .unwrap()
            .remove("radius_world");
        path["properties"]["space"] = json!({"const":"surface_brush_frame"});
        path["required"] = json!([
            "space",
            "mesh_hash",
            "points",
            "reach",
            "alignment",
            "sizing"
        ]);
        path["properties"]["reach"]["required"] =
            json!(["same_component", "normal_min_dot", "depth_radius"]);
        let mut alignment = json!({"type":"object","additionalProperties":false,"required":["type"],"properties":{"type":{"const":mode}}});
        if mode == "fixed_plane" {
            alignment["required"] = json!(["type", "frame"]);
            alignment["properties"]["frame"] = json!({"type":"object","additionalProperties":false,"required":["tangent","bitangent","normal"],"properties":{"tangent":vector(3),"bitangent":vector(3),"normal":vector(3)}});
        }
        path["properties"]["alignment"] = alignment;
        path["properties"]["sizing"] = json!({"type":"object","additionalProperties":false,"required":["units"],"properties":{"units":{"const":"object"}}});
        if mode == "camera_plane" {
            path["required"].as_array_mut().unwrap().push(json!("view"));
            path["properties"]["view"] = json!({"type":"object","additionalProperties":false,"required":["camera","viewport"],"properties":{"camera":camera,"viewport":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":1,"maximum":4096}}}});
        }
        frame_paths.push(path);
    }
    let mut explicit = legacy.clone();
    explicit["properties"]["evaluator_version"] = json!({"const":2});
    explicit["properties"]["brush"]["properties"]["radius"] =
        json!({"type":"number","format":"float","exclusiveMinimum":0,"x-unit":"metres"});
    explicit["properties"]["path"] = json!({"oneOf":frame_paths});
    let captured_view = explicit["properties"]["path"]["oneOf"][2]["properties"]["view"].clone();
    let mut variants = vec![legacy, explicit.clone()];
    for (unit, radius_unit) in [
        ("viewport", "logical_viewport_pixels"),
        ("texture", "reference_texels"),
    ] {
        let mut branch = explicit.clone();
        branch["properties"]["brush"]["properties"]["radius"] = json!({"type":"number","format":"float","minimum":0.01,"maximum":8192,"x-unit":radius_unit});
        for path in branch["properties"]["path"]["oneOf"]
            .as_array_mut()
            .unwrap()
        {
            path["properties"]["sizing"]["properties"]["units"] = json!({"const":unit});
            if unit == "viewport" && path["properties"]["view"].is_null() {
                path["properties"]["view"] = captured_view.clone();
                path["required"].as_array_mut().unwrap().push(json!("view"));
            }
        }
        variants.push(branch);
    }
    let mut stroke = json!({"oneOf":variants});
    let mut stabilized_request = stabilization::extend_strokes(&mut stroke);
    projector::extend(&mut stroke, &mut stabilized_request, &captured_view);
    sampling::extend(&mut stroke, &mut stabilized_request);
    procedural::extend(&mut stroke, &mut stabilized_request);
    protection::extend(&mut stroke);
    protection::extend(&mut stabilized_request);
    let operation = json!({"oneOf":[
        mesh_maps::operation(),
        {"type":"object","additionalProperties":false,"required":["type"],"properties":{"type":{"enum":["fill","group"]}}},
        {"type":"object","additionalProperties":false,"required":["type"],"properties":{"type":{"const":"paint"},"strokes":{"type":"array","items":reference("stroke")}}},
        {"type":"object","additionalProperties":false,"required":["type","images","offset","scale","rotation","repeat"],"properties":{"type":{"const":"projection"},"mapping":object_projection::mapping(),"images":{"type":"object","minProperties":1,"propertyNames":{"enum":channels},"additionalProperties":string()},"offset":vector(2),"scale":vector(2),"rotation":{"type":"number","format":"float"},"repeat":{"type":"boolean"}}},
        {"type":"object","additionalProperties":false,"required":["type","exposure","saturation"],"properties":{"type":{"const":"adjustment"},"exposure":{"type":"number","format":"float","minimum":-16,"maximum":16},"saturation":{"type":"number","format":"float","minimum":0,"maximum":4}}}
    ]});
    let mut defs = json!({"procedural_alpha":procedural::graph(),"particle_settings":procedural::particles(),"particle_stroke":procedural::particle_stroke(),"stroke":stroke,"stabilized_request":stabilized_request,"operation":operation,"channels":channel_values,"mask":{"type":"object","additionalProperties":false,"required":["selection","image","inverted","strokes"],"properties":{"selection":{"type":["integer","null"],"minimum":1},"image":{"type":["string","null"]},"inverted":{"type":"boolean"},"strokes":{"type":"array","items":reference("stroke")},"effects":{"type":"array","maxItems":32,"items":reference("effect")}}}});
    defs.as_object_mut()
        .unwrap()
        .extend(effects::definitions().as_object().unwrap().clone());
    defs["blend_mode"] = json!({"enum":["normal","multiply","add","screen","overlay","subtract","difference","minimum","maximum","average","exclusion"]});
    defs["channel_mixing"] = json!({"type":"object","maxProperties":8,"propertyNames":{"enum":channels},
    "description":"Replaces the override map. Missing entries inherit layer mixing; {} resets all overrides. Channel opacity multiplies layer opacity. Only Normal accepts non-default normal_blend, and Normal rejects scalar blend.",
    "additionalProperties":{"type":"object","additionalProperties":false,"properties":{
        "opacity":{"type":"number","format":"float","minimum":0,"maximum":1,"default":1},
        "blend":{"oneOf":[reference("blend_mode"),{"type":"null"}],"default":null},
        "normal_blend":{"enum":["reoriented","whiteout","linear","replace"],"default":"reoriented"}
    }}});
    let mut commands = Vec::new();
    let mut add = |method, description, read_only: bool, fields: Vec<(&str, Value, bool)>| {
        let mut properties = serde_json::Map::new();
        let mut required = Vec::new();
        if !matches!(method, "capabilities.find" | "capabilities.explain") {
            properties.insert("session_id".into(), string());
            properties.insert(
                "request_id".into(),
                json!({"type":"string","minLength":1,"maxLength":128}),
            );
        }
        if !read_only {
            properties.insert(
                "expected_revision".into(),
                json!({"type":"integer","minimum":0}),
            );
            required.push("expected_revision".to_string());
        }
        for (name, schema, needed) in fields {
            properties.insert(name.into(), schema);
            if needed {
                required.push(name.to_string());
            }
        }
        commands.push(CommandSchema{method,description,read_only,input:json!({"type":"object","properties":properties,"required":required,"additionalProperties":false,"$defs":defs})});
    };
    let tool_settings = brush_tool_settings_schema(&defs["stroke"]);
    add(
        "paint.tool.set",
        "Configure the guarded native next-stroke draft, including procedural alpha and particles.",
        false,
        vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            ("expected_tool_generation", identity(), true),
            ("settings", tool_settings.clone(), true),
        ],
    );
    add(
        "paint.stabilized_stroke",
        "Prepare and atomically commit a Lazy mouse gesture. Recover timeouts with the same session/request identity.",
        false,
        vec![
            ("session_id", string(), true),
            (
                "request_id",
                json!({"type":"string","minLength":1,"maxLength":128}),
                true,
            ),
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            ("request", reference("stabilized_request"), true),
            ("protection_settings", protection::settings_schema(), false),
            ("mask", json!({"type":"boolean"}), false),
            (
                "replace_index",
                json!({"type":"integer","minimum":0}),
                false,
            ),
            (
                "replace_stroke_sha256",
                json!({"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9a-f]{64}$"}),
                false,
            ),
        ],
    );
    add(
        "paint.preparation.status",
        "Inspect a preparation identity and its recoverable receipt.",
        true,
        vec![
            ("session_id", string(), true),
            (
                "target_request_id",
                json!({"type":"string","minLength":1,"maxLength":128}),
                true,
            ),
        ],
    );
    add(
        "paint.preparation.cancel",
        "Cancel unpublished preparation and wait for worker retirement through status.",
        false,
        vec![
            ("session_id", string(), true),
            (
                "target_request_id",
                json!({"type":"string","minLength":1,"maxLength":128}),
                true,
            ),
        ],
    );
    add(
        "paint.preset.list",
        "Discover portable brush presets without decoding alpha images.",
        true,
        vec![
            ("root", string(), false),
            ("query", string(), false),
            ("pack", string(), false),
            ("offset", json!({"type":"integer","minimum":0}), false),
            (
                "limit",
                json!({"type":"integer","minimum":1,"maximum":100}),
                false,
            ),
        ],
    );
    for method in [
        "asset.preset.list",
        "asset.preset.get",
        "asset.preset.save",
        "asset.preset.apply",
    ] {
        let mut fields = if method == "asset.preset.save" {
            Vec::new()
        } else {
            vec![("root", string(), false)]
        };
        let read_only = matches!(method, "asset.preset.list" | "asset.preset.get");
        if matches!(method, "asset.preset.list" | "asset.preset.save") {
            fields.push(("kind", json!({"enum":["material","mask"]}), true));
        }
        if matches!(method, "asset.preset.get" | "asset.preset.apply") {
            fields.push(("id", string(), true));
        }
        if method == "asset.preset.list" {
            fields.extend([
                ("query", string(), false),
                ("pack", string(), false),
                ("offset", json!({"type":"integer","minimum":0}), false),
                (
                    "limit",
                    json!({"type":"integer","minimum":1,"maximum":100}),
                    false,
                ),
            ]);
        }
        if !read_only {
            fields.push(("texture_set_id", identity(), true));
            fields.push(("layer_id", identity(), method == "asset.preset.save"));
        }
        if method == "asset.preset.save" {
            fields.extend([("name",json!({"type":"string","minLength":1,"maxLength":128}),true),("tags",json!({"type":"array","maxItems":32,"items":{"type":"string","minLength":1,"maxLength":64}}),false)]);
        }
        if method == "asset.preset.apply" {
            fields.extend([
                ("session_id", string(), true),
                (
                    "request_id",
                    json!({"type":"string","minLength":1,"maxLength":128}),
                    true,
                ),
            ]);
            fields.extend([
                (
                    "parent",
                    json!({"type":["integer","null"],"minimum":1}),
                    false,
                ),
                (
                    "preset_sha256",
                    json!({"type":"string","pattern":"^[0-9a-f]{64}$"}),
                    true,
                ),
            ]);
        }
        add(
            method,
            "Portable material/mask stack: save the selected subtree or mask, inspect its checksum, then apply as one undoable edit with fresh IDs. Mesh-bound painting/selections require the same mesh.",
            read_only,
            fields,
        );
    }
    add(
        "paint.preset.get",
        "Inspect a portable brush preset before applying its reviewed checksum.",
        true,
        vec![("id", string(), true), ("root", string(), false)],
    );
    add(
        "paint.preset.save",
        "Save explicit next-stroke settings and alpha as an immutable portable pack.",
        false,
        vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            (
                "name",
                json!({"type":"string","minLength":1,"maxLength":128}),
                true,
            ),
            (
                "tags",
                json!({"type":"array","maxItems":32,"items":{"type":"string","minLength":1,"maxLength":64}}),
                false,
            ),
            ("settings", tool_settings, true),
        ],
    );
    add(
        "paint.preset.apply",
        "Prepare next-stroke settings on the guarded Paint target, embedding a missing alpha once.",
        false,
        vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            ("id", string(), true),
            ("root", string(), false),
            (
                "preset_sha256",
                json!({"type":"string","minLength":64,"maxLength":64}),
                true,
            ),
            (
                "expected_tool_generation",
                json!({"type":"integer","minimum":1}),
                true,
            ),
        ],
    );
    for (method, description) in [
        (
            "library.list",
            "Inspect live reusable-asset packs and inventory validation errors.",
        ),
        (
            "library.search",
            "Search live asset metadata; inspect previews before judging artistic fit.",
        ),
        (
            "library.get",
            "Inspect one qualified reusable-asset ID and its working/preview paths.",
        ),
    ] {
        let mut fields = vec![("root", string(), false)];
        if method == "library.get" {
            fields.push(("id", string(), true));
        } else {
            fields.extend([("kind", string(), false), ("pack", string(), false)]);
            if method == "library.search" {
                fields.extend([
                    ("query", string(), false),
                    ("offset", json!({"type":"integer","minimum":0}), false),
                    (
                        "limit",
                        json!({"type":"integer","minimum":1,"maximum":1000}),
                        false,
                    ),
                ]);
            }
        }
        add(method, description, true, fields);
    }
    add(
        "library.import",
        "Embed a selected catalogued image as an undoable resource; other asset kinds require their own import workflows.",
        false,
        vec![("id", string(), true), ("root", string(), false)],
    );
    add(
        "project.get",
        "Inspect the current project identity, revision and editable layer summary.",
        true,
        vec![],
    );
    add(
        "render.status",
        "Inspect accepted and evaluated material revisions.",
        true,
        vec![],
    );
    add(
        "job.status",
        "Inspect a submitted capture or export job.",
        true,
        vec![("id", identity(), true)],
    );
    add(
        "capabilities.get",
        "Inspect command schemas, material channels, GPU capabilities and limits.",
        true,
        vec![],
    );
    add(
        "capabilities.find",
        "Find applicable command names from an artist task or search phrase.",
        true,
        vec![("query", json!({"type":"string","minLength":1,"maxLength":256}), true)],
    );
    add(
        "capabilities.explain",
        "Read a compact command contract or inspect one field or example.",
        true,
        vec![
            ("command", json!({"type":"string","minLength":1,"maxLength":256}), true),
            ("field", json!({"type":"string","minLength":1,"maxLength":256}), false),
            ("example", json!({"type":"string","minLength":1,"maxLength":256}), false),
        ],
    );
    add(
        "capabilities.schema",
        "Read the precise parameter schema for one command.",
        true,
        vec![("command", string(), true)],
    );
    add(
        "asset.import",
        "Import a UV-ready OBJ or glTF mesh and initialize texture sets.",
        false,
        vec![
            ("path", string(), true),
            ("resolution", resolution.clone(), false),
        ],
    );
    add(
        "asset.mesh",
        "Inspect mesh identity, parts, material assignments and bounds.",
        true,
        vec![],
    );
    add(
        "asset.sample",
        "Sample evaluated channels at a UV location.",
        true,
        vec![
            ("texture_set_id", identity(), true),
            ("uv", vector(2), true),
        ],
    );
    add(
        "asset.diagnostics",
        "Inspect sampled UV coverage/overlap and material channel ranges.",
        true,
        vec![],
    );
    add(
        "asset.pick_view",
        "Resolve a capture pixel through its exact camera.",
        true,
        vec![
            ("camera", camera.clone(), true),
            ("pixel", vector(2), true),
            ("size", resolution.clone(), true),
        ],
    );
    add(
        "asset.capture",
        "Publish matched mesh observation views from the current evaluated revision.",
        false,
        vec![
            ("path", string(), true),
            ("size", resolution.clone(), false),
            (
                "views",
                json!({"type":"array","minItems":1,"maxItems":16,"items":{"type":"object","required":["name","settings"],"additionalProperties":false,"properties":{"name":{"type":"string","minLength":1,"maxLength":64,"pattern":"^[A-Za-z0-9_-]+$"},"settings":view}}}),
                false,
            ),
        ],
    );
    add(
        "asset.pick",
        "Resolve a world-space ray to triangle, barycentrics and UV.",
        true,
        vec![("origin", vector(3), true), ("direction", vector(3), true)],
    );
    add(
        "asset.surface",
        "Resolve a bound triangle and barycentric coordinates.",
        true,
        vec![
            ("mesh_hash", string(), true),
            ("triangle", json!({"type":"integer","minimum":0}), true),
            ("barycentric", vector(3), true),
        ],
    );
    for (method, description, read_only, fields) in resources::commands()
        .into_iter()
        .chain(effects::commands())
        .chain(mesh_maps::commands())
    {
        add(method, description, read_only, fields);
    }
    add(
        "asset.image.import",
        "Embed a workspace image and retain supplied provenance.",
        false,
        vec![("path", string(), true), ("provenance", string(), false)],
    );
    add(
        "asset.layers",
        "Inspect one texture set's layer stack without embedded strokes.",
        true,
        vec![("texture_set_id", identity(), true)],
    );
    add(
        "asset.layer.add",
        "Add an editable material effect to a texture set.",
        false,
        vec![
            ("texture_set_id", identity(), true),
            ("name", string(), true),
            ("operation", reference("operation"), true),
            ("channels", reference("channels"), false),
            ("parent", json!({"type":["integer","null"]}), false),
        ],
    );
    add(
        "asset.layer.update",
        "Configure a selected layer atomically.",
        false,
        vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            ("name", string(), false),
            ("enabled", json!({"type":"boolean"}), false),
            (
                "opacity",
                json!({"type":"number","format":"float","minimum":0,"maximum":1}),
                false,
            ),
            ("blend", reference("blend_mode"), false),
            ("channel_mixing", reference("channel_mixing"), false),
            ("parent", json!({"type":["integer","null"]}), false),
            ("channels", reference("channels"), false),
            ("operation", reference("operation"), false),
            ("mask", reference("mask"), false),
        ],
    );
    add(
        "asset.layer.convert_to_paint",
        "Convert a UV Projection to Paint at the texture set's authored resolution.",
        false,
        vec![
            ("session_id", string(), true),
            ("request_id", json!({"type":"string","minLength":1,"maxLength":128}), true),
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
        ],
    );
    add(
        "asset.layer.mask.update",
        "Update mask selection, image or inversion while preserving all saved strokes.",
        false,
        vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            (
                "selection",
                json!({"type":["integer","null"],"minimum":1}),
                false,
            ),
            (
                "image",
                json!({"type":["string","null"],"minLength":64,"maxLength":64,"pattern":"^[0-9a-f]{64}$"}),
                false,
            ),
            ("inverted", json!({"type":"boolean"}), false),
        ],
    );
    for (method, description) in [
        ("asset.layer.remove", "Remove a layer and its descendants."),
        (
            "asset.layer.duplicate",
            "Duplicate a layer subtree with new identities.",
        ),
        (
            "asset.layer.move",
            "Move a layer to a bottom-to-top stack index.",
        ),
    ] {
        let mut fields = vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
        ];
        if method == "asset.layer.move" {
            fields.push(("destination", json!({"type":"integer","minimum":0}), true));
        }
        add(method, description, false, fields);
    }
    add(
        "asset.resolution",
        "Change authoring resolution and replay recorded strokes.",
        false,
        vec![
            ("texture_set_id", identity(), true),
            ("resolution", resolution.clone(), true),
        ],
    );
    add(
        "paint.projector.set",
        "Configure the target-local next-stroke camera stencil/projector. Does not rewrite marks or portable brush presets.",
        false,
        vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            ("expected_tool_generation", identity(), true),
            ("settings", projector_settings_schema(), true),
        ],
    );
    add(
        "paint.exclusion.set",
        "Exclude mesh parts and/or a named face selection from future marks, independently of the quick mask. Empty parts and omitted/null selection restore painting.",
        false,
        vec![
            (
                "texture_set_id",
                json!({"type":"integer","minimum":1}),
                true,
            ),
            ("layer_id", json!({"type":"integer","minimum":1}), true),
            (
                "expected_tool_generation",
                json!({"type":"integer","minimum":0}),
                true,
            ),
            (
                "parts",
                json!({"type":"array","maxItems":4096,"items":{"type":"integer","minimum":0}}),
                true,
            ),
            (
                "selection_id",
                json!({"type":["integer","null"],"minimum":1}),
                false,
            ),
        ],
    );
    add(
        "paint.quick_mask.set",
        "Configure a target-local temporary quick mask. Accepted marks retain their own protection; explicit strokes supply their protection snapshot.",
        false,
        vec![
            (
                "texture_set_id",
                json!({"type":"integer","minimum":1}),
                true,
            ),
            ("layer_id", json!({"type":"integer","minimum":1}), true),
            (
                "expected_tool_generation",
                json!({"type":"integer","minimum":0}),
                true,
            ),
            ("settings", protection::quick_mask_input_schema(), true),
        ],
    );
    add(
        "paint.sampling.set",
        "Configure target-local blur/smudge controls without rewriting existing strokes.",
        false,
        vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            ("expected_tool_generation", identity(), true),
            ("settings", sampling::settings_schema(), true),
        ],
    );
    add(
        "paint.tool.get",
        "Inspect transient next-stroke settings on an explicit Paint layer.",
        true,
        vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
        ],
    );
    add(
        "paint.stroke",
        "Commit one UV or mesh-bound stroke as one undoable edit.",
        false,
        vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            ("stroke", reference("stroke"), true),
            ("protection_settings", protection::settings_schema(), false),
            ("mask", json!({"type":"boolean"}), false),
        ],
    );
    add(
        "paint.stroke_file",
        "Commit a stroke from a bounded workspace JSON file.",
        false,
        vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            ("path", string(), true),
            ("protection_settings", protection::settings_schema(), false),
            ("prepare", json!({"type":"boolean"}), false),
            (
                "stroke_sha256",
                json!({"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9a-f]{64}$"}),
                false,
            ),
            ("mask", json!({"type":"boolean"}), false),
        ],
    );
    add(
        "paint.strokes",
        "Read a bounded full or summary page of strokes with typed SHA-256 digests.",
        true,
        vec![
            ("mask", json!({"type":"boolean"}), false),
            ("summary_only", json!({"type":"boolean"}), false),
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            ("offset", json!({"type":"integer","minimum":0}), false),
            (
                "limit",
                json!({"type":"integer","minimum":0,"maximum":128}),
                false,
            ),
        ],
    );
    add(
        "paint.remove_stroke",
        "Remove one recorded stroke from a paint layer.",
        false,
        vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            ("index", json!({"type":"integer","minimum":0}), true),
        ],
    );
    add(
        "selection.create",
        "Create a mesh-bound named face, part, assignment, UV-island, screen-area or source-polygon loop selection.",
        false,
        vec![
            ("name", string(), true),
            ("mesh_hash", string(), true),
            ("screen", screen_selection, false),
            (
                "polygon_loop",
                json!({"type":"object","additionalProperties":false,"properties":{
                "triangle":{"type":"integer","minimum":0,"description":"Current mesh triangle inside a source quad. Omit only with a visible one-pixel screen seed."},
                "direction":{"type":"integer","enum":[0,1],"default":0,"description":"Opposite source-quad edge pair: 0/2 or 1/3. Both sides of the seed are traversed."}},
                "description":"Requires retained source polygon topology. Stops at boundaries/non-quads and rejects ambiguous non-manifold edges."}),
                false,
            ),
            (
                "triangles",
                json!({"type":"array","items":{"type":"integer","minimum":0}}),
                false,
            ),
            (
                "kind",
                json!({"enum":["part","material","uv_island"]}),
                false,
            ),
            ("target", json!({"type":"integer","minimum":0}), false),
            (
                "targets",
                json!({"type":"array","minItems":1,"maxItems":4096,"items":{"type":"integer","minimum":0}}),
                false,
            ),
        ],
    );
    add(
        "selection.list",
        "List mesh-bound selections.",
        true,
        vec![],
    );
    add(
        "selection.split",
        "Split a named polygroup along mesh edges or a captured curve. Retain its ID on the larger side.",
        false,
        vec![
            ("selection_id", identity(), true),
            ("mesh_hash", string(), true),
            ("name", string(), true),
            ("path", json!({"oneOf":[
                {"type":"object","required":["type","edges"],"additionalProperties":false,"properties":{
                    "type":{"const":"edges"},
                    "edges":{"type":"array","minItems":1,"maxItems":256,"items":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":0}}}
                }},
                {"type":"object","required":["type","view"],"additionalProperties":false,"properties":{
                    "type":{"enum":["curve","pick_edges"]},
                    "view":{"type":"object","required":["camera","viewport","points"],"additionalProperties":false,"properties":{
                        "camera":camera,
                        "viewport":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":1,"maximum":4096}},
                        "points":{"type":"array","minItems":1,"maxItems":256,"items":vector(2)},
                        "hidden_parts":{"type":"array","maxItems":4096,"items":{"type":"integer","minimum":0}},
                        "hidden_faces":{"type":"array","maxItems":4096,"items":{"type":"integer","minimum":0}}
                    }}
                }}
            ]}), true),
        ],
    );
    add(
        "selection.update",
        "Rename a saved polygroup or replace its triangle membership while preserving its mask bindings.",
        false,
        vec![
            ("selection_id", identity(), true),
            ("name", string(), false),
            ("mesh_hash", string(), false),
            ("triangles", json!({"type":"array","items":{"type":"integer","minimum":0},"minItems":1}), false),
        ],
    );
    add(
        "selection.remove",
        "Remove an unused selection.",
        false,
        vec![("selection_id", identity(), true)],
    );
    add(
        "selection.get",
        "Read a bounded page of saved selection faces; limit 0 returns metadata only.",
        true,
        vec![
            ("selection_id", identity(), true),
            (
                "offset",
                json!({"type":"integer","minimum":0,"maximum":4000000,"default":0}),
                false,
            ),
            (
                "limit",
                json!({"type":"integer","minimum":0,"maximum":4096,"default":128}),
                false,
            ),
        ],
    );
    for (method, description, read_only) in [
        (
            "transaction.apply",
            "Commit a bounded batch of authored commands as one undo entry.",
            false,
        ),
        (
            "transaction.validate",
            "Preflight an authored batch without reserving provisional identities or committing edits.",
            true,
        ),
    ] {
        let mut fields = vec![(
            "commands",
            json!({"type":"array","minItems":1,"maxItems":64,"items":{"type":"object","additionalProperties":false,"required":["method","params"],"properties":{"method":string(),"params":{"type":"object"},"as":{"type":"string","minLength":1,"maxLength":64,"pattern":"^[A-Za-z_][A-Za-z0-9_]*$"}}}}),
            true,
        )];
        if read_only {
            fields.push((
                "expected_revision",
                json!({"type":"integer","minimum":0}),
                true,
            ));
        }
        add(method, description, read_only, fields);
    }
    add("history.undo", "Undo one authored edit.", false, vec![]);
    add("history.redo", "Redo one authored edit.", false, vec![]);
    add(
        "project.open",
        "Open an editable portable project with exclusive writer ownership.",
        false,
        vec![
            ("path", string(), true),
            ("read_only", json!({"type":"boolean"}), false),
        ],
    );
    add(
        "project.save",
        "Save an editable archive to a fresh path or replace this session's owned project.",
        false,
        vec![
            ("path", string(), true),
            ("replace", json!({"type":"boolean"}), false),
        ],
    );
    let mut export_fields = vec![("path", string(), true)];
    export_fields.extend(exporting::fields(resolution.clone()));
    add(
        "asset.export",
        "Publish a revision snapshot with selected maps, templates, codecs and UV padding.",
        false,
        export_fields,
    );
    let mut plan_fields = exporting::fields(resolution);
    plan_fields.extend([
        (
            "expected_revision",
            json!({"type":"integer","minimum":0}),
            true,
        ),
        (
            "offset",
            json!({"type":"integer","minimum":0,"maximum":128}),
            false,
        ),
        (
            "limit",
            json!({"type":"integer","minimum":1,"maximum":16,"default":8}),
            false,
        ),
        (
            "summary_only",
            json!({"type":"boolean","default":true}),
            false,
        ),
    ]);
    add(
        "asset.export.plan",
        "Validate and page the resolved export outputs without GPU work or publication.",
        true,
        plan_fields,
    );
    add(
        "asset.export.template.get",
        "Read and validate a portable output template without editing authored state.",
        true,
        vec![
            ("path", string(), true),
            (
                "expected_revision",
                json!({"type":"integer","minimum":0}),
                false,
            ),
        ],
    );
    add(
        "asset.export.template.save",
        "Write a validated output template to a fresh workspace path; no document/history edit.",
        false,
        vec![
            ("path", string(), true),
            ("template", json!({"$ref":"#/$defs/export_template"}), true),
        ],
    );
    add(
        "job.cancel",
        "Request cancellation before output publication.",
        false,
        vec![("id", identity(), true)],
    );
    if let Some(command) = commands
        .iter_mut()
        .find(|command| command.method == "asset.layer.mask.update")
    {
        command.input["anyOf"] =
            json!([{"required":["selection"]},{"required":["image"]},{"required":["inverted"]}]);
    }
    for command in &mut commands {
        if matches!(
            command.method,
            "asset.export"
                | "asset.export.plan"
                | "asset.export.template.save"
                | "asset.export.template.get"
        ) {
            command.input["$defs"]
                .as_object_mut()
                .unwrap()
                .extend(exporting::definitions().as_object().unwrap().clone());
        }
    }
    commands
}

pub fn inspection() -> Value {
    Value::Object(
        definitions()
            .iter()
            .map(|schema| (schema.method.into(), schema.describe()))
            .collect(),
    )
}
mod procedural;
mod projector;
mod protection;
mod sampling;
pub(crate) use projector::settings_schema as projector_settings_schema;
pub(crate) use protection::settings_schema as quick_mask_settings_schema;
pub(crate) use sampling::settings_schema as sampling_settings_schema;

mod exporting;
mod selection;
