use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use texture_workshop::{
    asset::{
        evaluator::{GpuEvaluator, incremental::PreviewCache, resident::ResidentReadback},
        *,
    },
    document::Document,
    gpu::GpuContext,
    session::EditorSession,
};

/// Four overlapping world-space sheets have distinct, non-overlapping UV islands.
/// Bridges at y=-2 connect the first three sheets outside the radius-one mark.
/// The fourth sheet remains a genuinely separate geometric component.
fn sheets(resolution: [u32; 2]) -> AssetProject {
    sheets_at_depths(resolution, [0., 0.5, -0.1, 0.1])
}

fn sheets_at_depths(resolution: [u32; 2], depths: [f32; 4]) -> AssetProject {
    sheets_with_normal(resolution, depths, [0., 0., -1.])
}

fn sheets_with_normal(resolution: [u32; 2], depths: [f32; 4], normal: [f32; 3]) -> AssetProject {
    let mut obj = format!("vn 0 0 1\nvn {} {} {}\n", normal[0], normal[1], normal[2]);
    let mut index = 1;
    for (island, z) in depths.into_iter().enumerate() {
        let left = island as f32 * 0.25 + 0.015625;
        let right = (island + 1) as f32 * 0.25 - 0.015625;
        for ([x, y], [u, v]) in [
            ([-2., -2.], [left, 0.125]),
            ([2., -2.], [right, 0.125]),
            ([2., 2.], [right, 0.875]),
            ([-2., 2.], [left, 0.875]),
        ] {
            obj.push_str(&format!("v {x} {y} {z}\nvt {u} {v}\n"));
        }
        let normal = if island == 2 { 2 } else { 1 };
        obj.push_str(&format!(
            "f {i}/{i}/{normal} {j}/{j}/{normal} {k}/{k}/{normal}\nf {i}/{i}/{normal} {k}/{k}/{normal} {l}/{l}/{normal}\n",
            i=index,j=index+1,k=index+2,l=index+3,
        ));
        index += 4;
    }
    for z in [depths[1], depths[2]] {
        for ([x, y, z], [u, v]) in [
            ([-2., -2., 0.], [0.01, 0.01]),
            ([-2., -2., z], [0.02, 0.01]),
            ([2., -2., 0.], [0.01, 0.02]),
        ] {
            obj.push_str(&format!("v {x} {y} {z}\nvt {u} {v}\n"));
        }
        obj.push_str(&format!(
            "f {i}/{i}/1 {j}/{j}/1 {k}/{k}/1\n",
            i = index,
            j = index + 1,
            k = index + 2
        ));
        index += 3;
    }
    let mesh = mesh::from_obj(obj.as_bytes(), "surface reach sheets").unwrap();
    let mut project = AssetProject::new(mesh, resolution).unwrap();
    let mut fill = MaterialLayer::new(2, "black", MaterialOperation::Fill);
    fill.channels = [(Channel::Roughness, [0., 0., 0., 1.])].into();
    let mut paint = MaterialLayer::new(
        3,
        "reach",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![],
        },
    );
    paint.channels = [(Channel::Roughness, [1.; 4])].into();
    project.texture_sets[0].layers = vec![fill, paint];
    project
}

fn reach(component: bool, angle: f32, depth: f32) -> Value {
    json!({"same_component":component,"normal_min_dot":angle,"depth_radius":depth})
}

fn stroke_json(project: &AssetProject, settings: Value) -> Value {
    json!({"evaluator_version":2,"reference_resolution":project.texture_sets[0].resolution,
        "mode":"paint","clone_offset":[0,0],
        "brush":{"radius":8,"hardness":1,"opacity":1,"flow":1,"spacing":0.25,
            "angle":0,"size_jitter":0,"angle_jitter":0,"seed":31,"alpha":null,
            "channels":{"roughness":[1,1,1,1]}},
        "path":{"space":"surface_brush","mesh_hash":project.mesh.sha256,"radius_world":1,
            "points":[{"triangle":0,"barycentric":[0.5,0,0.5],"pressure":1}],"reach":settings}})
}

fn with_stroke(mut project: AssetProject, stroke: Value) -> AssetProject {
    project.texture_sets[0].layers[1].operation = MaterialOperation::Paint {
        base: None,
        strokes: vec![serde_json::from_value(stroke).expect("new surface brush path must decode")],
    };
    project
}

fn island_centres(output: &texture_workshop::asset::evaluator::EvaluatedSet) -> [f32; 4] {
    let map = &output.maps[&Channel::Roughness];
    std::array::from_fn(|island| {
        let x = (island as u32 * 2 + 1) * output.resolution[0] / 8;
        map.data[((output.resolution[1] / 2 * output.resolution[0] + x) * 4) as usize]
    })
}

#[test]
fn surface_brush_command_is_atomic_and_roundtrips_reach() {
    let mut document = Document::default();
    let project = sheets([64, 32]);
    let stroke = stroke_json(&project, reach(false, -1., 1.));
    document.set_asset(project).unwrap();
    let mut session = EditorSession::new(document);
    let root = std::env::current_dir().unwrap();
    let params = json!({"expected_revision":0,"texture_set_id":1,"layer_id":3,"stroke":stroke});
    let before = session.document.clone();
    let validation = session.command("transaction.validate", json!({"expected_revision":0,
        "commands":[{"method":"paint.stroke","params":{"texture_set_id":1,"layer_id":3,"stroke":params["stroke"]}}]}), &root)
        .expect("preflight must accept the new explicit surface brush path");
    assert_eq!(validation["valid"], true);
    assert_eq!(session.document, before);
    assert_eq!(session.revision, 0);
    assert_eq!(session.history.counts(), (0, 0));
    session.command("paint.stroke", params, &root).unwrap();
    let saved = session
        .command(
            "paint.strokes",
            json!({"texture_set_id":1,"layer_id":3}),
            &root,
        )
        .unwrap();
    assert_eq!(
        saved["strokes"][0]["path"]["reach"],
        stroke["path"]["reach"]
    );
    assert_eq!(session.revision, 1);
    assert_eq!(session.history.counts(), (1, 0));
    session.undo(1).unwrap();
    assert_eq!(session.document, before);
    session.redo(2).unwrap();
    assert_eq!(session.revision, 3);
    let committed = session.document.clone();
    for invalid in [
        json!({"same_component":true,"normal_min_dot":1,"depth_radius":0.25}),
        json!({"same_component":true,"normal_min_dot":-1.01,"depth_radius":0.25}),
        json!({"same_component":true,"normal_min_dot":0.1,"depth_radius":-0.1}),
        json!({"same_component":true,"normal_min_dot":0.1,"depth_radius":8.1}),
        json!({"same_component":true,"normal_min_dot":0.1,"depth_radius":0.25,"depth_typo":1}),
    ] {
        let mut bad = stroke.clone();
        bad["path"]["reach"] = invalid;
        assert!(
            session
                .command(
                    "paint.stroke",
                    json!({"expected_revision":3,"texture_set_id":1,"layer_id":3,"stroke":bad}),
                    &root
                )
                .is_err()
        );
        assert_eq!(session.document, committed);
        assert_eq!(session.revision, 3);
        assert_eq!(session.history.counts(), (1, 0));
    }
    for (pointer, value) in [
        ("/evaluator_version", json!(1)),
        ("/path/mesh_hash", json!("stale")),
        ("/path/points/0/barycentric", json!([0.2, 0.2, 0.2])),
        ("/path/unknown", json!(true)),
    ] {
        let mut bad = stroke.clone();
        if pointer == "/path/unknown" {
            bad["path"]["unknown"] = value;
        } else {
            *bad.pointer_mut(pointer).unwrap() = value;
        }
        assert!(
            session
                .command(
                    "paint.stroke",
                    json!({"expected_revision":3,"texture_set_id":1,"layer_id":3,"stroke":bad}),
                    &root
                )
                .is_err()
        );
        assert_eq!(session.document, committed);
    }
}

#[test]
fn surface_reach_changes_only_requested_surfaces() {
    let base = sheets([64, 32]);
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let settings = [
        (reach(true, 0.1, 0.25), [1., 0., 0., 0.]),
        (reach(true, 0.1, 1.), [1., 1., 0., 0.]),
        (reach(true, -1., 0.25), [1., 0., 1., 0.]),
        (reach(false, 0.1, 0.25), [1., 0., 0., 1.]),
        (reach(false, -1., 1.), [1., 1., 1., 1.]),
        (reach(true, 0.1, 0.5), [1., 1., 0., 0.]),
        (reach(true, 0.1, 0.4999), [1., 0., 0., 0.]),
        (reach(true, 0.1, 0.), [1., 0., 0., 0.]),
    ];
    for (reach, expected) in settings {
        let stroke = stroke_json(&base, reach.clone());
        let project = with_stroke(base.clone(), stroke);
        let output = evaluator
            .evaluate_set(&project, 1, [64, 32], &|| false)
            .unwrap();
        assert_eq!(island_centres(&output), expected, "reach {reach}");
    }
    let mut legacy = stroke_json(&base, reach(true, 0.1, 0.25));
    legacy["path"]["space"] = json!("surface");
    legacy["path"].as_object_mut().unwrap().remove("reach");
    let project = with_stroke(base.clone(), legacy);
    let output = evaluator
        .evaluate_set(&project, 1, [64, 32], &|| false)
        .unwrap();
    assert_eq!(island_centres(&output), [1., 0., 0., 0.]);
    let perpendicular = sheets_with_normal([64, 32], [0., 0.5, -0.1, 0.1], [1., 0., 0.]);
    for (threshold, expected) in [(0., [1., 0., 0., 0.]), (-0.0001, [1., 0., 1., 0.])] {
        let project = with_stroke(
            perpendicular.clone(),
            stroke_json(&perpendicular, reach(true, threshold, 0.25)),
        );
        let output = evaluator
            .evaluate_set(&project, 1, [64, 32], &|| false)
            .unwrap();
        assert_eq!(
            island_centres(&output),
            expected,
            "strict normal dot threshold {threshold}"
        );
    }
}

#[test]
fn reach_is_shared_by_erase_clone_masks_and_independent_pressure() {
    let base = sheets([64, 32]);
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let all = stroke_json(&base, reach(false, -1., 1.));
    let mut erased = stroke_json(&base, reach(true, 0.1, 0.25));
    erased["mode"] = json!("erase");
    let mut project = with_stroke(base.clone(), all.clone());
    if let MaterialOperation::Paint { strokes, .. } =
        &mut project.texture_sets[0].layers[1].operation
    {
        strokes.push(serde_json::from_value(erased).unwrap());
    }
    let output = evaluator
        .evaluate_set(&project, 1, [64, 32], &|| false)
        .unwrap();
    assert_eq!(island_centres(&output), [0., 1., 1., 1.]);
    let mut cloned = stroke_json(&base, reach(true, 0.1, 0.25));
    cloned["mode"] = json!("clone");
    cloned["clone_offset"] = json!([0.5, 0]);
    if let MaterialOperation::Paint { strokes, .. } =
        &mut project.texture_sets[0].layers[1].operation
    {
        strokes.push(serde_json::from_value(cloned).unwrap());
    }
    let output = evaluator
        .evaluate_set(&project, 1, [64, 32], &|| false)
        .unwrap();
    assert_eq!(island_centres(&output), [1., 1., 1., 1.]);
    let mut masked = base.clone();
    masked.texture_sets[0].layers[0]
        .channels
        .insert(Channel::Roughness, [1.; 4]);
    let mut mask = stroke_json(&base, reach(true, 0.1, 0.25));
    mask["brush"]["channels"] = json!({"base_color":[0,0,0,1]});
    masked.texture_sets[0].layers[0]
        .mask
        .strokes
        .push(serde_json::from_value(mask).unwrap());
    let output = evaluator
        .evaluate_set(&masked, 1, [64, 32], &|| false)
        .unwrap();
    // Masking out this sole Fill exposes the canonical roughness background.
    assert_eq!(
        island_centres(&output),
        [Channel::Roughness.default_value()[0], 1., 1., 1.]
    );
    let mut zero = all.clone();
    zero["path"]["points"][0]["pressure"] = json!(0);
    let project = with_stroke(base.clone(), zero.clone());
    let output = evaluator
        .evaluate_set(&project, 1, [64, 32], &|| false)
        .unwrap();
    assert_eq!(island_centres(&output), [0.; 4]);
    zero["brush"]["dynamics"] =
        json!({"size_pressure":{"enabled":false},"flow_pressure":{"enabled":false}});
    let project = with_stroke(base.clone(), zero.clone());
    let output = evaluator
        .evaluate_set(&project, 1, [64, 32], &|| false)
        .unwrap();
    assert_eq!(island_centres(&output), [1.; 4]);
    zero["brush"]["dynamics"] =
        json!({"size_pressure":{"minimum":0.25},"flow_pressure":{"enabled":false}});
    let project = with_stroke(base, zero);
    let output = evaluator
        .evaluate_set(&project, 1, [64, 32], &|| false)
        .unwrap();
    assert_eq!(island_centres(&output), [1., 0., 1., 1.]);
}

#[test]
fn partial_pressure_and_size_jitter_preserve_relative_depth_bounds() {
    // p=.5 and size variation=.5 guarantee an effective radius in [.25,.5].
    // Thus depth .2 is inside every seeded radius; depth .6 is outside all.
    // Centre witnesses are also within the smallest tangent radius.
    let base = sheets_at_depths([64, 32], [0., 0.2, 0.6, 0.1]);
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    for seed in [7, 31, 81] {
        let mut stroke = stroke_json(&base, reach(false, -1., 1.));
        stroke["path"]["points"][0]["pressure"] = json!(0.5);
        stroke["brush"]["size_jitter"] = json!(0.5);
        stroke["brush"]["seed"] = json!(seed);
        stroke["brush"]["dynamics"] = json!({"flow_pressure":{"enabled":false}});
        let project = with_stroke(base.clone(), stroke);
        let output = evaluator
            .evaluate_set(&project, 1, [64, 32], &|| false)
            .unwrap();
        assert_eq!(island_centres(&output), [1., 1., 0., 1.], "seed {seed}");
    }
}

#[test]
fn wide_reach_still_respects_material_and_selection_gates() {
    use sha2::{Digest, Sha256};
    let base = sheets([64, 32]);
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let mut selected = with_stroke(base.clone(), stroke_json(&base, reach(false, -1., 8.)));
    selected.selections.push(Selection {
        id: 4,
        name: "source sheet".into(),
        mesh_hash: selected.mesh.sha256.clone(),
        triangles: vec![0, 1],
    });
    selected.texture_sets[0].layers[1].mask.selection = Some(4);
    let output = evaluator
        .evaluate_set(&selected, 1, [64, 32], &|| false)
        .unwrap();
    assert_eq!(island_centres(&output), [1., 0., 0., 0.]);
    let mut mesh = (*base.mesh).clone();
    mesh.materials.push("excluded sheet".into());
    for triangle in &mut mesh.triangles[6..8] {
        triangle.material = 1;
    }
    // Refresh only fixture identity after assigning a second valid material.
    mesh.sha256 = format!(
        "{:x}",
        Sha256::digest(
            serde_json::to_vec(&(
                &mesh.vertices,
                &mesh.triangles,
                &mesh.materials,
                &mesh.parts
            ))
            .unwrap()
        )
    );
    let mut restricted = AssetProject::new(mesh, [64, 32]).unwrap();
    restricted.texture_sets[0].layers = base.texture_sets[0].layers.clone();
    restricted.texture_sets[1].id = 4;
    let stroke = stroke_json(&restricted, reach(false, -1., 8.));
    let restricted = with_stroke(restricted, stroke);
    restricted.validate(u64::MAX).unwrap();
    let output = evaluator
        .evaluate_set(&restricted, 1, [64, 32], &|| false)
        .unwrap();
    assert_eq!(island_centres(&output), [1., 1., 1., 0.]);
    let untouched = evaluator
        .evaluate_set(&restricted, 4, [64, 32], &|| false)
        .unwrap();
    assert_eq!(
        island_centres(&untouched),
        [Channel::Roughness.default_value()[0]; 4]
    );
}

#[test]
fn surface_reach_expansion_matches_full_and_resident_replay() {
    let gpu = GpuContext::headless().unwrap();
    // The fourth island is in a separate 256px tile and three world radii deep:
    // the legacy 1.25r AABB cannot invalidate its tile after increasing reach.
    let mut base = sheets_at_depths([1029, 35], [0., 0.5, -0.1, 3.]);
    base.texture_sets[0].layers[1]
        .channels
        .insert(Channel::Height, [0.002, 0.002, 0.002, 1.]);
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let mut cache = PreviewCache::default();
    let mut initial_stroke = stroke_json(&base, reach(true, 0.1, 0.25));
    initial_stroke["brush"]["channels"]["height"] = json!([0.002, 0.002, 0.002, 1]);
    let original = with_stroke(base.clone(), initial_stroke);
    cache
        .evaluate(&mut evaluator, Arc::new(original), 2048, &|| false)
        .unwrap();
    let mut stroke = stroke_json(&base, reach(false, -1., 4.));
    stroke["brush"]["channels"]["height"] = json!([0.002, 0.002, 0.002, 1]);
    stroke["brush"]["dynamics"] = json!({"position_jitter":0.15});
    let expanded = with_stroke(base, stroke);
    let cached = cache
        .evaluate(&mut evaluator, Arc::new(expanded.clone()), 2048, &|| false)
        .unwrap();
    let full = evaluator
        .evaluate_set(&expanded, 1, [1029, 35], &|| false)
        .unwrap();
    assert_eq!(island_centres(&full)[3], 1.);
    let snapshot = Arc::new(
        evaluator
            .evaluate_resident(&expanded, 1, 1, &|| false)
            .unwrap(),
    );
    let readback = ResidentReadback::new(gpu)
        .request(snapshot, 1, &Channel::ALL, [0, 0, 1029, 35])
        .unwrap()
        .wait(Duration::from_secs(60))
        .unwrap();
    for channel in Channel::ALL {
        assert_eq!(
            cached[&1].maps[&channel].data, full.maps[&channel].data,
            "incremental {channel:?}"
        );
        assert_eq!(
            readback.maps[&channel].data, full.maps[&channel].data,
            "resident {channel:?}"
        );
    }
}

#[test]
fn surface_reach_persists_in_archives_masks_and_isolated_recovery() {
    use std::io::{Cursor, Read, Write};
    use std::time::Instant;
    use texture_workshop::recovery::{self, RecoveryManager};
    let project = sheets([64, 32]);
    let stroke: Stroke =
        serde_json::from_value(stroke_json(&project, reach(false, -1., 4.))).unwrap();
    let mut document = Document::default();
    document.set_asset(project).unwrap();
    Arc::make_mut(document.asset.as_mut().unwrap()).texture_sets[0].layers[0]
        .mask
        .strokes
        .push(stroke);
    let encoded = archive::encode(&document).unwrap();
    assert_eq!(
        archive::project_version(document.asset.as_ref().unwrap()),
        5
    );
    assert_eq!(archive::decode(&encoded).unwrap(), document);
    let mut zip = zip::ZipArchive::new(Cursor::new(encoded)).unwrap();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        if entry.name() == "manifest.json" {
            let mut value: Value = serde_json::from_slice(&data).unwrap();
            assert_eq!(value["version"], 5);
            value["version"] = json!(4);
            data = serde_json::to_vec(&value).unwrap();
        }
        writer
            .start_file(entry.name(), zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(&data).unwrap();
    }
    assert!(
        archive::decode(&writer.finish().unwrap().into_inner())
            .unwrap_err()
            .contains("version 5")
    );
    let temporary = std::env::temp_dir();
    let root = temporary.join(format!(
        "tw-surface-reach-recovery-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let mut manager = RecoveryManager::new(&root).unwrap();
    manager.request(&document, None, 7, 2).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while manager.busy() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    manager.poll().unwrap().unwrap();
    drop(manager);
    let candidates = recovery::candidates(&root).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(recovery::load(&candidates[0]).unwrap(), document);
    recovery::discard(&candidates[0]).unwrap();
    assert_eq!(
        root.canonicalize().unwrap().parent().unwrap(),
        temporary.canonicalize().unwrap()
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn surface_brush_strict_payload_and_file_route_share_validation() {
    let project = sheets([64, 32]);
    let stroke = stroke_json(&project, reach(true, 0.1, 0.25));
    let parsed: Stroke = serde_json::from_value(stroke.clone()).unwrap();
    project
        .validate_strokes(std::slice::from_ref(&parsed))
        .unwrap();
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut bad = parsed.clone();
        if let StrokePath::SurfaceBrush(path) = &mut bad.path {
            path.reach.normal_min_dot = invalid;
        }
        assert!(project.validate_strokes(&[bad]).is_err());
        let mut bad = parsed.clone();
        if let StrokePath::SurfaceBrush(path) = &mut bad.path {
            path.reach.depth_radius = invalid;
        }
        assert!(project.validate_strokes(&[bad]).is_err());
    }
    for path in [
        {
            let mut value = stroke.clone();
            value["path"]["extra"] = json!(0);
            value
        },
        {
            let mut value = stroke.clone();
            value["path"]["reach"]["extra"] = json!(0);
            value
        },
        {
            let mut value = stroke.clone();
            value["path"]["points"][0]["pressure_typo"] = json!(0.5);
            value
        },
    ] {
        assert!(serde_json::from_value::<Stroke>(path).is_err());
    }
    let root = std::env::temp_dir().join(format!(
        "tw-surface-reach-file-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("stroke.json");
    let mut document = Document::default();
    document.set_asset(project).unwrap();
    let mut session = EditorSession::new(document);
    std::fs::write(&path, serde_json::to_vec(&stroke).unwrap()).unwrap();
    session
        .command(
            "paint.stroke_file",
            json!({"expected_revision":0,"texture_set_id":1,"layer_id":3,"path":"stroke.json"}),
            &root,
        )
        .unwrap();
    let before = session.document.clone();
    let mut invalid = stroke;
    invalid["path"]["reach"]["depth_radiuz"] = json!(1);
    std::fs::write(&path, serde_json::to_vec(&invalid).unwrap()).unwrap();
    assert!(
        session
            .command(
                "paint.stroke_file",
                json!({"expected_revision":1,"texture_set_id":1,"layer_id":3,"path":"stroke.json"}),
                &root
            )
            .is_err()
    );
    assert_eq!(session.document, before);
    assert_eq!(session.revision, 1);
    assert_eq!(session.history.counts(), (1, 0));
    assert_eq!(
        root.canonicalize().unwrap().parent().unwrap(),
        std::env::temp_dir().canonicalize().unwrap()
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn surface_brush_discovery_describes_units_examples_and_response_path() {
    let mut document = Document::default();
    document.set_asset(sheets([64, 32])).unwrap();
    let mut session = EditorSession::new(document);
    let schema = session
        .command(
            "capabilities.schema",
            json!({"command":"paint.stroke"}),
            std::path::Path::new("."),
        )
        .unwrap();
    let paths =
        schema["input_schema"]["$defs"]["stroke"]["oneOf"][0]["properties"]["path"]["oneOf"]
            .as_array()
            .unwrap();
    let path = paths
        .iter()
        .find(|path| path["properties"]["space"]["const"] == "surface_brush")
        .unwrap();
    assert_eq!(
        path["properties"]["reach"]["properties"]["depth_radius"]["x-unit"],
        "effective_radius_multiple"
    );
    assert_eq!(
        path["properties"]["reach"]["properties"]["normal_min_dot"]["x-unit"],
        "normal_dot"
    );
    assert!(
        schema["examples"]
            .as_array()
            .unwrap()
            .iter()
            .any(|example| example["params"]["stroke"]["path"]["space"] == "surface_brush")
    );
    let response = session
        .command(
            "capabilities.schema",
            json!({"command":"paint.strokes"}),
            std::path::Path::new("."),
        )
        .unwrap();
    assert!(
        response["output_schema"]["$defs"]["stroke"]["oneOf"][0]["properties"]["path"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .any(|path| path["properties"]["space"]["const"] == "surface_brush")
    );
}
