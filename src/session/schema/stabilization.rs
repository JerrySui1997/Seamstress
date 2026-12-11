//! Contextual strict schemas for portable intent, raw input and authoritative dabs.
use super::{string, vector};
use serde_json::{Value, json};

fn object(fields: &[(&str, Value)]) -> Value {
    json!({"type":"object","additionalProperties":false,
        "required":fields.iter().map(|(name,_)|name).collect::<Vec<_>>(),
        "properties":fields.iter().map(|(name,value)|(name.to_string(),value.clone())).collect::<serde_json::Map<_,_>>()})
}
fn records(item: Value) -> Value {
    json!({"type":"array","minItems":1,"maxItems":100000,"items":item})
}
fn distance() -> Value {
    json!({"type":"number","format":"float","minimum":0.25,"maximum":512})
}
fn settings() -> Value {
    object(&[
        ("algorithm", json!({"const":"lazy_mouse_v1"})),
        ("distance", distance()),
        ("finish", json!({"enum":["stop","cursor"]})),
    ])
}
pub(super) fn tool_settings(mut schema: Value) -> Value {
    let enabled = object(&[
        ("algorithm", json!({"const":"lazy_mouse_v1"})),
        ("uv_distance", distance()),
        ("screen_distance", distance()),
        ("finish", json!({"enum":["stop","cursor"]})),
    ]);
    let original = schema["oneOf"].as_array().unwrap().clone();
    for mut branch in original {
        branch["properties"]["stabilization"] = enabled.clone();
        branch["required"]
            .as_array_mut()
            .unwrap()
            .push(json!("stabilization"));
        schema["oneOf"].as_array_mut().unwrap().push(branch);
    }
    schema
}
pub(super) fn extend_strokes(stroke: &mut Value) -> Value {
    let original = stroke["oneOf"].as_array().unwrap().clone();
    let input = records(object(&[
        ("position", vector(2)),
        (
            "pressure",
            json!({"type":"number","format":"float","minimum":0,"maximum":1}),
        ),
    ]));
    let fraction = json!({"type":"number","minimum":0,"maximum":1});
    let index = json!({"type":"integer","minimum":0,"maximum":99999});
    let source = json!({"oneOf":[
        object(&[("type",json!({"const":"initial"})),("index",index.clone())]),
        object(&[("type",json!({"const":"input"})),("segment",index),("fraction",fraction.clone())]),
        object(&[("type",json!({"const":"finish_tail"})),("fraction",fraction)])]});
    let mut resolved_uv = original[0].clone();
    resolved_uv["properties"]["evaluator_version"] = json!({"const":2});
    resolved_uv["properties"]["path"] = object(&[
        ("space", json!({"const":"uv_stabilized"})),
        ("settings", settings()),
        ("input", input.clone()),
        (
            "dabs",
            records(object(&[
                ("point", vector(3)),
                ("direction", vector(2)),
                ("source", source.clone()),
            ])),
        ),
    ]);
    stroke["oneOf"].as_array_mut().unwrap().push(resolved_uv);
    let mut requests = Vec::new();
    let request = |brush: Value, raw: Value| {
        object(&[
            (
                "reference_resolution",
                original[0]["properties"]["reference_resolution"].clone(),
            ),
            ("mode", json!({"enum":["paint","erase","clone"]})),
            ("brush", brush),
            ("clone_offset", vector(2)),
            ("settings", settings()),
            ("input", raw),
        ])
    };
    requests.push(request(
        original[0]["properties"]["brush"].clone(),
        object(&[("space", json!({"const":"uv"})), ("points", input.clone())]),
    ));
    let view = original[1]["properties"]["path"]["oneOf"][2]["properties"]["view"].clone();
    let legacy = &original[0]["properties"]["path"]["oneOf"][3];
    let point = legacy["properties"]["points"]["items"].clone();
    let mut reach = legacy["properties"]["reach"].clone();
    reach["required"] = json!(["same_component", "normal_min_dot", "depth_radius"]);
    for (unit, branch) in original.iter().enumerate() {
        let planes = if unit == 0 { 1 } else { 3 };
        for plane in 0..planes {
            let mut footprint = if unit == 0 {
                object(&[
                    ("type", json!({"const":"legacy"})),
                    (
                        "radius_world",
                        json!({"type":"number","format":"float","exclusiveMinimum":0}),
                    ),
                    ("reach", reach.clone()),
                ])
            } else {
                let frame = &branch["properties"]["path"]["oneOf"][plane];
                object(&[
                    ("type", json!({"const":"explicit"})),
                    ("alignment", frame["properties"]["alignment"].clone()),
                    ("sizing", frame["properties"]["sizing"].clone()),
                    ("reach", reach.clone()),
                ])
            };
            let mut resolved = branch.clone();
            resolved["properties"]["evaluator_version"] = json!({"const":2});
            resolved["properties"]["path"] = object(&[
                ("space", json!({"const":"surface_stabilized"})),
                ("settings", settings()),
                ("mesh_hash", string()),
                ("view", view.clone()),
                ("footprint", footprint.clone()),
                (
                    "spacing_pixels",
                    json!({"type":"number","format":"float","minimum":0.25,"maximum":32768}),
                ),
                ("input", input.clone()),
                (
                    "dabs",
                    records(object(&[
                        ("point", point.clone()),
                        ("pixel", vector(2)),
                        ("direction", vector(3)),
                        ("source", source.clone()),
                        ("component_restart", json!({"type":"boolean"})),
                    ])),
                ),
            ]);
            stroke["oneOf"].as_array_mut().unwrap().push(resolved);
            if unit != 0 {
                footprint["properties"]["alignment"] = object(&[(
                    "type",
                    json!({"const":(["tangent_plane","fixed_plane","camera_plane"][plane])}),
                )]);
            }
            requests.push(request(
                branch["properties"]["brush"].clone(),
                object(&[
                    ("space", json!({"const":"screen"})),
                    ("points", input.clone()),
                    ("mesh_hash", string()),
                    ("view", view.clone()),
                    ("footprint", footprint),
                ]),
            ));
        }
    }
    json!({"oneOf":requests})
}
