//! L15 authored image dependencies; queued for the completed-batch checkpoint.
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};
use texture_workshop::asset::{
    self,
    resources::{ResourceSource, image_uses, replacement_candidate},
    *,
};

fn fixture() -> (AssetProject, String, String) {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nusemtl first\nf 1/1 2/2 3/3\nusemtl second\nf 1/1 2/2 3/3\n",
        "resource uses",
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, [16, 16]).unwrap();
    let mut keys = Vec::new();
    for (index, colour) in [[0.2, 0.3, 0.4, 1.], [0.7, 0.6, 0.5, 1.]]
        .into_iter()
        .enumerate()
    {
        use sha2::{Digest, Sha256};
        let image = texture_workshop::pixels::Pixels::new(8, 8, 4, colour.repeat(64)).unwrap();
        let bytes = image.png().unwrap();
        let key = format!("{:x}", Sha256::digest(&bytes));
        project.resources.insert(
            key.clone(),
            Arc::new(Resource {
                name: format!("image-{index}"),
                sha256: key.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        keys.push(key);
    }
    let mut stroke:Stroke=serde_json::from_value(json!({"evaluator_version":1,"reference_resolution":[16,16],"mode":"paint","brush":Brush::default(),"path":{"space":"uv","points":[[0.3,0.4,0.6],[0.7,0.6,1]]}})).unwrap();
    stroke.brush.alpha = Some(keys[0].clone());
    let mut projection = MaterialLayer::new(
        3,
        "Projection",
        MaterialOperation::Projection {
            mapping: Default::default(),
            images: BTreeMap::from([
                (Channel::BaseColor, keys[0].clone()),
                (Channel::Height, keys[0].clone()),
            ]),
            offset: [0.1, 0.2],
            scale: [2., 1.],
            rotation: 17.,
            repeat: true,
        },
    );
    projection.mask.image = Some(keys[0].clone());
    projection.mask.strokes.push(stroke.clone());
    project.texture_sets[0].layers.push(projection);
    project.texture_sets[0].layers.push(MaterialLayer::new(
        4,
        "Paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![stroke],
        },
    ));
    (project, keys[0].clone(), keys[1].clone())
}

#[test]
fn quick_mask_images_are_replaced_inside_saved_protection_snapshots() {
    let (mut project, old, new) = fixture();
    let mesh_hash = project.mesh.sha256.clone();
    let MaterialOperation::Paint { strokes, .. } = &mut project.texture_sets[0].layers[1].operation
    else {
        panic!("paint")
    };
    strokes[0].evaluator_version = 2;
    strokes[0].protection = Some(asset::protection::StrokeProtection {
        excluded_parts: vec![],
        excluded_faces: vec![],
        mesh_hash,
        triangles: Some(vec![0]),
        image: Some(old.clone()),
        inverted: true,
    });
    let uses = image_uses(&project, &old, 0, 512, &|| false).unwrap();
    assert!(uses.uses.iter().any(|entry| matches!(
        entry.target,
        asset::resources::ImageTarget::StrokeProtection {
            mask: false,
            stroke: 0
        }
    )));
    let result = replacement_candidate(&project, &old, &new, &|| false)
        .unwrap()
        .project
        .unwrap();
    let MaterialOperation::Paint { strokes, .. } = &result.texture_sets[0].layers[1].operation
    else {
        panic!("paint")
    };
    assert_eq!(
        strokes[0].protection.as_ref().unwrap().image.as_deref(),
        Some(new.as_str())
    );
    assert_eq!(
        strokes[0].protection.as_ref().unwrap().triangles,
        Some(vec![0])
    );
    assert_eq!(
        image_uses(&result, &old, 0, 0, &|| false)
            .unwrap()
            .total_uses,
        0
    );
}
#[test]
fn image_dependency_pages_are_deterministic_complete_and_bounded() {
    let (project, old, _) = fixture();
    let all = image_uses(&project, &old, 0, 128, &|| false).unwrap();
    assert_eq!(all.total_uses, 5);
    assert_eq!(all.uses.len(), 5);
    let first = image_uses(&project, &old, 0, 2, &|| false).unwrap();
    let last = image_uses(&project, &old, 2, 128, &|| false).unwrap();
    assert_eq!(first.next_offset, Some(2));
    assert_eq!([first.uses, last.uses].concat(), all.uses);
    assert_eq!(
        image_uses(&project, &old, 0, 0, &|| false)
            .unwrap()
            .total_uses,
        5
    );
    assert!(
        image_uses(&project, &old, 0, 0, &|| false)
            .unwrap()
            .uses
            .is_empty()
    );
    assert!(
        image_uses(&project, &old, 100, 2, &|| false)
            .unwrap()
            .uses
            .is_empty()
    );
    assert!(image_uses(&project, &old, 0, 513, &|| false).is_err());
}

#[test]
fn image_inventory_filters_layer_bindings_excludes_captures_and_keeps_bounded_pages() {
    use asset::resources::image_inventory;
    use sha2::{Digest, Sha256};
    let (mut project, old, new) = fixture();
    let capture = asset::sampling::MAGIC.to_vec();
    let capture_key = format!("{:x}", Sha256::digest(&capture));
    project.resources.insert(
        capture_key.clone(),
        Arc::new(Resource {
            name: "Immutable capture".into(),
            sha256: capture_key,
            provenance: None,
            bytes: Arc::new(capture),
        }),
    );
    let all = image_inventory(&project, None, 0, 1, &|| false).unwrap();
    assert_eq!(all.total, 2);
    assert_eq!(all.images.len(), 1);
    assert_eq!(all.next_offset, Some(1));
    let scoped = image_inventory(&project, Some((1, 3)), 0, 512, &|| false).unwrap();
    assert_eq!(scoped.total, 1);
    assert_eq!(scoped.images[0].resource, old);
    assert_eq!(scoped.images[0].uses, 4);
    assert!(!scoped.images.iter().any(|image| image.resource == new));
    assert!(image_inventory(&project, Some((1, 99)), 0, 0, &|| false).is_err());
    assert!(image_inventory(&project, None, 0, 513, &|| false).is_err());
    assert!(image_inventory(&project, None, 0, 1, &|| true).is_err());
    assert!(
        image_inventory(&project, None, 0, 0, &|| false)
            .unwrap()
            .images
            .is_empty()
    );
}

#[test]
fn replacement_preserves_artwork_geometry_parameters_and_rejects_invalid_candidates() {
    let (project, old, new) = fixture();
    let before = project.clone();
    let replacement = replacement_candidate(&project, &old, &new, &|| false).unwrap();
    assert_eq!(replacement.replaced_uses, 5);
    let replaced = replacement.project.unwrap();
    assert_eq!(
        image_uses(&replaced, &old, 0, 0, &|| false)
            .unwrap()
            .total_uses,
        0
    );
    assert_eq!(
        image_uses(&replaced, &new, 0, 0, &|| false)
            .unwrap()
            .total_uses,
        5
    );
    let restored = replacement_candidate(&replaced, &new, &old, &|| false)
        .unwrap()
        .project
        .unwrap();
    assert_eq!(restored, before, "Only resource references may change");
    assert!(Arc::ptr_eq(&project.mesh, &replaced.mesh));
    assert!(replacement_candidate(&project, &old, &new, &|| true).is_err());
    assert!(replacement_candidate(&project, &old, &"0".repeat(64), &|| false).is_err());
    assert_eq!(project, before);
    assert!(
        replacement_candidate(&project, &old, &old, &|| false)
            .unwrap()
            .project
            .is_none()
    );
}

#[test]
fn history_counts_tracked_source_storage_and_evicts_older_steps() {
    let (mut project, old, _) = fixture();
    let mut original = texture_workshop::document::Document::default();
    original.set_asset(project.clone()).unwrap();
    let mut history = texture_workshop::history::History::default();
    history.record(original);
    let baseline = history.retained_bytes();
    let path = format!("{}paint.png", "sources/".repeat(350));
    let path_bytes = path.len();
    project
        .resource_sources
        .insert(old, vec![ResourceSource::Workspace { path }]);
    let mut tracked = texture_workshop::document::Document::default();
    tracked.set_asset(project).unwrap();
    let mut tracked_history = texture_workshop::history::History::default();
    tracked_history.record(tracked.clone());
    assert!(tracked_history.retained_bytes() >= baseline + path_bytes);
    history.configure(20, baseline + path_bytes / 2);
    history.record(tracked);
    assert_eq!(
        history.counts(),
        (1, 0),
        "Source metadata must count toward the history budget"
    );
}

#[test]
fn tracked_workspace_sources_are_portable_data_with_strict_containment() {
    for path in ["images/paint.png", "images\\paint.png", "纹理/颜色.png"] {
        ResourceSource::Workspace { path: path.into() }
            .validate()
            .unwrap();
    }
    for path in [
        "../paint.png",
        "images/../paint.png",
        "C:/paint.png",
        "/paint.png",
        "\\\\server\\paint.png",
        "a//b.png",
        "",
    ] {
        assert!(
            ResourceSource::Workspace { path: path.into() }
                .validate()
                .is_err(),
            "{path}"
        );
    }
    let source = ResourceSource::Workspace {
        path: "images/paint.png".into(),
    };
    assert_eq!(
        serde_json::from_value::<ResourceSource>(serde_json::to_value(&source).unwrap()).unwrap(),
        source
    );
    assert_eq!(source.identity(), source.clone().identity());
}

#[test]
fn captured_projector_images_stencils_masks_and_other_sets_are_all_authored_dependencies() {
    let (mut project, old, new) = fixture();
    let mut stroke:Stroke=serde_json::from_value(json!({"evaluator_version":2,"reference_resolution":[16,16],"mode":"paint","brush":Brush::default(),
        "path":{"space":"surface","mesh_hash":project.mesh.sha256,"radius_world":0.1,"points":[{"triangle":0,"barycentric":[0.3,0.3,0.4],"pressure":0.7}]}})).unwrap();
    stroke.brush.alpha = Some(old.clone());
    let settings = asset::projector::ProjectorSettings {
        enabled: true,
        images: BTreeMap::from([(Channel::BaseColor, old.clone())]),
        stencil: Some(asset::projector::StencilSettings {
            image: old.clone(),
            ..Default::default()
        }),
        ..Default::default()
    };
    stroke.projector = settings
        .capture(
            &project.mesh.sha256,
            CapturedBrushView {
                camera: asset::geometry::Camera::framed(&project.mesh),
                viewport: [64, 64],
            },
        )
        .unwrap();
    if let MaterialOperation::Paint { strokes, .. } =
        &mut project.texture_sets[0].layers[1].operation
    {
        strokes.push(stroke.clone());
    }
    project.texture_sets[0].layers[1]
        .mask
        .strokes
        .push(stroke.clone());
    let mut other = MaterialLayer::new(5, "Other set", MaterialOperation::Fill);
    other.mask.image = Some(old.clone());
    // UV strokes work on either set without rewriting geometry-bound samples.
    other
        .mask
        .strokes
        .push(project.texture_sets[0].layers[0].mask.strokes[0].clone());
    project.texture_sets[1].layers.push(other);
    let before = project.clone();
    assert_eq!(
        image_uses(&project, &old, 0, 0, &|| false)
            .unwrap()
            .total_uses,
        13
    );
    let replaced = replacement_candidate(&project, &old, &new, &|| false)
        .unwrap()
        .project
        .unwrap();
    assert_eq!(
        image_uses(&replaced, &new, 0, 0, &|| false)
            .unwrap()
            .total_uses,
        13
    );
    assert_eq!(
        replacement_candidate(&replaced, &new, &old, &|| false)
            .unwrap()
            .project
            .unwrap(),
        before
    );
    assert!(
        replaced
            .resources
            .values()
            .zip(before.resources.values())
            .all(|(a, b)| Arc::ptr_eq(a, b))
    );
}

#[test]
fn tracked_sources_require_v5_and_reopen_without_accessing_external_files() {
    let (mut project, old, _) = fixture();
    assert_eq!(asset::archive::project_version(&project), 4);
    assert!(
        serde_json::to_value(&project)
            .unwrap()
            .get("resource_sources")
            .is_none()
    );
    let mut legacy = texture_workshop::document::Document::default();
    legacy.set_asset(project.clone()).unwrap();
    assert_eq!(
        asset::archive::decode(&asset::archive::encode(&legacy).unwrap()).unwrap(),
        legacy
    );
    project.resource_sources.insert(
        old.clone(),
        vec![ResourceSource::Workspace {
            path: "missing-original/paint.png".into(),
        }],
    );
    assert_eq!(asset::archive::project_version(&project), 5);
    let mut document = texture_workshop::document::Document::default();
    document.set_asset(project.clone()).unwrap();
    assert_eq!(
        asset::archive::decode(&asset::archive::encode(&document).unwrap()).unwrap(),
        document
    );
    project
        .resource_sources
        .get_mut(&old)
        .unwrap()
        .push(ResourceSource::Workspace {
            path: "missing-original/paint.png".into(),
        });
    assert!(
        texture_workshop::document::Document::default()
            .set_asset(project)
            .is_err()
    );
}

#[test]
fn replacement_rejects_corrupt_image_identity_and_captured_material_resources() {
    use sha2::{Digest, Sha256};
    let (mut project, old, new) = fixture();
    let bytes = b"TWSAMP01 captured source, deliberately not an imported bitmap".to_vec();
    let key = format!("{:x}", Sha256::digest(&bytes));
    project.resources.insert(
        key.clone(),
        Arc::new(Resource {
            name: "Material capture".into(),
            sha256: key.clone(),
            provenance: None,
            bytes: Arc::new(bytes),
        }),
    );
    let before = project.clone();
    assert!(
        replacement_candidate(&project, &old, &key, &|| false)
            .unwrap_err()
            .contains("immutable")
    );
    assert!(
        replacement_candidate(&project, &key, &new, &|| false)
            .unwrap_err()
            .contains("immutable")
    );
    assert_eq!(project, before);
    Arc::make_mut(project.resources.get_mut(&new).unwrap()).sha256 = old.clone();
    assert!(replacement_candidate(&project, &old, &new, &|| false).is_err());
}
