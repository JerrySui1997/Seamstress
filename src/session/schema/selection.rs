//! Compact screen-region intent shared by ordinary and transactional selection creation.
use serde_json::{Value, json};

pub(super) fn screen(camera: &Value) -> Value {
    let mut camera = camera.clone();
    for field in ["eye", "target", "near", "far"] {
        camera["properties"][field]["x-unit"] = json!("metres");
    }
    camera["properties"]["vertical_fov_degrees"]["x-unit"] = json!("degrees");
    let point = json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","format":"float","minimum":0,"maximum":4096},"x-unit":"logical_viewport_pixels"});
    json!({"type":"object","additionalProperties":false,"required":["camera","viewport","region"],"properties":{
        "camera":camera,"viewport":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":1,"maximum":4096},"x-unit":"logical_viewport_pixels"},
        "region":{"oneOf":[
            {"type":"object","additionalProperties":false,"required":["shape","bounds"],"properties":{"shape":{"const":"rectangle"},"bounds":{"type":"array","minItems":4,"maxItems":4,"items":{"type":"number","format":"float","minimum":0,"maximum":4096},"x-unit":"logical_viewport_pixels","description":"[left, top, right, bottom] pixel edges; right and bottom are exclusive."}}},
            {"type":"object","additionalProperties":false,"required":["shape","points"],"properties":{"shape":{"const":"lasso"},"points":{"type":"array","minItems":3,"maxItems":256,"items":point}}}
        ]},"visible_only":{"type":"boolean","default":true},"respect_opacity":{"type":"boolean","default":true},
        "include_backfaces":{"type":"boolean","default":true},
        "hidden_parts":{"type":"array","maxItems":4096,"items":{"type":"integer","minimum":0}},
        "hidden_faces":{"type":"array","maxItems":4096,"items":{"type":"integer","minimum":0}},
        "materials":{"type":"array","minItems":1,"maxItems":128,"uniqueItems":true,"items":{"type":"integer","minimum":0}}
    },"description":"Captured camera and top-left pixel-edge region. Resolution bounds sampling, not authored maps. Visible-only tests all occluders before optional material filtering; respect_opacity uses the exact authored material."})
}
