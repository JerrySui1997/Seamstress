use texture_workshop::{
    document::{Document, Operation},
    history::History,
    presets,
};

fn diagnostic() -> Operation {
    Operation::Diagnose {
        expected_columns: None,
    }
}

#[test]
fn stack_order_bypass_duplicate_and_stable_ids() {
    let mut doc = Document::default();
    let a = doc.add("First", diagnostic()).unwrap();
    let b = doc.add("Second", Operation::PeriodicSmooth).unwrap();
    let copy = doc.duplicate(a).unwrap();
    assert_ne!(a, copy);
    assert_eq!(
        doc.layers.iter().map(|l| l.id).collect::<Vec<_>>(),
        vec![a, copy, b]
    );
    doc.move_layer(b, 0).unwrap();
    doc.layers[1].enabled = false;
    assert_eq!(
        doc.active().map(|l| l.id).collect::<Vec<_>>(),
        vec![b, copy]
    );
    doc.remove(a).unwrap();
    assert!(doc.move_layer(999, 0).is_err());
    assert!(doc.move_layer(b, 99).is_err());
}

#[test]
fn history_restores_actual_stack_and_new_edit_clears_redo() {
    let mut doc = Document::default();
    let mut history = History::default();
    history.record(doc.clone());
    doc.add("Diagnose", diagnostic()).unwrap();
    assert!(history.undo(&mut doc));
    assert!(doc.layers.is_empty());
    assert!(history.redo(&mut doc));
    assert_eq!(doc.layers.len(), 1);
    history.undo(&mut doc);
    history.record(doc.clone());
    doc.add("Other", diagnostic()).unwrap();
    assert!(!history.redo(&mut doc));
}

#[test]
fn projects_roundtrip_and_reject_duplicate_ids_and_future_versions() {
    let mut doc = Document::default();
    doc.add("Inspect", diagnostic()).unwrap();
    let text = serde_json::to_string(&doc).unwrap();
    assert_eq!(Document::from_json(&text).unwrap(), doc);
    doc.layers.push(doc.layers[0].clone());
    assert!(Document::from_json(&serde_json::to_string(&doc).unwrap()).is_err());
    doc.layers.clear();
    doc.version = 99;
    assert!(Document::from_json(&serde_json::to_string(&doc).unwrap()).is_err());
}

#[test]
fn presets_load_editable_stacks_and_keep_source_identity() {
    assert!(presets::catalog().len() >= 5);
    for preset in presets::catalog() {
        let mut doc = Document::default();
        presets::apply(&mut doc, preset.id).unwrap();
        assert!(!doc.layers.is_empty());
        assert!(matches!(
            doc.layers[0].operation,
            Operation::Diagnose { .. }
        ));
        let text = serde_json::to_string(&doc).unwrap();
        Document::from_json(&text).unwrap();
        if preset.id == "roof" {
            assert!(
                doc.layers
                    .iter()
                    .any(|l| !l.enabled && matches!(l.operation, Operation::Perspective { .. }))
            );
        }
    }
    assert!(presets::apply(&mut Document::default(), "unknown").is_err());
}

#[test]
fn adding_layers_rejects_capacity_and_identity_exhaustion_without_changes() {
    let mut doc = Document::default();
    for _ in 0..128 {
        doc.add("Inspect", diagnostic()).unwrap();
    }
    let before = doc.clone();
    assert!(doc.add("Excess", diagnostic()).is_err());
    assert!(doc.duplicate(doc.layers[0].id).is_err());
    assert_eq!(doc, before);
    let mut doc = Document {
        next_id: u64::MAX,
        ..Document::default()
    };
    assert!(doc.add("Exhausted", diagnostic()).is_err());
}
