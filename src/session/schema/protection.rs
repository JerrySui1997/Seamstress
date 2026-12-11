use serde_json::{Value, json};
pub(crate) fn settings_schema() -> Value {
    json!({"type":"object","additionalProperties":false,"properties":{
        "enabled":{"type":"boolean","default":false},
        "selection":{"type":["integer","null"],"minimum":1},
        "image":{"type":["string","null"],"minLength":1,"maxLength":64},"inverted":{"type":"boolean","default":false},
        "excluded_selection":{"type":["integer","null"],"minimum":1},
        "excluded_parts":{"type":"array","maxItems":4096,"items":{"type":"integer","minimum":0},"default":[]}}})
}
pub(crate) fn quick_mask_input_schema() -> Value {
    let mut schema = settings_schema();
    schema["properties"]
        .as_object_mut()
        .unwrap()
        .remove("excluded_selection");
    schema["properties"]
        .as_object_mut()
        .unwrap()
        .remove("excluded_parts");
    schema
}
pub(super) fn extend(strokes: &mut Value) {
    for variant in strokes["oneOf"].as_array_mut().unwrap() {
        variant["properties"]["protection"] = json!({"type":"object","additionalProperties":false,
            "required":["mesh_hash","triangles","image","inverted"],"properties":{
            "mesh_hash":{"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9a-f]{64}$"},
            "triangles":{"type":["array","null"],"maxItems":4000000,"uniqueItems":true,"items":{"type":"integer","minimum":0}},
            "image":{"type":["string","null"],"minLength":1,"maxLength":64},"inverted":{"type":"boolean"},
            "excluded_parts":{"type":"array","maxItems":4096,"items":{"type":"integer","minimum":0}},
            "excluded_faces":{"type":"array","maxItems":4000000,"items":{"type":"integer","minimum":0}}}});
    }
}
