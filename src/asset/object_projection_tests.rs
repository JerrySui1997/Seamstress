use super::*;

#[test]
fn quarter_turn_frame_has_known_object_coordinates_and_descriptor_rows() {
    let transform = Transform {
        origin: [2., -1., 3.],
        rotation_degrees: [0., 0., 90.],
        tile_size: [2., 4., 8.],
    };
    transform.validate().unwrap();
    let local = transform.local([-2., 1., 3.]);
    assert!((local - DVec3::new(1., 1., 0.)).length() < 1e-12);
    let mapping = Mapping::ObjectPlanar {
        axis: Axis::Z,
        transform,
        height: HeightTransfer {
            scale_metres: 0.002,
            midlevel: 0.25,
        },
    };
    let rows = mapping.descriptor(Some(0x0123_4567)).unwrap();
    assert_eq!(rows[0], [3., 0., 0x4567 as f32, 0x0123 as f32]);
    assert!(rows[1][0].abs() < 1e-6 && (rows[1][1] - 1.).abs() < 1e-6);
    assert_eq!(rows[1][3], 0.5);
    assert_eq!(rows[4], [2., -1., 3., 0.]);
    assert_eq!(rows[5], [0.002, 0.25, 0., 0.]);
    assert_eq!(rows[6], [2., 4., 8., 0.]);
}

#[test]
fn useful_mesh_defaults_and_explicit_height_units_are_independent() {
    let mesh = super::super::mesh::from_obj(
        b"v -2 0 0\nv 2 0 0\nv -2 2 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "mapping default",
    )
    .unwrap();
    let mapping = Mapping::for_mesh(&mesh, true);
    let rows = mapping.descriptor(None).unwrap();
    assert_eq!(rows[0], [4., 4., 65535., 65535.]);
    assert_eq!(rows[4], [0., 1., 0., 0.]);
    assert_eq!(rows[6], [1., 1., 1., 0.]);
    assert_eq!(rows[5], [0.01, 0.5, 0., 0.]);
    assert_eq!(
        serde_json::to_value(Mapping::default()).unwrap(),
        serde_json::json!({"type":"uv"})
    );
}

#[test]
fn invalid_mapping_is_rejected_and_unknown_fields_are_not_ignored() {
    let mut transform = Transform {
        origin: [0.; 3],
        rotation_degrees: [0.; 3],
        tile_size: [1.; 3],
    };
    transform.tile_size[0] = 0.;
    assert!(transform.validate().is_err());
    transform.tile_size = [1.; 3];
    transform.origin[0] = f32::NAN;
    assert!(transform.validate().is_err());
    assert!(
        HeightTransfer {
            scale_metres: f32::INFINITY,
            midlevel: 0.5
        }
        .validate()
        .is_err()
    );
    assert!(
        HeightTransfer {
            scale_metres: 0.01,
            midlevel: 2.
        }
        .validate()
        .is_err()
    );
    assert!(
        serde_json::from_value::<Mapping>(serde_json::json!({"type":"uv","transform":{}})).is_err()
    );
}

#[test]
fn object_mapping_is_guarded_atomic_owned_undoable_and_portable_with_legacy_uv_omitted() {
    use crate::{asset, document::Document, session::EditorSession};
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    let mesh = asset::mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "portable projection",
    )
    .unwrap();
    let mut project = asset::AssetProject::new(mesh, [16, 16]).unwrap();
    let pixels = crate::pixels::Pixels::new(8, 8, 4, [0.2, 0.4, 0.6, 1.].repeat(64)).unwrap();
    let bytes = pixels.png().unwrap();
    let key = format!("{:x}", Sha256::digest(&bytes));
    project.resources.insert(
        key.clone(),
        Arc::new(asset::Resource {
            name: "Embedded material".into(),
            sha256: key.clone(),
            provenance: None,
            bytes: Arc::new(bytes),
        }),
    );
    let legacy = json!({"type":"projection","images":{"base_color":key},"offset":[0.25,0.5],"scale":[2.,-1.],"rotation":0.5,"repeat":true});
    let operation: asset::MaterialOperation = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(serde_json::to_value(&operation).unwrap(), legacy);
    let mut layer = asset::MaterialLayer::new(2, "UV material", operation);
    layer.channels = [(asset::Channel::BaseColor, [1.; 4])].into();
    project.texture_sets[0].layers.push(layer);
    assert!(!uses_project(&project));
    assert!(asset::archive::project_version(&project) < 9);
    let mapping = Mapping::for_mesh(&project.mesh, true);
    let mut document = Document::default();
    document.set_asset(project).unwrap();
    let mut editor = EditorSession::new(document);
    let root = std::env::current_dir().unwrap();
    let before = editor.document.clone();
    let counts = editor.history.counts();
    let mut updated = legacy.clone();
    updated["mapping"] = json!(mapping);
    let request = json!({"expected_revision":0,"session_id":editor.session_id,"request_id":"object-placement","texture_set_id":1,"layer_id":2,"operation":updated});
    editor
        .command("asset.layer.update", request.clone(), &root)
        .unwrap();
    let authored = editor.document.clone();
    assert_eq!(editor.history.counts(), (counts.0 + 1, 0));
    assert_eq!(
        asset::archive::project_version(authored.asset.as_ref().unwrap()),
        9
    );
    assert_eq!(
        asset::archive::decode(&asset::archive::encode(&authored).unwrap()).unwrap(),
        authored
    );
    for (id, revision, invalid) in [
        ("invalid-tile", editor.revision, true),
        ("stale-placement", 0, false),
    ] {
        let mut rejected = request.clone();
        rejected["request_id"] = json!(id);
        rejected["expected_revision"] = json!(revision);
        if invalid {
            rejected["operation"]["mapping"]["transform"]["tile_size"] = json!([0., 1., 1.]);
        }
        let counts = editor.history.counts();
        let revision = editor.revision;
        assert!(
            editor
                .command("asset.layer.update", rejected, &root)
                .is_err()
        );
        assert_eq!(editor.document, authored);
        assert_eq!(editor.revision, revision);
        assert_eq!(editor.history.counts(), counts);
    }
    editor
        .command(
            "history.undo",
            json!({"expected_revision":editor.revision}),
            &root,
        )
        .unwrap();
    assert_eq!(editor.document, before);
    editor
        .command(
            "history.redo",
            json!({"expected_revision":editor.revision}),
            &root,
        )
        .unwrap();
    assert_eq!(editor.document, authored);
    let copied=editor.command("asset.layer.duplicate",json!({"expected_revision":editor.revision,"session_id":editor.session_id,"request_id":"copy-placement","texture_set_id":1,"layer_id":2}),&root).unwrap()["selected_layer"].as_u64().unwrap();
    let mut copy = updated.clone();
    copy["mapping"]["transform"]["tile_size"] = json!([0.25, 0.5, 1.]);
    editor.command("asset.layer.update",json!({"expected_revision":editor.revision,"session_id":editor.session_id,"request_id":"copy-size","texture_set_id":1,"layer_id":copied,"operation":copy}),&root).unwrap();
    let project = editor.document.asset.as_ref().unwrap();
    assert_eq!(
        serde_json::to_value(&project.layer(1, 2).unwrap().operation).unwrap(),
        updated
    );
    assert_ne!(
        project.layer(1, 2).unwrap().operation,
        project.layer(1, copied).unwrap().operation
    );
    let mut disabled = project.as_ref().clone();
    disabled.texture_sets[0]
        .layers
        .iter_mut()
        .for_each(|l| l.enabled = false);
    assert!(uses_project(&disabled));
    assert_eq!(asset::archive::project_version(&disabled), 9);
}
