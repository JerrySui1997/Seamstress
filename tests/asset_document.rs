use texture_workshop::{
    asset::{AssetProject, Channel, MaterialLayer, MaterialOperation, mesh},
    document::Document,
};

#[path = "support/polygon_loops.rs"]
mod polygon_loops;
#[path = "support/resource_updates.rs"]
mod resource_updates;

#[test]
fn polygon_topology_retains_source_faces_and_preserves_existing_triangulation() {
    let prefix = "v 0 0 0\nv 1 0 0\nv 2 0 0\nv 0 1 0\nv 1 1 0\nv 2 1 0\nvt 0 0\nvt 0.5 0\nvt 1 0\nvt 0 1\nvt 0.5 1\nvt 1 1\n";
    let polygons = mesh::from_obj(
        format!("{prefix}f 1/1 2/2 5/5 4/4\nf 2/2 3/3 6/6 5/5\n").as_bytes(),
        "strip",
    )
    .unwrap();
    let triangles = mesh::from_obj(
        format!("{prefix}f 1/1 2/2 5/5\nf 1/1 5/5 4/4\nf 2/2 3/3 6/6\nf 2/2 6/6 5/5\n").as_bytes(),
        "strip",
    )
    .unwrap();
    assert_eq!(polygons.vertices, triangles.vertices);
    assert_eq!(polygons.triangles, triangles.triangles);
    let value = serde_json::to_value(&polygons).unwrap();
    assert_eq!(
        value["source_topology"]["faces"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(
        value["source_topology"]["faces"][0]["triangles"],
        serde_json::json!([0, 2])
    );
    assert_eq!(
        value["source_topology"]["faces"][1]["triangles"],
        serde_json::json!([2, 4])
    );
    assert!(
        serde_json::to_value(triangles)
            .unwrap()
            .get("source_topology")
            .is_none()
    );
}

fn mesh() -> mesh::MeshAsset {
    mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "triangle",
    )
    .unwrap()
}

#[test]
fn filled_uv_polygon_accepts_triangle_and_rejects_crossing_edges() {
    use texture_workshop::asset::{Brush, PaintMode, Stroke};
    let project = AssetProject::new(mesh(), [64, 32]).unwrap();
    let make = |points: serde_json::Value| -> Stroke {
        serde_json::from_value(serde_json::json!({
            "evaluator_version": 1, "reference_resolution": [64, 32],
            "mode": PaintMode::Paint, "brush": Brush::default(),
            "path": {"space":"uv_polygon", "points": points}
        }))
        .unwrap()
    };
    let triangle = make(serde_json::json!([[0.1, 0.1], [0.8, 0.1], [0.2, 0.8]]));
    assert!(
        project
            .validate_strokes(std::slice::from_ref(&triangle))
            .is_ok()
    );
    let roundtrip: Stroke =
        serde_json::from_slice(&serde_json::to_vec(&triangle).unwrap()).unwrap();
    assert_eq!(triangle, roundtrip);
    let mut alpha = triangle.clone();
    alpha.brush.alpha = Some("unsupported".into());
    assert!(project.validate_strokes(&[alpha]).is_err());
    let crossed = make(serde_json::json!([
        [0.1, 0.1],
        [0.8, 0.8],
        [0.1, 0.8],
        [0.8, 0.1]
    ]));
    assert!(project.validate_strokes(&[crossed]).is_err());
    let flat = make(serde_json::json!([[0.1, 0.1], [0.2, 0.2], [0.3, 0.3]]));
    assert!(project.validate_strokes(&[flat]).is_err());
    let doubled = make(serde_json::json!([
        [0.1, 0.1],
        [0.8, 0.1],
        [0.4, 0.1],
        [0.4, 0.8],
        [0.1, 0.8]
    ]));
    assert!(project.validate_strokes(&[doubled]).is_err());
}

#[test]
fn filled_polygon_accepts_concavity_and_winding_but_rejects_invalid_coordinates_and_count() {
    use texture_workshop::asset::{Brush, PaintMode, Stroke, StrokePath};
    let project = AssetProject::new(mesh(), [64, 32]).unwrap();
    let mut points = vec![[0.1, 0.1], [0.9, 0.1], [0.5, 0.4], [0.9, 0.9], [0.1, 0.9]];
    let make = |points| Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 1,
        reference_resolution: [64, 32],
        mode: PaintMode::Paint,
        brush: Brush::default(),
        path: StrokePath::UvPolygon { points },
        clone_offset: [0.; 2],
    };
    assert!(project.validate_strokes(&[make(points.clone())]).is_ok());
    points.reverse();
    assert!(project.validate_strokes(&[make(points.clone())]).is_ok());
    points[0][0] = f32::NAN;
    assert!(project.validate_strokes(&[make(points.clone())]).is_err());
    points[0][0] = 1.01;
    assert!(project.validate_strokes(&[make(points)]).is_err());
    assert!(
        project
            .validate_strokes(&[make(vec![[0., 0.]; 257])])
            .is_err()
    );
}

#[test]
fn asset_project_has_independent_layers_and_explicit_channels() {
    let mut doc = Document::default();
    doc.set_asset(AssetProject::new(mesh(), [64, 32]).unwrap())
        .unwrap();
    assert_eq!(doc.version, 4);
    let project = doc.asset.as_mut().map(std::sync::Arc::make_mut).unwrap();
    let set = &mut project.texture_sets[0];
    let mut first = MaterialLayer::new(2, "Red", MaterialOperation::Fill);
    first.channels.insert(Channel::BaseColor, [1., 0., 0., 1.]);
    let mut second = first.clone();
    second.id = 3;
    second.channels.insert(Channel::BaseColor, [0., 0., 1., 1.]);
    set.layers.extend([first, second]);
    doc.next_id = 4;
    doc.validate().unwrap();
    let project = doc.asset.as_ref().unwrap();
    assert_ne!(
        project.texture_sets[0].layers[0].channels,
        project.texture_sets[0].layers[1].channels
    );
    assert!(doc.source.is_none());
}

#[test]
fn invalid_asset_resolution_is_rejected() {
    assert!(AssetProject::new(mesh(), [0, 64]).is_err());
    assert!(AssetProject::new(mesh(), [100_000, 64]).is_err());
}

#[test]
fn installing_populated_assets_reserves_every_authored_identity() {
    let mut project = AssetProject::new(mesh(), [16, 16]).unwrap();
    project.texture_sets[0].layers.push(MaterialLayer::new(
        8,
        "Paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![],
        },
    ));
    project.selections.push(texture_workshop::asset::Selection {
        id: 12,
        name: "Panel".into(),
        mesh_hash: project.mesh.sha256.clone(),
        triangles: vec![0],
    });
    let mut document = Document::default();
    document.set_asset(project).unwrap();
    assert_eq!(document.next_id, 13);
    document.validate().unwrap();
}

#[test]
fn duplicate_ids_and_parent_cycles_are_rejected() {
    let mut doc = Document::default();
    doc.set_asset(AssetProject::new(mesh(), [64, 64]).unwrap())
        .unwrap();
    let project = std::sync::Arc::make_mut(doc.asset.as_mut().unwrap());
    let mut a = MaterialLayer::new(2, "A", MaterialOperation::Group);
    a.parent = Some(3);
    let mut b = MaterialLayer::new(3, "B", MaterialOperation::Group);
    b.parent = Some(2);
    project.texture_sets[0].layers.extend([a, b]);
    doc.next_id = 4;
    assert!(doc.validate().is_err());
}

#[test]
fn asset_history_accounts_for_shared_geometry_and_editable_strokes() {
    let mut document = Document::default();
    document
        .set_asset(AssetProject::new(mesh(), [64, 64]).unwrap())
        .unwrap();
    let mut history = texture_workshop::history::History::default();
    history.record(document.clone());
    let first = history.retained_bytes();
    assert!(first > 0);
    document.name = "Another state".into();
    history.record(document.clone());
    assert_eq!(history.retained_bytes(), first);
    let project = std::sync::Arc::make_mut(document.asset.as_mut().unwrap());
    project.texture_sets[0].layers.push(MaterialLayer::new(
        2,
        "Paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![texture_workshop::asset::Stroke {
                protection: None,
                particles: None,
                sampling: None,
                projector: None,
                evaluator_version: 1,
                reference_resolution: [64, 64],
                mode: Default::default(),
                brush: Default::default(),
                path: texture_workshop::asset::StrokePath::Uv {
                    points: vec![[0.5, 0.5, 1.]; 1000],
                },
                clone_offset: [0.; 2],
            }],
        },
    ));
    document.next_id = 3;
    history.record(document);
    assert!(history.retained_bytes() > first + 12_000);
}

#[test]
fn paint_protection_is_portable_and_rejects_stale_or_invalid_bindings() {
    use serde_json::json;
    use texture_workshop::asset::{Brush, Stroke};
    let project = AssetProject::new(mesh(), [64, 32]).unwrap();
    let mut value = json!({"evaluator_version":2,"reference_resolution":[64,32],
        "mode":"paint","brush":Brush::default(),
        "path":{"space":"uv","points":[[0.5,0.5,1.0]]},
        "protection":{"mesh_hash":project.mesh.sha256,"triangles":[0],"image":null,"inverted":false}});
    let stroke: Stroke = serde_json::from_value(value.clone()).unwrap();
    project
        .validate_strokes(std::slice::from_ref(&stroke))
        .unwrap();
    assert_eq!(
        serde_json::to_value(&stroke).unwrap()["protection"],
        value["protection"]
    );
    for invalid in [
        json!({"mesh_hash":"stale","triangles":[0],"image":null,"inverted":false}),
        json!({"mesh_hash":project.mesh.sha256,"triangles":[99999],"image":null,"inverted":false}),
        json!({"mesh_hash":project.mesh.sha256,"triangles":[0,0],"image":null,"inverted":false}),
        json!({"mesh_hash":project.mesh.sha256,"triangles":null,"image":"missing","inverted":false}),
    ] {
        value["protection"] = invalid;
        let invalid: Stroke = serde_json::from_value(value.clone()).unwrap();
        assert!(project.validate_strokes(&[invalid]).is_err());
    }
    value.as_object_mut().unwrap().remove("protection");
    let legacy: Stroke = serde_json::from_value(value).unwrap();
    assert!(
        serde_json::to_value(legacy)
            .unwrap()
            .get("protection")
            .is_none()
    );
}
