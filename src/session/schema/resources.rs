//! Image-update schemas, shared with native/CLI/SDK discovery.
use serde_json::{Value, json};

pub(super) fn source() -> Value {
    let text = json!({"type":"string","minLength":1,"maxLength":4096});
    json!({"oneOf":[
        {"type":"object","additionalProperties":false,"required":["kind","path"],
            "properties":{"kind":{"const":"workspace"},"path":text}},
        {"type":"object","additionalProperties":false,"required":["kind","id"],
            "properties":{"kind":{"const":"library"},"id":text,"root":text}}
    ]})
}

type Fields = Vec<(&'static str, Value, bool)>;
pub(super) fn commands() -> Vec<(&'static str, &'static str, bool, Fields)> {
    let hash = json!({"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9a-f]{64}$"});
    let guarded_read = || {
        vec![
            ("resource", hash.clone(), true),
            (
                "expected_revision",
                json!({"type":"integer","minimum":0}),
                true,
            ),
        ]
    };
    let mut uses = guarded_read();
    uses.extend([
        (
            "offset",
            json!({"type":"integer","minimum":0,"default":0}),
            false,
        ),
        (
            "limit",
            json!({"type":"integer","minimum":0,"maximum":512,"default":128}),
            false,
        ),
    ]);
    let mut check = guarded_read();
    check.push(("source_id", hash.clone(), false));
    let inventory = vec![
        (
            "expected_revision",
            json!({"type":"integer","minimum":0}),
            true,
        ),
        (
            "texture_set_id",
            json!({"type":"integer","minimum":1}),
            false,
        ),
        ("layer_id", json!({"type":"integer","minimum":1}), false),
        (
            "offset",
            json!({"type":"integer","minimum":0,"default":0}),
            false,
        ),
        (
            "limit",
            json!({"type":"integer","minimum":0,"maximum":512,"default":128}),
            false,
        ),
    ];
    let mut commands = vec![
        (
            "asset.resource.list",
            "Page embedded images, optionally restricted to both texture_set_id and layer_id. Names are bounded display labels.",
            true,
            inventory,
        ),
        (
            "asset.resource.uses",
            "Inspect bounded authored image uses across all sets at the guarded revision; limit zero counts only.",
            true,
            uses,
        ),
        (
            "asset.resource.replace",
            "Replace editable bindings to an embedded image as one undoable edit. Captured material samples and converted Paint sources are fixed.",
            false,
            vec![
                ("resource", hash.clone(), true),
                ("replacement", hash.clone(), true),
            ],
        ),
        (
            "asset.resource.source.track",
            "Track a workspace or qualified-library source whose bytes match the embedded image; no pixel change.",
            false,
            vec![("resource", hash.clone(), true), ("source", source(), true)],
        ),
        (
            "asset.resource.source.check",
            "Check tracked source hashes without editing artwork; missing files preserve embedded replay.",
            true,
            check,
        ),
        (
            "asset.resource.source.update",
            "Import a reviewed source and replace editable image bindings as one undoable edit. Reject changed source bytes.",
            false,
            vec![
                ("resource", hash.clone(), true),
                ("source_id", hash.clone(), true),
                ("expected_source_sha256", hash.clone(), true),
            ],
        ),
        (
            "asset.resource.source.remove",
            "Stop tracking one source while retaining its embedded image and artwork.",
            false,
            vec![("resource", hash.clone(), true), ("source_id", hash, true)],
        ),
    ];
    for (_, _, _, fields) in &mut commands {
        fields.extend([
            ("session_id", json!({"type":"string","minLength":1}), true),
            (
                "request_id",
                json!({"type":"string","minLength":1,"maxLength":128}),
                true,
            ),
        ]);
    }
    commands
}

pub(super) fn usage() -> Value {
    let uint = json!({"type":"integer","minimum":0});
    let channel = json!({"enum":["base_color","roughness","metallic","normal","height","occlusion","emission","opacity"]});
    let target = json!({"oneOf":[
        {"type":"object","additionalProperties":false,"required":["kind","effect_id"],
            "properties":{"kind":{"const":"content_effect"},"effect_id":{"type":"integer","minimum":1}}},
        {"type":"object","additionalProperties":false,"required":["kind","effect_id"],
            "properties":{"kind":{"const":"mask_effect"},"effect_id":{"type":"integer","minimum":1}}},
        {"type":"object","additionalProperties":false,"required":["kind","channel"],
            "properties":{"kind":{"const":"projection"},"channel":channel}},
        {"type":"object","additionalProperties":false,"required":["kind","channel"],
            "properties":{"kind":{"const":"paint_base"},"channel":channel}},
        {"type":"object","additionalProperties":false,"required":["kind"],
            "properties":{"kind":{"const":"mask_image"}}},
        {"type":"object","additionalProperties":false,"required":["kind","mask","stroke"],
            "properties":{"kind":{"const":"stroke_alpha"},"mask":{"type":"boolean"},"stroke":uint}},
        {"type":"object","additionalProperties":false,"required":["kind","mask","stroke","channel"],
            "properties":{"kind":{"const":"stroke_projection"},"mask":{"type":"boolean"},"stroke":uint,"channel":channel}},
        {"type":"object","additionalProperties":false,"required":["kind","mask","stroke"],
            "properties":{"kind":{"const":"stroke_stencil"},"mask":{"type":"boolean"},"stroke":uint}},
        {"type":"object","additionalProperties":false,"required":["kind","mask","stroke"],
            "properties":{"kind":{"const":"stroke_protection"},"mask":{"type":"boolean"},"stroke":uint}}
    ]});
    json!({"type":"object","additionalProperties":false,"required":["texture_set_id","layer_id","target"],
        "properties":{"texture_set_id":{"type":"integer","minimum":1},
            "layer_id":{"type":"integer","minimum":1},"target":target}})
}
