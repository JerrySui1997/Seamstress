use texture_workshop::asset::*;

fn project() -> AssetProject {
    let mesh = mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", "test").unwrap();
    AssetProject::new(mesh, [64, 32]).unwrap()
}

fn stroke() -> Stroke {
    Stroke {
        protection: None,
        particles: None,
        sampling: None,
        projector: None,
        evaluator_version: 2,
        reference_resolution: [64, 32],
        mode: PaintMode::Paint,
        brush: Brush {
            radius: 8.,
            hardness: 1.,
            channels: [(Channel::Roughness, [1.; 4])].into(),
            ..Default::default()
        },
        path: StrokePath::Uv {
            points: vec![[0.5, 0.5, 0.25]],
        },
        clone_offset: [0.; 2],
    }
}

fn painted(stroke: Stroke) -> AssetProject {
    let mut project = project();
    let mut base = MaterialLayer::new(2, "base", MaterialOperation::Fill);
    base.channels = [(Channel::Roughness, [0., 0., 0., 1.])].into();
    let mut paint = MaterialLayer::new(
        3,
        "paint",
        MaterialOperation::Paint {
            base: None,
            strokes: vec![stroke],
        },
    );
    paint.channels = [(Channel::Roughness, [1.; 4])].into();
    project.texture_sets[0].layers = vec![base, paint];
    project
}

#[test]
fn dynamics_validate_curves_bounds_unknown_fields_and_polygon() {
    let mut s = stroke();
    for value in [-0.1, 1.1, f32::NAN] {
        s.brush.dynamics.flow_jitter = value;
        assert!(project().validate_strokes(&[s.clone()]).is_err());
    }
    s.brush.dynamics.flow_jitter = 0.;
    for value in [0., 8.1, f32::INFINITY] {
        s.brush.dynamics.size_pressure.exponent = value;
        assert!(project().validate_strokes(&[s.clone()]).is_err());
    }
    assert!(serde_json::from_value::<BrushDynamics>(serde_json::json!({"typo":1})).is_err());
    assert!(
        serde_json::from_value::<BrushDynamics>(serde_json::json!({"size_pressure":{"typo":1}}))
            .is_err()
    );
    s.brush.dynamics = BrushDynamics::default();
    s.brush.dynamics.size_pressure.minimum = 0.25;
    s.brush.dynamics.size_pressure.exponent = 2.;
    assert_eq!(s.brush.dynamics.size_pressure.response(0.), 0.25);
    assert_eq!(s.brush.dynamics.size_pressure.response(0.5), 0.4375);
    s.path = StrokePath::UvPolygon {
        points: vec![[0., 0.], [1., 0.], [0., 1.]],
    };
    assert!(project().validate_strokes(&[s]).is_err());
}

#[test]
fn archives_choose_v5_only_for_v2_in_paint_or_mask() {
    use std::io::{Cursor, Read, Write};
    use texture_workshop::document::Document;
    let mut s = stroke();
    s.evaluator_version = 1;
    let mut doc = Document::default();
    doc.set_asset(painted(s)).unwrap();
    let manifest = |bytes: &[u8]| -> serde_json::Value {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut text = String::new();
        zip.by_name("manifest.json")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        serde_json::from_str(&text).unwrap()
    };
    let v4 = archive::encode(&doc).unwrap();
    assert_eq!(manifest(&v4)["version"], 4);
    assert_eq!(archive::decode(&v4).unwrap(), doc);
    let p = std::sync::Arc::make_mut(doc.asset.as_mut().unwrap());
    p.texture_sets[0].layers[1].mask.strokes.push(stroke());
    let v5 = archive::encode(&doc).unwrap();
    assert_eq!(manifest(&v5)["version"], 5);
    assert_eq!(archive::decode(&v5).unwrap(), doc);
    let mut surface = stroke();
    surface.brush.dynamics.follow_direction = true;
    surface.path = StrokePath::Surface {
        mesh_hash: project().mesh.sha256.clone(),
        radius_world: 0.1,
        points: vec![SurfaceSample {
            triangle: 0,
            barycentric: [0.3, 0.3, 0.4],
            pressure: 0.,
        }],
    };
    for authored in [stroke(), surface] {
        let mut painted_doc = Document::default();
        painted_doc.set_asset(painted(authored)).unwrap();
        let bytes = archive::encode(&painted_doc).unwrap();
        assert_eq!(manifest(&bytes)["version"], 5);
        assert_eq!(archive::decode(&bytes).unwrap(), painted_doc);
    }
    // Relabeling new data as v4 must fail, even when the v2 is only a mask.
    let mut zip = zip::ZipArchive::new(Cursor::new(v5)).unwrap();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        if entry.name() == "manifest.json" {
            let mut value: serde_json::Value = serde_json::from_slice(&data).unwrap();
            value["version"] = 4.into();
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
}

#[test]
fn gpu_independent_pressure_minimum_curve_and_seeded_variation() {
    use texture_workshop::{asset::evaluator::GpuEvaluator, gpu::GpuContext};
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let mut render = |s: Stroke| {
        evaluator
            .evaluate_set(&painted(s), 1, [64, 32], &|| false)
            .unwrap()
            .maps
            .remove(&Channel::Roughness)
            .unwrap()
    };
    let mut s = stroke();
    let coupled = render(s.clone());
    assert!((coupled.pixel(32, 16)[0] - 0.25).abs() < 1e-6);
    assert_eq!(coupled.pixel(37, 16)[0], 0.);
    s.brush.dynamics.size_pressure.enabled = false;
    let flow_only = render(s.clone());
    assert!((flow_only.pixel(37, 16)[0] - 0.25).abs() < 1e-6);
    s.brush.dynamics.size_pressure.enabled = true;
    s.brush.dynamics.flow_pressure.enabled = false;
    let size_only = render(s.clone());
    assert_eq!(size_only.pixel(32, 16)[0], 1.);
    assert_eq!(size_only.pixel(37, 16)[0], 0.);
    s.path = StrokePath::Uv {
        points: vec![[0.5, 0.5, 0.]],
    };
    s.brush.dynamics.size_pressure.minimum = 0.75;
    assert_eq!(render(s.clone()).pixel(37, 16)[0], 1.);
    s.brush.dynamics.flow_pressure = PressureResponse {
        enabled: true,
        minimum: 0.2,
        exponent: 2.,
    };
    assert!((render(s.clone()).pixel(32, 16)[0] - 0.2).abs() < 1e-6);
    s.path = StrokePath::Uv {
        points: vec![[0.2, 0.5, 1.], [0.8, 0.5, 1.]],
    };
    s.brush.dynamics.flow_jitter = 0.8;
    s.brush.dynamics.position_jitter = 1.;
    let first = render(s.clone());
    if let Some(directory) = std::env::var_os("TEXTURE_WORKSHOP_DYNAMICS_EVIDENCE") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        for (name, pixels) in [
            ("coupled", &coupled),
            ("flow-only", &flow_only),
            ("size-only", &size_only),
            ("variation", &first),
        ] {
            image::RgbaImage::from_raw(pixels.width as u32, pixels.height as u32, pixels.rgba8())
                .unwrap()
                .save(directory.join(format!("{name}.png")))
                .unwrap();
        }
    }
    assert_eq!(first.data, render(s.clone()).data);
    s.brush.seed = 928;
    assert_ne!(first.data, render(s).data);
}

#[test]
fn rejected_dynamics_preserve_revision_history_and_ids_through_shared_commands() {
    use texture_workshop::{document::Document, session::EditorSession};
    let mut doc = Document::default();
    doc.set_asset(painted(stroke())).unwrap();
    let mut session = EditorSession::new(doc);
    let before = session.document.clone();
    let counts = session.history.counts();
    let root = std::env::current_dir().unwrap();
    for dynamics in [
        serde_json::json!({"position_jitter":1.01}),
        serde_json::json!({"size_pressure":{"minimum":-0.1}}),
        serde_json::json!({"flow_pressure":{"exponent":9}}),
        serde_json::json!({"unknown":true}),
    ] {
        let mut value = serde_json::to_value(stroke()).unwrap();
        value["brush"]["dynamics"] = dynamics;
        assert!(session.command("paint.stroke", serde_json::json!({"expected_revision":0,"texture_set_id":1,"layer_id":3,"stroke":value}), &root).is_err());
        assert_eq!(session.document, before);
        assert_eq!(session.revision, 0);
        assert_eq!(session.history.counts(), counts);
    }
    session.command("paint.stroke", serde_json::json!({"expected_revision":0,"texture_set_id":1,"layer_id":3,"stroke":stroke()}), &root).unwrap();
    assert_eq!(session.revision, 1);
    assert_eq!(session.history.counts(), (1, 0));
    assert_eq!(
        session
            .command("capabilities.get", serde_json::json!({}), &root)
            .unwrap()["project_format"],
        "twproj-v5"
    );
}

#[test]
fn scattered_stroke_invalidates_neighbor_tile_and_matches_full_replay() {
    use std::sync::Arc;
    use texture_workshop::{
        asset::evaluator::{GpuEvaluator, incremental::PreviewCache},
        gpu::GpuContext,
    };
    let mut p = painted(stroke());
    p.texture_sets[0].resolution = [512, 64];
    p.texture_sets[0].layers[1].operation = MaterialOperation::Paint {
        base: None,
        strokes: vec![],
    };
    let mut evaluator = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let mut cache = PreviewCache::default();
    cache
        .evaluate(&mut evaluator, Arc::new(p.clone()), 512, &|| false)
        .unwrap();
    let mut s = stroke();
    s.reference_resolution = [512, 64];
    s.path = StrokePath::Uv {
        points: vec![[245. / 512., 0.2, 1.], [245. / 512., 0.8, 1.]],
    };
    s.brush.dynamics.position_jitter = 1.;
    p.texture_sets[0].layers[1].operation = MaterialOperation::Paint {
        base: None,
        strokes: vec![s],
    };
    let cached = cache
        .evaluate(&mut evaluator, Arc::new(p.clone()), 512, &|| false)
        .unwrap();
    let full = evaluator.evaluate_set(&p, 1, [512, 64], &|| false).unwrap();
    assert!(
        (0..64).any(|y| (256..265).any(|x| full.maps[&Channel::Roughness].pixel(x, y)[0] > 0.))
    );
    for channel in Channel::ALL {
        assert_eq!(
            cached[&1].maps[&channel].data, full.maps[&channel].data,
            "{channel:?}"
        );
    }
}

#[test]
fn v2_dynamics_are_accepted_and_legacy_rejects_nondefault_dynamics() {
    let brush = serde_json::to_value(Brush::default()).unwrap();
    let mut value = serde_json::json!({"evaluator_version":2,"reference_resolution":[64,32],"mode":"paint","brush":brush,"path":{"space":"uv","points":[[0.5,0.5,0.0]]}});
    value["brush"]["dynamics"] =
        serde_json::json!({"size_pressure":{"enabled":false,"minimum":0.0,"exponent":1.0}});
    let stroke: Stroke = serde_json::from_value(value.clone()).unwrap();
    project().validate_strokes(&[stroke]).unwrap();
    value["evaluator_version"] = 1.into();
    let stroke: Stroke = serde_json::from_value(value).unwrap();
    assert!(project().validate_strokes(&[stroke]).is_err());
}

#[test]
fn crash_recovery_preserves_dynamic_stroke_settings_and_version() {
    use std::time::{Duration, Instant};
    use texture_workshop::{
        document::Document,
        recovery::{self, RecoveryManager},
    };
    let mut s = stroke();
    s.brush.dynamics.flow_pressure.enabled = false;
    s.brush.dynamics.size_pressure.minimum = 0.2;
    s.brush.dynamics.size_pressure.exponent = 2.;
    s.brush.dynamics.position_jitter = 0.3;
    let mut document = Document::default();
    document.set_asset(painted(s)).unwrap();
    let root = std::env::temp_dir().join(format!(
        "tw-dynamics-recovery-{}-{}",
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
    let restored = recovery::load(&candidates[0]).unwrap();
    assert_eq!(restored, document);
    assert_eq!(
        archive::project_version(restored.asset.as_ref().unwrap()),
        5
    );
    recovery::discard(&candidates[0]).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}
