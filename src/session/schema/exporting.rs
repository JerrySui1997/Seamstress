//! Shared strict export schemas; component definitions are referenced, not expanded per map.
use serde_json::{Value, json};

pub(super) fn definitions() -> Value {
    let component = json!({"oneOf":[
        {"type":"object","additionalProperties":false,"required":["source","channel"],"properties":{
            "source":{"const":"channel"},"channel":{"enum":crate::asset::Channel::ALL.map(|c|c.key())},
            "component":{"type":"integer","minimum":0,"maximum":3,"default":0},"invert":{"type":"boolean","default":false}}},
        {"type":"object","additionalProperties":false,"required":["source","value"],"properties":{
            "source":{"const":"constant"},"value":{"type":"number","minimum":0,"maximum":1}}},
        {"type":"object","additionalProperties":false,"required":["source"],"properties":{
            "source":{"const":"height"},"invert":{"type":"boolean","default":false}}}
    ]});
    json!({"export_component":component,
        "export_output":{"type":"object","additionalProperties":false,"required":["id","channels"],"properties":{
            "id":key(),"label":{"type":"string","maxLength":128},"semantic":{"enum":["colour","data","normal","height"]},
            "channels":{"type":"array","minItems":1,"maxItems":4,"items":{"$ref":"#/$defs/export_component"}},
            "binding":{"enum":crate::asset::export::OutputMap::ALL.map(|m|m.key())},
            "format":{"enum":["png","tga","tiff","jpeg"]},"bit_depth":{"type":"integer","enum":[8,16]},
            "filename":{"type":"string","minLength":1,"maxLength":512}}},
        "export_template":{"type":"object","additionalProperties":false,"required":["version","filename","outputs"],"properties":{
            "version":{"const":1},"name":{"type":"string","maxLength":128},"filename":{"type":"string","minLength":1,"maxLength":512},
            "outputs":{"type":"array","minItems":1,"maxItems":32,"items":{"$ref":"#/$defs/export_output"}}}}
    })
}

fn key() -> Value {
    json!({"type":"string","minLength":1,"maxLength":64,"pattern":"^[A-Za-z0-9_-]+$"})
}

pub(super) fn fields(resolution: Value) -> Vec<(&'static str, Value, bool)> {
    let maps = json!({"type":"array","minItems":1,"maxItems":32,"uniqueItems":true,"items":key(),
        "description":"Stable output keys from the active template; omission selects all. Without a template the nine standard keys remain available."});
    vec![
        (
            "preset",
            json!({"enum":["standard","unity_urp_lit","unity_urp_unlit"]}),
            false,
        ),
        ("resolution", resolution.clone(), false),
        ("bit_depth", json!({"type":"integer","enum":[8,16]}), false),
        (
            "texture_sets",
            json!({"type":"array","minItems":1,"maxItems":128,"uniqueItems":true,"items":{"type":"integer","minimum":1}}),
            false,
        ),
        ("maps", maps.clone(), false),
        (
            "set_overrides",
            json!({"type":"array","maxItems":128,"items":{"type":"object","additionalProperties":false,"required":["texture_set_id"],"properties":{
            "texture_set_id":{"type":"integer","minimum":1},"resolution":resolution,"bit_depth":{"type":"integer","enum":[8,16]},"maps":maps}}}),
            false,
        ),
        ("template", json!({"$ref":"#/$defs/export_template"}), false),
        (
            "template_file",
            json!({"type":"string","minLength":1,"description":"Workspace-contained JSON template, at most 256 KiB. Mutually exclusive with template."}),
            false,
        ),
        (
            "format",
            json!({"enum":["png","tga","tiff","jpeg","psd"],"default":"png"}),
            false,
        ),
        (
            "jpeg_quality",
            json!({"type":"integer","minimum":1,"maximum":100,"default":95}),
            false,
        ),
        (
            "padding",
            json!({"type":"object","additionalProperties":false,"required":["mode","width"],"properties":{
            "mode":{"enum":["disabled","dilate","infinite"]},"width":{"type":"integer","minimum":0,"maximum":8192,"description":"Export texels. Used by finite dilation; disabled leaves evaluated pixels unchanged."}}}),
            false,
        ),
    ]
}
