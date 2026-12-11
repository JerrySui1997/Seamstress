use eframe::egui::{self, Pos2, Rect, Vec2};
use serde_json::json;
use std::time::{Duration, Instant};
use texture_workshop::{app::Workbench, document::Operation, pixels::Pixels};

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
fn view(app: &mut Workbench) -> serde_json::Value {
    app.handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap()
}
fn click(app: &mut Workbench, ctx: &egui::Context, name: &str) {
    if name == "reconstruction-edit-result"
        && app.reconstruction_view_state()["surface"]["advanced_open"] != true
    {
        click(app, ctx, "reconstruction-advanced");
    }
    if name == "reconstruction-edit-result"
        && view(app)["regions"]["reconstruction-edit-result"].is_null()
    {
        click(app, ctx, "reconstruction-inspect-result");
        for _ in 0..8 {
            frame(app, ctx, vec![]);
        }
    }
    if name.starts_with("surface-")
        || name == "reconstruction-advanced"
        || name == "reconstruction-edit-result"
        || name == "reconstruction-inspect-result"
    {
        reveal(app, ctx, name);
    }

    let value = view(app);
    let r = &value["regions"][name];
    assert!(r.is_array(), "Missing {name}: {}", value["regions"]);
    let pos = Pos2::new(
        (r[0].as_f64().unwrap() + r[2].as_f64().unwrap()) as f32 / 2.,
        (r[1].as_f64().unwrap() + r[3].as_f64().unwrap()) as f32 / 2.,
    );
    for pressed in [true, false] {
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
    frame(app, ctx, vec![]);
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
    panic!(
        "could not reveal {key}: control {:?}, inspector {:?}",
        region(app, key),
        region(app, "inspector")
    );
}
fn ready(app: &mut Workbench, ctx: &egui::Context) {
    let deadline = Instant::now() + Duration::from_secs(15);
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
            break;
        }
        assert!(Instant::now() < deadline, "render timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn display_size(app: &mut Workbench, ctx: &egui::Context, size: [usize; 2]) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        frame(app, ctx, vec![]);
        if app.reconstruction_view_state()["display_size"] == json!(size) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "display timed out: {}",
            app.reconstruction_summary()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn fixture() -> (Workbench, egui::Context) {
    let mut app = Workbench::demo().unwrap();
    let pixels = Pixels::new(48, 32, 3, vec![0.4; 48 * 32 * 3]).unwrap();
    app.document.source = Some(
        texture_workshop::engine::import_source("Stack UI", None, &pixels.png().unwrap()).unwrap(),
    );
    app.document.layers.clear();
    app.selected = None;
    app.worker.submit(app.document.clone());
    let ctx = egui::Context::default();
    ready(&mut app, &ctx);
    (app, ctx)
}

#[test]
fn toolbar_creates_a_stack_layer_and_reopens_the_same_selected_layer() {
    let (mut app, ctx) = fixture();
    click(&mut app, &ctx, "reconstruction-open");
    assert_eq!(
        app.document.layers.len(),
        1,
        "Reconstruct creates a normal stack node"
    );
    let id = app.selected.unwrap();
    assert!(matches!(
        app.document.layers[0].operation,
        Operation::Reconstruction { .. }
    ));
    assert_eq!(view(&mut app)["reconstruction"]["layer_id"], id);
    let revision = app.revision;
    click(&mut app, &ctx, "reconstruction-open");
    assert_eq!(app.document.layers.len(), 1);
    assert_eq!(app.revision, revision, "Opening controls is a view change");
    assert!(view(&mut app)["regions"]["surface-find-pieces"].is_array());
}

#[test]
fn browser_adds_independent_nodes_and_rows_open_their_native_controls_without_dirtying() {
    let (mut app, ctx) = fixture();
    app.handle_agent(
        "view.set",
        json!({"expected_revision":app.revision,"category":1}),
        &std::env::current_dir().unwrap(),
    )
    .unwrap();
    frame(&mut app, &ctx, vec![]);
    click(&mut app, &ctx, "add-effect-8");
    let first = app.selected.unwrap();
    ready(&mut app, &ctx);
    click(&mut app, &ctx, "add-effect-8");
    let second = app.selected.unwrap();
    assert_ne!(first, second);
    assert_eq!(app.document.layers.len(), 2);
    let mut settings = app.document.reconstruction_settings(first).unwrap().clone();
    settings.relief_scale = 0.13;
    app.document
        .set_reconstruction_settings(first, settings)
        .unwrap();
    let revision = app.revision;
    let before = app.document.clone();
    click(&mut app, &ctx, &format!("layer-{first}"));
    assert_eq!(app.selected, Some(first));
    assert_eq!(view(&mut app)["reconstruction"]["layer_id"], first);
    assert!(
        (view(&mut app)["reconstruction"]["relief_scale"]
            .as_f64()
            .unwrap()
            - 0.13)
            .abs()
            < 0.0001
    );
    assert!(view(&mut app)["regions"]["surface-find-pieces"].is_array());
    click(&mut app, &ctx, &format!("layer-{second}"));
    assert_eq!(app.selected, Some(second));
    assert!(
        (view(&mut app)["reconstruction"]["relief_scale"]
            .as_f64()
            .unwrap()
            - 0.13)
            .abs()
            > 0.0001
    );
    assert_eq!(app.document, before);
    assert_eq!(app.revision, revision);
    assert_eq!(
        app.document
            .reconstruction_settings(first)
            .unwrap()
            .relief_scale,
        0.13
    );
    assert_ne!(
        app.document
            .reconstruction_settings(second)
            .unwrap()
            .relief_scale,
        0.13
    );
}

#[test]
fn reconstruction_stack_actions_duplicate_move_bypass_remove_and_undo() {
    let (mut app, ctx) = fixture();
    click(&mut app, &ctx, "reconstruction-open");
    let first = app.selected.unwrap();
    click(&mut app, &ctx, "action-duplicate");
    let second = app.selected.unwrap();
    assert_ne!(first, second);
    assert_eq!(app.document.layers.len(), 2);
    click(&mut app, &ctx, "action-down");
    assert_eq!(app.document.layers[0].id, second);
    app.workspace_action("bypass").unwrap();
    assert!(!app.document.layers[0].enabled);
    click(&mut app, &ctx, "action-delete");
    assert_eq!(app.document.layers.len(), 1);
    app.undo();
    assert_eq!(app.document.layers.len(), 2);
    assert!(
        !app.document
            .layers
            .iter()
            .find(|l| l.id == second)
            .unwrap()
            .enabled
    );
}

#[test]
fn earlier_layer_authoring_keeps_its_frame_and_final_crop_disables_piece_picking() {
    let (mut app, ctx) = fixture();
    click(&mut app, &ctx, "reconstruction-open");
    let reconstruction = app.selected.unwrap();
    ready(&mut app, &ctx);
    click(&mut app, &ctx, "surface-find-pieces");
    display_size(&mut app, &ctx, [48, 32]);
    ready(&mut app, &ctx);
    app.handle_agent("layer.add", json!({"expected_revision":app.revision,"name":"Later crop", "operation":{"type":"crop","rect":[0,0,24,16]}}), &std::env::current_dir().unwrap()).unwrap();
    ready(&mut app, &ctx);
    app.select_reconstruction_layer(reconstruction).unwrap();
    display_size(&mut app, &ctx, [48, 32]);
    app.handle_agent(
        "view.set",
        json!({"expected_revision":app.revision,"target":"final", "mode":"texture"}),
        &std::env::current_dir().unwrap(),
    )
    .unwrap();
    display_size(&mut app, &ctx, [24, 16]);
    let revision = app.revision;
    let picked = app.reconstruction_view_state()["selected_id"].clone();
    click(&mut app, &ctx, "texture-image");
    assert_eq!(
        app.reconstruction_view_state()["selected_id"],
        picked,
        "Final is a downstream frame and cannot edit earlier IDs"
    );
    assert_eq!(app.revision, revision);
    click(&mut app, &ctx, "reconstruction-edit-result");
    display_size(&mut app, &ctx, [48, 32]);
    click(&mut app, &ctx, "reconstruction-image");
    assert!(
        app.reconstruction_view_state()["selected_id"]
            .as_u64()
            .unwrap()
            > 0,
        "Edit result returns to the selected node's ID frame"
    );
}

#[test]
fn ordinary_layer_output_input_and_original_keep_their_own_frames_around_reconstruction() {
    let (mut app, ctx) = fixture();
    let root = std::env::current_dir().unwrap();
    app.handle_agent("layer.add", json!({"expected_revision":app.revision,"name":"Earlier crop", "operation":{"type":"crop","rect":[0,0,40,20]}}), &root).unwrap();
    let earlier = app.selected.unwrap();
    ready(&mut app, &ctx);
    click(&mut app, &ctx, "reconstruction-open");
    ready(&mut app, &ctx);
    click(&mut app, &ctx, "surface-find-pieces");
    display_size(&mut app, &ctx, [40, 20]);
    ready(&mut app, &ctx);
    app.handle_agent("layer.add", json!({"expected_revision":app.revision,"name":"Later crop", "operation":{"type":"crop","rect":[0,0,12,12]}}), &root).unwrap();
    let later = app.selected.unwrap();
    ready(&mut app, &ctx);
    for (selected, target, ratio) in [
        (earlier, "layer", 2.0),
        (later, "layer", 1.0),
        (earlier, "input", 1.5),
        (later, "input", 2.0),
        (earlier, "original", 1.5),
        (later, "original", 1.5),
        (earlier, "final", 1.0),
        (later, "final", 1.0),
    ] {
        app.handle_agent("view.set", json!({"expected_revision":app.revision,"selected_layer":selected,"target":target,"mode":"texture","inspector":0}), &root).unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            frame(&mut app, &ctx, vec![]);
            if app.handle_agent("render.status", json!({}), &root).unwrap()["presentation_ready"]
                == true
            {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        if target == "final" {
            display_size(&mut app, &ctx, [12, 12]);
        } else {
            assert_eq!(
                app.reconstruction_view_state()["display_ready"],
                false,
                "{target} on {selected} must not receive final generated channels"
            );
        }
        let v = view(&mut app);
        let r = &v["regions"]["texture-image"];
        let width = r[2].as_f64().unwrap() - r[0].as_f64().unwrap();
        let height = r[3].as_f64().unwrap() - r[1].as_f64().unwrap();
        assert!(
            (width / height - ratio).abs() < 0.01,
            "{target} on {selected}: expected aspect {ratio}, got {}",
            width / height
        );
    }
}
