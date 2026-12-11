use serde_json::json;
use texture_workshop::{
    asset::{AssetProject, mesh},
    document::Document,
    session::EditorSession,
};

#[path = "support/resource_commands.rs"]
mod resource_commands;

fn session() -> EditorSession {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "triangle",
    )
    .unwrap();
    let mut doc = Document::default();
    doc.set_asset(AssetProject::new(mesh, [64, 64]).unwrap())
        .unwrap();
    EditorSession::new(doc)
}

#[test]
fn polygroup_updates_preserve_mask_identity_and_reject_stale_faces_atomically() {
    let root = std::env::current_dir().unwrap();
    let mut editor = session();
    let hash = editor.document.asset.as_ref().unwrap().mesh.sha256.clone();
    editor.command("transaction.apply", json!({"expected_revision":0,"commands":[
        {"as":"region","method":"selection.create","params":{"name":"Draft","mesh_hash":hash,"triangles":[0]}},
        {"as":"layer","method":"asset.layer.add","params":{"texture_set_id":1,"name":"Fill","operation":{"type":"fill"}}},
        {"method":"asset.layer.mask.update","params":{"texture_set_id":1,"layer_id":{"$ref":"layer.selected_layer"},"selection":{"$ref":"region.selection_id"}}}
    ]}), &root).unwrap();
    let selection = editor.document.asset.as_ref().unwrap().selections[0].id;
    let before = editor.document.clone();
    for bad_hash in ["stale", &hash] {
        assert!(editor.command("selection.update", json!({
            "expected_revision":1,"selection_id":selection,"name":"Invalid edit",
            "mesh_hash":bad_hash,"triangles":[1]
        }), &root).is_err());
        assert_eq!(editor.document, before);
        assert_eq!(editor.revision, 1);
    }
    editor.command("selection.update", json!({
        "expected_revision":1,"selection_id":selection,"name":"Shoulder bevel",
        "mesh_hash":hash,"triangles":[0,0]
    }), &root).unwrap();
    let asset = editor.document.asset.as_ref().unwrap();
    assert_eq!(asset.selections[0].id, selection);
    assert_eq!(asset.selections[0].name, "Shoulder bevel");
    assert_eq!(asset.selections[0].triangles, [0]);
    assert_eq!(asset.texture_sets[0].layers[0].mask.selection, Some(selection));
    editor.command("history.undo", json!({"expected_revision":2}), &root).unwrap();
    assert_eq!(editor.document, before);
}

#[test]
fn convert_to_paint_rejects_unsupported_target_without_an_edit() {
    let mut editor = session();
    let root = std::env::current_dir().unwrap();
    let layer = editor
        .command(
            "asset.layer.add",
            json!({
                "expected_revision":0,"texture_set_id":1,"operation":{"type":"fill"},"name":"Fill"
            }),
            &root,
        )
        .unwrap()["selected_layer"]
        .as_u64()
        .unwrap();
    let before = editor.document.clone();
    let error = editor
        .command(
            "asset.layer.convert_to_paint",
            json!({
                "expected_revision":1,"session_id":editor.session_id,"request_id":"convert-fill",
                "texture_set_id":1,"layer_id":layer
            }),
            &root,
        )
        .unwrap_err();
    assert!(error.contains("UV Projection"), "{error}");
    assert_eq!(editor.document, before);
    assert_eq!(editor.revision, 1);
    assert_eq!(editor.history.counts(), (1, 0));
}

#[test]
fn compact_protection_uses_transaction_aliases_and_rejects_mixed_sources_atomically() {
    let mut editor = session();
    let root = std::env::current_dir().unwrap();
    let hash = editor.document.asset.as_ref().unwrap().mesh.sha256.clone();
    let stroke = json!({"evaluator_version":2,"reference_resolution":[64,64],"mode":"paint",
        "brush":texture_workshop::asset::Brush::default(),"path":{"space":"uv","points":[[0.5,0.5,1.0]]}});
    let mut params = json!({"expected_revision":0,"session_id":editor.session_id,"request_id":"compact-preflight","commands":[
        {"as":"region","method":"selection.create","params":{"name":"Area","mesh_hash":hash,"triangles":[0]}},
        {"as":"layer","method":"asset.layer.add","params":{"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}},
        {"method":"paint.stroke","params":{"texture_set_id":1,"layer_id":{"$ref":"layer.selected_layer"},"stroke":stroke,
            "protection_settings":{"enabled":true,"selection":{"$ref":"region.selection_id"}}}}
    ]});
    let before = editor.document.clone();
    assert_eq!(
        editor
            .command("transaction.validate", params.clone(), &root)
            .unwrap()["valid"],
        true
    );
    assert_eq!(editor.document, before);
    params["request_id"] = json!("compact-apply");
    editor.command("transaction.apply", params, &root).unwrap();
    assert_eq!(editor.revision, 1);
    assert_eq!(editor.history.counts(), (1, 0));
    let project = editor.document.asset.as_ref().unwrap();
    let layer = project.texture_sets[0].layers.last().unwrap().id;
    let selection = project.selections[0].id;
    let texture_workshop::asset::MaterialOperation::Paint { strokes, .. } =
        &project.layer(1, layer).unwrap().operation
    else {
        panic!("paint")
    };
    let captured = serde_json::to_value(&strokes[0]).unwrap();
    let before = editor.document.clone();
    for (index, mut invalid) in [captured, stroke].into_iter().enumerate() {
        if index == 1 {
            invalid["evaluator_version"] = json!(1);
        }
        assert!(
            editor
                .command(
                    "paint.stroke",
                    json!({"expected_revision":1,"session_id":editor.session_id,
            "request_id":format!("invalid-protection-{index}"),"texture_set_id":1,"layer_id":layer,
            "stroke":invalid,"protection_settings":{"enabled":true,"selection":selection}}),
                    &root
                )
                .is_err()
        );
        assert_eq!(editor.document, before);
        assert_eq!(editor.history.counts(), (1, 0));
    }
}
#[test]
fn compact_paint_protection_is_captured_without_changing_native_tool_drafts() {
    let mut editor = session();
    let root = std::env::current_dir().unwrap();
    let layer=editor.command("asset.layer.add",json!({"expected_revision":0,"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}),&root).unwrap()["selected_layer"].as_u64().unwrap();
    let hash = editor.document.asset.as_ref().unwrap().mesh.sha256.clone();
    let selection = editor
        .command(
            "selection.create",
            json!({"expected_revision":1,"name":"Protected area","mesh_hash":hash,"triangles":[0]}),
            &root,
        )
        .unwrap()["selection_id"]
        .as_u64()
        .unwrap();
    let params = json!({"expected_revision":2,"session_id":editor.session_id,"request_id":"compact-protection",
        "texture_set_id":1,"layer_id":layer,
        "stroke":{"evaluator_version":2,"reference_resolution":[64,64],"mode":"paint","brush":texture_workshop::asset::Brush::default(),"path":{"space":"uv","points":[[0.5,0.5,1.0]]}},
        "protection_settings":{"enabled":true,"selection":selection}});
    let result = editor
        .command("paint.stroke", params.clone(), &root)
        .unwrap();
    assert_eq!(editor.revision, 3);
    assert!(
        !editor
            .brush_tool_snapshot(1, layer)
            .unwrap()
            .quick_mask
            .enabled
    );
    let current = editor
        .document
        .asset
        .as_ref()
        .unwrap()
        .layer(1, layer)
        .unwrap();
    let texture_workshop::asset::MaterialOperation::Paint { strokes, .. } = &current.operation
    else {
        panic!("paint")
    };
    assert_eq!(
        strokes[0].protection.as_ref().unwrap().triangles,
        Some(vec![0])
    );
    editor.command("selection.remove",json!({"expected_revision":3,"session_id":editor.session_id,"request_id":"drop-protection-source","selection_id":selection}),&root).unwrap();
    let before = editor.document.clone();
    assert_eq!(
        editor.command("paint.stroke", params, &root).unwrap(),
        result
    );
    assert_eq!(editor.document, before);
    assert!(
        editor
            .document
            .asset
            .as_ref()
            .unwrap()
            .selections
            .is_empty()
    );
}
#[test]
fn polygon_loop_selection_is_prepared_atomic_and_saved_as_ordinary_faces() {
    let prefix = "v 0 0 0\nv 1 0 0\nv 2 0 0\nv 0 1 0\nv 1 1 0\nv 2 1 0\nvt 0 0\nvt 0.5 0\nvt 1 0\nvt 0 1\nvt 0.5 1\nvt 1 1\n";
    let mesh = mesh::from_obj(
        format!("{prefix}f 1/1 2/2 5/5 4/4\nf 2/2 3/3 6/6 5/5\n").as_bytes(),
        "loop",
    )
    .unwrap();
    let mut doc = Document::default();
    doc.set_asset(AssetProject::new(mesh, [64, 32]).unwrap())
        .unwrap();
    let mut editor = EditorSession::new(doc);
    let root = std::env::current_dir().unwrap();
    let before = editor.document.clone();
    let params = json!({"expected_revision":0,"session_id":editor.session_id,"request_id":"polygon-loop",
        "name":"Across the strip","mesh_hash":editor.document.asset.as_ref().unwrap().mesh.sha256,
        "polygon_loop":{"triangle":0,"direction":1}});
    let result = editor
        .command("selection.create", params.clone(), &root)
        .unwrap();
    assert_eq!(editor.revision, 1);
    assert_eq!(editor.history.counts(), (1, 0));
    assert_eq!(
        editor
            .document
            .asset
            .as_ref()
            .unwrap()
            .selections
            .last()
            .unwrap()
            .triangles,
        vec![0, 1, 2, 3]
    );
    assert_eq!(
        editor.command("selection.create", params, &root).unwrap(),
        result
    );
    editor
        .command("history.undo", json!({"expected_revision":1}), &root)
        .unwrap();
    assert_eq!(editor.document, before);
}
#[test]
fn saved_selection_pages_are_bounded_read_only_and_accept_summary_requests() {
    let mut editor = session();
    let project = std::sync::Arc::make_mut(editor.document.asset.as_mut().unwrap());
    let triangle = project.mesh.triangles[0].clone();
    std::sync::Arc::make_mut(&mut project.mesh)
        .triangles
        .resize(5, triangle);
    project.selections.push(texture_workshop::asset::Selection {
        id: 9,
        name: "Saved faces".into(),
        mesh_hash: project.mesh.sha256.clone(),
        triangles: vec![0, 1, 2, 3, 4],
    });
    let before = editor.document.clone();
    let root = std::env::current_dir().unwrap();
    for (offset, limit, faces, next) in [
        (0, 2, json!([0, 1]), json!(2)),
        (2, 2, json!([2, 3]), json!(4)),
        (4, 2, json!([4]), json!(null)),
        (7, 2, json!([]), json!(null)),
        (0, 0, json!([]), json!(null)),
    ] {
        let result = editor
            .command(
                "selection.get",
                json!({"selection_id":9,"offset":offset,"limit":limit}),
                &root,
            )
            .unwrap();
        assert_eq!(result["triangles"], faces);
        assert_eq!(result["next_offset"], next);
        assert_eq!(result["total_triangles"], 5);
        assert_eq!(result["revision"], 0);
    }
    assert!(
        editor
            .command(
                "selection.get",
                json!({"selection_id":9,"limit":4097}),
                &root
            )
            .is_err()
    );
    assert!(
        editor
            .command("selection.get", json!({"selection_id":99}), &root)
            .is_err()
    );
    assert_eq!(editor.document, before);
    assert_eq!(editor.history.counts(), (0, 0));
}

#[test]
fn screen_selection_prepares_into_existing_faces_and_binds_masks_atomically() {
    let mut editor = session();
    let root = std::env::current_dir().unwrap();
    let before = editor.document.clone();
    let hash = editor.document.asset.as_ref().unwrap().mesh.sha256.clone();
    let camera = json!({"eye":[0,0,2],"target":[0,0,0],"up":[0,1,0],"vertical_fov_degrees":90,"near":0.1,"far":10});
    let screen = json!({"camera":camera,"viewport":[16,16],"region":{"shape":"rectangle","bounds":[0,0,16,16]}});
    let params = json!({"expected_revision":0,"session_id":editor.session_id,"request_id":"screen-mask-transaction","commands":[
        {"as":"layer","method":"asset.layer.add","params":{"texture_set_id":1,"name":"Fill","operation":{"type":"fill"},"channels":{"base_color":[0.2,0.4,0.6,1]}}},
        {"as":"region","method":"selection.create","params":{"name":"Visible region","mesh_hash":hash,"screen":screen}},
        {"method":"asset.layer.mask.update","params":{"texture_set_id":1,"layer_id":{"$ref":"layer.selected_layer"},"selection":{"$ref":"region.selection_id"}}}
    ]});
    assert!(editor.requires_stabilized_preparation("transaction.apply", &params));
    editor
        .command("transaction.apply", params.clone(), &root)
        .unwrap();
    assert_eq!(editor.revision, 1);
    assert_eq!(editor.history.counts(), (1, 0));
    let project = editor.document.asset.as_ref().unwrap();
    assert_eq!(project.selections.len(), 1);
    assert_eq!(project.selections[0].triangles, vec![0]);
    assert_eq!(
        project.texture_sets[0].layers[0].mask.selection,
        Some(project.selections[0].id)
    );
    editor.command("transaction.apply", params, &root).unwrap();
    assert_eq!(editor.revision, 1);
    assert_eq!(editor.history.counts(), (1, 0));
    editor
        .command("history.undo", json!({"expected_revision":1}), &root)
        .unwrap();
    assert_eq!(editor.document, before);
}

#[test]
fn screen_selection_rejects_ambiguous_empty_and_stale_intents_without_edits() {
    let mut editor = session();
    let root = std::env::current_dir().unwrap();
    let before = editor.document.clone();
    let hash = editor.document.asset.as_ref().unwrap().mesh.sha256.clone();
    let screen = json!({"camera":{"eye":[0,0,2],"target":[0,0,0],"up":[0,1,0],"vertical_fov_degrees":90,"near":0.1,"far":10},
        "viewport":[16,16],"region":{"shape":"rectangle","bounds":[0,0,1,1]},"respect_opacity":false});
    let base = json!({"expected_revision":0,"name":"Region","mesh_hash":hash,"screen":screen});
    let mut stale = base.clone();
    stale["expected_revision"] = json!(1);
    assert!(editor.command("selection.create", stale, &root).is_err());
    let mut ambiguous = base.clone();
    ambiguous["triangles"] = json!([0]);
    assert!(
        editor
            .command("selection.create", ambiguous, &root)
            .is_err()
    );
    assert!(editor.command("selection.create", base, &root).is_err());
    assert_eq!(editor.document, before);
    assert_eq!(editor.revision, 0);
    assert_eq!(editor.history.counts(), (0, 0));
}

#[test]
fn export_bit_depth_is_optional_and_accepts_only_supported_integer_values() {
    use texture_workshop::session::schema::validate_parameters;
    for bits in [8, 16] {
        validate_parameters(
            "asset.export",
            &json!({"expected_revision":0,"path":"export","bit_depth":bits}),
            false,
        )
        .expect("advertised 8/16-bit PNG export must be accepted");
    }
    validate_parameters(
        "asset.export",
        &json!({"expected_revision":0,"path":"export"}),
        false,
    )
    .unwrap();
    for bits in [
        json!(0),
        json!(12),
        json!(32),
        json!("16"),
        json!(16.5),
        json!(null),
    ] {
        assert!(
            validate_parameters(
                "asset.export",
                &json!({"expected_revision":0,"path":"export","bit_depth":bits}),
                false
            )
            .is_err()
        );
    }
}

#[test]
fn export_selection_is_strict_and_rejected_before_gpu_or_history_changes() {
    let mut session = session();
    let root = std::env::current_dir().unwrap();
    let before = session.document.clone();
    let history = session.history.counts();
    for extra in [
        json!({"texture_sets":[]}),
        json!({"texture_sets":[1,1]}),
        json!({"texture_sets":[999]}),
        json!({"maps":[]}),
        json!({"maps":["normal","normal"]}),
        json!({"maps":["typo"]}),
        json!({"set_overrides":[{"texture_set_id":999,"bit_depth":16}]}),
        json!({"set_overrides":[{"texture_set_id":1,"bit_depth":12}]}),
        json!({"set_overrides":[{"texture_set_id":1,"maps":[]}]}),
        json!({"set_overrides":[{"texture_set_id":1,"typo":16}]}),
        json!({"set_overrides":[{"texture_set_id":1},{"texture_set_id":1}]}),
    ] {
        let mut params =
            json!({"expected_revision":0,"path":"outputs/not-published-selective-export"});
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let error = session
            .command("asset.export", params.clone(), &root)
            .unwrap_err();
        assert!(
            !error.contains("hardware GPU"),
            "validation must precede GPU/job acquisition: {params}: {error}"
        );
        assert_eq!(session.revision, 0);
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), history);
    }
    let error = session
        .command(
            "asset.export",
            json!({"expected_revision":999,"path":"outputs/stale-export",
        "texture_sets":[1],"maps":["normal"]}),
            &root,
        )
        .unwrap_err();
    assert!(error.to_lowercase().contains("revision"));
    assert!(!root.join("outputs/not-published-selective-export").exists());
}

#[test]
fn export_plan_and_template_portability_need_no_gpu_or_authored_mutation() {
    use texture_workshop::asset::export::template::OutputTemplate;
    let mut session = session();
    let before = session.document.clone();
    let history = session.history.counts();
    let root = std::env::temp_dir().join(format!(
        "tw-export-template-contract-{}",
        std::process::id()
    ));
    assert!(!root.exists());
    std::fs::create_dir(&root).unwrap();
    let mut template = OutputTemplate::default();
    template.filename = "{set_id}_{map}".into();
    template.outputs.retain(|o| o.id == "base_color");
    template.outputs[0].id = "albedo".into();
    let template = serde_json::to_value(template).unwrap();
    let params = json!({"expected_revision":0,"preset":"standard","format":"tiff","template":template,"maps":["albedo"],"limit":1});
    let plan = session
        .command("asset.export.plan", params.clone(), &root)
        .unwrap();
    assert_eq!(plan["total_sets"], 1);
    assert_eq!(plan["sets"][0]["outputs"][0]["filename"], "1_albedo.tif");
    assert_eq!(plan["sets"][0]["outputs"][0]["bit_depth"], 8);
    assert!(plan["next_offset"].is_null());
    let save = json!({"expected_revision":0,"path":"template.json","template":template});
    let mut stale = save.clone();
    stale["expected_revision"] = json!(1);
    assert!(
        session
            .command("asset.export.template.save", stale, &root)
            .is_err()
    );
    assert!(!root.join("template.json").exists());
    session
        .command("asset.export.template.save", save.clone(), &root)
        .unwrap();
    assert!(
        session
            .command("asset.export.template.save", save, &root)
            .is_err()
    );
    let loaded = session
        .command(
            "asset.export.template.get",
            json!({"path":"template.json"}),
            &root,
        )
        .unwrap();
    assert_eq!(loaded["template"], template);
    let mut file = params.clone();
    file.as_object_mut().unwrap().remove("template");
    file["template_file"] = json!("template.json");
    assert_eq!(
        session.command("asset.export.plan", file, &root).unwrap(),
        plan
    );
    let mut both = params;
    both["template_file"] = json!("template.json");
    assert!(session.command("asset.export.plan", both, &root).is_err());
    assert_eq!(session.revision, 0);
    assert_eq!(session.document, before);
    assert_eq!(session.history.counts(), history);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn polygon_edits_reject_crossings_and_stale_revisions_without_mutation() {
    let mut session = session();
    let root = std::env::current_dir().unwrap();
    let layer = session.command("asset.layer.add", json!({"expected_revision":0,"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}), &root).unwrap()["selected_layer"].clone();
    let stroke = json!({"evaluator_version":1,"reference_resolution":[64,64],"mode":"paint","brush":texture_workshop::asset::Brush::default(),"path":{"space":"uv_polygon","points":[[0.1,0.1],[0.8,0.8],[0.1,0.8],[0.8,0.1]]}});
    let before = session.document.clone();
    let history = session.history.counts();
    assert!(
        session
            .command(
                "paint.stroke",
                json!({"expected_revision":1,"texture_set_id":1,"layer_id":layer,"stroke":stroke}),
                &root
            )
            .is_err()
    );
    assert_eq!(session.document, before);
    assert_eq!(session.revision, 1);
    assert_eq!(session.history.counts(), history);
    let mut valid = stroke;
    valid["path"]["points"] = json!([[0.1, 0.1], [0.8, 0.1], [0.1, 0.8]]);
    assert!(
        session
            .command(
                "paint.stroke",
                json!({"expected_revision":0,"texture_set_id":1,"layer_id":layer,"stroke":valid}),
                &root
            )
            .is_err()
    );
    assert_eq!(session.document, before);
    session
        .command(
            "paint.stroke",
            json!({"expected_revision":1,"texture_set_id":1,"layer_id":layer,"stroke":valid}),
            &root,
        )
        .unwrap();
    assert_eq!(session.revision, 2);
}

#[test]
fn reopening_external_changes_refreshes_owned_save_baseline() {
    let root = std::env::temp_dir().join(format!(
        "tw-reopen-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("project.twproj");
    let mut session = session();
    texture_workshop::asset::archive::save_new(&path, &session.document).unwrap();
    let before = session.document.clone();
    assert!(
        session
            .command(
                "project.open",
                json!({"expected_revision":0,"path":"project.twproj","read_only":"true"}),
                &root
            )
            .is_err()
    );
    assert_eq!(session.document, before);
    assert_eq!(session.revision, 0);
    assert!(!session.read_only);
    session.open_project(0, &path, false).unwrap();
    let mut external = session.document.clone();
    external.name = "External edit".into();
    let external_bytes = texture_workshop::asset::archive::encode(&external).unwrap();
    std::fs::write(&path, &external_bytes).unwrap();
    session.open_project(1, &path, false).unwrap();
    assert_eq!(session.document, external);
    session
        .edit(2, |document| {
            document.name = "After reopen".into();
            Ok(())
        })
        .unwrap();
    session
        .command(
            "project.save",
            json!({"expected_revision":3,"path":"project.twproj","replace":true}),
            &root,
        )
        .unwrap();
    assert_eq!(
        texture_workshop::asset::archive::load(&path).unwrap(),
        session.document
    );
    let saved = std::fs::read(&path).unwrap();
    let before = session.document.clone();
    let history = session.history.counts();
    std::fs::write(&path, b"invalid archive").unwrap();
    assert!(session.open_project(3, &path, false).is_err());
    assert_eq!(session.document, before);
    assert_eq!(session.revision, 3);
    assert_eq!(session.history.counts(), history);
    std::fs::write(&path, saved).unwrap();
    session
        .command(
            "project.save",
            json!({"expected_revision":3,"path":"project.twproj","replace":true}),
            &root,
        )
        .unwrap();
    drop(session);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn supplied_parameter_types_are_checked_before_execution() {
    use texture_workshop::session::schema::validate_parameters;
    for (method, params) in [
        (
            "project.open",
            json!({"expected_revision":0,"path":"project.twproj","read_only":"true"}),
        ),
        (
            "project.save",
            json!({"expected_revision":0,"path":"project.twproj","replace":0}),
        ),
        (
            "asset.export",
            json!({"expected_revision":0,"path":"export","preset":false}),
        ),
        (
            "paint.stroke_file",
            json!({"expected_revision":0,"texture_set_id":1,"layer_id":1,"path":"stroke.json","mask":"false"}),
        ),
        (
            "asset.layer.add",
            json!({"expected_revision":0,"texture_set_id":1,"name":"Projection","operation":{"type":"projection","repeat":"false"}}),
        ),
        (
            "asset.layer.add",
            json!({"expected_revision":0,"texture_set_id":1,"name":"Fill","operation":{"type":"fill"},"channels":{"roughness":[0,0,"bad",1]}}),
        ),
    ] {
        assert!(
            validate_parameters(method, &params, false).is_err(),
            "{method}: {params}"
        );
    }
}

#[test]
fn wrong_transaction_types_are_atomic_and_nested_defaults_remain_supported() {
    let mut session = session();
    let root = std::env::current_dir().unwrap();
    let added = session.command("asset.layer.add", json!({"expected_revision":0,"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}), &root).unwrap();
    let before = session.document.clone();
    let stroke = json!({"evaluator_version":1,"reference_resolution":[64,64],"mode":"paint",
        "brush":texture_workshop::asset::Brush::default(),"path":{"space":"uv","points":[[0.5,0.5,1]]}});
    let result = session.command("transaction.apply", json!({"expected_revision":1,"commands":[
        {"method":"asset.layer.add","params":{"texture_set_id":1,"name":"First","operation":{"type":"fill"}}},
        {"method":"paint.stroke","params":{"texture_set_id":1,"layer_id":added["selected_layer"],"stroke":stroke,"mask":"true"}}
    ]}), &root);
    assert!(result.is_err());
    assert_eq!(session.document, before);
    assert_eq!(session.revision, 1);
    assert_eq!(session.history.counts(), (1, 0));
    // Missing clone_offset retains its serde default, and missing mask paints
    // the selected layer. The same stroke also accepts an explicit mask flag.
    session.command("paint.stroke", json!({"expected_revision":1,"texture_set_id":1,"layer_id":added["selected_layer"],"stroke":stroke}), &root).unwrap();
    session.command("paint.stroke", json!({"expected_revision":2,"texture_set_id":1,"layer_id":added["selected_layer"],"stroke":stroke,"mask":true}), &root).unwrap();
}

#[test]
fn asset_commands_target_the_shared_document_and_retries_do_not_duplicate_edits() {
    let mut session = session();
    let root = std::env::current_dir().unwrap();
    let project = session.command("project.get", json!({}), &root).unwrap();
    let request = json!({"expected_revision":0,"session_id":project["session_id"],"request_id":"create-red","texture_set_id":1,"name":"Red","operation":{"type":"fill"},"channels":{"base_color":[1,0,0,1]}});
    let first = session
        .command("asset.layer.add", request.clone(), &root)
        .unwrap();
    let again = session
        .command("asset.layer.add", request.clone(), &root)
        .unwrap();
    assert_eq!(first, again);
    assert_eq!(session.revision, 1);
    assert_eq!(
        session.document.asset.as_ref().unwrap().texture_sets[0]
            .layers
            .len(),
        1
    );
    let mut changed = request;
    changed["name"] = json!("Different");
    assert!(session.command("asset.layer.add", changed, &root).is_err());
    let before = session.document.clone();
    assert!(session.command("asset.layer.remove",json!({"expected_revision":0,"texture_set_id":1,"layer_id":first["selected_layer"]}),&root).is_err());
    assert_eq!(before, session.document);
    assert!(!project.to_string().contains("vertices"));
}

#[test]
fn a_failed_transaction_leaves_all_layers_and_ids_unchanged() {
    let mut session = session();
    let root = std::env::current_dir().unwrap();
    let before = session.document.clone();
    let result=session.command("transaction.apply",json!({"expected_revision":0,"commands":[
        {"method":"asset.layer.add","params":{"texture_set_id":1,"name":"One","operation":{"type":"fill"}}},
        {"method":"asset.layer.remove","params":{"texture_set_id":1,"layer_id":999}}
    ]}),&root);
    assert!(result.is_err());
    assert_eq!(session.revision, 0);
    assert_eq!(session.document, before);
    assert_eq!(session.history.counts(), (0, 0));
}

#[test]
fn native_legacy_mutations_cannot_mix_tile_data_into_asset_projects() {
    let mut app = texture_workshop::app::Workbench::demo().unwrap();
    app.session = session();
    let root = std::env::current_dir().unwrap();
    let before = app.document.clone();
    for method in [
        "material.remove",
        "project.rename",
        "source.import",
        "workspace.action",
    ] {
        let result = app.handle_agent(method, json!({"expected_revision":0,"slot":"roughness","name":"Other","path":"missing.png","action":"bypass"}), &root);
        assert!(
            result.is_err(),
            "{method} must use asset-specific mutation routing"
        );
        assert_eq!(app.document, before);
        assert_eq!(app.revision, 0);
    }
}

#[test]
fn command_typos_are_rejected_before_any_authored_change() {
    let mut session = session();
    let root = std::env::current_dir().unwrap();
    let before = session.document.clone();
    let params = json!({"expected_revision":0,"texture_set_id":1,"name":"Fill","operation":{"type":"fill"},"opactiy":0.2});
    assert!(
        session
            .command("asset.layer.add", params.clone(), &root)
            .is_err()
    );
    let mut nested = params;
    nested.as_object_mut().unwrap().remove("expected_revision");
    assert!(session.command("transaction.apply", json!({"expected_revision":0,"commands":[{"method":"asset.layer.add","params":nested}]}), &root).is_err());
    assert_eq!(session.document, before);
    assert_eq!(session.revision, 0);
    assert_eq!(session.history.counts(), (0, 0));
}

#[test]
fn removing_a_layer_requires_only_its_explicit_target() {
    let mut session = session();
    let root = std::env::current_dir().unwrap();
    let added = session.command("asset.layer.add",json!({"expected_revision":0,"texture_set_id":1,"name":"Fill","operation":{"type":"fill"}}),&root).unwrap();
    session
        .command(
            "asset.layer.remove",
            json!({"expected_revision":1,"texture_set_id":1,"layer_id":added["selected_layer"]}),
            &root,
        )
        .unwrap();
    assert!(session.asset().unwrap().texture_sets[0].layers.is_empty());
    assert_eq!(session.revision, 2);
}
