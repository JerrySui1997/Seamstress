//! Geometry data providers, independently authored and explicitly targeted.
use serde_json::{Value, json};
pub(super) fn settings() -> Value {
    json!({"type":"object","additionalProperties":false,"properties":{
        "resolution":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":1,"maximum":2048},"default":[1024,1024]},
        "roles":{"type":"array","minItems":1,"maxItems":4,"uniqueItems":true,"items":role()},
        "ao_distance":{"type":"number","format":"float","minimum":0.00001,"maximum":2,"default":0.05,"x-unit":"mesh_diagonal"},
        "ao_samples":{"type":"integer","minimum":8,"maximum":128,"default":32},
        "selection":{"type":["integer","null"],"minimum":1}
    }})
}
fn role() -> Value {
    json!({"type":"string","enum":["ao","curvature","object_normal","position"]})
}
pub(super) fn operation() -> Value {
    json!({"type":"object","additionalProperties":false,"required":["type"],"properties":{"type":{"const":"mesh_maps"},"settings":settings()}})
}
type Fields = Vec<(&'static str, Value, bool)>;
pub(super) fn commands() -> Vec<(&'static str, &'static str, bool, Fields)> {
    let target = || {
        vec![
            ("session_id", json!({"type":"string","minLength":1}), true),
            (
                "request_id",
                json!({"type":"string","minLength":1,"maxLength":128}),
                true,
            ),
            (
                "texture_set_id",
                json!({"type":"integer","minimum":1}),
                true,
            ),
            ("layer_id", json!({"type":"integer","minimum":1}), true),
        ]
    };
    let mut generate = target();
    generate.push(("settings", settings(), false));
    let mut import = target();
    import.extend([
        ("kind",role(),true),("path",json!({"type":"string","minLength":1,"maxLength":4096}),true),
        ("source",json!({"type":"object","additionalProperties":false,"required":["mesh_hash","bounds_min","bounds_max","encoding","curvature_scale"],"properties":{
            "mesh_hash":{"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9a-f]{64}$"},
            "bounds_min":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number","format":"float"}},
            "bounds_max":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number","format":"float"}},
            "encoding":{"type":"string","enum":["canonical","signed","unorm"]},
            "curvature_scale":{"type":"number","format":"float","exclusiveMinimum":0}
        }}),true)
    ]);
    let mut inspect = target();
    inspect.extend([
        ("kind", role(), true),
        ("preview", json!({"type":"boolean","default":true}), false),
        (
            "expected_revision",
            json!({"type":"integer","minimum":0}),
            true,
        ),
    ]);
    vec![
        (
            "asset.mesh_map.generate",
            "Generate selected geometry-map roles from current UV0 on the targeted Mesh maps layer; bounded background preparation, atomic publication and one Undo.",
            false,
            generate,
        ),
        (
            "asset.mesh_map.import",
            "Normalize an explicitly declared geometry map into the same immutable binding as generated maps; Data semantics, mesh/object bounds guarded.",
            false,
            import,
        ),
        (
            "asset.mesh_map.inspect",
            "Inspect the explicit provider instance, even disabled, with data ranges/coverage and an optional bounded128px diagnostic preview. Set preview:false for metadata-only agent responses.",
            true,
            inspect,
        ),
    ]
}
