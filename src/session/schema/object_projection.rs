//! Object material placement on the existing Projection operation.
use serde_json::{Value, json};

pub(super) fn mapping() -> Value {
    let vector = |items: Value| json!({"type":"array","minItems":3,"maxItems":3,"items":items});
    let transform = json!({"type":"object","additionalProperties":false,"required":["origin","rotation_degrees","tile_size"],"properties":{
        "origin":vector(json!({"type":"number","format":"float"})),
        "rotation_degrees":vector(json!({"type":"number","format":"float"})),
        "tile_size":vector(json!({"type":"number","format":"float","minimum":0.000001}))
    }});
    let height = json!({"type":"object","additionalProperties":false,"properties":{
        "scale_metres":{"type":"number","format":"float","minimum":-10,"maximum":10,"default":0.01},
        "midlevel":{"type":"number","format":"float","minimum":0,"maximum":1,"default":0.5}
    }});
    json!({"description":"Omitted/uv keeps the legacy UV mapping and archive eligibility. Object modes share aligned channel coordinates, object-metre tile sizes, X/Y/Z degree rotations, canonical +Y tangent normals and explicit physical Height conversion. Overlapping UVs cannot store different object-space results in one texel.","oneOf":[
        {"type":"object","additionalProperties":false,"required":["type"],"properties":{"type":{"const":"uv"}}},
        {"type":"object","additionalProperties":false,"required":["type","axis","transform"],"properties":{"type":{"const":"object_planar"},"axis":{"enum":["x","y","z"]},"transform":transform,"height":height}},
        {"type":"object","additionalProperties":false,"required":["type","transform"],"properties":{"type":{"const":"triplanar"},"transform":transform,"blend_sharpness":{"type":"number","format":"float","minimum":1,"maximum":64,"default":4},"height":height}}
    ]})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn object_projection_discovery_accepts_legacy_and_new_modes_but_rejects_invalid_contracts() {
        let schema = crate::session::schema::definitions()
            .iter()
            .find(|s| s.method == "asset.layer.update")
            .unwrap()
            .input_schema();
        let projection = schema["$defs"]["operation"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["properties"]["type"]["const"] == "projection")
            .unwrap();
        assert_eq!(
            projection["properties"]["mapping"]["oneOf"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert!(
            projection["properties"]["mapping"]["oneOf"][1]["required"]
                .as_array()
                .unwrap()
                .contains(&json!("axis"))
        );
        let mut params = json!({"expected_revision":0,"texture_set_id":1,"layer_id":2,"operation":{"type":"projection","images":{"base_color":"embedded"},"offset":[0,0],"scale":[1,1],"rotation":0,"repeat":true}});
        crate::session::schema::validate_parameters("asset.layer.update", &params, false).unwrap();
        let transform =
            json!({"origin":[0,0,0],"rotation_degrees":[0,90,0],"tile_size":[0.1,0.2,0.3]});
        for mapping in [
            json!({"type":"uv"}),
            json!({"type":"object_planar","axis":"x","transform":transform}),
            json!({"type":"triplanar","transform":transform,"height":{"scale_metres":0.001,"midlevel":0.5}}),
        ] {
            params["operation"]["mapping"] = mapping;
            crate::session::schema::validate_parameters("asset.layer.update", &params, false)
                .unwrap();
        }
        for mapping in [
            json!({"type":"uv","transform":transform}),
            json!({"type":"triplanar","transform":transform,"blend_sharpness":0}),
            json!({"type":"triplanar","transform":transform,"height":{"scale_metres":11}}),
        ] {
            params["operation"]["mapping"] = mapping;
            assert!(
                crate::session::schema::validate_parameters("asset.layer.update", &params, false)
                    .is_err(),
                "{params}"
            );
        }
        assert!(
            serde_json::from_value::<crate::asset::object_projection::Mapping>(
                json!({"type":"object_planar","transform":transform})
            )
            .is_err()
        );
    }
}
