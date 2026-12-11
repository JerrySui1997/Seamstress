use eframe::egui::{self, Pos2, Rect, Vec2};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use texture_workshop::{
    app::Workbench,
    pixels::Pixels,
    preview::{
        MAX_PREVIEW_TEXTURE_BYTES, PreviewSettings, Shape, bounded_dimensions,
        effective_height_strength,
    },
    reconstruction::{MaterialFamily, ReconstructionSettings},
};

fn frame(app: &mut Workbench, ctx: &egui::Context, events: Vec<egui::Event>) {
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1560., 960.))),
            events,
            ..Default::default()
        },
        |ctx| app.ui(ctx),
    );
}
fn region(app: &mut Workbench, name: &str) -> Rect {
    let view = app
        .handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    let a = &view["regions"][name];
    assert!(a.is_array(), "Missing region {name}: {}", view["regions"]);
    Rect::from_min_max(
        Pos2::new(a[0].as_f64().unwrap() as f32, a[1].as_f64().unwrap() as f32),
        Pos2::new(a[2].as_f64().unwrap() as f32, a[3].as_f64().unwrap() as f32),
    )
}
fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}
fn click(app: &mut Workbench, ctx: &egui::Context, pos: Pos2) {
    frame(
        app,
        ctx,
        vec![egui::Event::PointerMoved(pos), button(pos, true)],
    );
    frame(app, ctx, vec![button(pos, false)]);
}
fn wait_for(app: &mut Workbench, ctx: &egui::Context, test: impl Fn(&mut Workbench) -> bool) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) {
        frame(app, ctx, vec![]);
        if test(app) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("Timed out: {}", app.reconstruction_summary());
}
fn source_app(w: usize, h: usize) -> (Workbench, egui::Context) {
    let mut app = Workbench::demo().unwrap();
    let mut data = vec![];
    for _y in 0..h {
        for x in 0..w {
            data.extend([if x < w / 2 { 0.15 } else { 0.85 }; 3]);
        }
    }
    let p = Pixels::new(w, h, 3, data).unwrap();
    app.document.source = Some(
        texture_workshop::engine::import_source("Native UI fixture", None, &p.png().unwrap())
            .unwrap(),
    );
    app.document.layers.clear();
    app.worker.submit(app.document.clone());
    let ctx = egui::Context::default();
    wait_for(&mut app, &ctx, |a| {
        a.handle_agent(
            "render.status",
            json!({}),
            &std::env::current_dir().unwrap(),
        )
        .unwrap()["ready"]
            == true
    });
    (app, ctx)
}
fn reveal(app: &mut Workbench, ctx: &egui::Context, key: &str) {
    for _ in 0..35 {
        let inspector = region(app, "inspector");
        let r = region(app, key);
        let pinned = app.reconstruction_view_state()["surface"]["advanced_open"] == true;
        let header_control = key == "reconstruction-advanced"
            || key.starts_with("reconstruction-task-")
            || [
                "surface-apply",
                "surface-revert",
                "surface-reset",
                "surface-status",
                "surface-clay-preview",
                "surface-material-preview",
                "surface-compare-saved",
                "surface-compare-draft",
            ]
            .contains(&key);
        let top = if pinned && !header_control {
            region(app, "surface-compare-saved").bottom() + 8.
        } else {
            inspector.top() + 30.
        };
        if r.top() >= top && r.bottom() <= inspector.bottom() + 0.5 {
            return;
        }
        let delta = if r.top() < top { 80. } else { -80. };
        frame(
            app,
            ctx,
            vec![
                egui::Event::PointerMoved(egui::pos2(inspector.left() + 30., inspector.center().y)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., delta),
                    modifiers: Default::default(),
                },
            ],
        );
        for _ in 0..5 {
            frame(app, ctx, vec![]);
        }
    }
    panic!("could not reveal {key}");
}
fn open_and_analyse(app: &mut Workbench, ctx: &egui::Context) {
    let pos = region(app, "reconstruction-open").center();
    click(app, ctx, pos);
    frame(app, ctx, vec![]);
    let pos = region(app, "surface-find-pieces").center();
    click(app, ctx, pos);
    wait_for(app, ctx, |a| {
        a.reconstruction_summary()["status"]["state"] == "complete"
            && a.reconstruction_view_state()["display_ready"] == true
    });
    reveal(app, ctx, "reconstruction-advanced");
    let pos = region(app, "reconstruction-advanced").center();
    click(app, ctx, pos);
    frame(app, ctx, vec![]);
    let pos = region(app, "reconstruction-task-pieces").center();
    click(app, ctx, pos);
    frame(app, ctx, vec![]);
    reveal(app, ctx, "reconstruction-inspect-result");
    let pos = region(app, "reconstruction-inspect-result").center();
    click(app, ctx, pos);
    for _ in 0..8 {
        frame(app, ctx, vec![]);
    }
}
fn image_point(rect: Rect, w: usize, h: usize, x: f32, y: f32) -> Pos2 {
    Pos2::new(
        rect.left() + (x + 0.5) / w as f32 * rect.width(),
        rect.top() + (y + 0.5) / h as f32 * rect.height(),
    )
}

#[test]
fn generated_normals_disable_double_bump_and_relief_shape_roundtrips() {
    let mut s = PreviewSettings::default();
    s.height_strength = 0.08;
    assert_eq!(effective_height_strength(&s, false), 0.08);
    assert_eq!(effective_height_strength(&s, true), 0.);
    s.shape = Shape::Relief;
    assert_eq!(effective_height_strength(&s, false), 0.);
    assert_eq!(
        serde_json::from_value::<Shape>(json!("relief")).unwrap(),
        Shape::Relief
    );
    s.validate().unwrap();
    s.normal_strength = f32::NAN;
    assert!(s.validate().is_err());
    assert!(MAX_PREVIEW_TEXTURE_BYTES < 512 * 1024 * 1024);
}

#[test]
fn bounded_display_dimensions_preserve_aspect_and_small_maps() {
    assert_eq!(bounded_dimensions(4096, 2048), [2048, 1024]);
    assert_eq!(bounded_dimensions(32, 48), [32, 48]);
    assert_eq!(bounded_dimensions(3000, 8), [2048, 5]);
    assert_eq!(bounded_dimensions(8, 40000), [1, 2048]);
}

#[test]
fn native_reconstruction_button_analysis_pick_and_raw_channel_are_reachable() {
    let (mut app, ctx) = source_app(48, 32);
    assert!(!app.reconstruction_summary()["available"].as_bool().unwrap());
    assert_eq!(app.reconstruction_view_state()["selected_id"], 0);
    assert_eq!(app.reconstruction_view_state()["tool"], "pick");
    open_and_analyse(&mut app, &ctx);
    let graph = app.document.reconstruction.as_ref().unwrap().graph.clone();
    let rect = region(&mut app, "reconstruction-image");
    let p = image_point(rect, 48, 32, 8., 16.);
    click(&mut app, &ctx, p);
    assert_eq!(
        app.reconstruction_view_state()["selected_id"],
        json!(graph.labels[16 * 48 + 8])
    );
    reveal(&mut app, &ctx, "reconstruction-channel-normal");
    let pos = region(&mut app, "reconstruction-channel-normal").center();
    click(&mut app, &ctx, pos);
    assert_eq!(app.reconstruction_view_state()["channel"], "normal");
    assert_eq!(
        app.reconstruction_view_state()["display_size"],
        json!([48, 32])
    );
    assert!(
        app.document.material.maps.is_empty(),
        "Generated preview must preserve imported-map slots"
    );
}

#[test]
fn native_split_is_transactional_and_single_undo_restores_authored_labels() {
    let (mut app, ctx) = source_app(48, 32);
    open_and_analyse(&mut app, &ctx);
    let rect = region(&mut app, "reconstruction-image");
    click(&mut app, &ctx, image_point(rect, 48, 32, 8., 16.));
    let before = app
        .document
        .reconstruction
        .as_ref()
        .unwrap()
        .graph
        .labels
        .clone();
    let count = app
        .document
        .reconstruction
        .as_ref()
        .unwrap()
        .graph
        .regions
        .len();
    reveal(&mut app, &ctx, "reconstruction-tool-split");
    let p = region(&mut app, "reconstruction-tool-split").center();
    click(&mut app, &ctx, p);
    let rect = region(&mut app, "reconstruction-image");
    let p = image_point(rect, 48, 32, 7., 10.);
    let q = image_point(rect, 48, 32, 7., 20.);
    frame(
        &mut app,
        &ctx,
        vec![egui::Event::PointerMoved(p), button(p, true)],
    );
    frame(&mut app, &ctx, vec![egui::Event::PointerMoved(q)]);
    assert_eq!(
        app.document.reconstruction.as_ref().unwrap().graph.labels,
        before,
        "No partial authoring during a drag"
    );
    assert!(
        app.reconstruction_view_state()["stroke_points"]
            .as_u64()
            .unwrap()
            > 0
    );
    frame(&mut app, &ctx, vec![button(q, false)]);
    assert_eq!(
        app.document
            .reconstruction
            .as_ref()
            .unwrap()
            .graph
            .regions
            .len(),
        count + 1
    );
    wait_for(&mut app, &ctx, |a| {
        a.reconstruction_summary()["status"]["state"] == "complete"
    });
    app.undo();
    assert_eq!(
        app.document.reconstruction.as_ref().unwrap().graph.labels,
        before,
        "One undo restores the entire stroke even after generation completes"
    );
    app.redo();
    assert_ne!(
        app.document.reconstruction.as_ref().unwrap().graph.labels,
        before
    );
}

#[test]
fn actual_background_display_is_bounded_for_wide_source() {
    let (mut app, ctx) = source_app(3000, 8);
    let settings = ReconstructionSettings {
        analysis: texture_workshop::reconstruction::AnalysisSettings {
            family: MaterialFamily::Continuous,
            ..Default::default()
        },
        ..Default::default()
    };
    app.start_reconstruction_analysis(settings).unwrap();
    wait_for(&mut app, &ctx, |a| {
        a.reconstruction_summary()["status"]["state"] == "complete"
            && a.reconstruction_view_state()["display_ready"] == true
    });
    let view: Value = app.reconstruction_view_state();
    assert_eq!(view["display_size"], json!([2048, 5]));
    assert!(view["display_bytes"].as_u64().unwrap() <= 8 * 2048 * 2048 * 4);
}

#[test]
fn stale_colour_input_drops_all_reconstruction_display_channels() {
    let (mut app, ctx) = source_app(48, 32);
    open_and_analyse(&mut app, &ctx);
    let reconstruction = app.selected.unwrap();
    assert_eq!(app.reconstruction_view_state()["display_ready"], true);
    wait_for(&mut app, &ctx, |a| {
        a.handle_agent(
            "render.status",
            json!({}),
            &std::env::current_dir().unwrap(),
        )
        .unwrap()["ready"]
            == true
    });
    app.add_effect_at_selection(1).unwrap();
    // A later crop preserves this node's input. Move it below Reconstruction
    // so the prefix changes and its authored graph is explicitly stale.
    app.workspace_action("down").unwrap();
    app.select_reconstruction_layer(reconstruction).unwrap();
    wait_for(&mut app, &ctx, |a| {
        a.reconstruction_summary()["status"]["state"] == "stale"
            && a.reconstruction_view_state()["display_ready"] == false
    });
    assert_eq!(app.reconstruction_view_state()["display_bytes"], 0);
}

#[test]
fn unapplied_native_seed_draft_survives_generation_and_derived_cache_restore() {
    let (mut app, ctx) = source_app(48, 32);
    open_and_analyse(&mut app, &ctx);
    reveal(&mut app, &ctx, "reconstruction-tool-seed");
    let p = region(&mut app, "reconstruction-tool-seed").center();
    click(&mut app, &ctx, p);
    let rect = region(&mut app, "reconstruction-image");
    click(&mut app, &ctx, image_point(rect, 48, 32, 8., 16.));
    assert_eq!(app.reconstruction_view_state()["seed_count"], 1);
    assert!(
        app.document
            .reconstruction
            .as_ref()
            .unwrap()
            .settings
            .analysis
            .seeds
            .is_empty()
    );
    wait_for(&mut app, &ctx, |a| {
        a.handle_agent(
            "render.status",
            json!({}),
            &std::env::current_dir().unwrap(),
        )
        .unwrap()["ready"]
            == true
    });
    let generation_base = app.document.reconstruction.clone().unwrap();
    app.start_reconstruction_generation().unwrap();
    wait_for(&mut app, &ctx, |a| {
        a.reconstruction_summary()["status"]["state"] == "complete"
            && a.reconstruction_view_state()["display_ready"] == true
            // The worker publishes completion before the UI necessarily consumes
            // its result. An old display can still be ready in that interval.
            && a.document.reconstruction.as_ref().is_some_and(|branch|
                !std::sync::Arc::ptr_eq(branch,&generation_base))
    });
    assert!(
        !std::sync::Arc::ptr_eq(
            app.document.reconstruction.as_ref().unwrap(),
            &generation_base
        ),
        "worker complete must include acceptance of its generated branch before replacing derived state"
    );
    assert_eq!(
        app.reconstruction_view_state()["seed_count"],
        1,
        "Generating cached maps must preserve unapplied analysis edits"
    );
    let old_id = app.reconstruction_summary()["status"]["id"]
        .as_u64()
        .unwrap();
    let branch = app.document.reconstruction.clone().unwrap();
    app.session
        .document
        .set_reconstruction_state(
            app.selected.unwrap(),
            Some(std::sync::Arc::new((*branch).clone())),
        )
        .unwrap();
    app.session.document.sync_reconstruction_alias(app.selected);
    let restoration_base = app.document.reconstruction.clone().unwrap();
    wait_for(&mut app, &ctx, |a| {
        a.reconstruction_summary()["status"]["id"].as_u64().unwrap() > old_id
            && a.reconstruction_summary()["status"]["state"] == "complete"
            && a.reconstruction_view_state()["display_ready"] == true
            && a.document
                .reconstruction
                .as_ref()
                .is_some_and(|branch| !std::sync::Arc::ptr_eq(branch, &restoration_base))
    });
    assert_eq!(
        app.reconstruction_view_state()["seed_count"],
        1,
        "Restoring only derived caches must preserve unapplied analysis edits"
    );
}
