use eframe::egui;
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use texture_workshop::{
    app::Workbench,
    document::Document,
    pixels::Pixels,
    reconstruction::{MaterialFamily, ReconstructionSettings},
};

#[test]
fn accepted_material_reevaluates_colour_stack_and_allows_next_analysis() {
    let (mut app, ctx) = app();
    let mut settings = ReconstructionSettings::default();
    settings.analysis.family = MaterialFamily::Continuous;
    app.start_reconstruction_analysis(settings.clone()).unwrap();
    wait(&mut app, &ctx, true);
    wait(&mut app, &ctx, false);
    assert_eq!(
        get(&mut app, "render.status")["ready"],
        true,
        "The accepted Reconstruction output must finish reevaluating before the next analysis"
    );
    app.start_reconstruction_analysis(settings).unwrap();
}
fn frame(app: &mut Workbench, ctx: &egui::Context) {
    let _ = ctx.run(egui::RawInput::default(), |ctx| app.ui(ctx));
}
fn get(app: &mut Workbench, method: &str) -> Value {
    app.handle_agent(method, json!({}), &std::env::current_dir().unwrap())
        .unwrap()
}
fn wait(app: &mut Workbench, ctx: &egui::Context, material: bool) {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        frame(app, ctx);
        let s = get(
            app,
            if material {
                "reconstruction.get"
            } else {
                "render.status"
            },
        );
        if material {
            assert_ne!(s["status"]["state"], "error", "{s}");
            if s["status"]["state"] == "complete" {
                return;
            }
        } else if s["ready"] == true {
            return;
        }
        assert!(Instant::now() < until, "{s}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn app() -> (Workbench, egui::Context) {
    let mut app = Workbench::demo().unwrap();
    let p = Pixels::new(64, 48, 3, vec![0.5; 64 * 48 * 3]).unwrap();
    app.document.source =
        Some(texture_workshop::engine::import_source("fixture", None, &p.png().unwrap()).unwrap());
    app.document.layers.clear();
    app.worker.submit(app.document.clone());
    let ctx = egui::Context::default();
    wait(&mut app, &ctx, false);
    (app, ctx)
}
fn analyze(app: &mut Workbench, ctx: &egui::Context) {
    let mut s = ReconstructionSettings::default();
    s.analysis.family = MaterialFamily::Continuous;
    app.start_reconstruction_analysis(s).unwrap();
    wait(app, ctx, true);
    wait(app, ctx, false);
}
#[test]
fn stale_source_cannot_export_but_explicit_reanalysis_can_replace_it() {
    let (mut app, ctx) = app();
    analyze(&mut app, &ctx);
    let old = app.document.reconstruction.clone().unwrap();
    let root = std::env::current_dir().unwrap();
    app.handle_agent("layer.add",json!({"expected_revision":app.revision,"name":"different footprint","operation":{"type":"crop","rect":[0,0,32,32]}}),&root).unwrap();
    let crop = app.document.layers.last().unwrap().id;
    app.handle_agent(
        "layer.move",
        json!({"expected_revision":app.revision,"id":crop,"destination":0}),
        &root,
    )
    .unwrap();
    wait(&mut app, &ctx, false);
    frame(&mut app, &ctx);
    assert_eq!(get(&mut app, "reconstruction.get")["stale"], true);
    assert!(
        app.export_reconstruction(root.join("outputs/should-not-be-exported"), false, 0)
            .is_err()
    );
    assert!(Arc::ptr_eq(
        &old,
        app.document.reconstruction.as_ref().unwrap()
    ));
    analyze(&mut app, &ctx);
    assert_eq!(get(&mut app, "reconstruction.get")["size"], json!([32, 32]));
    assert_eq!(get(&mut app, "reconstruction.get")["stale"], false);
}
#[test]
fn portable_project_preserves_authoring_and_rejects_stale_cached_settings() {
    let (mut app, ctx) = app();
    analyze(&mut app, &ctx);
    let text = serde_json::to_string(&app.document).unwrap();
    let loaded = Document::from_json(&text).unwrap();
    assert_eq!(loaded.version, 3);
    assert_eq!(loaded.reconstruction, app.document.reconstruction);
    let mut invalid = serde_json::to_value(&loaded).unwrap();
    let reconstruction = invalid["layers"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|layer| layer["operation"]["type"] == "reconstruction")
        .unwrap();
    reconstruction["operation"]["settings"]["modifier"]["elevation"] = json!(0.7);
    reconstruction["operation"]["state"]["settings"]["modifier"]["elevation"] = json!(0.7);
    assert!(Document::from_json(&invalid.to_string()).is_err());
    assert!(Document::from_json(&serde_json::to_string(&Document::default()).unwrap()).is_ok());
    let summary = get(&mut app, "project.get");
    let summary = summary.to_string();
    assert!(!summary.contains("encoded_base64"));
    assert!(!summary.contains("\"labels\""));
}
#[test]
fn invalid_edits_and_old_revisions_do_not_mutate_authored_material() {
    let (mut app, ctx) = app();
    analyze(&mut app, &ctx);
    let before = app.document.clone();
    let rev = app.revision;
    let root = std::env::current_dir().unwrap();
    assert!(
        app.handle_agent(
            "reconstruction.edit",
            json!({"expected_revision":rev-1,"action":{"type":"region","id":1,"locked":true}}),
            &root
        )
        .is_err()
    );
    assert!(
        app.handle_agent(
            "reconstruction.edit",
            json!({"expected_revision":rev,"action":{"type":"region","id":999,"locked":true}}),
            &root
        )
        .is_err()
    );
    let mut s = app
        .document
        .reconstruction
        .as_ref()
        .unwrap()
        .settings
        .clone();
    s.analysis.periodic = !s.analysis.periodic;
    assert!(
        app.update_reconstruction_settings(s)
            .unwrap_err()
            .contains("Analyze")
    );
    assert_eq!(app.document, before);
    assert_eq!(app.revision, rev);
}
#[test]
fn region_change_and_derived_refresh_form_one_undoable_authoring_step() {
    let (mut app, ctx) = app();
    analyze(&mut app, &ctx);
    let before = app.document.reconstruction.as_ref().unwrap().graph.clone();
    app.edit_reconstruction(json!({"type":"region","id":1,"name":"Named piece","locked":true}))
        .unwrap();
    wait(&mut app, &ctx, false);
    wait(&mut app, &ctx, true);
    app.undo();
    assert_eq!(app.document.reconstruction.as_ref().unwrap().graph, before);
    app.redo();
    assert_eq!(
        app.document.reconstruction.as_ref().unwrap().graph.regions[0].name,
        "Named piece"
    );
}

#[test]
fn undo_retains_authored_constraints_without_accumulating_derived_map_caches() {
    let (mut app, ctx) = app();
    analyze(&mut app, &ctx);
    assert!(
        app.document
            .reconstruction
            .as_ref()
            .unwrap()
            .bundle
            .is_some()
    );
    app.edit_reconstruction(json!({"type":"region","id":1,"name":"Changed"}))
        .unwrap();
    wait(&mut app, &ctx, false);
    wait(&mut app, &ctx, true);
    app.undo();
    assert!(
        app.document
            .reconstruction
            .as_ref()
            .unwrap()
            .bundle
            .is_none(),
        "Undo history should retain authoring, not every PNG result cache"
    );
    wait(&mut app, &ctx, false);
    wait(&mut app, &ctx, true);
    assert_eq!(
        get(&mut app, "reconstruction.get")["status"]["state"],
        "complete"
    );
}

#[test]
fn first_analysis_accepts_imported_geometry_and_cache_refresh_does_not_change_authored_revision() {
    let (mut app, ctx) = app();
    let height = Pixels::new(
        64,
        48,
        1,
        (0..64 * 48).map(|i| (i % 64) as f32 / 64.).collect(),
    )
    .unwrap();
    app.document.material.maps.insert(
        texture_workshop::preview::MapSlot::Height,
        texture_workshop::engine::import_source("height", None, &height.png().unwrap()).unwrap(),
    );
    let mut settings = ReconstructionSettings::default();
    settings.imported_geometry = true;
    settings.analysis.family = MaterialFamily::Continuous;
    app.start_reconstruction_analysis(settings).unwrap();
    wait(&mut app, &ctx, true);
    wait(&mut app, &ctx, false);
    app.edit_reconstruction(json!({"type":"region","id":1,"name":"Renamed"}))
        .unwrap();
    let authored_revision = app.revision;
    wait(&mut app, &ctx, false);
    wait(&mut app, &ctx, true);
    assert_eq!(
        app.revision, authored_revision,
        "Derived caches must not create authoring revision conflicts"
    );
}

#[test]
fn failed_candidate_keeps_previous_accepted_material_and_explicit_cancel_stays_cancelled() {
    let (mut app, ctx) = app();
    analyze(&mut app, &ctx);
    for _ in 0..40 {
        frame(&mut app, &ctx);
        if app.reconstruction_view_state()["display_ready"] == true {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.reconstruction_view_state()["display_ready"], true);
    let before = app.document.reconstruction.clone().unwrap();
    let mut settings = before.settings.clone();
    settings
        .analysis
        .seeds
        .push(texture_workshop::reconstruction::Seed {
            x: 1000,
            y: 4,
            id: 2,
        });
    app.start_reconstruction_analysis(settings).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        frame(&mut app, &ctx);
        let s = get(&mut app, "reconstruction.get");
        if s["status"]["state"] == "complete" || s["status"]["state"] == "error" {
            break;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.document.reconstruction.as_ref().unwrap(), &before);
    assert!(app.reconstruction_view_state()["display_ready"] == true);
    app.start_reconstruction_generation().unwrap();
    app.cancel_reconstruction();
    for _ in 0..12 {
        frame(&mut app, &ctx);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        get(&mut app, "reconstruction.get")["status"]["state"],
        "cancelled"
    );
    assert!(
        app.document
            .reconstruction
            .as_ref()
            .unwrap()
            .bundle
            .is_some()
    );
}
