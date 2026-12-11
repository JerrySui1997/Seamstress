use serde_json::{Value, json};
pub(crate) fn settings_schema() -> Value {
    json!({"type":"object","additionalProperties":false,"properties":{
        "blur_radius_texels":{"type":"number","minimum":0.25,"maximum":64,"default":4,"x-unit":"reference_texels"},
        "smudge_pull":{"type":"number","minimum":0,"maximum":1,"default":0.5}}})
}
fn sampling_schema() -> Value {
    let channels = crate::asset::Channel::ALL.map(|c| c.key());
    let hash = json!({"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9a-f]{64}$"});
    json!({"type":"object","additionalProperties":false,"properties":{
        "knots":{"type":"array","maxItems":4096,"items":{"type":"array","minItems":4,"maxItems":4,"items":{"type":"number"}}},
        "settings":settings_schema(),
        "capture":{"type":"object","additionalProperties":false,
            "required":["mesh_hash","texture_set_id","layer_id","source_revision","resolution","rect","images"],"properties":{
                "mesh_hash":hash,"texture_set_id":{"type":"integer","minimum":1},"layer_id":{"type":"integer","minimum":1},"source_revision":{"type":"integer","minimum":0},
                "resolution":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":1,"maximum":8192}},
                "rect":{"type":"array","minItems":4,"maxItems":4,"items":{"type":"integer","minimum":0,"maximum":8192}},
                "images":{"type":"object","minProperties":1,"maxProperties":8,"propertyNames":{"enum":channels},"additionalProperties":hash}}}}})
}
pub(super) fn extend(strokes: &mut Value, requests: &mut Value) {
    for schema in [strokes, requests] {
        for variant in schema["oneOf"].as_array_mut().unwrap() {
            variant["properties"]["mode"] =
                json!({"enum":["paint","erase","clone","clone_below","smudge","blur"]});
            variant["properties"]["sampling"] = sampling_schema();
        }
    }
}
