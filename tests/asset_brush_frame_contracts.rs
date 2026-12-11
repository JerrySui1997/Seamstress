use serde_json::{Value, json};
use texture_workshop::asset::*;

#[test]
fn frame_masks_require_v5_without_migrating_legacy() {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "triangle",
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, [64, 32]).unwrap();
    let mut layer = MaterialLayer::new(3, "mask", MaterialOperation::Fill);
    assert_eq!(archive::project_version(&project), 4);
    let mut path = frame_path();
    path["mesh_hash"] = json!(project.mesh.sha256);
    layer.mask.strokes.push(Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [64, 32],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 0.001,
            ..Brush::default()
        },
        path: serde_json::from_value(path).unwrap(),
        clone_offset: [0.; 2],
    });
    project.texture_sets[0].layers.push(layer);
    assert_eq!(archive::project_version(&project), 5);
    project.texture_sets[0]
        .layers
        .last_mut()
        .unwrap()
        .mask
        .strokes
        .clear();
    assert_eq!(archive::project_version(&project), 4);
}

fn frame_path() -> Value {
    json!({"space":"surface_brush_frame","mesh_hash":"mesh","points":[{"triangle":0,"barycentric":[1,0,0],"pressure":1}],"reach":{"same_component":true,"normal_min_dot":0.1,"depth_radius":0.25},"alignment":{"type":"tangent_plane"},"sizing":{"units":"object"}})
}

#[test]
fn frame_contract_rejects_unknown_or_redundant_context() {
    assert!(serde_json::from_value::<StrokePath>(frame_path()).is_ok());
    for (pointer, value) in [
        ("/view", Value::Null),
        ("/radius_world", json!(1)),
        ("/alignment/frame", json!({})),
        ("/sizing/extra", json!(true)),
        ("/points/0/extra", json!(true)),
        ("/reach/extra", json!(true)),
    ] {
        let mut path = frame_path();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        path.pointer_mut(parent)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert(key.into(), value);
        assert!(
            serde_json::from_value::<StrokePath>(path).is_err(),
            "{pointer}"
        );
    }
    let mut partial = frame_path();
    partial["reach"]
        .as_object_mut()
        .unwrap()
        .remove("same_component");
    assert!(serde_json::from_value::<StrokePath>(partial).is_err());
}

#[test]
fn object_radius_is_not_a_legacy_texel_radius() {
    let brush = Brush {
        radius: 0.001,
        ..Brush::default()
    };
    assert!(validate_object_brush(&brush).is_ok());
    assert!(validate_brush(&brush).is_err());
    for radius in [0., -1., f32::INFINITY, f32::NAN, f32::from_bits(1)] {
        assert!(
            validate_object_brush(&Brush {
                radius,
                ..Brush::default()
            })
            .is_err()
        );
    }
}

#[test]
fn frame_basis_rejects_reflection_shear_and_degeneracy() {
    let good = ObjectPlaneFrame {
        tangent: [1., 0., 0.],
        bitangent: [0., 1., 0.],
        normal: [0., 0., 1.],
    };
    assert!(good.validate().is_ok());
    for bad in [
        ObjectPlaneFrame {
            normal: [0., 0., -1.],
            ..good
        },
        ObjectPlaneFrame {
            tangent: [1., 0.1, 0.],
            ..good
        },
        ObjectPlaneFrame {
            tangent: [0.; 3],
            ..good
        },
        ObjectPlaneFrame {
            normal: [f32::NAN, 0., 1.],
            ..good
        },
    ] {
        assert!(bad.validate().is_err());
    }
}

#[test]
fn captured_camera_projects_pixel_edges_and_forward_depth() {
    let camera = geometry::Camera {
        eye: [0., 0., 0.],
        target: [0., 0., -1.],
        up: [0., 1., 0.],
        vertical_fov_degrees: 90.,
        near: 1.,
        far: 10.,
    };
    assert_eq!(
        camera.project_pixel([0., 0., -1.], [200, 100]).unwrap(),
        ([100., 50.], 1.)
    );
    let (pixel, depth) = camera.project_pixel([2., 1., -2.], [200, 100]).unwrap();
    assert!((pixel[0] - 150.).abs() < 1e-4 && (pixel[1] - 25.).abs() < 1e-4);
    assert_eq!(depth, 2.);
    assert!(camera.project_pixel([0., 0., -10.], [200, 100]).is_ok());
    assert!(camera.project_pixel([0., 0., -0.99], [200, 100]).is_err());
    assert!(camera.project_pixel([0., 0., -10.01], [200, 100]).is_err());
}

#[test]
fn frame_commands_and_files_reject_atomically() {
    use texture_workshop::{document::Document, session::EditorSession};
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "triangle",
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, [64, 32]).unwrap();
    project.texture_sets[0].layers.push(MaterialLayer::new(
        3,
        "paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![],
        },
    ));
    let mut path = frame_path();
    path["mesh_hash"] = json!(project.mesh.sha256);
    let stroke = json!({"evaluator_version":2,"reference_resolution":[64,32],"mode":"paint","brush":Brush {radius:0.001,..Default::default()},"path":path});
    let mut document = Document::default();
    document.set_asset(project).unwrap();
    let mut session = EditorSession::new(document);
    let root = std::env::temp_dir().join(format!(
        "tw-frame-contract-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let before = session.document.clone();
    let counts = session.history.counts();
    for invalid in [
        {
            let mut v = stroke.clone();
            v["path"]["radius_world"] = json!(1);
            v
        },
        {
            let mut v = stroke.clone();
            v["path"]["alignment"] = json!({"type":"camera_plane"});
            v
        },
        {
            let mut v = stroke.clone();
            v["brush"]["radius"] = json!(0);
            v
        },
        {
            let mut v = stroke.clone();
            v["evaluator_version"] = json!(1);
            v
        },
    ] {
        assert!(
            session
                .command(
                    "paint.stroke",
                    json!({"expected_revision":0,"texture_set_id":1,"layer_id":3,"stroke":invalid}),
                    &root
                )
                .is_err()
        );
        assert!(session.command("transaction.validate",json!({"expected_revision":0,"commands":[{"method":"paint.stroke","params":{"texture_set_id":1,"layer_id":3,"stroke":invalid}}]}),&root).is_err());
        std::fs::write(
            root.join("stroke.json"),
            serde_json::to_vec(&invalid).unwrap(),
        )
        .unwrap();
        assert!(session.command("paint.stroke_file",json!({"expected_revision":0,"texture_set_id":1,"layer_id":3,"path":"stroke.json"}),&root).is_err());
        assert_eq!(session.document, before);
        assert_eq!(session.revision, 0);
        assert_eq!(session.history.counts(), counts);
    }
    std::fs::write(
        root.join("stroke.json"),
        serde_json::to_vec(&stroke).unwrap(),
    )
    .unwrap();
    session
        .command(
            "paint.stroke_file",
            json!({"expected_revision":0,"texture_set_id":1,"layer_id":3,"path":"stroke.json"}),
            &root,
        )
        .unwrap();
    assert_eq!(session.revision, 1);
    assert_eq!(session.history.counts(), (1, 0));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn all_nine_alignment_unit_shapes_require_exact_view_context() {
    for units in ["object", "viewport", "texture"] {
        for alignment in ["tangent_plane", "fixed_plane", "camera_plane"] {
            let mut wire = frame_path();
            wire["sizing"] = json!({"units":units});
            wire["alignment"] = json!({"type":alignment});
            if alignment == "fixed_plane" {
                wire["alignment"]["frame"] =
                    json!({"tangent":[1,0,0],"bitangent":[0,1,0],"normal":[0,0,1]});
            }
            let needs_view = units == "viewport" || alignment == "camera_plane";
            assert_eq!(
                serde_json::from_value::<StrokePath>(wire.clone()).is_ok(),
                !needs_view
            );
            wire["view"] = json!({"camera":{"eye":[0,0,1],"target":[0,0,0],"up":[0,1,0],"vertical_fov_degrees":90,"near":0.1,"far":10},"viewport":[800,400]});
            assert_eq!(
                serde_json::from_value::<StrokePath>(wire.clone()).is_ok(),
                needs_view
            );
            wire["view"] = Value::Null;
            assert!(serde_json::from_value::<StrokePath>(wire).is_err());
        }
    }
}

#[test]
fn viewport_radius_diagnostic_names_logical_pixels_and_preserves_common_errors() {
    let invalid = Brush {
        radius: 0.001,
        ..Default::default()
    };
    assert_eq!(
        BrushSizing::Viewport.validate_brush(&invalid).unwrap_err(),
        "Logical-pixel brush radius must be in 0.01–8192"
    );
    assert_eq!(
        BrushSizing::Texture.validate_brush(&invalid),
        validate_brush(&invalid)
    );
    assert!(BrushSizing::Object.validate_brush(&invalid).is_ok());
    let common = Brush {
        hardness: 2.,
        ..Default::default()
    };
    for unit in [
        BrushSizing::Object,
        BrushSizing::Viewport,
        BrushSizing::Texture,
    ] {
        assert_eq!(unit.validate_brush(&common), validate_brush(&common));
    }
}

struct NewUnitFixture {
    session: texture_workshop::session::EditorSession,
    root: std::path::PathBuf,
}
impl NewUnitFixture {
    fn new() -> Self {
        let mesh = mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "triangle",
        )
        .unwrap();
        let mut project = AssetProject::new(mesh, [64, 32]).unwrap();
        for id in [3, 4] {
            project.texture_sets[0].layers.push(MaterialLayer::new(
                id,
                "paint",
                MaterialOperation::Paint {
                    base: None,
                    strokes: vec![],
                },
            ));
        }
        let mut document = texture_workshop::document::Document::default();
        document.set_asset(project).unwrap();
        let root = std::env::temp_dir().join(format!(
            "tw-new-unit-contract-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        Self {
            session: texture_workshop::session::EditorSession::new(document),
            root,
        }
    }
    fn stroke(&self, units: &str, radius: f32) -> Value {
        let mut path = frame_path();
        path["mesh_hash"] = json!(self.session.document.asset.as_ref().unwrap().mesh.sha256);
        path["sizing"] = json!({"units":units});
        if units == "viewport" {
            path["view"] = json!({"camera":{"eye":[0,0,2],"target":[0,0,0],"up":[0,1,0],"vertical_fov_degrees":60,"near":0.1,"far":10},"viewport":[800,400]});
        }
        let wire = json!({"evaluator_version":2,"reference_resolution":[64,32],"mode":"paint","brush":Brush {radius,..Default::default()},"path":path});
        serde_json::to_value(serde_json::from_value::<Stroke>(wire).unwrap()).unwrap()
    }
    fn command(&mut self, method: &str, mut params: Value) -> Result<Value, String> {
        params["expected_revision"] = json!(self.session.revision);
        self.session.command(method, params, &self.root)
    }
    fn reject(&mut self, method: &str, params: Value) {
        let document = self.session.document.clone();
        let revision = self.session.revision;
        let history = self.session.history.counts();
        let next_id = self.session.document.next_id;
        assert!(self.command(method, params).is_err(), "{method}");
        assert_eq!(self.session.document, document);
        assert_eq!(self.session.revision, revision);
        assert_eq!(self.session.history.counts(), history);
        assert_eq!(self.session.document.next_id, next_id);
    }
}
impl Drop for NewUnitFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn new_unit_direct_file_and_preflight_preserve_atomic_boundaries() {
    let mut f = NewUnitFixture::new();
    let viewport = f.stroke("viewport", 0.01);
    let texture = f.stroke("texture", 8192.);
    let mut missing_view = viewport.clone();
    missing_view["path"].as_object_mut().unwrap().remove("view");
    f.reject(
        "paint.stroke",
        json!({"texture_set_id":1,"layer_id":3,"stroke":missing_view}),
    );
    f.command(
        "paint.stroke",
        json!({"texture_set_id":1,"layer_id":3,"stroke":viewport}),
    )
    .unwrap();
    assert_eq!(f.session.revision, 1);
    assert_eq!(f.session.history.counts(), (1, 0));
    let mut invalid = texture.clone();
    invalid["brush"]["radius"] = json!(0.001);
    std::fs::write(
        f.root.join("stroke.json"),
        serde_json::to_vec(&invalid).unwrap(),
    )
    .unwrap();
    f.reject(
        "paint.stroke_file",
        json!({"texture_set_id":1,"layer_id":3,"path":"stroke.json"}),
    );
    std::fs::write(
        f.root.join("stroke.json"),
        serde_json::to_vec(&texture).unwrap(),
    )
    .unwrap();
    f.command(
        "paint.stroke_file",
        json!({"texture_set_id":1,"layer_id":3,"path":"stroke.json"}),
    )
    .unwrap();
    assert_eq!(f.session.revision, 2);
    assert_eq!(f.session.history.counts(), (2, 0));
    let MaterialOperation::Paint { strokes, .. } =
        &f.session.document.asset.as_ref().unwrap().texture_sets[0]
            .layers
            .iter()
            .find(|layer| layer.id == 3)
            .unwrap()
            .operation
    else {
        panic!("Paint target")
    };
    assert_eq!(strokes.len(), 2);
    assert_eq!(
        serde_json::to_value(&strokes[0]).unwrap()["path"],
        viewport["path"]
    );
    assert_eq!(
        serde_json::to_value(&strokes[1]).unwrap()["path"],
        texture["path"]
    );
    let before = f.session.document.clone();
    f.command("transaction.validate", json!({"commands":[{"method":"paint.stroke","params":{"texture_set_id":1,"layer_id":3,"stroke":viewport}}]})).unwrap();
    assert_eq!(f.session.document, before);
    assert_eq!(f.session.revision, 2);
    assert_eq!(f.session.history.counts(), (2, 0));
    let mut invalid = viewport.clone();
    invalid["path"]["sizing"]["unexpected"] = json!(true);
    f.reject("transaction.validate", json!({"commands":[{"method":"paint.stroke","params":{"texture_set_id":1,"layer_id":3,"stroke":invalid}}]}));
}

#[test]
fn new_unit_operation_and_mask_routes_preserve_targeting_and_atomicity() {
    let mut f = NewUnitFixture::new();
    let texture = f.stroke("texture", 0.01);
    let viewport = f.stroke("viewport", 8192.);
    let untouched = f.session.document.asset.as_ref().unwrap().texture_sets[0]
        .layers
        .clone();
    let mut invalid = texture.clone();
    invalid["path"]["sizing"]["unexpected"] = json!(true);
    f.reject("asset.layer.add", json!({"texture_set_id":1,"name":"New paint","operation":{"type":"paint","strokes":[invalid]}}));
    let created = f.command("asset.layer.add", json!({"texture_set_id":1,"name":"New paint","operation":{"type":"paint","strokes":[texture]}})).unwrap()["selected_layer"].as_u64().unwrap();
    assert_eq!(f.session.revision, 1);
    let created_layer = f.session.document.asset.as_ref().unwrap().texture_sets[0]
        .layers
        .iter()
        .find(|layer| layer.id == created)
        .unwrap();
    assert_eq!(
        serde_json::to_value(&created_layer.operation).unwrap()["strokes"][0]["path"],
        texture["path"]
    );
    let mut invalid = viewport.clone();
    invalid["path"].as_object_mut().unwrap().remove("view");
    f.reject("asset.layer.update", json!({"texture_set_id":1,"layer_id":created,"operation":{"type":"paint","strokes":[invalid]}}));
    f.command("asset.layer.update", json!({"texture_set_id":1,"layer_id":created,"operation":{"type":"paint","strokes":[viewport]}})).unwrap();
    assert_eq!(f.session.revision, 2);
    let before_mask = f.session.document.asset.as_ref().unwrap().texture_sets[0]
        .layers
        .iter()
        .find(|layer| layer.id == created)
        .unwrap()
        .clone();
    assert_eq!(
        serde_json::to_value(&before_mask.operation).unwrap()["strokes"][0]["path"],
        viewport["path"]
    );
    let mut invalid = texture.clone();
    invalid["brush"]["radius"] = json!(0.001);
    f.reject(
        "paint.stroke",
        json!({"texture_set_id":1,"layer_id":created,"mask":true,"stroke":invalid}),
    );
    f.command(
        "paint.stroke",
        json!({"texture_set_id":1,"layer_id":created,"mask":true,"stroke":texture}),
    )
    .unwrap();
    assert_eq!(f.session.revision, 3);
    assert_eq!(f.session.history.counts(), (3, 0));
    let layers = &f.session.document.asset.as_ref().unwrap().texture_sets[0].layers;
    for original in untouched {
        assert_eq!(
            layers.iter().find(|layer| layer.id == original.id).unwrap(),
            &original
        );
    }
    let actual = layers.iter().find(|layer| layer.id == created).unwrap();
    assert_eq!(actual.operation, before_mask.operation);
    assert_eq!(actual.mask.strokes.len(), 1);
    assert_eq!(
        serde_json::to_value(&actual.mask.strokes[0]).unwrap()["path"],
        texture["path"]
    );
}
