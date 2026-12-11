use serde_json::json;
use texture_workshop::app::Workbench;
#[test]
fn agent_edits_the_actual_editor_and_stale_revisions_are_rejected() {
    let root = std::env::current_dir().unwrap();
    let mut app = Workbench::demo().unwrap();
    let first = app.handle_agent("project.get", json!({}), &root).unwrap();
    let revision = first["revision"].as_u64().unwrap();
    let result=app.handle_agent("layer.add",json!({"expected_revision":revision,"name":"Agent crop","operation":{"type":"crop","rect":[0,0,128,128]}}),&root).unwrap();
    assert!(result["revision"].as_u64().unwrap() > revision);
    assert!(app.document.layers.iter().any(|l| l.name == "Agent crop"));
    let before = app.document.clone();
    let error = app
        .handle_agent(
            "preset.apply",
            json!({"expected_revision":revision,"id":"organic"}),
            &root,
        )
        .unwrap_err();
    assert!(error.contains("revision"));
    assert_eq!(app.document, before);
    assert!(
        app.handle_agent("layer.remove", json!({"id":1}), &root)
            .is_err()
    );
    assert!(!first.to_string().contains("encoded_base64"));
}

#[test]
fn project_inspection_never_embeds_mask_pixels() {
    use std::sync::Arc;
    use texture_workshop::document::{Axes, Emphasis, Operation, SourceAsset};
    let mut app = Workbench::demo().unwrap();
    app.document
        .add(
            "Mask",
            Operation::Cuts {
                overlap: [None, None],
                axes: Axes::Both,
                emphasis: Emphasis::Painted,
                feather: 1,
                mask: Some(Arc::new(SourceAsset {
                    name: "mask".into(),
                    original_path: None,
                    encoded_base64: "x".repeat(4_100_000),
                    sha256: "test".into(),
                })),
            },
        )
        .unwrap();
    let value = app
        .handle_agent("project.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    assert!(!value.to_string().contains("encoded_base64"));
    assert!(value.to_string().len() < 10_000);
    let layer = value["layers"].as_array().unwrap().last().unwrap();
    let mut operation = layer["operation"].clone();
    operation["overlap"] = json!([12, 12]);
    let before = app.document.layers.last().unwrap().operation.clone();
    app.handle_agent(
        "layer.update",
        json!({"expected_revision":app.revision,"id":layer["id"],"operation":operation}),
        &std::env::current_dir().unwrap(),
    )
    .unwrap();
    if let (
        Operation::Cuts { mask: Some(a), .. },
        Operation::Cuts {
            mask: Some(b),
            overlap,
            ..
        },
    ) = (&before, &app.document.layers.last().unwrap().operation)
    {
        assert_eq!(a, b);
        assert_eq!(*overlap, [Some(12), Some(12)]);
    } else {
        panic!("Mask lost on update");
    }
}

#[test]
fn expired_queued_mutation_does_not_execute_when_editor_resumes() {
    use std::time::{Duration, Instant};
    let root = std::env::temp_dir().join(format!("tw-expiry-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let session = root.join("session.json");
    let mut app = Workbench::demo().unwrap();
    app.start_bridge(&root, &session).unwrap();
    let revision = app.revision;
    let caller = std::thread::spawn(move || {
        texture_workshop::bridge::call(
            &session,
            "layer.add",
            json!({"expected_revision":revision,"name":"Expired request","operation":{"type":"periodic_smooth"}}),
        )
    });
    assert!(caller.join().unwrap().unwrap_err().contains("time"));
    let ctx = eframe::egui::Context::default();
    let start = Instant::now();
    let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| app.ui(ctx));
    assert!(start.elapsed() < Duration::from_secs(3));
    assert!(
        !app.document
            .layers
            .iter()
            .any(|l| l.name == "Expired request")
    );
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}
