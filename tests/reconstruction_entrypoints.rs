use serde_json::json;
use texture_workshop::{app::Workbench, document::Operation};

#[test]
fn bridge_new_reconstruction_has_one_method_even_when_surface_is_omitted_or_null() {
    let mut app = Workbench::demo().unwrap();
    for settings in [json!({}), json!({"surface":null})] {
        app.handle_agent(
            "layer.add",
            json!({"expected_revision":app.revision,
            "name":"Reconstruction", "operation":{"type":"reconstruction", "settings":settings}}),
            &std::env::current_dir().unwrap(),
        )
        .unwrap();
        let Operation::Reconstruction { settings, .. } =
            &app.document.layers.last().unwrap().operation
        else {
            panic!()
        };
        assert!(
            settings.surface.is_some(),
            "new authoring must not select old procedural relief"
        );
    }
}

#[test]
fn previous_inspector_index_redirects_to_layer_properties_without_dirtying_project() {
    let mut app = Workbench::demo().unwrap();
    let revision = app.revision;
    app.handle_agent(
        "view.set",
        json!({"expected_revision":revision,"inspector":3}),
        &std::env::current_dir().unwrap(),
    )
    .unwrap();
    let view = app
        .handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    assert_eq!(view["inspector"], 0);
    assert_eq!(app.revision, revision);
}

#[test]
fn explicit_external_map_inputs_remain_separate_from_procedural_method_selection() {
    let mut app = Workbench::demo().unwrap();
    app.handle_agent(
        "layer.add",
        json!({"expected_revision":app.revision,
        "name":"Imported geometry", "operation":{"type":"reconstruction",
        "settings":{"imported_geometry":true}}}),
        &std::env::current_dir().unwrap(),
    )
    .unwrap();
    let Operation::Reconstruction { settings, .. } = &app.document.layers.last().unwrap().operation
    else {
        panic!()
    };
    assert!(settings.imported_geometry);
    assert!(settings.surface.is_none());
}
