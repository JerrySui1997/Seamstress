//! Independently enumerated, supplied-dab wire fixtures. No filtering, picking or
//! production spacing helper constructs the expected saved paths in this target.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{Cursor, Read, Write},
    path::PathBuf,
};
use texture_workshop::{
    asset::{self, AssetProject, Brush, MaterialLayer, MaterialOperation, mesh},
    document::Document,
    session::{EditorSession, schema::validate_parameters},
};

const EVIDENCE: &str = "outputs/artist-agent-stabilization-import-fixtures-20261116-01";

struct Fixture {
    session: EditorSession,
    root: PathBuf,
    sequence: usize,
}
impl Fixture {
    fn new() -> Self {
        let mesh = mesh::from_obj(
            b"v 0 0 0\nv 2 0 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "analytic XY plane",
        )
        .unwrap();
        let mut project = AssetProject::new(mesh, [160, 320]).unwrap();
        for id in [3, 4] {
            project.texture_sets[0].layers.push(MaterialLayer::new(
                id,
                "target",
                MaterialOperation::Paint {
                    base: None,
                    strokes: vec![],
                },
            ));
        }
        let mut document = Document::default();
        document.set_asset(project).unwrap();
        let session = EditorSession::new(document);
        let root = std::env::current_dir()
            .unwrap()
            .join(EVIDENCE)
            .join("runtime")
            .join(&session.session_id);
        std::fs::create_dir_all(&root).unwrap();
        Self {
            session,
            root,
            sequence: 0,
        }
    }
    fn params(&mut self, mut params: Value) -> Value {
        self.sequence += 1;
        params["expected_revision"] = json!(self.session.revision);
        params["session_id"] = json!(self.session.session_id);
        params["request_id"] = json!(format!("import-{}", self.sequence));
        params
    }
    fn command(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let mut params = self.params(params);
        if method == "paint.strokes" {
            params.as_object_mut().unwrap().remove("expected_revision");
        }
        self.session.command(method, params, &self.root)
    }
    fn reject(&mut self, method: &str, params: Value) -> String {
        let before = self.session.document.clone();
        let revision = self.session.revision;
        let history = self.session.history.counts();
        let error = self.command(method, params).expect_err(method);
        assert_eq!(self.session.document, before, "{method}: {error}");
        assert_eq!(self.session.revision, revision);
        assert_eq!(self.session.history.counts(), history);
        assert_eq!(self.session.document.next_id, before.next_id);
        error
    }
    fn strokes(&mut self, layer: u64, mask: bool) -> Value {
        self.command(
            "paint.strokes",
            json!({"texture_set_id":1,"layer_id":layer,"mask":mask}),
        )
        .unwrap()["strokes"]
            .clone()
    }
    fn fixtures(&self) -> Vec<Value> {
        let settings = json!({"algorithm":"lazy_mouse_v1","distance":16,"finish":"stop"});
        let mut brush = serde_json::to_value(Brush::default()).unwrap();
        brush["radius"] = json!(16);
        brush["spacing"] = json!(0.25);
        let base = json!({"evaluator_version":2,"reference_resolution":[160,320],"mode":"paint","brush":brush,"clone_offset":[0,0]});
        let mut uv = base.clone();
        // The raw cursor never reaches either stored dab. Replaying/re-filtering
        // this informational provenance would visibly change these authored dabs.
        uv["path"] = json!({"space":"uv_stabilized","settings":settings,
            "input":[{"position":[0.1,0.1],"pressure":1},{"position":[0.2,0.1],"pressure":0.5}],
            "dabs":[{"point":[0.625,0.25,0.75],"direction":[1,0],"source":{"type":"initial","index":0}},
                {"point":[0.625,0.25,0.75],"direction":[1,0],"source":{"type":"input","segment":0,"fraction":0.5}}]});
        let mut result = vec![uv];
        let reach = json!({"same_component":true,"normal_min_dot":0.1,"depth_radius":0.25});
        let mut footprints = vec![(
            json!({"type":"legacy","radius_world":0.2,"reach":reach}),
            16.,
            10.,
        )];
        for alignment in [
            json!({"type":"tangent_plane"}),
            json!({"type":"fixed_plane","frame":{"tangent":[1,0,0],"bitangent":[0,1,0],"normal":[0,0,1]}}),
            json!({"type":"camera_plane"}),
        ] {
            for (units, radius, spacing) in [
                ("object", 0.2, 10.),
                ("viewport", 16., 4.),
                ("texture", 16., 5.),
            ] {
                footprints.push((json!({"type":"explicit","alignment":alignment,"sizing":{"units":units},"reach":reach}),radius,spacing));
            }
        }
        for (footprint, radius, spacing) in footprints {
            let mut stroke = base.clone();
            stroke["brush"]["radius"] = json!(radius);
            // Focal length=400/(2*tan(45deg))=200, depth=1. Object
            // radius .2 ->40px; .25 spacing ->10px. Viewport16 ->4px.
            // UV derivative is diag(80,160) texels/world: the minimum
            // texture semiaxis is16/160=.1 world ->20px, step5px.
            stroke["path"] = json!({"space":"surface_stabilized","settings":settings,
                "mesh_hash":self.session.asset().unwrap().mesh.sha256,
                "view":{"camera":{"eye":[0,0,1],"target":[0,0,0],"up":[0,1,0],"vertical_fov_degrees":90,"near":0.1,"far":10},"viewport":[800,400]},
                "footprint":footprint,"spacing_pixels":spacing,
                "input":[{"position":[400,200],"pressure":1},{"position":[450,200],"pressure":0.5}],
                "dabs":[
                    {"point":{"triangle":0,"barycentric":[0.5,0.25,0.25],"pressure":0.75},"pixel":[500,100],"direction":[1,0,0],"source":{"type":"initial","index":0},"component_restart":true},
                    {"point":{"triangle":0,"barycentric":[0.5,0.25,0.25],"pressure":0.75},"pixel":[500,100],"direction":[1,0,0],"source":{"type":"input","segment":0,"fraction":0.5},"component_restart":false},
                    {"point":{"triangle":0,"barycentric":[0.25,0.5,0.25],"pressure":0.5},"pixel":[600,100],"direction":[1,0,0],"source":{"type":"input","segment":0,"fraction":1},"component_restart":false}]});
            result.push(stroke);
        }
        result
    }
}

fn routes(stroke: &Value) -> Vec<(&'static str, Value)> {
    vec![
        (
            "paint.stroke",
            json!({"texture_set_id":1,"layer_id":3,"stroke":stroke}),
        ),
        (
            "paint.stroke",
            json!({"texture_set_id":1,"layer_id":3,"mask":true,"stroke":stroke}),
        ),
        (
            "asset.layer.add",
            json!({"texture_set_id":1,"name":"import","operation":{"type":"paint","strokes":[stroke]}}),
        ),
        (
            "asset.layer.update",
            json!({"texture_set_id":1,"layer_id":3,"operation":{"type":"paint","strokes":[stroke]}}),
        ),
        (
            "asset.layer.update",
            json!({"texture_set_id":1,"layer_id":3,"mask":{"selection":null,"image":null,"inverted":false,"strokes":[stroke]}}),
        ),
    ]
}

#[test]
fn supplied_uv_legacy_and_nine_cells_keep_exact_dabs_on_every_import_route() {
    let mut f = Fixture::new();
    for (cell, stroke) in f.fixtures().iter().enumerate() {
        for (method, params) in routes(stroke) {
            let before = f.session.document.clone();
            let revision = f.session.revision;
            let history = f.session.history.counts();
            assert!(
                f.session.requires_stabilized_preparation(method, &params),
                "cell {cell}: {method}"
            );
            let result = f.command(method, params.clone()).unwrap();
            let layer = result["selected_layer"].as_u64().unwrap_or(3);
            let mask = params["mask"] == true || params["mask"].is_object();
            let stored = f.strokes(layer, mask);
            let expected: asset::Stroke = serde_json::from_value(stroke.clone()).unwrap();
            assert_eq!(stored, json!([expected]), "cell {cell}: {method}");
            assert_eq!(f.session.revision, revision + 1);
            assert_eq!(f.session.history.counts().0, history.0 + 1);
            let untouched = before.asset.as_ref().unwrap().texture_sets[0]
                .layers
                .iter()
                .find(|l| l.id == 4)
                .unwrap();
            assert_eq!(
                f.session.asset().unwrap().texture_sets[0]
                    .layers
                    .iter()
                    .find(|l| l.id == 4)
                    .unwrap(),
                untouched
            );
            f.session.undo(revision + 1).unwrap();
            assert_eq!(
                f.session.document, before,
                "one Undo: cell {cell}: {method}"
            );
        }
    }
}

#[test]
fn malformed_nested_alternatives_reject_atomically_across_all_routes() {
    let mut f = Fixture::new();
    let all = f.fixtures();
    for base in [&all[0], &all[3]] {
        let mut cases = Vec::new();
        let mut edits = vec![
            ("/evaluator_version", json!(1)),
            ("/path/space", json!("stabilized_unknown")),
            ("/path/settings/algorithm", json!("lazy_mouse_v2")),
            ("/path/settings/finish", json!("continue")),
            ("/path/settings/typo", json!(1)),
            ("/path/input/0/typo", json!(1)),
            ("/path/input/0/pressure", json!(1.01)),
            ("/path/dabs/0/typo", json!(1)),
            ("/path/dabs/0/source/typo", json!(1)),
            ("/path/dabs/0/source/index", json!(2)),
            ("/path/dabs/1/source/segment", json!(1)),
            ("/path/dabs/1/source/fraction", json!(1.01)),
            ("/path/dabs/0/direction", json!([1])),
            ("/path/dabs", json!([])),
        ];
        if base["path"]["space"] == "surface_stabilized" {
            edits.extend([
                ("/path/mesh_hash", json!("0".repeat(64))),
                ("/path/spacing_pixels", json!(4.01)),
                ("/path/view/camera/typo", json!(1)),
                ("/path/footprint/sizing/units", json!("screen")),
                ("/path/footprint/alignment/type", json!("normal")),
                ("/path/footprint/reach/typo", json!(1)),
                ("/path/dabs/0/point/triangle", json!(1)),
                ("/path/dabs/0/point/pressure", json!(-0.1)),
                ("/path/dabs/0/point/typo", json!(1)),
                ("/path/dabs/0/point/barycentric", json!([0.5, 0.5, 0.5])),
            ]);
        } else {
            edits.push(("/path/input/0/position", json!([-0.1, 0])));
        }
        for (pointer, value) in edits {
            let mut invalid = base.clone();
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            invalid.pointer_mut(parent).unwrap()[key] = value;
            cases.push((pointer, invalid));
        }
        for (pointer, invalid) in cases {
            for (method, params) in routes(&invalid) {
                // Domain-only invalidity may pass JSON schema but must fail the
                // actual public command. Unknown variants/members fail schema too.
                if pointer.ends_with("typo")
                    || pointer.ends_with("direction")
                    || pointer.ends_with("space")
                {
                    let guarded = f.params(params.clone());
                    assert!(
                        validate_parameters(method, &guarded, false).is_err(),
                        "schema {pointer}: {method}"
                    );
                }
                f.reject(method, params);
            }
        }
    }
    f.command(
        "paint.stroke",
        json!({"texture_set_id":1,"layer_id":3,"stroke":all[0]}),
    )
    .unwrap();
    assert_eq!(f.session.history.counts(), (1, 0));
}

#[test]
fn transactions_validate_then_apply_fresh_aliases_and_rollback_late_worker_failure() {
    let mut f = Fixture::new();
    let fixtures = f.fixtures();
    let mut commands = vec![
        json!({"as":"new","method":"asset.layer.add","params":{"texture_set_id":1,"name":"resolved batch","operation":{"type":"paint","strokes":[]}}}),
    ];
    for stroke in &fixtures {
        commands.push(json!({"method":"paint.stroke","params":{"texture_set_id":1,"layer_id":{"$ref":"new.selected_layer"},"stroke":stroke}}));
    }
    commands.push(json!({"method":"asset.layer.update","params":{"texture_set_id":1,"layer_id":{"$ref":"new.selected_layer"},"mask":{"selection":null,"image":null,"inverted":false,"strokes":fixtures}}}));
    let before = f.session.document.clone();
    let validation = f
        .command("transaction.validate", json!({"commands":commands}))
        .unwrap();
    assert_eq!(validation["valid"], true);
    assert!(
        validation["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["provisional"] == true)
    );
    assert_eq!(f.session.document, before);
    assert_eq!(f.session.history.counts(), (0, 0));
    let mut late = commands.clone();
    let mut invalid = fixtures[1].clone();
    invalid["path"]["spacing_pixels"] = json!(10.01);
    late.push(json!({"method":"paint.stroke","params":{"texture_set_id":1,"layer_id":{"$ref":"new.selected_layer"},"stroke":invalid}}));
    for method in ["transaction.validate", "transaction.apply"] {
        f.reject(method, json!({"commands":late}));
    }
    let applied = f
        .command("transaction.apply", json!({"commands":commands}))
        .unwrap();
    let layer = applied["results"][0]["selected_layer"].as_u64().unwrap();
    assert_eq!(
        applied["results"][0]["selected_layer"],
        validation["results"][0]["selected_layer"]
    );
    let expected: Vec<asset::Stroke> = fixtures
        .iter()
        .map(|v| serde_json::from_value(v.clone()).unwrap())
        .collect();
    assert_eq!(f.strokes(layer, false), json!(expected));
    assert_eq!(f.strokes(layer, true), json!(expected));
    assert_eq!(f.session.revision, 1);
    assert_eq!(f.session.history.counts(), (1, 0));
    f.session.undo(1).unwrap();
    assert_eq!(f.session.document, before);
}

fn rewrite_archive(bytes: &[u8], mut change: impl FnMut(&str, &mut Vec<u8>)) -> Vec<u8> {
    let mut input = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..input.len() {
        let mut entry = input.by_index(index).unwrap();
        let name = entry.name().to_owned();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        change(&name, &mut data);
        output
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(&data).unwrap();
    }
    output.finish().unwrap().into_inner()
}
fn manifest(bytes: &[u8]) -> Value {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    serde_json::from_reader(archive.by_name("manifest.json").unwrap()).unwrap()
}

#[test]
fn archive_versions_reopen_exact_authoritative_content_and_resources_without_reprepare() {
    let mut f = Fixture::new();
    let legacy = asset::archive::encode(&f.session.document).unwrap();
    assert_eq!(manifest(&legacy)["version"], 4);
    let fixtures = f.fixtures();
    let alpha = texture_workshop::pixels::Pixels::new(8, 8, 1, vec![0.75; 64])
        .unwrap()
        .png()
        .unwrap();
    let hash = format!("{:x}", Sha256::digest(&alpha));
    std::fs::write(f.root.join("alpha.png"), &alpha).unwrap();
    f.command("asset.image.import", json!({"path":"alpha.png"}))
        .unwrap();
    let mut with_alpha = fixtures.clone();
    for stroke in &mut with_alpha {
        stroke["brush"]["alpha"] = json!(hash);
    }
    // Mask-only new data must select v5 even with no content Paint stroke.
    f.command("asset.layer.update",json!({"texture_set_id":1,"layer_id":3,"mask":{"selection":null,"image":null,"inverted":false,"strokes":with_alpha}})).unwrap();
    let mask_only = asset::archive::encode(&f.session.document).unwrap();
    assert_eq!(manifest(&mask_only)["version"], 5);
    let forced_v4 = rewrite_archive(&mask_only, |name, bytes| {
        if name == "manifest.json" {
            let mut value: Value = serde_json::from_slice(bytes).unwrap();
            value["version"] = json!(4);
            *bytes = serde_json::to_vec(&value).unwrap();
        }
    });
    assert!(asset::archive::decode(&forced_v4).is_err());
    f.command(
        "asset.layer.update",
        json!({"texture_set_id":1,"layer_id":3,"operation":{"type":"paint","strokes":with_alpha}}),
    )
    .unwrap();
    // Changing opacity after import cannot certify or regenerate captured hits.
    f.command(
        "asset.layer.update",
        json!({"texture_set_id":1,"layer_id":3,"opacity":0.125}),
    )
    .unwrap();
    assert!(f.session.requires_stabilized_preparation(
        "asset.layer.update",
        &json!({"texture_set_id":1,"layer_id":3,"name":"old-looking edit"})
    ));
    let before_resource = f.session.document.clone();
    let resource_revision = f.session.revision;
    let resource_history = f.session.history.counts();
    assert!(
        f.session
            .requires_stabilized_preparation("asset.image.import", &json!({"path":"alpha.png"}))
    );
    let imported = f
        .command("asset.image.import", json!({"path":"alpha.png"}))
        .unwrap();
    assert_eq!(imported["resource"], hash);
    assert_eq!(f.session.document, before_resource);
    assert_eq!(f.session.revision, resource_revision);
    assert_eq!(f.session.history.counts(), resource_history);
    let saved = f.session.document.clone();
    f.command("project.save", json!({"path":"resolved.twproj"}))
        .unwrap();
    let bytes = std::fs::read(f.root.join("resolved.twproj")).unwrap();
    assert_eq!(asset::archive::decode(&bytes).unwrap(), saved);
    let revision = f.session.revision;
    f.command("project.open", json!({"path":"resolved.twproj"}))
        .unwrap();
    assert_eq!(f.session.document, saved);
    assert_eq!(f.session.revision, revision + 1);
    assert_eq!(f.session.history.counts(), (0, 0));
    assert_eq!(
        f.session.asset().unwrap().resources[&hash].bytes.as_slice(),
        alpha
    );
    let summary = f
        .command(
            "paint.strokes",
            json!({"texture_set_id":1,"layer_id":3,"summary_only":true}),
        )
        .unwrap();
    assert!(
        summary["strokes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["source_reprepare_available"] == false)
    );
    let corrupt = rewrite_archive(&bytes, |name, data| {
        if name == format!("assets/{hash}") {
            data[0] ^= 1;
        }
    });
    std::fs::write(f.root.join("corrupt.twproj"), corrupt).unwrap();
    f.reject("project.open", json!({"path":"corrupt.twproj"}));
    // Failed open preserves the original same-path writer lease and save baseline.
    f.command(
        "project.save",
        json!({"path":"resolved.twproj","replace":true}),
    )
    .unwrap();
    assert_eq!(
        asset::archive::load(&f.root.join("resolved.twproj")).unwrap(),
        saved
    );
}

#[test]
fn prepared_file_requires_hash_and_preserves_exact_supplied_stroke() {
    let mut f = Fixture::new();
    let stroke = f.fixtures().remove(0);
    let bytes = serde_json::to_vec(&stroke).unwrap();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    std::fs::write(f.root.join("stroke.json"), bytes).unwrap();
    let base = json!({"texture_set_id":1,"layer_id":3,"path":"stroke.json","prepare":true});
    f.reject("paint.stroke_file", base.clone());
    let mut mismatch = base.clone();
    mismatch["stroke_sha256"] = json!("0".repeat(64));
    f.reject("paint.stroke_file", mismatch);
    let mut valid = base;
    valid["stroke_sha256"] = json!(hash);
    f.command("paint.stroke_file", valid).unwrap();
    let typed: asset::Stroke = serde_json::from_value(stroke).unwrap();
    assert_eq!(f.strokes(3, false), json!([typed]));
    assert_eq!(f.session.history.counts(), (1, 0));
}
