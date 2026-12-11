use texture_workshop::{
    document::{Document, Extensions, Operation},
    engine,
    pixels::{MapKind, Pixels},
};
#[test]
fn bundled_python_sdk_effect_runs_through_the_real_rust_stack() {
    let python = std::env::var("TEXTURE_WORKSHOP_PYTHON").expect("Set TEXTURE_WORKSHOP_PYTHON");
    let source = Pixels::new(
        16,
        16,
        4,
        (0..256).flat_map(|_| [0.2, 0.4, 0.6, 1.]).collect(),
    )
    .unwrap();
    let mut doc = Document {
        source: Some(engine::import_source("Sample", None, &source.png().unwrap()).unwrap()),
        extensions: Extensions {
            python_executable: Some(python),
            search_path: Some(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("extensions")
                    .to_string_lossy()
                    .into(),
            ),
            enabled: vec![],
            trusted_root: None,
        },
        ..Document::default()
    };
    doc.extensions.trusted_root = Some(
        std::fs::canonicalize(doc.extensions.search_path.as_ref().unwrap())
            .unwrap()
            .to_string_lossy()
            .into_owned(),
    );
    doc.add(
        "Warm paint",
        Operation::PythonEffect {
            plugin_id: "example.warm-paint".into(),
            parameters: serde_json::json!({"warmth":0.2}),
        },
    )
    .unwrap();
    assert!(
        engine::evaluate(&doc, MapKind::Colour, &|| false)
            .unwrap_err()
            .contains("not enabled")
    );
    doc.extensions.enabled.push("example.warm-paint".into());
    let output = engine::evaluate(&doc, MapKind::Colour, &|| false).unwrap();
    let p = output.output.pixel(5, 5);
    assert!(p[0] > 0.23 && p[2] < 0.5);
    assert_eq!(p[3], 1.);
}

#[test]
fn trust_does_not_follow_an_extension_id_into_a_different_directory() {
    let source = Pixels::new(16, 16, 3, vec![0.4; 768]).unwrap();
    let mut doc = Document {
        source: Some(engine::import_source("source", None, &source.png().unwrap()).unwrap()),
        ..Document::default()
    };
    doc.extensions.python_executable = Some("not-used".into());
    doc.extensions.search_path = Some(env!("CARGO_MANIFEST_DIR").into());
    doc.extensions.trusted_root = Some("unrelated-root".into());
    doc.extensions.enabled.push("example.warm-paint".into());
    doc.add(
        "Effect",
        Operation::PythonEffect {
            plugin_id: "example.warm-paint".into(),
            parameters: serde_json::json!({}),
        },
    )
    .unwrap();
    assert!(
        engine::evaluate(&doc, MapKind::Colour, &|| false)
            .unwrap_err()
            .contains("directory changed")
    );
}
