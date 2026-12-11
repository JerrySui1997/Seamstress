use serde_json::{Value, json};
use texture_workshop::{
    asset::{AssetProject, mesh},
    document::Document,
    session::{EditorSession, schema::validate_parameters},
};

fn session() -> EditorSession {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "triangle",
    )
    .unwrap();
    let mut document = Document::default();
    document
        .set_asset(AssetProject::new(mesh, [64, 64]).unwrap())
        .unwrap();
    EditorSession::new(document)
}

fn add(alias: &str) -> Value {
    json!({"as":alias,"method":"asset.layer.add","params":{"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}})
}

fn batch() -> Value {
    json!({"expected_revision":0,"commands":[add("paint"),
        {"as":"copy","method":"asset.layer.duplicate","params":{"texture_set_id":{"$ref":"paint.texture_set_id"},"layer_id":{"$ref":"paint.selected_layer"}}},
        {"method":"asset.layer.update","params":{"texture_set_id":1,"layer_id":{"$ref":"copy.selected_layer"},"name":"Copied paint"}}
    ]})
}

#[test]
fn backward_aliases_commit_once_and_undo_together() {
    let mut session = session();
    let before = session.document.clone();
    let root = std::env::current_dir().unwrap();
    let result = session
        .command("transaction.apply", batch(), &root)
        .unwrap();
    assert_eq!(result["revision"], 1);
    assert_eq!(result["results"][0]["selected_layer"], before.next_id);
    assert_eq!(result["results"][1]["selected_layer"], before.next_id + 1);
    assert_eq!(
        session.asset().unwrap().texture_sets[0].layers[1].name,
        "Copied paint"
    );
    assert_eq!(session.history.counts(), (1, 0));
    session.undo(1).unwrap();
    assert_eq!(session.document, before);
}

#[test]
fn preflight_runs_domain_validation_without_reserving_ids_or_history() {
    let mut session = session();
    let root = std::env::current_dir().unwrap();
    let before = session.document.clone();
    let result = session
        .command("transaction.validate", batch(), &root)
        .unwrap();
    assert_eq!(result["valid"], true);
    assert_eq!(result["revision"], 0);
    for member in result["results"].as_array().unwrap() {
        assert_eq!(member["provisional"], true);
    }
    assert_eq!(session.document, before);
    assert_eq!(session.revision, 0);
    assert_eq!(session.history.counts(), (0, 0));
    let added = session.command("asset.layer.add", json!({"expected_revision":0,"texture_set_id":1,"name":"Other","operation":{"type":"fill"}}), &root).unwrap();
    assert_eq!(
        added["selected_layer"],
        result["results"][0]["selected_layer"]
    );
    assert!(
        session
            .command("transaction.validate", batch(), &root)
            .is_err()
    );
}

#[test]
fn invalid_aliases_and_domain_errors_are_atomic_for_apply_and_preflight() {
    let root = std::env::current_dir().unwrap();
    let update = |reference: Value| json!({"method":"asset.layer.update","params":{"texture_set_id":1,"layer_id":reference,"name":"Changed"}});
    let cases = vec![
        vec![add("same"), add("same")],
        vec![update(json!({"$ref":"later.selected_layer"})), add("later")],
        vec![
            add("paint"),
            update(json!({"$ref":"unknown.selected_layer"})),
        ],
        vec![add("paint"), update(json!({"$ref":"paint.missing"}))],
        vec![add("paint"), update(json!({"$ref":"paint"}))],
        vec![
            add("paint"),
            update(json!({"$ref":"paint..selected_layer"})),
        ],
        vec![
            add("paint"),
            update(json!({"$ref":"paint.selected_layer","extra":1})),
        ],
        vec![add("paint"), update(json!({"$ref":2}))],
        vec![add("bad.alias")],
        vec![add("")],
        vec![
            add("paint"),
            json!({"method":"asset.layer.add","params":{"texture_set_id":1,"name":{"$ref":"paint.selected_layer"},"operation":{"type":"fill"}}}),
        ],
        vec![
            add("paint"),
            json!({"method":"asset.layer.update","params":{"texture_set_id":1,"layer_id":{"$ref":"paint.selected_layer"},"parent":{"$ref":"paint.selected_layer"}}}),
        ],
        vec![
            add("paint"),
            json!({"method":"project.save","params":{"path":"should-not-exist.twproj"}}),
        ],
        vec![
            add("paint"),
            json!({"method":"asset.export","params":{"path":"should-not-exist"}}),
        ],
    ];
    for method in ["transaction.apply", "transaction.validate"] {
        for commands in &cases {
            let mut session = session();
            let before = session.document.clone();
            assert!(
                session
                    .command(
                        method,
                        json!({"expected_revision":0,"commands":commands}),
                        &root
                    )
                    .is_err(),
                "{method}: {commands:?}"
            );
            assert_eq!(session.document, before);
            assert_eq!(session.revision, 0);
            assert_eq!(session.history.counts(), (0, 0));
        }
    }
}

#[test]
fn preflight_preserves_guards_and_is_discoverable() {
    let root = std::env::current_dir().unwrap();
    let mut session = session();
    let capabilities = session
        .command("capabilities.get", json!({}), &root)
        .unwrap();
    assert!(
        capabilities["methods"]
            .as_array()
            .unwrap()
            .contains(&json!("transaction.validate"))
    );
    session.read_only = true;
    assert!(
        session
            .command("transaction.validate", batch(), &root)
            .is_err()
    );
    session.read_only = false;
    for commands in [
        json!([]),
        json!((0..65).map(|_| add("x")).collect::<Vec<_>>()),
    ] {
        assert!(
            session
                .command(
                    "transaction.validate",
                    json!({"expected_revision":0,"commands":commands}),
                    &root
                )
                .is_err()
        );
    }
    let mut input = batch();
    input["session_id"] = json!("different session");
    assert!(
        session
            .command("transaction.validate", input, &root)
            .is_err()
    );
}

#[test]
fn nested_typos_and_published_bounds_are_rejected_before_execution() {
    let base = json!({"expected_revision":0,"texture_set_id":1,"layer_id":1,"stroke":{"evaluator_version":1,"reference_resolution":[64,64],"mode":"paint","brush":texture_workshop::asset::Brush::default(),"path":{"space":"uv","points":[[0.5,0.5,1]]}}});
    for (pointer, value) in [
        ("/stroke/brush/opactiy", json!(0.5)),
        ("/stroke/path/pointz", json!([])),
        ("/stroke/unknown", json!(true)),
        ("/stroke/brush/opacity", json!(1.1)),
        ("/stroke/brush/radius", json!(0)),
        ("/stroke/brush/channels/typo", json!([1, 1, 1, 1])),
        ("/stroke/brush/channels/base_color", json!([1, 1, 1])),
        ("/stroke/path/points", json!([])),
        ("/stroke/path/points", json!([[0.5, 0.5, 1, 2]])),
    ] {
        let mut input = base.clone();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        input.pointer_mut(parent).unwrap()[key] = value;
        assert!(
            validate_parameters("paint.stroke", &input, false).is_err(),
            "{pointer}: {input}"
        );
    }
    for (method, input) in [
        (
            "asset.layer.add",
            json!({"expected_revision":0,"texture_set_id":1,"name":"Fill","operation":{"type":"fill","typo":0}}),
        ),
        (
            "asset.layer.update",
            json!({"expected_revision":0,"texture_set_id":1,"layer_id":1,"mask":{"invert":true}}),
        ),
        (
            "asset.layer.update",
            json!({"expected_revision":0,"texture_set_id":1,"layer_id":1,"opacity":-0.1}),
        ),
        (
            "transaction.apply",
            json!({"expected_revision":0,"commands":[{"method":"asset.layer.add","paramz":{}}]}),
        ),
        (
            "transaction.apply",
            json!({"expected_revision":0,"commands":[{"method":"asset.layer.add","params":{},"typo":1}]}),
        ),
        (
            "asset.layer.add",
            json!({"expected_revision":0,"texture_set_id":1,"name":"Projection","operation":{"type":"projection","images":{}}}),
        ),
    ] {
        assert!(
            validate_parameters(method, &input, false).is_err(),
            "{method}: {input}"
        );
    }
    validate_parameters("paint.stroke", &base, false).unwrap();
    validate_parameters("asset.layer.add", &json!({"expected_revision":0,"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}), false).unwrap();
}

#[test]
fn stroke_file_cannot_discard_unknown_fields_before_validation() {
    let mut session = session();
    let root = std::env::temp_dir().join(format!("tw-stroke-validation-{}", session.session_id));
    std::fs::create_dir(&root).unwrap();
    let added = session.command("asset.layer.add", json!({"expected_revision":0,"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}), &root).unwrap();
    let mut brush = serde_json::to_value(texture_workshop::asset::Brush::default()).unwrap();
    brush["opactiy"] = json!(0.1);
    std::fs::write(root.join("stroke.json"), serde_json::to_vec(&json!({"evaluator_version":1,"reference_resolution":[64,64],"mode":"paint","brush":brush,"path":{"space":"uv","points":[[0.5,0.5,1]]}})).unwrap()).unwrap();
    let before = session.document.clone();
    let result = session.command("paint.stroke_file", json!({"expected_revision":1,"texture_set_id":1,"layer_id":added["selected_layer"],"path":"stroke.json"}), &root);
    std::fs::remove_file(root.join("stroke.json")).unwrap();
    std::fs::remove_dir(&root).unwrap();
    assert!(result.is_err());
    assert_eq!(session.document, before);
    assert_eq!(session.revision, 1);
    assert_eq!(session.history.counts(), (1, 0));
}

#[test]
fn preflight_and_apply_both_reject_revision_exhaustion() {
    let root = std::env::current_dir().unwrap();
    for method in ["transaction.validate", "transaction.apply"] {
        let mut session = session();
        session.revision = u64::MAX;
        let before = session.document.clone();
        let mut input = batch();
        input["expected_revision"] = json!(u64::MAX);
        assert!(session.command(method, input, &root).is_err(), "{method}");
        assert_eq!(session.document, before);
        assert_eq!(session.revision, u64::MAX);
        assert_eq!(session.history.counts(), (0, 0));
    }
}

#[test]
fn native_brush_boundaries_survive_json_dispatch_and_bad_values_leave_state_unchanged() {
    use texture_workshop::asset::{Brush, MaterialOperation};
    let mut session = session();
    let root = std::env::current_dir().unwrap();
    let layer = session.command("asset.layer.add", json!({"expected_revision":0,"texture_set_id":1,"name":"Native paint","operation":{"type":"paint"}}), &root).unwrap()["selected_layer"].clone();
    // Real f32 fields use the same json! serialization as native stroke dispatch.
    // Include every bounded Brush field, at both supported endpoints.
    for brush in [
        Brush {
            radius: 0.01_f32,
            spacing: 0.01_f32,
            hardness: 0.0,
            opacity: 0.0,
            flow: 0.0,
            size_jitter: 0.0,
            angle_jitter: 0.0,
            ..Brush::default()
        },
        Brush {
            radius: 8192.0,
            spacing: 4.0,
            hardness: 1.0,
            opacity: 1.0,
            flow: 1.0,
            size_jitter: 1.0,
            angle_jitter: 1.0,
            ..Brush::default()
        },
    ] {
        let stroke = json!({"evaluator_version":1,"reference_resolution":[64,64],"mode":"paint","brush":brush,"path":{"space":"uv","points":[[0.5_f32,0.5_f32,1.0_f32]]}});
        let input = json!({"expected_revision":session.revision,"texture_set_id":1,"layer_id":layer,"stroke":stroke});
        validate_parameters("paint.stroke", &input, false).expect("valid native f32 boundary");
        session.command("paint.stroke", input, &root).unwrap();
    }
    let MaterialOperation::Paint { strokes, .. } =
        &session.asset().unwrap().texture_sets[0].layers[0].operation
    else {
        panic!("expected Paint")
    };
    assert_eq!(strokes.len(), 2);
    assert_eq!(strokes[0].brush.radius, 0.01_f32);
    assert_eq!(strokes[0].brush.spacing, 0.01_f32);
    assert_eq!(strokes[1].brush.radius, 8192.0);
    assert_eq!(session.revision, 3);
    assert_eq!(session.history.counts(), (3, 0));

    let before = session.document.clone();
    for (field, value) in [
        ("radius", json!(f32::from_bits(0.01_f32.to_bits() - 1))),
        ("spacing", json!(f32::from_bits(0.01_f32.to_bits() - 1))),
        ("radius", json!(0.009)),
        ("spacing", json!(0.009)),
        ("radius", json!(f32::from_bits(8192.0_f32.to_bits() + 1))),
        ("spacing", json!(f32::from_bits(4.0_f32.to_bits() + 1))),
        ("hardness", json!(-0.01)),
        ("opacity", json!(1.01)),
        ("flow", json!(-0.01)),
        ("size_jitter", json!(1.01)),
        ("angle_jitter", json!(1.01)),
        ("angle", json!(1e100)),
    ] {
        let mut brush = json!(Brush::default());
        brush[field] = value;
        let input = json!({"expected_revision":3,"texture_set_id":1,"layer_id":layer,"stroke":{"evaluator_version":1,"reference_resolution":[64,64],"mode":"paint","brush":brush,"path":{"space":"uv","points":[[0.5,0.5,1]]}}});
        assert!(
            session.command("paint.stroke", input, &root).is_err(),
            "{field}"
        );
        assert_eq!(session.document, before);
        assert_eq!(session.revision, 3);
        assert_eq!(session.history.counts(), (3, 0));
    }
}

#[test]
fn decimal_camera_bounds_follow_native_f32_and_integer_limits_stay_exact() {
    use texture_workshop::asset::render::Camera;
    let camera = Camera {
        eye: [0.0, 0.0, 2.0],
        target: [0.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        vertical_fov_degrees: 45.0,
        near: 0.000001_f32,
        far: 1000000000000.0_f32,
    };
    let input = json!({"camera":camera,"pixel":[0,0],"size":[64,64]});
    validate_parameters("asset.pick_view", &input, false)
        .expect("native decimal camera boundaries");
    let mut below = input.clone();
    below["camera"]["near"] = json!(f32::from_bits(0.000001_f32.to_bits() - 1));
    assert!(validate_parameters("asset.pick_view", &below, false).is_err());
    let mut above = input;
    above["camera"]["far"] = json!(f32::from_bits(1000000000000.0_f32.to_bits() + 1));
    assert!(validate_parameters("asset.pick_view", &above, false).is_err());
    for limit in [json!(0), json!(1001), json!(1000.01), json!(u64::MAX)] {
        assert!(validate_parameters("library.search", &json!({"limit":limit}), false).is_err());
    }
    validate_parameters("library.search", &json!({"limit":1000}), false).unwrap();
}
