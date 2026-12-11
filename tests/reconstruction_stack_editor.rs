use eframe::egui;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use texture_workshop::{
    app::Workbench, document::Operation, pixels::Pixels, reconstruction::ReconstructionSettings,
};

fn frame(a: &mut Workbench, c: &egui::Context) {
    let _ = c.run(egui::RawInput::default(), |c| a.ui(c));
}
fn call(a: &mut Workbench, method: &str, mut params: Value, root: &Path) -> Value {
    params["expected_revision"] = json!(a.revision);
    a.handle_agent(method, params, root).unwrap()
}
fn wait(a: &mut Workbench, c: &egui::Context, test: impl Fn(&mut Workbench) -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        frame(a, c);
        if test(a) {
            return;
        }
        assert!(
            Instant::now() < until,
            "timed out: {}",
            a.reconstruction_summary()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn ready(a: &mut Workbench, c: &egui::Context) {
    wait(a, c, |a| {
        a.handle_agent("render.status", json!({}), Path::new("."))
            .unwrap()["ready"]
            == true
    });
}
fn material(a: &mut Workbench, c: &egui::Context) {
    wait(a, c, |a| {
        a.handle_agent("reconstruction.status", json!({}), Path::new("."))
            .unwrap()["stack_ready"]
            == true
    });
}
fn fixture() -> (Workbench, egui::Context) {
    let mut a = Workbench::demo().unwrap();
    let mut p = Pixels::new(64, 40, 3, vec![0.; 64 * 40 * 3]).unwrap();
    for y in 0..40 {
        for x in 0..64 {
            for ch in 0..3 {
                p.data[(y * 64 + x) * 3 + ch] = if x < 32 { 0.15 } else { 0.85 };
            }
        }
    }
    a.document.source = Some(
        texture_workshop::engine::import_source("editor fixture", None, &p.png().unwrap()).unwrap(),
    );
    a.document.layers.clear();
    a.selected = None;
    a.worker.submit(a.document.clone());
    let c = egui::Context::default();
    ready(&mut a, &c);
    (a, c)
}

#[test]
fn independent_api_nodes_keep_jobs_graphs_settings_and_selection_separate() {
    let (mut a, c) = fixture();
    let first = a.add_reconstruction_layer(Default::default()).unwrap();
    material(&mut a, &c);
    let first_state = a.document.reconstruction_state(first).unwrap().clone();
    let first_status = call(
        &mut a,
        "reconstruction.status",
        json!({"layer_id":first}),
        Path::new("."),
    );
    let second = a
        .add_reconstruction_layer(ReconstructionSettings {
            relief_scale: 0.08,
            ..Default::default()
        })
        .unwrap();
    // Switch while the second job is in flight; its result must still land on its owner.
    frame(&mut a, &c);
    a.select_reconstruction_layer(first).unwrap();
    material(&mut a, &c);
    let second_state = a.document.reconstruction_state(second).unwrap().clone();
    assert!(Arc::ptr_eq(
        &first_state.graph,
        &a.document.reconstruction_state(first).unwrap().graph
    ));
    assert!(!Arc::ptr_eq(&first_state.graph, &second_state.graph));
    assert_eq!(
        a.document
            .reconstruction_settings(second)
            .unwrap()
            .relief_scale,
        0.08
    );
    assert_eq!(
        a.document
            .reconstruction_settings(first)
            .unwrap()
            .relief_scale,
        0.02
    );
    assert_eq!(a.selected, Some(first));
    let status = call(
        &mut a,
        "reconstruction.status",
        json!({"layer_id":first}),
        Path::new("."),
    );
    assert!(
        status["status"]["id"].as_u64().unwrap() >= first_status["status"]["id"].as_u64().unwrap()
    );
    assert_eq!(status["status"]["state"], "complete");
    let revision = a.revision;
    call(
        &mut a,
        "reconstruction.select",
        json!({"layer_id":second}),
        Path::new("."),
    );
    assert_eq!(a.revision, revision);
    assert_eq!(
        call(
            &mut a,
            "reconstruction.get",
            json!({"layer_id":first}),
            Path::new(".")
        )["settings"]["relief_scale"],
        json!(0.02_f32)
    );
    let project = call(&mut a, "project.get", json!({}), Path::new("."));
    let encoded = serde_json::to_string(&project).unwrap();
    assert!(!encoded.contains("encoded_base64"));
    assert!(!encoded.contains("\"labels\":"));
    assert!(encoded.len() < 100_000);
    let operation = project["layers"][0]["operation"].clone();
    call(
        &mut a,
        "layer.update",
        json!({"id":first,"operation":operation,"name":"Same IDs"}),
        Path::new("."),
    );
    assert_eq!(
        a.document.reconstruction_state(first).unwrap().graph,
        first_state.graph
    );
    assert!(
        a.handle_agent(
            "reconstruction.get",
            json!({"layer_id":999}),
            Path::new(".")
        )
        .is_err()
    );
}

#[test]
fn editing_one_layer_preserves_other_ids_and_only_upstream_changes_stale() {
    let (mut a, c) = fixture();
    let first = a.add_reconstruction_layer(Default::default()).unwrap();
    material(&mut a, &c);
    let second = a.add_reconstruction_layer(Default::default()).unwrap();
    material(&mut a, &c);
    let first_graph = a
        .document
        .reconstruction_state(first)
        .unwrap()
        .graph
        .clone();
    let mut settings = a.document.reconstruction_settings(second).unwrap().clone();
    settings.relief_scale = 0.07;
    call(
        &mut a,
        "reconstruction.settings",
        json!({"layer_id":second,"settings":settings}),
        Path::new("."),
    );
    material(&mut a, &c);
    assert!(Arc::ptr_eq(
        &first_graph,
        &a.document.reconstruction_state(first).unwrap().graph
    ));
    let crop = call(
        &mut a,
        "layer.add",
        json!({"name":"Later crop","operation":{"type":"crop","rect":[0,0,32,20]}}),
        Path::new("."),
    )["selected_layer"]
        .as_u64()
        .unwrap();
    ready(&mut a, &c);
    assert_eq!(
        call(
            &mut a,
            "reconstruction.get",
            json!({"layer_id":first}),
            Path::new(".")
        )["stale"],
        false
    );
    assert_eq!(
        call(
            &mut a,
            "reconstruction.get",
            json!({"layer_id":second}),
            Path::new(".")
        )["stale"],
        false
    );
    call(
        &mut a,
        "layer.move",
        json!({"id":crop,"destination":0}),
        Path::new("."),
    );
    ready(&mut a, &c);
    assert_eq!(
        call(
            &mut a,
            "reconstruction.get",
            json!({"layer_id":first}),
            Path::new(".")
        )["stale"],
        true
    );
    assert_eq!(
        call(
            &mut a,
            "reconstruction.get",
            json!({"layer_id":second}),
            Path::new(".")
        )["stale"],
        true
    );
    assert!(
        Arc::ptr_eq(
            &first_graph,
            &a.document.reconstruction_state(first).unwrap().graph
        ),
        "Stale IDs remain available for artist recovery"
    );
}

#[test]
fn exports_use_final_crop_and_bypass_uses_previous_material() {
    let (mut a, c) = fixture();
    let first = a.add_reconstruction_layer(Default::default()).unwrap();
    material(&mut a, &c);
    let second = a.add_reconstruction_layer(Default::default()).unwrap();
    material(&mut a, &c);
    call(
        &mut a,
        "layer.add",
        json!({"name":"Final crop","operation":{"type":"crop","rect":[0,0,31,19]}}),
        Path::new("."),
    );
    material(&mut a, &c);
    a.select_reconstruction_layer(first).unwrap();
    let root = std::env::temp_dir().join(format!(
        "seamstress-stack-export-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let job = a
        .export_reconstruction(root.join("bundle"), false, 0)
        .unwrap();
    wait(&mut a, &c, |a| {
        a.handle_agent("job.status", json!({"id":job}), Path::new("."))
            .unwrap()["state"]
            == "complete"
    });
    let image_job = a.start_image_export(root.join("final.png"), 0).unwrap();
    wait(&mut a, &c, |a| {
        a.handle_agent("job.status", json!({"id":image_job}), Path::new("."))
            .unwrap()["state"]
            == "complete"
    });
    for name in [
        "bundle/colour.png",
        "bundle/height.png",
        "bundle/normal.png",
        "final.png",
    ] {
        let p = Pixels::decode(&std::fs::read(root.join(name)).unwrap()).unwrap();
        assert_eq!((p.width, p.height), (31, 19), "{name}");
    }
    call(
        &mut a,
        "reconstruction.enable",
        json!({"layer_id":second,"enabled":false}),
        Path::new("."),
    );
    material(&mut a, &c);
    let status = call(&mut a, "render.status", json!({}), Path::new("."));
    assert_eq!(status["material_layer"], first);
    // Export result includes lossless integer IDs at the final resolution.
    assert!(root.join("bundle/ids.png").is_file());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn node_imports_are_independent_and_pending_cancel_stays_cancelled() {
    let (mut a, c) = fixture();
    let first = a.add_reconstruction_layer(Default::default()).unwrap();
    material(&mut a, &c);
    let second = a.add_reconstruction_layer(Default::default()).unwrap();
    material(&mut a, &c);
    let root = std::env::temp_dir().join(format!("seamstress-stack-map-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("height.png"),
        Pixels::new(64, 40, 1, vec![0.4; 64 * 40])
            .unwrap()
            .png()
            .unwrap(),
    )
    .unwrap();
    call(
        &mut a,
        "reconstruction.import",
        json!({"layer_id":second,"slot":"height","path":"height.png"}),
        &root,
    );
    assert!(
        a.document
            .reconstruction_sources(first)
            .unwrap()
            .maps
            .is_empty()
    );
    assert_eq!(
        a.document
            .reconstruction_sources(second)
            .unwrap()
            .maps
            .len(),
        1
    );
    let third = a.add_reconstruction_layer(Default::default()).unwrap();
    a.cancel_reconstruction();
    for _ in 0..10 {
        frame(&mut a, &c)
    }
    assert!(a.document.reconstruction_state(third).is_none());
    assert_eq!(a.reconstruction_summary()["status"]["state"], "cancelled");
    assert!(matches!(
        a.document.layers.last().unwrap().operation,
        Operation::Reconstruction { .. }
    ));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn upstream_geometry_changes_keep_downstream_authored_ids_but_colour_repairs_stale_them() {
    let (mut a, c) = fixture();
    let first = a.add_reconstruction_layer(Default::default()).unwrap();
    material(&mut a, &c);
    let second = a.add_reconstruction_layer(Default::default()).unwrap();
    material(&mut a, &c);
    let graph = a
        .document
        .reconstruction_state(second)
        .unwrap()
        .graph
        .clone();
    let mut settings = a.document.reconstruction_settings(first).unwrap().clone();
    settings.relief_scale = 0.09;
    settings.modifier.elevation = 0.3;
    call(
        &mut a,
        "reconstruction.settings",
        json!({"layer_id":first,"settings":settings}),
        Path::new("."),
    );
    material(&mut a, &c);
    assert_eq!(
        call(
            &mut a,
            "reconstruction.get",
            json!({"layer_id":second}),
            Path::new(".")
        )["stale"],
        false
    );
    assert!(Arc::ptr_eq(
        &graph,
        &a.document.reconstruction_state(second).unwrap().graph
    ));
    call(
        &mut a,
        "reconstruction.repair",
        json!({"layer_id":first,"repair":{"rect":[0,0,8,8],"offset":[32,0],"region":null}}),
        Path::new("."),
    );
    wait(&mut a, &c, |a| {
        a.document
            .reconstruction_state(first)
            .unwrap()
            .bundle
            .is_some()
            && a.handle_agent("render.status", json!({}), Path::new("."))
                .unwrap()["ready"]
                == true
    });
    assert_eq!(
        call(
            &mut a,
            "reconstruction.get",
            json!({"layer_id":second}),
            Path::new(".")
        )["stale"],
        true
    );
    assert!(Arc::ptr_eq(
        &graph,
        &a.document.reconstruction_state(second).unwrap().graph
    ));
}

#[test]
fn cross_layer_supersession_cancels_the_previous_job_without_losing_accepted_ids() {
    let (mut a, c) = fixture();
    let first = a.add_reconstruction_layer(Default::default()).unwrap();
    material(&mut a, &c);
    let second = a.add_reconstruction_layer(Default::default()).unwrap();
    material(&mut a, &c);
    let graph = a
        .document
        .reconstruction_state(first)
        .unwrap()
        .graph
        .clone();
    a.select_reconstruction_layer(first).unwrap();
    let old_job = a.start_reconstruction_analysis(Default::default()).unwrap();
    a.select_reconstruction_layer(second).unwrap();
    let new_job = a.start_reconstruction_analysis(Default::default()).unwrap();
    assert!(new_job > old_job);
    let status = call(
        &mut a,
        "reconstruction.status",
        json!({"layer_id":first}),
        Path::new("."),
    );
    assert_eq!(status["status"]["id"], old_job);
    assert_eq!(status["status"]["state"], "cancelled");
    assert!(
        status["status"]["error"]
            .as_str()
            .unwrap()
            .contains("Superseded")
    );
    material(&mut a, &c);
    assert!(Arc::ptr_eq(
        &graph,
        &a.document.reconstruction_state(first).unwrap().graph
    ));
    assert_eq!(
        call(
            &mut a,
            "reconstruction.status",
            json!({"layer_id":first}),
            Path::new(".")
        )["status"]["state"],
        "cancelled"
    );
    a.select_reconstruction_layer(first).unwrap();
    a.start_reconstruction_analysis(Default::default()).unwrap();
    wait(&mut a, &c, |a| {
        a.handle_agent(
            "reconstruction.status",
            json!({"layer_id":first}),
            Path::new("."),
        )
        .unwrap()["status"]["state"]
            == "complete"
    });
    material(&mut a, &c);
    assert_eq!(
        call(
            &mut a,
            "reconstruction.status",
            json!({"layer_id":first}),
            Path::new(".")
        )["status"]["state"],
        "complete"
    );
}
