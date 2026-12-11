use super::*;
use crate::{document::Document, session::EditorSession};
use serde_json::json;
use std::sync::Arc;

fn fixture(label: &str) -> (Document, std::path::PathBuf) {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        label,
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, [8, 8]).unwrap();
    project.texture_sets[0]
        .layers
        .push(MaterialLayer::new(2, "Portable", MaterialOperation::Fill));
    let mut document = Document::default();
    document.set_asset(project).unwrap();
    let mut random = [0; 8];
    getrandom::fill(&mut random).unwrap();
    let root = std::env::temp_dir().join(format!("tw-portable-{:x}", u64::from_le_bytes(random)));
    std::fs::create_dir(&root).unwrap();
    (document, root)
}

#[test]
fn packs_embed_only_used_images_reuse_immutable_bytes_and_apply_to_another_mesh() {
    use sha2::{Digest, Sha256};
    let (mut document, root) = fixture("image source");
    let project = Arc::make_mut(document.asset.as_mut().unwrap());
    let mut used = String::new();
    for value in [0.3, 0.8] {
        let bytes = crate::pixels::Pixels::new(
            8,
            8,
            4,
            (0..64).flat_map(|_| [value, value, value, 1.]).collect(),
        )
        .unwrap()
        .png()
        .unwrap();
        let key = format!("{:x}", Sha256::digest(&bytes));
        project.resources.insert(
            key.clone(),
            Arc::new(Resource {
                name: "Embedded".into(),
                sha256: key.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        if used.is_empty() {
            used = key;
        }
    }
    project.layer_mut(1, 2).unwrap().mask.image = Some(used.clone());
    let params = json!({"kind":"material","texture_set_id":1,"layer_id":2,"name":"Portable image"});
    let saved = stack_presets::save(&root, &document, &params, &|| false).unwrap();
    let again = stack_presets::save(&root, &document, &params, &|| false).unwrap();
    assert_eq!(again["id"], saved["id"]);
    assert_eq!(again["reused"], true);
    let inspected = json!({"id":saved["id"],"preset_sha256":saved["preset_sha256"]});
    let prepared = stack_presets::prepare_apply(&root, &inspected, &|| false).unwrap();
    let portable = prepared.document.asset.as_ref().unwrap();
    assert_eq!(portable.resources.len(), 1);
    assert!(portable.resources.contains_key(&used));
    assert!(prepared.required_mesh.is_none());
    assert!(portable.resource_sources.is_empty());
    let mut mesh = mesh::from_obj(
        b"v 0 0 0\nv 2 0 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "different geometry",
    )
    .unwrap();
    assert_ne!(mesh.sha256, document.asset.as_ref().unwrap().mesh.sha256);
    mesh.name = "Destination".into();
    let mut destination = Document::default();
    destination
        .set_asset(AssetProject::new(mesh, [16, 8]).unwrap())
        .unwrap();
    stack_presets::apply(&mut destination, prepared, &json!({"texture_set_id":1})).unwrap();
    destination.validate().unwrap();
    assert_eq!(
        destination.asset.as_ref().unwrap().resources[&used].bytes,
        document.asset.as_ref().unwrap().resources[&used].bytes
    );
    let observed = std::cell::Cell::new(0);
    assert!(
        stack_presets::prepare_apply_admitted(&root, &inspected, &|| false, &mut |size| {
            observed.set(size);
            Err("scratch denied".into())
        })
        .err()
        .unwrap()
        .contains("scratch denied")
    );
    assert!(observed.get() > 0);
    assert!(stack_presets::prepare_apply(&root, &inspected, &|| true).is_err());
    assert!(root.is_absolute() && root.starts_with(std::env::temp_dir()));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn portable_sampling_stacks_keep_immutable_capture_blobs_through_apply_and_reopen() {
    use sha2::{Digest, Sha256};

    let (mut document, root) = fixture("captured material source");
    let project = Arc::make_mut(document.asset.as_mut().unwrap());
    let mut keys = Vec::new();
    for value in [0.2, 0.4, 0.6, 0.9] {
        let pixels = crate::pixels::Pixels::new(
            8,
            8,
            4,
            (0..64).flat_map(|_| [value, value, value, 1.]).collect(),
        )
        .unwrap();
        let bytes = sampling::encode_map(&pixels, Channel::BaseColor, &|| false).unwrap();
        let key = format!("{:x}", Sha256::digest(&bytes));
        project.resources.insert(
            key.clone(),
            Arc::new(Resource {
                name: "Immutable captured material".into(),
                sha256: key.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        keys.push(key);
    }
    let mut strokes = Vec::new();
    for (mode, key) in [PaintMode::CloneBelow, PaintMode::Blur, PaintMode::Smudge]
        .into_iter()
        .zip(&keys)
    {
        let mut stroke = Stroke {
            protection: None,
            particles: None,
            evaluator_version: 2,
            reference_resolution: [8, 8],
            mode,
            brush: Brush {
                radius: 2.,
                channels: [(Channel::BaseColor, [1.; 4])].into(),
                ..Default::default()
            },
            path: StrokePath::Uv {
                points: vec![[0.25, 0.25, 1.], [0.75, 0.75, 1.]],
            },
            clone_offset: [0.; 2],
            projector: None,
            sampling: Some(sampling::StrokeSampling {
                settings: Default::default(),
                knots: Vec::new(),
                capture: Some(sampling::SourceCapture {
                    mesh_hash: project.mesh.sha256.clone(),
                    texture_set_id: 1,
                    layer_id: 2,
                    source_revision: 0,
                    resolution: [8, 8],
                    rect: [0, 0, 8, 8],
                    images: [(Channel::BaseColor, key.clone())].into(),
                }),
            }),
        };
        if mode == PaintMode::Smudge {
            let knots = sampling::smudge_knots(project, &stroke, &|| false).unwrap();
            stroke.sampling.as_mut().unwrap().knots = knots;
        }
        strokes.push(stroke);
    }
    project.layer_mut(1, 2).unwrap().operation = MaterialOperation::Paint {
        strokes,
        base: None,
    };
    for key in &keys[..3] {
        assert_eq!(
            resources::image_uses(project, key, 0, 0, &|| false)
                .unwrap()
                .total_uses,
            0
        );
    }
    assert!(
        resources::replacement_candidate(project, &keys[0], &keys[1], &|| false)
            .unwrap_err()
            .contains("Captured material samples are immutable")
    );
    let expected = keys[..3]
        .iter()
        .map(|key| (key.clone(), project.resources[key].bytes.clone()))
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut destination_project = AssetProject::new(project.mesh.as_ref().clone(), [8, 8]).unwrap();
    destination_project.texture_sets[0]
        .layers
        .push(MaterialLayer::new(
            2,
            "Existing target",
            MaterialOperation::Fill,
        ));
    document.validate().unwrap();
    let saved = stack_presets::save(
        &root,
        &document,
        &json!({"kind":"material","texture_set_id":1,"layer_id":2,"name":"Captured brush work"}),
        &|| false,
    )
    .unwrap();
    let prepared = stack_presets::prepare_apply(
        &root,
        &json!({"id":saved["id"],"preset_sha256":saved["preset_sha256"]}),
        &|| false,
    )
    .unwrap();
    let mut destination = Document::default();
    destination.set_asset(destination_project).unwrap();
    let applied =
        stack_presets::apply(&mut destination, prepared, &json!({"texture_set_id":1})).unwrap();
    let selected = applied["selected_layer"].as_u64().unwrap();
    destination.validate().unwrap();
    let encoded = archive::encode(&destination).unwrap();
    assert!(root.is_absolute() && root.starts_with(std::env::temp_dir()));
    std::fs::remove_dir_all(root).unwrap();
    let reopened = archive::decode(&encoded).unwrap();
    assert_eq!(reopened, destination);
    let project = reopened.asset.as_ref().unwrap();
    assert_eq!(project.resources.len(), expected.len());
    assert!(!project.resources.contains_key(&keys[3]));
    for (key, bytes) in expected {
        assert_eq!(project.resources[&key].bytes, bytes);
    }
    let MaterialOperation::Paint { strokes, .. } = &project.layer(1, selected).unwrap().operation
    else {
        panic!("Expected restored sampled painting");
    };
    assert_eq!(
        strokes.iter().map(|stroke| stroke.mode).collect::<Vec<_>>(),
        vec![PaintMode::CloneBelow, PaintMode::Blur, PaintMode::Smudge]
    );
    assert!(!strokes[2].sampling.as_ref().unwrap().knots.is_empty());
}

#[test]
fn stack_preset_cancellation_interrupts_archive_decode_after_admission() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::{cell::Cell, io::Write};

    let (_, root) = fixture("decode cancellation");
    let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    archive
        .start_file(
            "invalid-entry",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
    archive.write_all(&[0; 8192]).unwrap();
    let archive = archive.finish().unwrap().into_inner();
    let payload = serde_json::to_vec(&json!({
        "schema":"texture-workshop-stack-preset", "version":1, "kind":"material",
        "name":"Decode cancellation", "tags":[], "required_mesh":null,
        "layer_count":1, "archive":STANDARD.encode(archive)
    }))
    .unwrap();
    assert!(payload.len() < 64 * 1024);
    let saved = brush_presets::publish_data_preset(
        &root,
        "material_preset",
        "Decode cancellation",
        &[],
        &payload,
        &|| false,
    )
    .unwrap();
    let params = json!({"id":saved["id"],"preset_sha256":saved["preset_sha256"]});
    let unhandled = stack_presets::prepare_apply(&root, &params, &|| false)
        .err()
        .unwrap();
    assert!(
        unhandled.contains("Invalid archive entry name"),
        "{unhandled}"
    );

    let admitted = Cell::new(false);
    let decode_polls = Cell::new(0);
    let error = stack_presets::prepare_apply_admitted(
        &root,
        &params,
        &|| {
            if !admitted.get() {
                return false;
            }
            decode_polls.set(decode_polls.get() + 1);
            decode_polls.get() >= 2
        },
        &mut |bytes| {
            // This tiny pack is read in one chunk. Its expanded-entry admission
            // exceeds the complete encoded payload reservation.
            if bytes > payload.len() * 8 {
                admitted.set(true);
            }
            Ok(())
        },
    )
    .err()
    .unwrap();
    assert!(admitted.get());
    // Cancellation starts after decode's first poll. A check only before/after
    // decode would instead return the invalid-entry error observed above.
    assert!(
        decode_polls.get() >= 2,
        "Decoder did not poll cancellation: {error}"
    );
    assert!(error.contains("cancelled"), "{error}");
    assert!(root.is_absolute() && root.starts_with(std::env::temp_dir()));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn selection_masks_keep_geometry_binding_and_remap_references_without_partial_acceptance() {
    let (mut document, root) = fixture("selection source");
    let project = Arc::make_mut(document.asset.as_mut().unwrap());
    project.selections.push(Selection {
        id: 3,
        name: "Face".into(),
        mesh_hash: project.mesh.sha256.clone(),
        triangles: vec![0],
    });
    project
        .layer_mut(1, 2)
        .unwrap()
        .mask
        .effects
        .push(effects::LayerEffect::new(
            4,
            effects::EffectOperation::Combine {
                source: effects::MaskSource::Selection { selection_id: 3 },
                mode: effects::MaskCombine::Multiply,
                inverted: false,
            },
        ));
    let project = project.clone();
    document.set_asset(project).unwrap();
    let mut editor = EditorSession::new(document);
    let saved=editor.command("asset.preset.save",json!({"expected_revision":0,"kind":"mask","texture_set_id":1,"layer_id":2,"name":"Bound mask"}),&root).unwrap();
    let result=editor.command("asset.preset.apply",json!({"session_id":editor.session_id,"request_id":"bound-mask","expected_revision":0,"texture_set_id":1,"layer_id":2,"id":saved["id"],"preset_sha256":saved["preset_sha256"]}),&root).unwrap();
    assert_eq!(result["revision"], 1);
    let project = editor.document.asset.as_ref().unwrap();
    let id = match project.layer(1, 2).unwrap().mask.effects[0].operation {
        effects::EffectOperation::Combine {
            source: effects::MaskSource::Selection { selection_id },
            ..
        } => selection_id,
        _ => panic!("wrong mask"),
    };
    assert_ne!(id, 3);
    assert!(project.selections.iter().any(|s| s.id == id));
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 3 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "wrong mesh",
    )
    .unwrap();
    let mut wrong = Document::default();
    wrong
        .set_asset(AssetProject::new(mesh, [8, 8]).unwrap())
        .unwrap();
    let mut wrong = EditorSession::new(wrong);
    let before = wrong.document.clone();
    let counts = wrong.history.counts();
    let error=wrong.command("asset.preset.apply",json!({"session_id":wrong.session_id,"request_id":"wrong-mesh","expected_revision":0,"texture_set_id":1,"id":saved["id"],"preset_sha256":saved["preset_sha256"]}),&root).unwrap_err();
    assert!(error.contains("matching source mesh"), "{error}");
    assert_eq!(wrong.document, before);
    assert_eq!(wrong.history.counts(), counts);
    assert_eq!(wrong.revision, 0);
    assert!(root.is_absolute() && root.starts_with(std::env::temp_dir()));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn portable_material_and_mask_stacks_apply_with_fresh_ids_one_undo_and_checksum_guards() {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "stack source",
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, [8, 8]).unwrap();
    let mut group = MaterialLayer::new(2, "Portable group", MaterialOperation::Group);
    group.mask.effects.push(effects::LayerEffect::new(
        4,
        effects::EffectOperation::Levels {
            input: [0., 1.],
            gamma: 2.,
            output: [0., 1.],
        },
    ));
    let mut fill = MaterialLayer::new(3, "Independent child", MaterialOperation::Fill);
    fill.parent = Some(2);
    fill.channel_mixing.insert(
        Channel::Height,
        ChannelMixing {
            blend: Some(BlendMode::Maximum),
            ..Default::default()
        },
    );
    project.texture_sets[0].layers = vec![group, fill];
    let mut document = Document::default();
    document.set_asset(project).unwrap();
    let mut source = EditorSession::new(document);
    let mut random = [0; 8];
    getrandom::fill(&mut random).unwrap();
    let root =
        std::env::temp_dir().join(format!("tw-stack-preset-{:x}", u64::from_le_bytes(random)));
    std::fs::create_dir(&root).unwrap();
    let material=source.command("asset.preset.save",json!({"expected_revision":0,"kind":"material","texture_set_id":1,"layer_id":2,"name":"Reusable material"}),&root).unwrap();
    let mask=source.command("asset.preset.save",json!({"expected_revision":0,"kind":"mask","texture_set_id":1,"layer_id":2,"name":"Reusable mask"}),&root).unwrap();
    let inspected = source
        .command("asset.preset.get", json!({"id":material["id"]}), &root)
        .unwrap();
    assert_eq!(inspected["preset_sha256"], material["preset_sha256"]);
    assert!(inspected.get("archive").is_none());
    let baseline = source.document.clone();
    let result=source.command("asset.preset.apply",json!({"session_id":source.session_id,"request_id":"material-apply-1","expected_revision":0,"texture_set_id":1,"id":material["id"],"preset_sha256":material["preset_sha256"]}),&root).unwrap();
    let selected = result["selected_layer"].as_u64().unwrap();
    assert_ne!(selected, 2);
    let asset = source.document.asset.as_ref().unwrap();
    assert_eq!(asset.texture_sets[0].layers.len(), 4);
    assert_eq!(
        asset.layer(1, selected).unwrap().mask.effects[0].operation,
        asset.layer(1, 2).unwrap().mask.effects[0].operation
    );
    assert_ne!(asset.layer(1, selected).unwrap().mask.effects[0].id, 4);
    assert!(
        asset.texture_sets[0]
            .layers
            .iter()
            .any(|l| l.parent == Some(selected))
    );
    let current = source.document.clone();
    for (index,mut params) in [json!({"expected_revision":0,"texture_set_id":1,"id":material["id"],"preset_sha256":material["preset_sha256"]}),json!({"expected_revision":source.revision,"texture_set_id":1,"id":material["id"],"preset_sha256":"0".repeat(64)})].into_iter().enumerate() {
        params["session_id"]=json!(source.session_id);params["request_id"]=json!(format!("bad-{index}"));
        assert!(source.command("asset.preset.apply",params,&root).is_err());assert_eq!(source.document,current);
    }
    source
        .command(
            "history.undo",
            json!({"expected_revision":source.revision}),
            &root,
        )
        .unwrap();
    assert_eq!(source.document, baseline);
    Arc::make_mut(source.document.asset.as_mut().unwrap())
        .layer_mut(1, 3)
        .unwrap()
        .mask
        .inverted = true;
    source.command("asset.preset.apply",json!({"session_id":source.session_id,"request_id":"mask-apply-1","expected_revision":source.revision,"texture_set_id":1,"layer_id":3,"id":mask["id"],"preset_sha256":mask["preset_sha256"]}),&root).unwrap();
    assert!(
        !source
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 3)
            .unwrap()
            .mask
            .inverted
    );
    assert_eq!(
        source
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 3)
            .unwrap()
            .mask
            .effects
            .len(),
        1
    );
    assert!(
        source
            .command(
                "asset.preset.list",
                json!({"kind":"material","query":""}),
                &root
            )
            .unwrap()["assets"]
            .as_array()
            .unwrap()
            .len()
            == 1
    );
    assert!(root.is_absolute() && root.starts_with(std::env::temp_dir()));
    std::fs::remove_dir_all(root).unwrap();
}
