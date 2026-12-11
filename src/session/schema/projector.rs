use serde_json::{Value, json};
pub(crate) fn settings_schema() -> Value {
    let hash = json!({"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9a-f]{64}$"});
    let channels = crate::asset::Channel::ALL.map(|c| c.key());
    json!({"type":"object","additionalProperties":false,"properties":{
        "enabled":{"type":"boolean","default":false},
        "images":{"type":"object","maxProperties":8,"propertyNames":{"enum":channels},"additionalProperties":hash,"default":{}},
        "stencil":{"oneOf":[{"type":"null"},{"type":"object","additionalProperties":false,"required":["image"],"properties":{
            "image":hash,"channel":{"enum":["luminance","alpha"],"default":"luminance"},
            "inverted":{"type":"boolean","default":false},"opacity":{"type":"number","minimum":0,"maximum":1,"default":1}}}],"default":null},
        "offset":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":-4096,"maximum":4096},"default":[0,0],"x-unit":"captured_viewport_fraction"},
        "scale":{"type":"array","minItems":2,"maxItems":2,"items":{"oneOf":[{"type":"number","minimum":-4096,"maximum":-0.000244140625},{"type":"number","minimum":0.000244140625,"maximum":4096}]},"default":[1,1],"x-unit":"captured_viewport_fraction"},
        "rotation_degrees":{"type":"number","minimum":-360,"maximum":360,"default":0,"x-unit":"degrees"},
        "repeat":{"type":"boolean","default":false},"front_faces_only":{"type":"boolean","default":true},
        "height_scale_metres":{"type":"number","minimum":-1,"maximum":1,"default":0.01,"x-unit":"metres"},
        "height_midpoint":{"type":"number","minimum":0,"maximum":1,"default":0.5}
    }})
}
pub(super) fn extend(strokes: &mut Value, requests: &mut Value, view: &Value) {
    let captured = json!({"type":"object","additionalProperties":false,"required":["mesh_hash","view","settings"],"properties":{
        "mesh_hash":{"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9a-f]{64}$"},"view":view,"settings":settings_schema()}});
    for branch in strokes["oneOf"].as_array_mut().unwrap() {
        branch["properties"]["projector"] = captured.clone();
        branch.as_object_mut().unwrap().entry("allOf").or_insert_with(||json!([]))
            .as_array_mut().unwrap().push(json!({"if":{"required":["projector"]},"then":{"properties":{"evaluator_version":{"const":2}},"required":["evaluator_version"]}}));
    }
    for branch in requests["oneOf"].as_array_mut().unwrap() {
        branch["properties"]["projector"] = captured.clone();
    }
}
