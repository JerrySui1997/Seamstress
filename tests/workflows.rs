use texture_workshop::{
    document::{Document, Operation},
    presets::Workflow,
};
#[test]
fn workflow_files_are_source_independent_and_assign_fresh_layer_ids() {
    let mut source = Document {
        name: "Example workflow".into(),
        ..Document::default()
    };
    source
        .add(
            "Measure",
            Operation::Diagnose {
                expected_columns: None,
            },
        )
        .unwrap();
    source.add("Compare", Operation::PeriodicSmooth).unwrap();
    source.layers[1].enabled = false;
    let workflow = Workflow::capture(&source);
    let text = serde_json::to_string(&workflow).unwrap();
    assert!(!text.contains("source"));
    let workflow = Workflow::parse(&text).unwrap();
    let mut target = Document::default();
    target.add("Old", Operation::PeriodicSmooth).unwrap();
    let old_next = target.next_id;
    workflow.apply_to(&mut target).unwrap();
    assert_eq!(target.layers.len(), 2);
    assert!(target.layers[0].id >= old_next);
    assert!(!target.layers[1].enabled);
    let mut invalid = serde_json::to_value(workflow).unwrap();
    invalid["version"] = 99.into();
    assert!(Workflow::parse(&invalid.to_string()).is_err());
}
