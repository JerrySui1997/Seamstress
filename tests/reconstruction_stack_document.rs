use std::sync::Arc;
use texture_workshop::{
    document::{Document, Operation},
    engine::import_source,
    history::History,
    pixels::{MapKind, Pixels},
    presets::Workflow,
    preview::{MapSlot, Material},
    reconstruction::{self, ReconstructionBranch, ReconstructionSettings, StoredBundle},
};

fn branch(seed: u64) -> Arc<ReconstructionBranch> {
    let image = Pixels::new(8, 8, 3, vec![0.4; 8 * 8 * 3]).unwrap();
    let mut settings = ReconstructionSettings::default();
    settings.seed = seed;
    settings.analysis.family = reconstruction::MaterialFamily::Continuous;
    let graph = reconstruction::analysis::analyze(&image, &settings.analysis, &|| false).unwrap();
    let mut branch = ReconstructionBranch {
        enabled: true,
        input_hash: reconstruction::input_hash(&image),
        stack_hash: "a".repeat(64),
        input: import_source("input", None, &image.png().unwrap()).unwrap(),
        graph: Arc::new(graph),
        settings,
        repairs: vec![],
        bundle: None,
    };
    branch.bundle = Some(Arc::new(StoredBundle {
        maps: Default::default(),
        settings_hash: reconstruction::settings_hash(&branch),
        algorithm: "native-test".into(),
        metrics: Default::default(),
    }));
    Arc::new(branch)
}
fn add(document: &mut Document, branch: Arc<ReconstructionBranch>) -> u64 {
    document
        .add(
            "Reconstruction",
            Operation::Reconstruction {
                settings: branch.settings.clone(),
                state: Some(branch),
                sources: Material::default(),
            },
        )
        .unwrap()
}

#[test]
fn legacy_v2_migrates_topmost_without_changing_existing_ids_or_branch() {
    let original = branch(7);
    let mut doc = Document::default();
    doc.version = 2;
    let crop = doc
        .add("Crop", Operation::Crop { rect: [0, 0, 8, 8] })
        .unwrap();
    doc.reconstruction = Some(original.clone());
    let migrated = Document::from_json(&serde_json::to_string(&doc).unwrap()).unwrap();
    assert_eq!(migrated.version, 3);
    assert_eq!(migrated.layers[0].id, crop);
    assert_eq!(migrated.reconstruction_ids(), vec![2]);
    assert_eq!(migrated.reconstruction_state(2), Some(&original));
    assert_eq!(migrated.reconstruction.as_ref(), Some(&original));
}

#[test]
fn v3_saves_each_state_once_and_selection_mirror_does_not_dirty_document() {
    let mut doc = Document::default();
    let a = add(&mut doc, branch(1));
    let b = add(&mut doc, branch(2));
    doc.sync_reconstruction_alias(Some(a));
    let before = doc.clone();
    doc.sync_reconstruction_alias(Some(b));
    assert_eq!(before, doc);
    let json = serde_json::to_value(&doc).unwrap();
    assert_eq!(json["version"], 3);
    assert!(json.get("reconstruction").is_none());
    let loaded = Document::from_json(&json.to_string()).unwrap();
    assert_eq!(loaded, doc);
    assert_eq!(
        loaded.reconstruction.as_ref(),
        loaded.reconstruction_state(b)
    );
}

#[test]
fn independent_settings_sources_and_duplicate_preserve_original_graph() {
    let mut doc = Document::default();
    let a = add(&mut doc, branch(1));
    let b = add(&mut doc, branch(2));
    let original = doc.reconstruction_state(a).unwrap().clone();
    let mut settings = doc.reconstruction_settings(b).unwrap().clone();
    settings.seed = 99;
    doc.set_reconstruction_settings(b, settings.clone())
        .unwrap();
    assert_eq!(doc.reconstruction_state(a), Some(&original));
    assert_eq!(doc.reconstruction_state(b).unwrap().settings, settings);
    assert!(doc.reconstruction_state(b).unwrap().bundle.is_none());
    let mut sources = Material::default();
    sources.maps.insert(MapSlot::Height, original.input.clone());
    doc.set_reconstruction_sources(a, sources.clone()).unwrap();
    assert_eq!(doc.reconstruction_state(a).unwrap().graph, original.graph);
    assert!(doc.reconstruction_state(a).unwrap().bundle.is_none());
    assert!(doc.reconstruction_sources(b).unwrap().maps.is_empty());
    let duplicate = doc.duplicate(a).unwrap();
    assert!(doc.reconstruction_state(duplicate).is_none());
    assert_eq!(doc.reconstruction_sources(duplicate), Some(&sources));
    assert_eq!(
        doc.reconstruction_settings(duplicate),
        doc.reconstruction_settings(a)
    );
}

#[test]
fn workflows_are_source_independent_and_apply_with_fresh_empty_state() {
    let mut doc = Document::default();
    let id = add(&mut doc, branch(4));
    let mut sources = Material::default();
    sources.maps.insert(
        MapSlot::Normal,
        doc.reconstruction_state(id).unwrap().input.clone(),
    );
    doc.set_reconstruction_sources(id, sources).unwrap();
    let workflow = Workflow::capture(&doc);
    assert_eq!(workflow.version, 2);
    let json = serde_json::to_string(&workflow).unwrap();
    assert!(!json.contains("encoded_base64"));
    let workflow = Workflow::parse(&json).unwrap();
    workflow.apply_to(&mut doc).unwrap();
    assert_ne!(doc.reconstruction_ids(), vec![id]);
    let new_id = doc.reconstruction_ids()[0];
    assert!(doc.reconstruction_state(new_id).is_none());
    assert!(doc.reconstruction_sources(new_id).unwrap().maps.is_empty());
    assert_eq!(doc.reconstruction_settings(new_id).unwrap().seed, 4);
    assert!(doc.reconstruction.is_none());
}

#[test]
fn history_restores_independent_nodes_without_derived_png_caches() {
    let mut doc = Document::default();
    let a = add(&mut doc, branch(1));
    let b = add(&mut doc, branch(2));
    doc.sync_reconstruction_alias(Some(a));
    let mut history = History::default();
    history.record(doc.clone());
    doc.set_reconstruction_state(a, None).unwrap();
    doc.remove(b).unwrap();
    assert!(history.undo(&mut doc));
    assert_eq!(doc.reconstruction_ids(), vec![a, b]);
    assert_eq!(doc.reconstruction_state(a).unwrap().settings.seed, 1);
    assert_eq!(doc.reconstruction_state(b).unwrap().settings.seed, 2);
    assert!(doc.reconstruction_state(a).unwrap().bundle.is_none());
    assert!(doc.reconstruction_state(b).unwrap().bundle.is_none());
    assert!(doc.reconstruction.as_ref().unwrap().bundle.is_none());
}

#[test]
fn recipes_reject_active_reconstruction_and_ignore_bypassed_layers() {
    let mut doc = Document::default();
    doc.source = Some(branch(1).input.clone());
    let id = add(&mut doc, branch(2));
    assert!(
        texture_workshop::recipe::compile(&doc)
            .unwrap_err()
            .contains("material")
    );
    doc.layers.iter_mut().find(|l| l.id == id).unwrap().enabled = false;
    let recipe = texture_workshop::recipe::compile(&doc).unwrap();
    assert!(recipe.steps.is_empty());
    let pixels = Pixels::new(8, 8, 3, vec![0.4; 8 * 8 * 3]).unwrap();
    assert_eq!(
        texture_workshop::recipe::replay(&pixels, &recipe, MapKind::Colour).unwrap(),
        pixels
    );
}

#[test]
fn invalid_node_bindings_and_unsupported_sources_are_rejected() {
    let mut doc = Document::default();
    let id = add(&mut doc, branch(1));
    let mut json = serde_json::to_value(&doc).unwrap();
    json["layers"][0]["operation"]["settings"]["seed"] = 55.into();
    assert!(Document::from_json(&json.to_string()).is_err());
    let mut json = serde_json::to_value(&doc).unwrap();
    json["layers"][0]["operation"]["state"]["bundle"]["settings_hash"] = "wrong".into();
    assert!(Document::from_json(&json.to_string()).is_err());
    let mut json = serde_json::to_value(&doc).unwrap();
    json["layers"][0]["operation"]["state"]["input_hash"] = "bad".into();
    assert!(Document::from_json(&json.to_string()).is_err());
    let mut sources = Material::default();
    sources
        .maps
        .insert(MapSlot::Metallic, branch(1).input.clone());
    assert!(doc.set_reconstruction_sources(id, sources).is_err());
    let crop = doc
        .add("crop", Operation::Crop { rect: [0, 0, 1, 1] })
        .unwrap();
    assert!(doc.set_reconstruction_state(crop, None).is_err());
    assert!(
        doc.set_reconstruction_settings(crop, Default::default())
            .is_err()
    );
    assert!(
        doc.set_reconstruction_sources(crop, Material::default())
            .is_err()
    );
}

#[test]
fn legacy_imported_geometry_snapshots_only_height_and_normal_sources() {
    let mut legacy = Document::default();
    legacy.version = 2;
    let mut state = (*branch(8)).clone();
    state.settings.imported_geometry = true;
    state.bundle = None;
    let state = Arc::new(state);
    legacy.reconstruction = Some(state.clone());
    for slot in [MapSlot::Height, MapSlot::Normal, MapSlot::Roughness] {
        legacy.material.maps.insert(slot, state.input.clone());
    }
    let loaded = Document::from_json(&serde_json::to_string(&legacy).unwrap()).unwrap();
    let id = loaded.reconstruction_ids()[0];
    let sources = loaded.reconstruction_sources(id).unwrap();
    assert_eq!(sources.maps.len(), 2);
    assert_eq!(sources.maps.get(&MapSlot::Height), Some(&state.input));
    assert_eq!(sources.maps.get(&MapSlot::Normal), Some(&state.input));
    assert_eq!(loaded.reconstruction_state(id), Some(&state));
}

#[test]
fn legacy_bypass_remains_bypassed_after_migration() {
    let mut legacy = Document::default();
    legacy.version = 2;
    let mut state = (*branch(8)).clone();
    state.enabled = false;
    legacy.reconstruction = Some(Arc::new(state));
    let loaded = Document::from_json(&serde_json::to_string(&legacy).unwrap()).unwrap();
    assert!(!loaded.layers.last().unwrap().enabled);
    assert!(!loaded.reconstruction.as_ref().unwrap().enabled);
}

#[test]
fn bound_alias_follows_updates_and_removal_without_becoming_authoritative() {
    let mut doc = Document::default();
    let a = add(&mut doc, branch(3));
    let b = add(&mut doc, branch(5));
    doc.sync_reconstruction_alias(Some(a));
    let replacement = branch(17);
    doc.set_reconstruction_state(a, Some(replacement.clone()))
        .unwrap();
    assert_eq!(doc.reconstruction_settings(a), Some(&replacement.settings));
    assert_eq!(doc.reconstruction.as_ref(), Some(&replacement));
    doc.set_reconstruction_state(a, None).unwrap();
    assert!(doc.reconstruction.is_none());
    assert_eq!(doc.reconstruction_settings(a).unwrap().seed, 17);
    doc.layers.iter_mut().find(|l| l.id == b).unwrap().enabled = false;
    let loaded = Document::from_json(&serde_json::to_string(&doc).unwrap()).unwrap();
    assert!(
        loaded.reconstruction.is_none(),
        "Last enabled node is unanalysed"
    );
    doc.sync_reconstruction_alias(Some(b));
    doc.remove(b).unwrap();
    doc.remove(a).unwrap();
    assert!(doc.reconstruction.is_none());
}

#[test]
fn unresolved_reconstruction_in_a_recipe_is_an_explicit_error() {
    let source = Pixels::new(8, 8, 3, vec![0.4; 8 * 8 * 3]).unwrap();
    let recipe = texture_workshop::recipe::Recipe {
        version: 1,
        source_size: [8, 8],
        steps: vec![texture_workshop::recipe::Step::Operation {
            operation: Operation::Reconstruction {
                settings: Default::default(),
                state: None,
                sources: Default::default(),
            },
        }],
    };
    assert!(
        texture_workshop::recipe::replay(&source, &recipe, MapKind::Colour)
            .unwrap_err()
            .contains("Reconstruction")
    );
}
