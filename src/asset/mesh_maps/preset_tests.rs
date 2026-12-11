use super::*;
use crate::{asset::*, document::Document, session::EditorSession};
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};

fn project(scale: u32) -> AssetProject {
    let obj =
        format!("v 0 0 0\nv {scale} 0 0\nv 0 {scale} 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n");
    AssetProject::new(
        mesh::from_obj(obj.as_bytes(), "preset destination").unwrap(),
        [8, 8],
    )
    .unwrap()
}
fn provider(project: &mut AssetProject, id: u64, value: f32) -> MaterialLayer {
    let (bounds_min, bounds_max) = project.mesh.bounds();
    let imported = import_map(
        project,
        1,
        MeshMapKind::Ao,
        encode_blob(
            MeshMapKind::Ao,
            [1, 1],
            &[[value, value, value, 1.]],
            &|| false,
        )
        .unwrap(),
        &ImportSpec {
            mesh_hash: project.mesh.sha256.clone(),
            bounds_min,
            bounds_max,
            encoding: ImportEncoding::Canonical,
            curvature_scale: 1.,
        },
        &|| false,
        &Default::default(),
    )
    .unwrap();
    project.resources.insert(
        imported.resource.sha256.clone(),
        Arc::new(imported.resource),
    );
    MaterialLayer::new(
        id,
        "Destination maps",
        MaterialOperation::MeshMaps(MeshMapSource {
            settings: Default::default(),
            bindings: BTreeMap::from([(MeshMapKind::Ao, imported.binding)]),
        }),
    )
}
fn document(project: AssetProject) -> Document {
    let mut doc = Document::default();
    doc.set_asset(project).unwrap();
    doc
}

#[test]
fn mesh_maps_consumer_presets_strip_sources_and_resolve_destination_roles_atomically() {
    let mut source = project(1);
    let mut group = MaterialLayer::new(2, "Reusable material", MaterialOperation::Group);
    // Both providers and consumers belong to this group in the source artwork.
    group.channels.retain(|c, _| *c == Channel::BaseColor);
    let mut maps = provider(&mut source, 3, 0.25);
    maps.parent = Some(2);
    let mut fill = MaterialLayer::new(4, "Dirt", MaterialOperation::Fill);
    fill.parent = Some(2);
    fill.mask.effects.push(effects::LayerEffect::new(
        5,
        effects::EffectOperation::Combine {
            source: effects::MaskSource::MeshGenerator {
                generator: Default::default(),
            },
            mode: Default::default(),
            inverted: false,
        },
    ));
    source.texture_sets[0].layers = vec![group, maps, fill];
    let source = document(source);
    let root = std::env::temp_dir().join(format!(
        "tw-map-preset-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    assert!(
        stack_presets::save(
            &root,
            &source,
            &json!({"kind":"material","texture_set_id":1,"layer_id":3,"name":"Maps only"}),
            &|| false
        )
        .unwrap_err()
        .contains("destination mesh")
    );
    let saved = stack_presets::save(
        &root,
        &source,
        &json!({"kind":"material","texture_set_id":1,"layer_id":2,"name":"Reusable dirt"}),
        &|| false,
    )
    .unwrap();
    let selected = json!({"id":saved["id"],"preset_sha256":saved["preset_sha256"]});
    let prepared = stack_presets::prepare_apply(&root, &selected, &|| false).unwrap();
    let template = &prepared.document;
    assert!(template.asset.as_ref().unwrap().resources.is_empty());
    assert!(!uses_project(template.asset.as_ref().unwrap()));
    assert!(mesh_generators::uses_project(
        template.asset.as_ref().unwrap()
    ));
    assert!(prepared.required_mesh.is_none());
    assert_eq!(
        template.asset.as_ref().unwrap().texture_sets[0]
            .layers
            .len(),
        2
    );
    assert!(
        template.validate().is_err(),
        "An unresolved template is not an ordinary authored project"
    );
    let packed = archive::encode_preset_template(template).unwrap();
    assert!(
        archive::decode(&packed).is_err(),
        "Ordinary archive loads remain strict"
    );
    let mut raw_missing = template.clone();
    Arc::make_mut(raw_missing.asset.as_mut().unwrap()).texture_sets[0].layers[1]
        .mask
        .image = Some("missing raw image".into());
    assert!(
        archive::encode_preset_template(&raw_missing)
            .unwrap_err()
            .contains("Missing image resource")
    );
    let mut missing = EditorSession::new(document(project(2)));
    let before = missing.document.clone();
    let mut params = selected.clone();
    params["texture_set_id"] = json!(1);
    params["expected_revision"] = json!(0);
    params["session_id"] = json!(missing.session_id);
    params["request_id"] = json!("missing-maps");
    assert!(
        missing
            .command("asset.preset.apply", params, &root)
            .is_err()
    );
    assert_eq!(missing.revision, 0);
    assert!(
        missing.document == before,
        "Missing-role apply cannot consume IDs/history or commit partial layers"
    );
    let mut destination = project(2);
    let maps = provider(&mut destination, 2, 0.75);
    destination.texture_sets[0].layers.push(maps);
    let destination_hash = destination.mesh.sha256.clone();
    let destination_key = resolve(&destination, 1, MeshMapKind::Ao)
        .unwrap()
        .binding
        .resource
        .clone();
    let mut session = EditorSession::new(document(destination));
    let mut params = selected.clone();
    params["texture_set_id"] = json!(1);
    params["expected_revision"] = json!(0);
    params["session_id"] = json!(session.session_id);
    params["request_id"] = json!("destination-maps");
    session
        .command("asset.preset.apply", params, &root)
        .unwrap();
    session.document.validate().unwrap();
    let accepted = session.document.asset.as_ref().unwrap();
    assert_eq!(accepted.mesh.sha256, destination_hash);
    assert_eq!(accepted.resources.len(), 1);
    assert!(accepted.resources.contains_key(&destination_key));
    assert_eq!(
        resolve(accepted, 1, MeshMapKind::Ao)
            .unwrap()
            .binding
            .resource,
        destination_key
    );
    let reopened = archive::decode(&archive::encode(&session.document).unwrap()).unwrap();
    assert!(
        reopened == session.document,
        "Reopen preserves destination maps and semantic generators"
    );
    let mut stale = session.document.clone();
    if let MaterialOperation::MeshMaps(source) =
        &mut Arc::make_mut(stale.asset.as_mut().unwrap()).texture_sets[0].layers[0].operation
    {
        source.bindings.get_mut(&MeshMapKind::Ao).unwrap().mesh_hash = "0".repeat(64);
    }
    let mut stale = EditorSession::new(stale);
    let before = stale.document.clone();
    let mut params = selected;
    params["texture_set_id"] = json!(1);
    params["expected_revision"] = json!(0);
    params["session_id"] = json!(stale.session_id);
    params["request_id"] = json!("stale-maps");
    assert!(stale.command("asset.preset.apply", params, &root).is_err());
    assert!(
        stale.document == before,
        "Stale binding apply rejects atomically"
    );
    assert_eq!(stale.revision, 0);
    assert!(root.is_absolute() && root.starts_with(std::env::temp_dir()));
    std::fs::remove_dir_all(root).unwrap();
}
