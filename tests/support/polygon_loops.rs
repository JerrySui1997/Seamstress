use texture_workshop::{
    asset::{
        self, AssetProject,
        mesh::{self, MeshAsset},
        polygon_loop::select_loop,
    },
    document::Document,
};

fn strip(faces: &str) -> MeshAsset {
    let prefix = "v 0 0 0\nv 1 0 0\nv 2 0 0\nv 0 1 0\nv 1 1 0\nv 2 1 0\nvt 0 0\nvt 0.5 0\nvt 1 0\nvt 0 1\nvt 0.5 1\nvt 1 1\n";
    mesh::from_obj(format!("{prefix}{faces}").as_bytes(), "loop fixture").unwrap()
}

#[test]
fn loop_directions_and_poles_have_independent_known_face_results() {
    let mesh = strip("f 1/1 2/2 5/5 4/4\nf 2/2 3/3 6/6 5/5\n");
    assert_eq!(select_loop(&mesh, 0, 0, &|| false).unwrap(), vec![0, 1]);
    assert_eq!(
        select_loop(&mesh, 0, 1, &|| false).unwrap(),
        vec![0, 1, 2, 3]
    );
    assert_eq!(
        select_loop(&mesh, 3, 1, &|| false).unwrap(),
        vec![0, 1, 2, 3]
    );
    assert!(asset::polygon_loop::storage_bytes(&mesh, 0).unwrap() < 32 * 1024);
    assert!(select_loop(&mesh, 0, 2, &|| false).is_err());
    assert!(select_loop(&mesh, 999, 0, &|| false).is_err());
    assert!(select_loop(&mesh, 0, 1, &|| true).is_err());
    let pole = strip("f 1/1 2/2 5/5 4/4\nf 2/2 3/3 5/5\n");
    assert_eq!(select_loop(&pole, 0, 1, &|| false).unwrap(), vec![0, 1]);
    assert!(select_loop(&pole, 2, 1, &|| false).is_err());
}

#[test]
fn closed_quad_ring_crosses_uv_splits_without_welding_distinct_parts() {
    let mut source = String::new();
    for y in [0, 1] {
        for (x, z) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
            source.push_str(&format!("v {x} {y} {z}\n"));
        }
    }
    source.push_str("vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n");
    for i in 0..4 {
        let next = (i + 1) % 4;
        source.push_str(&format!(
            "f {}/1 {}/2 {}/3 {}/4\n",
            i + 1,
            next + 1,
            next + 5,
            i + 5
        ));
    }
    let ring = mesh::from_obj(source.as_bytes(), "ring").unwrap();
    assert_eq!(
        select_loop(&ring, 0, 1, &|| false).unwrap(),
        (0..8).collect::<Vec<u32>>()
    );
    assert_eq!(select_loop(&ring, 0, 0, &|| false).unwrap(), vec![0, 1]);
    let isolated = strip("o first\nf 1/1 2/2 5/5 4/4\no second\nf 2/2 3/3 6/6 5/5\n");
    assert_eq!(select_loop(&isolated, 0, 1, &|| false).unwrap(), vec![0, 1]);
}

#[test]
fn nonmanifold_and_triangle_only_meshes_reject_without_mutation() {
    let mesh = strip("v 1 0 1\nv 1 1 1\nf 1/1 2/2 5/5 4/4\nf 2/2 3/3 6/6 5/5\nf 2/2 7/3 8/6 5/5\n");
    let before = mesh.clone();
    assert!(
        select_loop(&mesh, 0, 1, &|| false)
            .unwrap_err()
            .contains("non-manifold")
    );
    assert_eq!(mesh, before);
    let triangles = strip("f 1/1 2/2 5/5\nf 1/1 5/5 4/4\n");
    assert!(triangles.source_topology.is_none());
    assert!(
        select_loop(&triangles, 0, 0, &|| false)
            .unwrap_err()
            .contains("retained source polygons")
    );
}

#[test]
fn source_topology_uses_v6_while_legacy_triangle_projects_keep_v4() {
    for (faces, version) in [
        ("f 1/1 2/2 5/5 4/4\n", 6),
        ("f 1/1 2/2 5/5\nf 1/1 5/5 4/4\n", 4),
    ] {
        let mesh = strip(faces);
        let mut document = Document::default();
        document
            .set_asset(AssetProject::new(mesh, [32, 16]).unwrap())
            .unwrap();
        assert_eq!(
            asset::archive::project_version(document.asset.as_ref().unwrap()),
            version
        );
        let encoded = asset::archive::encode(&document).unwrap();
        assert_eq!(asset::archive::decode(&encoded).unwrap(), document);
    }
    let mesh = strip("f 1/1 2/2 5/5 4/4\n");
    let mut value = serde_json::to_value(&mesh).unwrap();
    value["source_topology"]["faces"][0]["vertices"][0] = serde_json::json!(999);
    let tampered: MeshAsset = serde_json::from_value(value.clone()).unwrap();
    assert!(tampered.verify_identity().is_err());
    value["source_topology"]["faces"][0]["triangles"] = serde_json::json!([0, 99]);
    assert!(
        serde_json::from_value::<MeshAsset>(value)
            .unwrap()
            .validate()
            .is_err()
    );
}

#[test]
fn new_protection_requires_v6_and_rejects_downgraded_archives() {
    use asset::{Brush, MaterialLayer, MaterialOperation, Stroke};
    use std::io::{Cursor, Read, Write};
    let mut project = AssetProject::new(strip("f 1/1 2/2 5/5\nf 1/1 5/5 4/4\n"), [32, 16]).unwrap();
    let stroke: Stroke = serde_json::from_value(serde_json::json!({
        "evaluator_version":2,"reference_resolution":[32,16],"mode":"paint",
        "brush":Brush::default(),"path":{"space":"uv","points":[[0.25,0.5,1.0]]}
    }))
    .unwrap();
    project.texture_sets[0].layers.push(MaterialLayer::new(
        2,
        "Paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![stroke],
        },
    ));
    assert_eq!(asset::archive::project_version(&project), 5);
    let mut previous = Document::default();
    previous.set_asset(project.clone()).unwrap();
    assert_eq!(
        asset::archive::decode(&asset::archive::encode(&previous).unwrap()).unwrap(),
        previous
    );
    let MaterialOperation::Paint { strokes, .. } = &mut project.texture_sets[0].layers[0].operation
    else {
        panic!("paint")
    };
    strokes[0].protection = Some(asset::protection::StrokeProtection {
        mesh_hash: project.mesh.sha256.clone(),
        triangles: Some(vec![0]),
        image: None,
        inverted: false,
        excluded_parts: vec![],
        excluded_faces: vec![],
    });
    assert_eq!(asset::archive::project_version(&project), 6);
    let mut document = Document::default();
    document.set_asset(project).unwrap();
    let encoded = asset::archive::encode(&document).unwrap();
    assert_eq!(asset::archive::decode(&encoded).unwrap(), document);
    let mut session = texture_workshop::session::EditorSession::new(document.clone());
    let capabilities = session
        .command(
            "capabilities.get",
            serde_json::json!({}),
            &std::env::current_dir().unwrap(),
        )
        .unwrap();
    assert_eq!(capabilities["project_format"], "twproj-v6");
    assert_eq!(
        capabilities["supported_project_formats"],
        serde_json::json!([
            "twproj-v4",
            "twproj-v5",
            "twproj-v6",
            "twproj-v7",
            "twproj-v8"
        ])
    );
    for version in [4, 5] {
        let mut original = zip::ZipArchive::new(Cursor::new(&encoded)).unwrap();
        let mut changed = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for index in 0..original.len() {
            let mut file = original.by_index(index).unwrap();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            if file.name() == "manifest.json" {
                let mut manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(manifest["version"], 6);
                manifest["version"] = version.into();
                bytes = serde_json::to_vec(&manifest).unwrap();
            }
            changed
                .start_file(file.name(), zip::write::SimpleFileOptions::default())
                .unwrap();
            changed.write_all(&bytes).unwrap();
        }
        let error = asset::archive::decode(&changed.finish().unwrap().into_inner()).unwrap_err();
        assert!(error.contains("version 6"), "{version}: {error}");
    }
}
