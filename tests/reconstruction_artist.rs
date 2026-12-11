use eframe::egui::{self, Pos2, Rect, Vec2};
use serde_json::json;
use texture_workshop::app::Workbench;
fn frame(app: &mut Workbench, ctx: &egui::Context, events: Vec<egui::Event>) {
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280., 768.))),
            events,
            ..Default::default()
        },
        |ctx| app.ui(ctx),
    );
}
fn rect(app: &mut Workbench, id: &str) -> Rect {
    let view = app
        .handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    let a = &view["regions"][id];
    assert!(a.is_array(), "Missing {id}");
    Rect::from_min_max(
        Pos2::new(a[0].as_f64().unwrap() as f32, a[1].as_f64().unwrap() as f32),
        Pos2::new(a[2].as_f64().unwrap() as f32, a[3].as_f64().unwrap() as f32),
    )
}
fn click(app: &mut Workbench, ctx: &egui::Context, p: Pos2) {
    for pressed in [true, false] {
        frame(
            app,
            ctx,
            vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ],
        );
    }
    frame(app, ctx, vec![]);
}
#[test]
fn focused_task_navigation_is_pinned_and_preserves_authored_settings() {
    let mut app = Workbench::demo().unwrap();
    let ctx = egui::Context::default();
    app.add_reconstruction_layer(Default::default()).unwrap();
    frame(&mut app, &ctx, vec![]);
    let p = rect(&mut app, "reconstruction-advanced").center();
    click(&mut app, &ctx, p);
    let before = serde_json::to_value(&app.document).unwrap();
    for task in ["pieces", "ink", "repair", "export", "shape"] {
        let p = rect(&mut app, &format!("reconstruction-task-{task}")).center();
        let inspector = rect(&mut app, "inspector");
        assert!(
            p.y < inspector.top() + 110.,
            "Task navigator must stay above scrolling content"
        );
        click(&mut app, &ctx, p);
        assert_eq!(app.reconstruction_view_state()["artist_task"], task);
        assert_eq!(
            serde_json::to_value(&app.document).unwrap(),
            before,
            "Navigation and drawing may not author changes"
        );
    }
}
fn ready(app: &mut Workbench, ctx: &egui::Context) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        frame(app, ctx, vec![]);
        if app.reconstruction_summary()["status"]["state"] == "complete"
            && app.reconstruction_view_state()["display_ready"] == true
        {
            return;
        }
        assert!(
            std::time::Instant::now() < end,
            "{}",
            app.reconstruction_summary()
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
fn reveal(app: &mut Workbench, ctx: &egui::Context, id: &str) {
    for _ in 0..45 {
        let r = rect(app, id);
        let inspector = rect(app, "inspector");
        if r.top() > inspector.top() + 155. && r.bottom() < inspector.bottom() - 8. {
            return;
        }
        let delta = if r.top() < inspector.top() + 155. {
            50.
        } else {
            -50.
        };
        frame(
            app,
            ctx,
            vec![
                egui::Event::PointerMoved(inspector.center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0., delta),
                    modifiers: Default::default(),
                },
            ],
        );
    }
    panic!("Could not reveal {id}");
}
fn press(app: &mut Workbench, ctx: &egui::Context, id: &str) {
    reveal(app, ctx, id);
    let p = rect(app, id).center();
    click(app, ctx, p);
}
fn image_point(r: Rect, x: f32, y: f32) -> Pos2 {
    Pos2::new(
        r.left() + (x + 0.5) / 48. * r.width(),
        r.top() + (y + 0.5) / 32. * r.height(),
    )
}
#[test]
fn repair_canvas_draft_is_bounded_and_apply_is_one_undoable_edit() {
    let mut app = Workbench::demo().unwrap();
    let ctx = egui::Context::default();
    let mut data = Vec::new();
    for y in 0..32 {
        for x in 0..48 {
            data.extend([x as f32 / 48., y as f32 / 32., 0.3]);
        }
    }
    let p = texture_workshop::pixels::Pixels::new(48, 32, 3, data).unwrap();
    app.document.source = Some(
        texture_workshop::engine::import_source("Box fixture", None, &p.png().unwrap()).unwrap(),
    );
    app.document.layers.clear();
    app.worker.submit(app.document.clone());
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        frame(&mut app, &ctx, vec![]);
        let view = app
            .handle_agent(
                "render.status",
                json!({}),
                &std::env::current_dir().unwrap(),
            )
            .unwrap();
        if view["ready"] == true {
            break;
        }
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    app.add_reconstruction_layer(Default::default()).unwrap();
    loop {
        frame(&mut app, &ctx, vec![]);
        if app
            .handle_agent(
                "render.status",
                json!({}),
                &std::env::current_dir().unwrap(),
            )
            .unwrap()["ready"]
            == true
        {
            break;
        }
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    app.start_reconstruction_analysis(Default::default())
        .unwrap();
    ready(&mut app, &ctx);
    let p = rect(&mut app, "reconstruction-advanced").center();
    click(&mut app, &ctx, p);
    let p = rect(&mut app, "reconstruction-task-repair").center();
    click(&mut app, &ctx, p);
    let before = serde_json::to_value(&app.document).unwrap();
    press(&mut app, &ctx, "reconstruction-repair-area");
    frame(&mut app, &ctx, vec![]);
    let r = rect(&mut app, "reconstruction-image");
    let a = image_point(r, 26., 19.);
    let b = image_point(r, 20., 12.);
    frame(
        &mut app,
        &ctx,
        vec![
            egui::Event::PointerMoved(a),
            egui::Event::PointerButton {
                pos: a,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ],
    );
    frame(&mut app, &ctx, vec![egui::Event::PointerMoved(b)]);
    frame(
        &mut app,
        &ctx,
        vec![egui::Event::PointerButton {
            pos: b,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }],
    );
    assert_eq!(
        app.reconstruction_view_state()["repair_target"],
        json!([20, 12, 27, 20])
    );
    assert_eq!(
        serde_json::to_value(&app.document).unwrap(),
        before,
        "A dragged box only drafts placement"
    );
    press(&mut app, &ctx, "reconstruction-repair-source");
    let r = rect(&mut app, "reconstruction-image");
    click(&mut app, &ctx, image_point(r, 9., 8.));
    assert_eq!(
        app.reconstruction_view_state()["repair_offset"],
        json!([-14, -8]),
        "Donor click denotes the patch centre"
    );
    assert_eq!(serde_json::to_value(&app.document).unwrap(), before);
    press(&mut app, &ctx, "reconstruction-repair-apply");
    assert_eq!(
        app.document.reconstruction.as_ref().unwrap().repairs.len(),
        1
    );
    app.undo();
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.document
            .reconstruction
            .as_ref()
            .unwrap()
            .repairs
            .is_empty()
    );
    assert_eq!(
        app.reconstruction_view_state()["canvas_action"],
        serde_json::Value::Null
    );
    assert_eq!(
        app.reconstruction_view_state()["repair_target_ready"],
        false
    );
}
#[test]
fn ink_drawing_preserves_supported_values_outside_artist_slider_ranges() {
    let mut app = Workbench::demo().unwrap();
    let ctx = egui::Context::default();
    let mut settings = texture_workshop::reconstruction::ReconstructionSettings::default();
    settings.lines.width = 24.;
    settings.lines.detail = 3.5;
    settings.lines.boundaries = 3.;
    app.add_reconstruction_layer(settings.clone()).unwrap();
    frame(&mut app, &ctx, vec![]);
    let p = rect(&mut app, "reconstruction-advanced").center();
    click(&mut app, &ctx, p);
    let p = rect(&mut app, "reconstruction-task-ink").center();
    click(&mut app, &ctx, p);
    for _ in 0..3 {
        frame(&mut app, &ctx, vec![]);
    }
    assert_eq!(
        app.reconstruction_view_state()["line_settings"],
        serde_json::to_value(&settings.lines).unwrap()
    );
    assert_eq!(
        app.document
            .reconstruction_settings(app.selected.unwrap())
            .unwrap()
            .lines,
        settings.lines
    );
}
#[test]
fn showing_outline_options_preserves_large_supported_sdk_hints() {
    let mut app = Workbench::demo().unwrap();
    let ctx = egui::Context::default();
    let mut settings = texture_workshop::reconstruction::ReconstructionSettings::default();
    settings.analysis.min_region_area = 40_000_000;
    settings.analysis.expected_columns = Some(3000);
    settings.analysis.expected_rows = Some(4096);
    app.add_reconstruction_layer(settings).unwrap();
    frame(&mut app, &ctx, vec![]);
    let p = rect(&mut app, "reconstruction-advanced").center();
    click(&mut app, &ctx, p);
    let p = rect(&mut app, "reconstruction-task-pieces").center();
    click(&mut app, &ctx, p);
    press(&mut app, &ctx, "reconstruction-outlines-options");
    for _ in 0..3 {
        frame(&mut app, &ctx, vec![]);
    }
    assert_eq!(
        app.reconstruction_view_state()["surface"]["dirty"],
        false,
        "Drawing hint controls must preserve SDK values"
    );
}
#[test]
fn compact_pinned_header_leaves_useful_body_space_at_1280_by_768() {
    let mut app = Workbench::demo().unwrap();
    let ctx = egui::Context::default();
    app.add_reconstruction_layer(Default::default()).unwrap();
    frame(&mut app, &ctx, vec![]);
    let p = rect(&mut app, "reconstruction-advanced").center();
    click(&mut app, &ctx, p);
    let header = rect(&mut app, "reconstruction-pinned-header");
    let body = rect(&mut app, "reconstruction-task-body");
    assert!(
        header.height() <= 105.,
        "Pinned header is {}px high",
        header.height()
    );
    assert!(
        body.height() >= 170.,
        "Only {}px of scrolling task body remains",
        body.height()
    );
    assert!(
        body.top() >= header.bottom() - 1.,
        "Task body overlaps pinned controls"
    );
    for id in [
        "reconstruction-advanced",
        "reconstruction-task-shape",
        "reconstruction-task-export",
        "surface-status",
        "surface-apply",
        "surface-revert",
        "surface-reset",
        "surface-clay-preview",
        "surface-compare-saved",
    ] {
        assert!(
            header.contains_rect(rect(&mut app, id)),
            "{id} is outside the visible pinned header"
        );
    }
}
#[test]
fn entering_shape_from_ink_restores_relief_view_without_changing_drafts() {
    let mut app = Workbench::demo().unwrap();
    let ctx = egui::Context::default();
    app.add_reconstruction_layer(Default::default()).unwrap();
    frame(&mut app, &ctx, vec![]);
    let p = rect(&mut app, "reconstruction-advanced").center();
    click(&mut app, &ctx, p);
    let p = rect(&mut app, "reconstruction-task-ink").center();
    click(&mut app, &ctx, p);
    let ink = rect(&mut app, "reconstruction-ink-width");
    click(&mut app, &ctx, egui::pos2(ink.left() + 40., ink.center().y));
    let before = app.document.clone();
    let revision = app.revision;
    let draft = app.reconstruction_view_state();
    let p = rect(&mut app, "reconstruction-task-shape").center();
    click(&mut app, &ctx, p);
    let view = app
        .handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    assert_eq!(view["mode"], "split");
    assert_eq!(view["reconstruction"]["channel"], "clay");
    assert_eq!(view["preview"]["shape"], "relief");
    assert_eq!(view["preview"]["unlit"], false);
    assert!(view["regions"]["material-canvas"].is_array());
    assert_eq!(app.document, before);
    assert_eq!(app.revision, revision);
    assert_eq!(
        view["reconstruction"]["line_settings"],
        draft["line_settings"]
    );
    assert_eq!(
        view["reconstruction"]["surface"]["draft"],
        draft["surface"]["draft"]
    );
}
