use eframe::egui::{self, Pos2, Rect, Vec2};
use serde_json::json;
use std::time::{Duration, Instant};
use texture_workshop::{app::Workbench, pixels::Pixels};

fn frame(app: &mut Workbench, ctx: &egui::Context, events: Vec<egui::Event>) {
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1560., 1200.))),
            events,
            ..Default::default()
        },
        |ctx| app.ui(ctx),
    );
}
fn ready(app: &mut Workbench, ctx: &egui::Context) {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        frame(app, ctx, vec![]);
        if app
            .handle_agent(
                "render.status",
                json!({}),
                &std::env::current_dir().unwrap(),
            )
            .unwrap()["ready"]
            == true
        {
            return;
        }
        assert!(Instant::now() < until, "render timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn fixture() -> (Workbench, egui::Context) {
    let mut app = Workbench::demo().unwrap();
    let pixels = Pixels::new(48, 32, 3, vec![0.4; 48 * 32 * 3]).unwrap();
    app.document.source = Some(
        texture_workshop::engine::import_source("Surface UI", None, &pixels.png().unwrap())
            .unwrap(),
    );
    app.document.layers.clear();
    app.selected = None;
    app.worker.submit(app.document.clone());
    let ctx = egui::Context::default();
    ready(&mut app, &ctx);
    (app, ctx)
}
fn region(app: &mut Workbench, key: &str) -> Rect {
    let view = app
        .handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    let r = &view["regions"][key];
    assert!(r.is_array(), "missing {key}: {}", view["regions"]);
    Rect::from_min_max(
        egui::pos2(r[0].as_f64().unwrap() as f32, r[1].as_f64().unwrap() as f32),
        egui::pos2(r[2].as_f64().unwrap() as f32, r[3].as_f64().unwrap() as f32),
    )
}
fn pointer(app: &mut Workbench, ctx: &egui::Context, pos: Pos2, pressed: bool) {
    frame(
        app,
        ctx,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        ],
    );
}
fn click(app: &mut Workbench, ctx: &egui::Context, key: &str) {
    reveal(app, ctx, key);
    let pos = region(app, key).center();
    pointer(app, ctx, pos, true);
    pointer(app, ctx, pos, false);
    frame(app, ctx, vec![]);
}
fn reveal(app: &mut Workbench, ctx: &egui::Context, key: &str) {
    for _ in 0..35 {
        let inspector = region(app, "inspector");
        let r = region(app, key);
        if r.top() >= inspector.top() + 30. && r.bottom() < inspector.bottom() - 5. {
            return;
        }
        let delta = if r.top() < inspector.top() + 30. {
            80.
        } else {
            -80.
        };
        frame(
            app,
            ctx,
            vec![
                egui::Event::PointerMoved(inspector.center()),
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
fn surface_ready(app: &mut Workbench, ctx: &egui::Context) {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        frame(app, ctx, vec![]);
        if app.reconstruction_view_state()["surface"]["editing_ready"] == true {
            return;
        }
        assert!(
            Instant::now() < until,
            "surface timed out: {}",
            app.reconstruction_summary()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
// Opening exact controls must reveal the numeric editor without authoring or
// truncating an otherwise valid patch received through the public settings path.
#[test]
fn shape_exact_controls_are_optional_and_preserve_valid_saved_values() {
    use texture_workshop::reconstruction::surface::SurfacePrototype;
    let (mut app, ctx) = fixture();
    app.add_effect_at_selection(8).unwrap();
    surface_ready(&mut app, &ctx);
    let id = app.selected.unwrap();
    let prototype = SurfacePrototype {
        control: [[1.2; 4]; 4],
        depth_gain: 4.,
        edge_width: 0.5,
        thickness: 0.4,
    };
    let mut settings = app.document.reconstruction_settings(id).unwrap().clone();
    settings.surface.as_mut().unwrap().prototype = Some(prototype.clone());
    app.handle_agent(
        "reconstruction.settings",
        json!({"expected_revision":app.revision,"layer_id":id,"settings":settings}),
        &std::env::current_dir().unwrap(),
    )
    .unwrap();
    surface_ready(&mut app, &ctx);
    let accepted = app.document.clone();
    let revision = app.revision;
    click(&mut app, &ctx, "reconstruction-advanced");
    let view = app
        .handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    assert!(
        view["regions"]["surface-control-0-0"].is_null(),
        "raw grid must remain hidden until requested"
    );
    assert!(
        view["regions"]["surface-profile"].is_array(),
        "visual profile must be available first"
    );
    assert!(view["regions"]["surface-orientation"].is_array());
    click(&mut app, &ctx, "surface-exact-control-points");
    for _ in 0..8 {
        frame(&mut app, &ctx, vec![]);
    }
    region(&mut app, "surface-control-0-0");
    assert_eq!(app.document, accepted);
    assert_eq!(app.revision, revision);
    assert_eq!(
        app.reconstruction_view_state()["surface"]["draft"]["prototype"],
        json!(prototype)
    );
    assert_eq!(app.reconstruction_view_state()["surface"]["dirty"], false);
}
#[test]
fn picked_guide_and_return_to_basic_restore_visible_live_relief() {
    let (mut app, ctx) = fixture();
    app.add_effect_at_selection(9).unwrap();
    surface_ready(&mut app, &ctx);
    click(&mut app, &ctx, "reconstruction-advanced");
    click(&mut app, &ctx, "reconstruction-select-piece");
    assert_eq!(
        app.handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
            .unwrap()["mode"],
        "texture"
    );
    let image = region(&mut app, "reconstruction-image");
    pointer(&mut app, &ctx, image.center(), true);
    pointer(&mut app, &ctx, image.center(), false);
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.reconstruction_view_state()["selected_id"]
            .as_u64()
            .unwrap()
            > 0
    );
    let accepted = app.document.clone();
    let revision = app.revision;
    click(&mut app, &ctx, "surface-use-selected-guide");
    let view = app
        .handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    assert_eq!(view["mode"], "split");
    assert_eq!(view["reconstruction"]["channel"], "clay");
    assert!(view["regions"]["material-canvas"].is_array());
    assert_eq!(app.document, accepted);
    assert_eq!(app.revision, revision);
    // The accepted-fit guard still requires Apply after changing the guide.
    click(&mut app, &ctx, "surface-apply");
    surface_ready(&mut app, &ctx);
    let accepted = app.document.clone();
    let revision = app.revision;
    let automatic = app.reconstruction_view_state()["surface"]["summary"]["automatic"].clone();
    reveal(&mut app, &ctx, "surface-profile");
    let profile = region(&mut app, "surface-profile").shrink2(egui::vec2(13., 12.));
    let h = automatic["control"][1][1].as_f64().unwrap() as f32;
    let from = egui::pos2(
        profile.left() + profile.width() / 3.,
        profile.top() + (0.7 - h) / 1.4 * profile.height(),
    );
    pointer(&mut app, &ctx, from, true);
    frame(
        &mut app,
        &ctx,
        vec![egui::Event::PointerMoved(from - egui::vec2(0., 15.))],
    );
    pointer(&mut app, &ctx, from - egui::vec2(0., 15.), false);
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        frame(&mut app, &ctx, vec![]);
        let state = app.reconstruction_view_state();
        if state["live_preview"]["state"] == "ready" && state["display_is_live"] == true {
            break;
        }
        assert!(Instant::now() < until, "live preview timed out: {state}");
        std::thread::sleep(Duration::from_millis(5));
    }
    let draft = app.reconstruction_view_state()["surface"]["draft"].clone();
    let view = app
        .handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    assert_eq!(view["mode"], "split");
    assert_eq!(view["preview"]["shape"], "relief");
    assert!(view["regions"]["material-canvas"].is_array());
    assert_eq!(app.document, accepted);
    assert_eq!(app.revision, revision);
    // The artist may intentionally return to 2D; closing Advanced restores Basic's geometry view.
    click(&mut app, &ctx, "reconstruction-task-ink");
    click(&mut app, &ctx, "reconstruction-advanced");
    let view = app
        .handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    assert_eq!(view["mode"], "split");
    assert_eq!(view["reconstruction"]["channel"], "clay");
    assert!(view["regions"]["material-canvas"].is_array());
    assert_eq!(view["reconstruction"]["surface"]["draft"], draft);
    assert_eq!(app.document, accepted);
    assert_eq!(app.revision, revision);
}
