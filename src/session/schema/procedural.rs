use serde_json::{Value, json};
fn number(low: f32, high: f32) -> Value {
    json!({"type":"number","format":"float","minimum":low,"maximum":high})
}
fn vector(n: usize, low: f32, high: f32) -> Value {
    json!({"type":"array","minItems":n,"maxItems":n,"items":number(low,high)})
}
fn object(fields: Vec<(&str, Value)>) -> Value {
    let required = fields.iter().map(|(key, _)| *key).collect::<Vec<_>>();
    let properties = fields
        .iter()
        .map(|(key, v)| ((*key).to_owned(), v.clone()))
        .collect::<serde_json::Map<_, _>>();
    json!({"type":"object","additionalProperties":false,"required":required,"properties":properties})
}
fn node(kind: &str, fields: Vec<(&str, Value)>) -> Value {
    let mut fields = fields;
    fields.insert(0, ("type", json!({"const":kind})));
    object(fields)
}
pub(super) fn graph() -> Value {
    let input = json!({"type":"integer","minimum":0,"maximum":31});
    let shape = |field| {
        vec![
            ("center", vector(2, -4., 4.)),
            (field, vector(2, 0.0001, 4.)),
            ("rotation_degrees", number(-360., 360.)),
            ("feather", number(0., 1.)),
        ]
    };
    json!({"type":"object","additionalProperties":false,"required":["version","nodes","output"],"properties":{
    "version":{"const":1},"output":input,"nodes":{"type":"array","minItems":1,"maxItems":32,"items":{"oneOf":[
        node("constant",vec![("value",number(0.,1.))]),node("ellipse",shape("radii")),node("rectangle",shape("half_size")),
        node("stripes",vec![("frequency",number(0.1,256.)),("rotation_degrees",number(-360.,360.)),("phase",number(-4.,4.)),("width",number(0.0001,1.)),("feather",number(0.,1.))]),
        node("noise",vec![("scale",vector(2,0.1,256.)),("seed",json!({"type":"integer","minimum":0,"maximum":4294967295u64})),("octaves",json!({"type":"integer","minimum":1,"maximum":6})),("persistence",number(0.,1.))]),
        node("levels",vec![("input",input.clone()),("low",number(0.,1.)),("high",number(0.,1.)),("invert",json!({"type":"boolean"}))]),
        node("combine",vec![("a",input.clone()),("b",input.clone()),("operation",json!({"enum":["multiply","add","subtract","minimum","maximum","average"]}))])
    ]}}}})
}
pub(super) fn particles() -> Value {
    json!({"type":"object","additionalProperties":false,"properties":{
        "count":{"type":"integer","minimum":1,"maximum":128,"default":32},"steps":{"type":"integer","minimum":1,"maximum":256,"default":60},
        "duration":{"type":"number","format":"float","minimum":0.01,"maximum":10,"default":1,"x-unit":"seconds"},
        "acceleration":vector(3,-100.,100.),"wind":vector(3,-100.,100.),"drag":number(0.,100.),
        "initial_speed":number(0.,100.),"spread_world":number(0.,100.),"radius_world":number(0.000001,100.),
        "fade":number(0.,1.),"boundary":{"enum":["stop","bounce"],"default":"stop"},"restitution":number(0.,1.),"seed":{"type":"integer","minimum":0}
    }})
}
pub(super) fn particle_stroke() -> Value {
    let sample = object(vec![
        ("triangle", json!({"type":"integer","minimum":0})),
        ("barycentric", vector(3, 0., 1.)),
        ("pressure", number(0., 1.)),
    ]);
    let mut schema = object(vec![
        ("settings", json!({"$ref":"#/$defs/particle_settings"})),
        (
            "capture",
            json!({"oneOf":[{"type":"null"},object(vec![
            ("mesh_hash",json!({"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9a-f]{64}$"})),
            ("texture_set_id",json!({"type":"integer","minimum":1})),("dabs",json!({"type":"array","minItems":1,"maxItems":32896,"items":object(vec![
                ("point",sample),("direction",vector(3,-10000.,10000.)),("particle",json!({"type":"integer","minimum":0,"maximum":127})),("age",number(0.,10.))
            ])}))])]}),
        ),
    ]);
    schema["required"] = json!(["settings"]);
    schema
}
pub(super) fn extend(stroke: &mut Value, requests: &mut Value) {
    for schema in [stroke, requests] {
        for variant in schema["oneOf"].as_array_mut().unwrap() {
            variant["properties"]["brush"]["properties"]["procedural_alpha"] =
                json!({"oneOf":[{"type":"null"},{"$ref":"#/$defs/procedural_alpha"}]});
            variant["properties"]["particles"] = json!({"$ref":"#/$defs/particle_stroke"});
        }
    }
}
pub(super) fn tool(mut schema: Value) -> Value {
    for variant in schema["oneOf"].as_array_mut().unwrap() {
        variant["properties"]["particles"] =
            json!({"oneOf":[{"type":"null"},{"$ref":"#/$defs/particle_settings"}]});
    }
    schema
}
