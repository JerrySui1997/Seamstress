//! Owned mask/content effect contracts shared by the existing transports.
use super::*;
type Fields = Vec<(&'static str, Value, bool)>;

pub(super) fn definitions() -> Value {
    let mut range = vector(2);
    range["items"]["minimum"] = json!(-1e6);
    range["items"]["maximum"] = json!(1e6);
    range["default"] = json!([0, 1]);
    range["x-unit"] = json!("linear_channel_value");
    let mut knot = range.clone();
    knot.as_object_mut().unwrap().remove("default");
    let channels = json!({"type":"array","minItems":1,"maxItems":8,"uniqueItems":true,
        "items":{"enum":crate::asset::Channel::ALL.map(|channel|channel.key())},"default":["base_color"],
        "description":"Content channels; mask effects operate on scalar coverage. Tone filters do not modify normal vectors."});
    let weight = json!({"type":"number","minimum":0,"maximum":1,"default":1});
    let sensitivity = json!({"type":"number","minimum":0,"maximum":1000,"default":1,"x-unit":"inverse_dimensionless_curvature"});
    let threshold = json!({"type":"number","minimum":0,"maximum":1,"default":0.05});
    let softness = json!({"type":"number","exclusiveMinimum":0,"maximum":2,"default":0.25});
    let breakup = reference("mesh_generator_breakup");
    json!({
        "mesh_generator_breakup":{"type":"object","additionalProperties":false,"properties":{
            "amount":{"type":"number","minimum":0,"maximum":1,"default":0,"description":"Optional coherent object-space modulation; only reduces the structural mask. Zero requires no position map solely for noise."},
            "frequency":{"type":"number","minimum":0.25,"maximum":256,"default":8,"x-unit":"cells_per_longest_object_extent"},
            "seed":{"type":"integer","minimum":0,"maximum":u32::MAX,"default":0}
        }},
        "mesh_generator":{"description":"Scalar mask from current destination mesh-map providers. Missing/stale required roles reject atomically. Only active weighted terms require maps; presets retain semantic requirements, never source map bindings.","oneOf":[
            {"type":"object","additionalProperties":false,"required":["kind"],"properties":{
                "kind":{"const":"cavity_dirt"},"ao_weight":weight,"curvature_weight":{"type":"number","minimum":0,"maximum":1,"default":0},
                "curvature_sensitivity":sensitivity,"threshold":threshold,"softness":softness,"breakup":breakup
            }},
            {"type":"object","additionalProperties":false,"required":["kind"],"properties":{
                "kind":{"const":"convex_edges"},"sensitivity":sensitivity,"threshold":threshold,"softness":softness,"breakup":breakup
            }},
            {"type":"object","additionalProperties":false,"required":["kind"],"properties":{
                "kind":{"const":"direction"},"direction":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number","minimum":-1e6,"maximum":1e6},"default":[0,1,0],"x-unit":"object_direction","description":"Finite nonzero object-space vector, normalized before comparison."},
                "threshold":{"type":"number","minimum":-1,"maximum":1,"default":0,"x-unit":"normal_direction_dot"},"softness":softness,"breakup":breakup
            }},
            {"type":"object","additionalProperties":false,"required":["kind"],"properties":{
                "kind":{"const":"position"},"axis":{"enum":["x","y","z"],"default":"y"},"mode":{"enum":["above","below","band"],"default":"below"},
                "range":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":0,"maximum":1},"default":[0.15,0.45],"x-unit":"normalized_object_bounds","description":"Start/end increase by at least1e-6; Above/Below transition across this interval, Band feathers outside it."},
                "softness":softness,"breakup":breakup
            }}
        ],"examples":[{"kind":"cavity_dirt"},{"kind":"convex_edges","sensitivity":2,"breakup":{"amount":0.1,"seed":42}},{"kind":"position","axis":"y","mode":"below","range":[0.1,0.3]}]},
        "effect_operation":{"oneOf":[{"type":"object","additionalProperties":false,"required":["type"],"properties":{
            "type":{"const":"sharpen"},"amount":{"type":"number","minimum":0,"maximum":16,"default":1},
            "radius_uv":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":0,"maximum":0.03125},"default":[0.00390625,0.00390625],"x-unit":"texture_uv_radius"}
        }},{"type":"object","additionalProperties":false,"required":["type"],"properties":{
            "type":{"const":"warp"},"displacement_uv":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":0,"maximum":0.03125},"default":[0.00390625,0.00390625],"x-unit":"texture_uv_displacement"},
            "frequency":{"type":"number","minimum":1,"maximum":256,"default":8},"seed":{"type":"integer","minimum":0,"maximum":u32::MAX,"default":0},
            "image":{"anyOf":[{"type":"null"},{"type":"string","pattern":"^[0-9a-f]{64}$"}],"default":null}
        }},{"type":"object","additionalProperties":false,"required":["type"],"properties":{
            "type":{"enum":["blur","dilate","erode"]},"radius_uv":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":0,"maximum":0.03125},"default":[0.00390625,0.00390625],"x-unit":"texture_uv_radius"}
        }},{"type":"object","additionalProperties":false,"required":["type","source"],"properties":{
            "type":{"const":"combine"},"source":{"oneOf":[
                {"type":"object","additionalProperties":false,"required":["type","image"],"properties":{"type":{"const":"image"},"image":{"type":"string","pattern":"^[0-9a-f]{64}$"}}},
                {"type":"object","additionalProperties":false,"required":["type","selection_id"],"properties":{"type":{"const":"selection"},"selection_id":identity()}},
                {"type":"object","additionalProperties":false,"required":["type","generator"],"properties":{"type":{"const":"mesh_generator"},"generator":reference("mesh_generator")}}
            ]},"mode":{"enum":["replace","multiply","add","subtract","minimum","maximum","difference"],"default":"multiply"},
            "inverted":{"type":"boolean","default":false}
        }},{"type":"object","additionalProperties":false,"required":["type"],"properties":{
            "type":{"const":"levels"},"input":range,"output":range,
            "gamma":{"type":"number","format":"float","minimum":0.01,"maximum":100,"default":1,"x-unit":"gamma"}
        }},{"type":"object","additionalProperties":false,"required":["type"],"properties":{
            "type":{"const":"curves"},"points":{"type":"array","minItems":2,"maxItems":16,"items":knot,"default":[[0,0],[1,1]],"description":"Finite coordinates in -1e6..1e6; inputs increase by at least 1e-9. Height coordinates are metres. End values clamp outside the curve."},
            "interpolation":{"enum":["linear","smooth"],"default":"smooth"}
        }},{"type":"object","additionalProperties":false,"required":["type"],"properties":{
            "type":{"const":"contrast"},"contrast":{"type":"number","minimum":0,"maximum":16,"default":1},
            "pivot":{"type":"number","minimum":-1e6,"maximum":1e6,"default":0.5,"x-unit":"linear_channel_value"},
            "brightness":{"type":"number","minimum":-1e6,"maximum":1e6,"default":0,"x-unit":"linear_channel_value"}
        }},{"type":"object","additionalProperties":false,"required":["type"],"properties":{
            "type":{"const":"hsl"},"hue_degrees":{"type":"number","minimum":-180,"maximum":180,"default":0,"x-unit":"degrees"},
            "saturation":{"type":"number","minimum":0,"maximum":4,"default":1},
            "lightness":{"type":"number","minimum":-1,"maximum":1,"default":0}
        }}]},
        "effect":{"type":"object","additionalProperties":false,"required":["id","name","operation"],"properties":{
            "id":identity(),"name":{"type":"string","minLength":1,"maxLength":128},
            "enabled":{"type":"boolean","default":true},
            "opacity":{"type":"number","format":"float","minimum":0,"maximum":1,"default":1},
            "channels":channels,"operation":reference("effect_operation")
        }}
    })
}
pub(super) fn commands() -> Vec<(&'static str, &'static str, bool, Fields)> {
    let mut result = Vec::new();
    for (method, description) in [
        (
            "asset.effect.list",
            "Inspect one layer's ordered mask or content effects.",
        ),
        (
            "asset.effect.add",
            "Append an owned effect and return its stable identity.",
        ),
        (
            "asset.effect.update",
            "Update the explicitly targeted effect; invalid edits reject atomically.",
        ),
        (
            "asset.effect.remove",
            "Remove the targeted effect as one undoable edit.",
        ),
        (
            "asset.effect.move",
            "Move the targeted effect to a zero-based bottom-to-top index.",
        ),
        (
            "asset.effect.duplicate",
            "Duplicate the targeted effect with a fresh identity.",
        ),
    ] {
        let mut fields = vec![
            ("texture_set_id", identity(), true),
            ("layer_id", identity(), true),
            ("scope", json!({"enum":["mask","content"]}), true),
        ];
        if !matches!(method, "asset.effect.list" | "asset.effect.add") {
            fields.push(("effect_id", identity(), true));
        }
        if matches!(method, "asset.effect.add" | "asset.effect.update") {
            let defs = definitions();
            for name in ["name", "enabled", "opacity", "channels"] {
                fields.push((name, defs["effect"]["properties"][name].clone(), false));
            }
            fields.push((
                "operation",
                reference("effect_operation"),
                method == "asset.effect.add",
            ));
        }
        if method == "asset.effect.move" {
            fields.push((
                "destination",
                json!({"type":"integer","minimum":0,"maximum":31}),
                true,
            ));
        }
        result.push((method, description, method == "asset.effect.list", fields));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mesh_generator_discovery_is_reachable_and_rejects_wrong_fields_and_bounds() {
        let schema = crate::session::schema::definitions()
            .iter()
            .find(|schema| schema.method == "asset.effect.add")
            .unwrap()
            .input_schema();
        assert!(schema["$defs"]["mesh_generator"].is_object());
        assert_eq!(
            schema["$defs"]["mesh_generator_breakup"]["properties"]["amount"]["default"],
            0
        );
        let mut params = json!({"expected_revision":0,"texture_set_id":1,"layer_id":2,"scope":"mask","operation":{"type":"combine","source":{"type":"mesh_generator","generator":{"kind":"cavity_dirt"}}}});
        crate::session::schema::validate_parameters("asset.effect.add", &params, false).unwrap();
        for generator in [
            json!({"kind":"cavity_dirt","curvature_weight":2}),
            json!({"kind":"direction","direction":[0,1]}),
            json!({"kind":"convex_edges","softness":0}),
            json!({"kind":"position","wrong":1}),
            json!({"kind":"cavity_dirt","breakup":{"seed":4294967296u64}}),
        ] {
            params["operation"]["source"]["generator"] = generator;
            assert!(
                crate::session::schema::validate_parameters("asset.effect.add", &params, false)
                    .is_err(),
                "{params}"
            );
        }
    }
}
