use serde_json::{Value, json};
use texture_workshop::{
    asset::{AssetProject, mesh},
    document::Document,
    session::{EditorSession, schema},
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

#[test]
fn resource_contracts_expose_bounded_pages_review_guards_and_transaction_scope() {
    let mut editor = session();
    for method in [
        "asset.resource.list",
        "asset.resource.uses",
        "asset.resource.replace",
        "asset.resource.source.track",
        "asset.resource.source.check",
        "asset.resource.source.update",
        "asset.resource.source.remove",
    ] {
        let described = contract(&mut editor, method);
        assert!(
            described["input_schema"]["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|key| key == "expected_revision")
        );
        assert_eq!(described["availability"]["requires_gpu"], false);
        assert_eq!(
            described["availability"]["transaction_member"],
            matches!(
                method,
                "asset.resource.replace" | "asset.resource.source.remove"
            )
        );
        assert_eq!(
            described["availability"]["allowed_read_only"],
            matches!(
                method,
                "asset.resource.list" | "asset.resource.uses" | "asset.resource.source.check"
            )
        );
        assert!(
            described["examples"][0]["context"]
                .as_str()
                .unwrap()
                .contains("checksum")
        );
    }
    let uses = contract(&mut editor, "asset.resource.uses");
    assert_eq!(uses["input_schema"]["properties"]["limit"]["maximum"], 512);
    let update = contract(&mut editor, "asset.resource.source.update");
    assert!(
        update["input_schema"]["required"]
            .as_array()
            .unwrap()
            .iter()
            .any(|key| key == "expected_source_sha256")
    );
}

fn contract(editor: &mut EditorSession, method: &str) -> Value {
    editor
        .command(
            "capabilities.schema",
            json!({"command":method}),
            std::path::Path::new("."),
        )
        .unwrap()
}

#[test]
fn screen_selection_discovery_exposes_capture_units_example_and_bounded_reads() {
    let mut editor = session();
    let selection = contract(&mut editor, "selection.create");
    assert_eq!(
        selection["input_schema"]["properties"]["screen"]["properties"]["viewport"]["x-unit"],
        "logical_viewport_pixels"
    );
    assert!(
        selection["examples"]
            .as_array()
            .unwrap()
            .iter()
            .any(|example| example["params"]["screen"].is_object())
    );
    assert!(
        selection["availability"]["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|note| note.as_str().unwrap().contains("opacity"))
    );
    let read = contract(&mut editor, "selection.get");
    assert_eq!(read["input_schema"]["properties"]["limit"]["maximum"], 4096);
    assert_eq!(read["availability"]["allowed_read_only"], true);
    assert_eq!(read["availability"]["requires_gpu"], false);
    assert_eq!(read["output_schema_status"], "complete");
}

#[test]
fn discovery_describes_implemented_results_examples_and_availability_without_changing_validation() {
    let mut editor = session();
    let before = editor.document.clone();
    let all = schema::inspection();
    for definition in schema::definitions() {
        let description = contract(&mut editor, definition.method);
        assert_eq!(description, all[definition.method]);
        assert_eq!(description["metadata_version"], 1);
        assert!(matches!(
            description["output_schema_status"].as_str(),
            Some("complete" | "partial" | "undescribed")
        ));
        assert!(description["availability"]["native_project_kinds"].is_array());
        assert!(description["availability"]["unattended_project_kinds"].is_array());
        assert!(
            description["examples"]
                .as_array()
                .is_some_and(|examples| !examples.is_empty())
        );
        for example in description["examples"].as_array().unwrap() {
            schema::validate_parameters(definition.method, &example["params"], false)
                .unwrap_or_else(|error| panic!("{} example: {error}", definition.method));
            assert!(example["context"].as_str().is_some_and(|s| !s.is_empty()));
        }
        for field in [
            "session_id",
            "request_id",
            "expected_revision",
            "layer_id",
            "texture_set_id",
        ] {
            assert!(
                description["input_schema"]["properties"][field]
                    .get("default")
                    .is_none()
            );
        }
    }
    assert_eq!(editor.document, before);
    assert_eq!(editor.revision, 0);
    assert_eq!(editor.history.counts(), (0, 0));
    assert!(
        schema::validate_parameters("asset.layer.add", &json!({"name":"Layer"}), false).is_err()
    );
    assert!(
        schema::validate_parameters(
            "paint.stroke",
            &json!({"expected_revision":0,"typo":1}),
            false
        )
        .is_err()
    );
    assert!(
        editor
            .command(
                "capabilities.schema",
                json!({"command":"future.graph"}),
                std::path::Path::new(".")
            )
            .is_err()
    );
    let bytes = serde_json::to_vec(&all).unwrap().len();
    assert!(
        bytes < 2_000_000,
        "discovery must fit comfortably below the 4MB bridge limit: {bytes}"
    );
    println!("complete discovery bytes: {bytes}");
}

#[test]
fn discovery_explains_defaults_units_and_shared_host_boundaries() {
    let mut editor = session();
    let strokes = contract(&mut editor, "paint.strokes");
    assert_eq!(
        strokes["input_schema"]["properties"]["limit"]["default"],
        16
    );
    let patch = contract(&mut editor, "asset.layer.mask.update");
    for field in ["selection", "image", "inverted"] {
        let shape = &patch["input_schema"]["properties"][field];
        assert!(shape.get("default").is_none());
        assert!(
            shape["description"]
                .as_str()
                .unwrap()
                .contains("Omitted preserves")
        );
    }
    let stroke = contract(&mut editor, "paint.stroke");
    assert_eq!(
        stroke["input_schema"]["$defs"]["stroke"]["oneOf"][0]["properties"]["brush"]["properties"]
            ["radius"]["minimum"],
        json!(0.01)
    );
    assert_eq!(
        stroke["input_schema"]["properties"]["mask"]["default"],
        false
    );
    assert_eq!(
        stroke["input_schema"]["$defs"]["stroke"]["oneOf"][0]["properties"]["brush"]["properties"]
            ["radius"]["x-unit"],
        "reference_texels"
    );
    assert_eq!(
        contract(&mut editor, "asset.export")["input_schema"]["properties"]["preset"]["default"],
        "unity_urp_lit"
    );
    assert_eq!(
        contract(&mut editor, "project.get")["availability"]["native_project_kinds"],
        json!(["asset"])
    );
    assert_eq!(
        contract(&mut editor, "project.get")["availability"]["unattended_project_kinds"],
        json!(["asset", "tile"])
    );
    assert_eq!(
        contract(&mut editor, "asset.capture")["availability"]["requires_current_material"],
        true
    );
    assert_eq!(
        contract(&mut editor, "asset.export")["availability"]["requires_gpu"],
        true
    );
    assert_eq!(
        contract(&mut editor, "transaction.validate")["availability"]["allowed_read_only"],
        false
    );
}

// Independent JSON Schema subset checker for the response contracts exercised below.
// This checks required fields, bounds, unions and references against actual replies.
fn accepts(value: &Value, schema: &Value, root: &Value) -> bool {
    if let Some(reference) = schema["$ref"].as_str() {
        return root
            .pointer(reference.strip_prefix('#').unwrap())
            .is_some_and(|target| accepts(value, target, root));
    }
    for keyword in ["oneOf", "anyOf"] {
        if let Some(variants) = schema[keyword].as_array() {
            let count = variants
                .iter()
                .filter(|variant| accepts(value, variant, root))
                .count();
            if (keyword == "oneOf" && count != 1) || count == 0 {
                return false;
            }
        }
    }
    let matches = |kind: &str| match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => value.is_u64() || value.is_i64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => false,
    };
    let type_ok = match schema.get("type") {
        Some(Value::String(kind)) => matches(kind),
        Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).any(matches),
        None => true,
        _ => false,
    };
    if !type_ok
        || schema
            .get("const")
            .is_some_and(|constant| constant != value)
        || schema["enum"]
            .as_array()
            .is_some_and(|choices| !choices.contains(value))
    {
        return false;
    }
    if let Some(fields) = value.as_object() {
        if schema["required"].as_array().is_some_and(|keys| {
            keys.iter()
                .any(|key| !fields.contains_key(key.as_str().unwrap()))
        }) {
            return false;
        }
        for (key, field) in fields {
            if let Some(target) = schema["properties"]
                .get(key)
                .or_else(|| schema.get("additionalProperties").filter(|s| s.is_object()))
            {
                if !accepts(field, target, root) {
                    return false;
                }
            } else if schema["additionalProperties"] == false {
                return false;
            }
        }
    }
    if let Some(items) = value.as_array() {
        if schema["minItems"]
            .as_u64()
            .is_some_and(|n| items.len() < n as usize)
            || schema["maxItems"]
                .as_u64()
                .is_some_and(|n| items.len() > n as usize)
        {
            return false;
        }
        if let Some(item_schema) = schema.get("items")
            && items.iter().any(|item| !accepts(item, item_schema, root))
        {
            return false;
        }
    }
    if let Some(n) = value.as_f64()
        && (schema["minimum"].as_f64().is_some_and(|min| n < min)
            || schema["maximum"].as_f64().is_some_and(|max| n > max))
    {
        return false;
    }
    true
}

fn checked(
    editor: &mut EditorSession,
    method: &str,
    params: Value,
    root: &std::path::Path,
) -> Value {
    let description = contract(editor, method);
    let result = editor
        .command(method, params, root)
        .unwrap_or_else(|error| panic!("{method}: {error}"));
    let schema = &description["output_schema"];
    assert!(!schema.is_null(), "missing {method} output schema");
    assert!(
        accepts(&result, schema, schema),
        "{method} result does not match contract: {result}"
    );
    let mut missing = result.clone();
    if let Some(key) = schema["required"]
        .as_array()
        .and_then(|keys| keys.first())
        .and_then(Value::as_str)
    {
        missing.as_object_mut().unwrap().remove(key);
        assert!(
            !accepts(&missing, schema, schema),
            "{method} required field was not checked"
        );
    }
    result
}

#[test]
fn converted_paint_and_fixed_image_uses_match_live_contracts() {
    let fixture = Fixture::new();
    let root = &fixture.0;
    let mut editor = session();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([128, 64, 32, 255]))
        .save(root.join("texture.png"))
        .unwrap();
    let image = checked(
        &mut editor, "asset.image.import", json!({"expected_revision":0,"path":"texture.png"}), root,
    );
    let layer = checked(&mut editor, "asset.layer.add", json!({"expected_revision":1,"texture_set_id":1,
        "name":"Texture","operation":{"type":"projection","images":{"base_color":image["resource"]},
            "offset":[0,0],"scale":[1,1],"rotation":0,"repeat":false}}), root);
    let session_id = editor.session_id.clone();
    let result = checked(&mut editor, "asset.layer.convert_to_paint", json!({
        "expected_revision":2,"texture_set_id":1,"layer_id":layer["selected_layer"],
        "session_id":session_id,"request_id":"convert-contract"
    }), root);
    assert_eq!(result["base_resolution"], json!([64, 64]));
    checked(&mut editor, "project.get", json!({}), root);
    checked(&mut editor, "asset.layers", json!({"texture_set_id":1}), root);
    let uses = checked(&mut editor, "asset.resource.uses", json!({"expected_revision":3,
        "session_id":session_id,"request_id":"paint-base-use","resource":image["resource"]}), root);
    assert_eq!(uses["uses"][0]["target"], json!({"kind":"paint_base","channel":"base_color"}));
}

#[test]
fn actual_cpu_replies_follow_project_mesh_layer_stroke_transaction_and_job_schemas() {
    let mut editor = session();
    let root = std::env::current_dir().unwrap();
    for method in [
        "project.get",
        "capabilities.get",
        "render.status",
        "asset.mesh",
        "selection.list",
        "asset.diagnostics",
    ] {
        checked(&mut editor, method, json!({}), &root);
    }
    checked(
        &mut editor,
        "capabilities.schema",
        json!({"command":"paint.stroke"}),
        &root,
    );
    checked(
        &mut editor,
        "asset.pick",
        json!({"origin":[0.2,0.2,1],"direction":[0,0,-1]}),
        &root,
    );
    let hash = editor.asset().unwrap().mesh.sha256.clone();
    checked(
        &mut editor,
        "asset.surface",
        json!({"mesh_hash":hash,"triangle":0,"barycentric":[0.5,0.25,0.25]}),
        &root,
    );
    let added = checked(
        &mut editor,
        "asset.layer.add",
        json!({"expected_revision":0,"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}),
        &root,
    );
    let layer = added["selected_layer"].as_u64().unwrap();
    checked(
        &mut editor,
        "asset.layers",
        json!({"texture_set_id":1}),
        &root,
    );
    let stroke = texture_workshop::asset::Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 1,
        reference_resolution: [64, 64],
        mode: Default::default(),
        brush: texture_workshop::asset::Brush {
            radius: 0.01,
            spacing: 0.01,
            ..Default::default()
        },
        path: texture_workshop::asset::StrokePath::Uv {
            points: vec![[0.5, 0.5, 1.]],
        },
        clone_offset: [0., 0.],
    };
    checked(
        &mut editor,
        "paint.stroke",
        json!({"expected_revision":1,"texture_set_id":1,"layer_id":layer,"stroke":stroke}),
        &root,
    );
    let page = checked(
        &mut editor,
        "paint.strokes",
        json!({"texture_set_id":1,"layer_id":layer}),
        &root,
    );
    assert_eq!(page["offset"], 0);
    let batch = json!({"expected_revision":2,"commands":[{"method":"asset.layer.add","as":"fill","params":{"texture_set_id":1,"name":"Fill","operation":{"type":"fill"}}}]});
    checked(&mut editor, "transaction.validate", batch.clone(), &root);
    checked(&mut editor, "transaction.apply", batch, &root);
    checked(
        &mut editor,
        "history.undo",
        json!({"expected_revision":3}),
        &root,
    );
    checked(
        &mut editor,
        "history.redo",
        json!({"expected_revision":4}),
        &root,
    );
    let id = editor
        .jobs
        .submit(5, "illustrative-job".into(), || Ok(()))
        .unwrap();
    checked(&mut editor, "job.status", json!({"id":id}), &root);
}

struct Fixture(std::path::PathBuf);

#[test]
fn export_plan_and_portable_templates_match_complete_discovery_outputs() {
    use texture_workshop::asset::export::template::OutputTemplate;
    let fixture = Fixture::new();
    let root = &fixture.0;
    let mut editor = session();
    let template = serde_json::to_value(OutputTemplate::default()).unwrap();
    let before = editor.document.clone();
    checked(
        &mut editor,
        "asset.export.template.save",
        json!({"expected_revision":0,"path":"maps.json","template":template}),
        root,
    );
    let loaded = checked(
        &mut editor,
        "asset.export.template.get",
        json!({"path":"maps.json","expected_revision":0}),
        root,
    );
    assert_eq!(loaded["template"], template);
    assert!(
        editor
            .command(
                "asset.export.template.get",
                json!({"path":"maps.json","expected_revision":1}),
                root
            )
            .is_err()
    );
    for summary in [true, false] {
        let plan = checked(
            &mut editor,
            "asset.export.plan",
            json!({"expected_revision":0,"template_file":"maps.json",
            "format":"tiff","summary_only":summary,"limit":1}),
            root,
        );
        assert_eq!(plan["total_sets"], 1);
        assert_eq!(plan["sets"][0]["outputs"].as_array().unwrap().len(), 9);
        let empty = checked(
            &mut editor,
            "asset.export.plan",
            json!({"expected_revision":0,"offset":1,"limit":1,"summary_only":summary}),
            root,
        );
        assert_eq!(empty["sets"], json!([]));
        assert!(empty["next_offset"].is_null());
    }
    assert_eq!(editor.document, before);
    assert_eq!(editor.history.counts(), (0, 0));
    assert_eq!(editor.revision, 0);
}

impl Fixture {
    fn new() -> Self {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "tw-contract-metadata-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn library_persistence_and_remaining_authored_replies_match_live_contracts() {
    let fixture = Fixture::new();
    let root = &fixture.0;
    let mut editor = session();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([128, 128, 128, 255]))
        .save(root.join("alpha.png"))
        .unwrap();
    std::fs::write(root.join("manifest.json"),json!({"schema":"texture-workshop-asset-library","version":1,"id":"test","name":"Test","assets":[{"id":"alpha","name":"Alpha","kind":"brush","file":"alpha.png","preview":"alpha.png","metadata":{"source":"fixture"}}]}).to_string()).unwrap();
    let list = checked(&mut editor, "library.list", json!({"root":"."}), root);
    assert_eq!(list["complete"], true);
    let search = checked(
        &mut editor,
        "library.search",
        json!({"root":".","query":"Alpha"}),
        root,
    );
    assert_eq!(search["offset"], 0);
    assert_eq!(search["limit"], 20);
    checked(
        &mut editor,
        "library.get",
        json!({"root":".","id":"test/alpha"}),
        root,
    );
    checked(
        &mut editor,
        "library.import",
        json!({"expected_revision":0,"root":".","id":"test/alpha"}),
        root,
    );
    checked(
        &mut editor,
        "asset.image.import",
        json!({"expected_revision":1,"path":"alpha.png","provenance":"test"}),
        root,
    );
    let mut revision = editor.revision;
    let added = checked(
        &mut editor,
        "asset.layer.add",
        json!({"expected_revision":revision,"texture_set_id":1,"name":"Fill","operation":{"type":"fill"}}),
        root,
    );
    let layer = added["selected_layer"].as_u64().unwrap();
    revision = editor.revision;
    checked(
        &mut editor,
        "asset.layer.update",
        json!({"expected_revision":revision,"texture_set_id":1,"layer_id":layer,"opacity":0.5}),
        root,
    );
    revision = editor.revision;
    let copy = checked(
        &mut editor,
        "asset.layer.duplicate",
        json!({"expected_revision":revision,"texture_set_id":1,"layer_id":layer}),
        root,
    );
    revision = editor.revision;
    checked(
        &mut editor,
        "asset.layer.move",
        json!({"expected_revision":revision,"texture_set_id":1,"layer_id":copy["selected_layer"],"destination":0}),
        root,
    );
    revision = editor.revision;
    checked(
        &mut editor,
        "asset.layer.remove",
        json!({"expected_revision":revision,"texture_set_id":1,"layer_id":copy["selected_layer"]}),
        root,
    );
    revision = editor.revision;
    checked(
        &mut editor,
        "asset.resolution",
        json!({"expected_revision":revision,"texture_set_id":1,"resolution":[32,64]}),
        root,
    );
    revision = editor.revision;
    let hash = editor.asset().unwrap().mesh.sha256.clone();
    let selection = checked(
        &mut editor,
        "selection.create",
        json!({"expected_revision":revision,"name":"Face","mesh_hash":hash,"triangles":[0]}),
        root,
    );
    revision = editor.revision;
    checked(&mut editor, "selection.list", json!({}), root);
    checked(
        &mut editor,
        "selection.remove",
        json!({"expected_revision":revision,"selection_id":selection["selection_id"]}),
        root,
    );
    revision = editor.revision;
    checked(
        &mut editor,
        "project.save",
        json!({"expected_revision":revision,"path":"fixture.twproj"}),
        root,
    );
    checked(
        &mut editor,
        "project.open",
        json!({"expected_revision":revision,"path":"fixture.twproj","read_only":true}),
        root,
    );
    let result=editor.command("transaction.validate",json!({"expected_revision":editor.revision,"commands":[{"method":"asset.layer.remove","params":{"texture_set_id":1,"layer_id":layer}}]}),root);
    assert!(result.unwrap_err().contains("read-only"));
}

#[test]
fn material_observations_stroke_files_and_cancel_follow_captured_result_shapes() {
    use std::{collections::BTreeMap, sync::Arc};
    use texture_workshop::{
        asset::{Channel, evaluator::EvaluatedSet},
        pixels::Pixels,
    };
    let fixture = Fixture::new();
    let root = &fixture.0;
    let mut editor = session();
    let layer=checked(&mut editor,"asset.layer.add",json!({"expected_revision":0,"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}),root)["selected_layer"].clone();
    let stroke = texture_workshop::asset::Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 1,
        reference_resolution: [64, 64],
        mode: Default::default(),
        brush: Default::default(),
        path: texture_workshop::asset::StrokePath::Uv {
            points: vec![[0.5, 0.5, 1.]],
        },
        clone_offset: [0., 0.],
    };
    std::fs::write(
        root.join("stroke.json"),
        serde_json::to_vec(&stroke).unwrap(),
    )
    .unwrap();
    checked(
        &mut editor,
        "paint.stroke_file",
        json!({"expected_revision":1,"texture_set_id":1,"layer_id":layer,"path":"stroke.json"}),
        root,
    );
    checked(
        &mut editor,
        "paint.remove_stroke",
        json!({"expected_revision":2,"texture_set_id":1,"layer_id":layer,"index":0}),
        root,
    );
    let maps = Channel::ALL
        .into_iter()
        .map(|channel| {
            (
                channel,
                Arc::new(Pixels {
                    width: 2,
                    height: 2,
                    channels: 4,
                    bits: 32,
                    data: channel.default_value().repeat(4),
                }),
            )
        })
        .collect();
    editor.asset_maps = Some(Arc::new(BTreeMap::from([(
        1,
        Arc::new(EvaluatedSet {
            texture_set_id: 1,
            resolution: [2, 2],
            maps,
        }),
    )])));
    editor.asset_rendered_revision = Some(editor.revision);
    checked(
        &mut editor,
        "asset.sample",
        json!({"texture_set_id":1,"uv":[0.5,0.5]}),
        root,
    );
    checked(&mut editor, "asset.diagnostics", json!({}), root);
    let camera =
        texture_workshop::asset::render::ViewSettings::framed(&editor.asset().unwrap().mesh).camera;
    checked(
        &mut editor,
        "asset.pick_view",
        json!({"camera":camera,"pixel":[32,32],"size":[64,64]}),
        root,
    );
    let job = editor
        .jobs
        .submit_controlled(editor.revision, "cancelled-fixture".into(), |control| {
            for _ in 0..1000 {
                if control.cancelled() {
                    return control.check();
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            Ok(())
        })
        .unwrap();
    let revision = editor.revision;
    checked(
        &mut editor,
        "job.cancel",
        json!({"expected_revision":revision,"id":job}),
        root,
    );
    let mut tile = EditorSession::new(Document::default());
    checked(&mut tile, "project.get", json!({}), root);
}

#[test]
fn contextual_frame_and_portable_settings_schemas_retain_distinct_radius_units() {
    use texture_workshop::asset::{Brush, brush_presets::BrushToolSettings};
    let mut editor = session();
    let stroke = contract(&mut editor, "paint.stroke");
    let branches = stroke["input_schema"]["$defs"]["stroke"]["oneOf"]
        .as_array()
        .unwrap();
    assert_eq!(branches.len(), 15);
    let units = [
        "reference_texels",
        "metres",
        "logical_viewport_pixels",
        "reference_texels",
    ];
    for (index, branch) in branches.iter().take(4).enumerate() {
        let radius = &branch["properties"]["brush"]["properties"]["radius"];
        assert_eq!(radius["x-unit"], units[index]);
        if index == 1 {
            assert_eq!(radius["exclusiveMinimum"], 0);
            assert!(radius.get("minimum").is_none());
            assert!(radius.get("maximum").is_none());
        } else {
            assert_eq!(radius["minimum"], 0.01);
            assert_eq!(radius["maximum"], 8192);
        }
        assert!(radius.get("default").is_none());
        assert_eq!(
            branch["properties"]["brush"]["properties"]["dynamics"]["properties"]["follow_direction"]
                ["default"],
            false
        );
        assert_eq!(
            branch["properties"]["brush"]["properties"]["dynamics"]["properties"]["position_jitter"]
                ["default"],
            0
        );
    }
    let view = json!({"camera":{"eye":[0,0,2],"target":[0,0,0],"up":[0,1,0],"vertical_fov_degrees":60,"near":0.1,"far":10},"viewport":[800,400]});
    for (unit_index, unit) in ["object", "viewport", "texture"].into_iter().enumerate() {
        let paths = branches[unit_index + 1]["properties"]["path"]["oneOf"]
            .as_array()
            .unwrap();
        assert_eq!(paths.len(), 3);
        for (alignment_index, alignment) in ["tangent_plane", "fixed_plane", "camera_plane"]
            .into_iter()
            .enumerate()
        {
            let advertised = &paths[alignment_index];
            assert_eq!(
                advertised["properties"]["sizing"]["properties"]["units"]["const"],
                unit
            );
            assert_eq!(
                advertised["properties"]["alignment"]["properties"]["type"]["const"],
                alignment
            );
            let needs_view = unit == "viewport" || alignment == "camera_plane";
            assert_eq!(
                advertised["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("view")),
                needs_view
            );
            assert_eq!(advertised["properties"].get("view").is_some(), needs_view);
            let mut path = json!({"space":"surface_brush_frame","mesh_hash":"mesh","points":[{"triangle":0,"barycentric":[1,0,0],"pressure":1}],"reach":{"same_component":true,"normal_min_dot":0.1,"depth_radius":0.25},"alignment":{"type":alignment},"sizing":{"units":unit}});
            if alignment == "fixed_plane" {
                path["alignment"]["frame"] =
                    json!({"tangent":[1,0,0],"bitangent":[0,1,0],"normal":[0,0,1]});
            }
            if needs_view {
                path["view"] = view.clone();
            }
            let mut params = json!({"expected_revision":0,"texture_set_id":1,"layer_id":3,"stroke":{"evaluator_version":2,"reference_resolution":[64,32],"mode":"paint","brush":Brush::default(),"path":path}});
            for radius in if unit == "object" {
                vec![0.001f32]
            } else {
                vec![0.01f32, 8192.]
            } {
                params["stroke"]["brush"]["radius"] = json!(radius);
                schema::validate_parameters("paint.stroke", &params, false).unwrap();
            }
            if needs_view {
                params["stroke"]["path"]
                    .as_object_mut()
                    .unwrap()
                    .remove("view");
            } else {
                params["stroke"]["path"]["view"] = view.clone();
            }
            assert!(!accepts(
                &params["stroke"]["path"],
                advertised,
                &stroke["input_schema"]
            ));
        }
    }
    for (index, branch) in branches.iter().enumerate().skip(4) {
        let path = &branch["properties"]["path"];
        let unit = if index < 6 { 0 } else { 1 + (index - 6) / 3 };
        assert_eq!(
            branch["properties"]["brush"]["properties"]["radius"]["x-unit"],
            units[unit]
        );
        assert_eq!(branch["properties"]["evaluator_version"]["const"], 2);
        assert_eq!(
            path["properties"]["space"]["const"],
            if index == 4 {
                "uv_stabilized"
            } else {
                "surface_stabilized"
            }
        );
        assert_eq!(path["additionalProperties"], false);
        assert_eq!(path["properties"]["dabs"]["maxItems"], 100000);
        if index >= 6 {
            assert_eq!(
                path["properties"]["footprint"]["properties"]["alignment"]["properties"]["type"]["const"],
                ["tangent_plane", "fixed_plane", "camera_plane"][(index - 6) % 3]
            );
        }
    }
    let save = contract(&mut editor, "paint.preset.save");
    let inputs = &save["input_schema"]["properties"]["settings"]["oneOf"];
    assert_eq!(inputs.as_array().unwrap().len(), 8);
    for method in ["paint.tool.get", "paint.preset.get", "paint.preset.apply"] {
        let response = contract(&mut editor, method);
        let output = &response["output_schema"];
        let settings = &output["$defs"]["brush_tool_settings"]["oneOf"];
        assert_eq!(settings.as_array().unwrap().len(), 8);
        for index in 4..8 {
            for branch in [&inputs[index], &settings[index]] {
                assert!(
                    branch["required"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("stabilization"))
                );
                assert_eq!(
                    branch["properties"]["stabilization"]["additionalProperties"],
                    false
                );
                assert_eq!(
                    branch["properties"]["brush"]["properties"]["radius"]["x-unit"],
                    units[index - 4]
                );
            }
        }
        for index in 0..4 {
            for branch in [&inputs[index], &settings[index]] {
                assert_eq!(
                    branch["properties"]["brush"]["properties"]["radius"]["x-unit"],
                    units[index]
                );
                assert_eq!(branch["properties"].get("alignment").is_some(), index != 0);
                assert!(branch["properties"].get("view").is_none());
                assert!(branch["properties"].get("reference_resolution").is_none());
            }
            let mut wire = serde_json::to_value(BrushToolSettings::default()).unwrap();
            if index > 0 {
                wire["alignment"] = json!({"type":"fixed_plane"});
                wire["sizing"] = json!({"units":(["object","viewport","texture"][index-1])});
            }
            for radius in if index == 1 {
                vec![0.001f32]
            } else {
                vec![0.01f32, 8192.]
            } {
                wire["brush"]["radius"] = json!(radius);
                assert!(
                    accepts(&wire, &settings[index], output),
                    "{method} branch {index} radius {radius}"
                );
                let params = json!({"expected_revision":0,"texture_set_id":1,"layer_id":3,"name":"Boundary", "settings":wire});
                schema::validate_parameters("paint.preset.save", &params, false).unwrap();
            }
            if index != 1 {
                assert_eq!(
                    inputs[index]["properties"]["brush"]["properties"]["radius"]["minimum"],
                    0.01
                );
                assert_eq!(
                    settings[index]["properties"]["brush"]["properties"]["radius"]["minimum"]
                        .as_f64(),
                    Some(f64::from(0.01f32))
                );
                assert_eq!(
                    settings[index]["properties"]["brush"]["properties"]["radius"]["maximum"],
                    8192.
                );
                wire["brush"]["radius"] = json!(0.001);
                assert!(!accepts(&wire, &settings[index], output));
                assert!(!accepts(&wire, &inputs[index], &save["input_schema"]));
            } else {
                assert_eq!(settings[index]["properties"]["brush"]["properties"]["radius"]["exclusiveMinimum"].as_f64(), Some(0.));
            }
        }
    }
}

#[test]
fn full_cli_discovery_schemas_are_self_contained_and_wire_bounded() {
    fn resolve_all(value: &Value, root: &Value) {
        match value {
            Value::Object(fields) => {
                if let Some(reference) = fields.get("$ref").and_then(Value::as_str) {
                    assert!(reference.starts_with("#/$defs/"));
                    assert!(
                        root.pointer(&reference[1..]).is_some(),
                        "unresolved {reference}"
                    );
                }
                for child in fields.values() {
                    resolve_all(child, root);
                }
            }
            Value::Array(values) => {
                for child in values {
                    resolve_all(child, root);
                }
            }
            _ => {}
        }
    }
    let catalog = schema::inspection();
    let encoded = serde_json::to_vec(&catalog).unwrap();
    assert!(
        encoded.len() < 2_000_000,
        "Full CLI discovery bytes {}",
        encoded.len()
    );
    for definition in schema::definitions() {
        let described = &catalog[definition.method];
        let input = &described["input_schema"];
        assert_eq!(input, &definition.input_schema());
        assert_eq!(
            input["$schema"],
            "https://json-schema.org/draft/2020-12/schema"
        );
        resolve_all(&described["input_schema"], &described["input_schema"]);
        resolve_all(&described["output_schema"], &described["output_schema"]);
    }
    println!("Full CLI discovery bytes {}", encoded.len());
}
