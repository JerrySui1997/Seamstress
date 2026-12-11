use eframe::egui;
use serde_json::json;
use texture_workshop::{
    app::Workbench,
    document::{Document, Operation},
    preview::{MapSlot, PreviewSettings, Shape},
};

#[test]
fn adding_after_middle_layer_uses_that_stages_dimensions() {
    let mut app = Workbench::demo().unwrap();
    let root = std::env::current_dir().unwrap();
    app.handle_agent("layer.add", json!({"expected_revision":app.revision,"name":"Small crop","operation":{"type":"crop","rect":[0,0,96,80]}}), &root).unwrap();
    let crop = app.selected.unwrap();
    app.handle_agent("layer.add", json!({"expected_revision":app.revision,"name":"Smaller crop","operation":{"type":"crop","rect":[0,0,32,32]}}), &root).unwrap();
    let ctx = egui::Context::default();
    for _ in 0..100 {
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.ui(ctx));
        if app.handle_agent("render.status", json!({}), &root).unwrap()["ready"] == true {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    app.selected = Some(crop);
    app.add_effect_at_selection(2).unwrap();
    let layers = &app.document.layers;
    assert!(
        matches!(layers[2].operation, Operation::Perspective { corners } if corners[2] == [95.,79.])
    );
    assert!(matches!(layers[3].operation, Operation::Crop { rect } if rect == [0,0,32,32]));
}

#[test]
fn old_projects_default_to_neutral_preview_and_new_maps_roundtrip() {
    let old = serde_json::to_value(Document::default()).unwrap();
    let mut old = old.as_object().unwrap().clone();
    old.remove("material");
    let mut doc = Document::from_json(&serde_json::to_string(&old).unwrap()).unwrap();
    assert!(doc.material.maps.is_empty());
    let asset = texture_workshop::engine::import_source(
        "normal",
        None,
        include_bytes!("../assets/kit/Stone.png"),
    )
    .unwrap();
    doc.material.maps.insert(MapSlot::Normal, asset);
    let restored = Document::from_json(&serde_json::to_string(&doc).unwrap()).unwrap();
    assert_eq!(restored.material, doc.material);
    let settings = PreviewSettings::default();
    assert_eq!(settings.shape, Shape::Sphere);
    assert_eq!(
        settings.height_strength, 0.0,
        "Colour must not invent relief"
    );
}

#[test]
fn invalid_preview_changes_are_atomic_and_view_changes_do_not_dirty_document() {
    let mut app = Workbench::demo().unwrap();
    let root = std::env::current_dir().unwrap();
    let before = app.document.clone();
    let revision = app.revision;
    app.handle_agent("view.set", json!({"expected_revision":revision,"mode":"material","shape":"cube","light_angle":1.2,"roughness":0.42}), &root).unwrap();
    assert_eq!(app.document, before);
    assert_eq!(app.revision, revision);
    let view = app.handle_agent("view.get", json!({}), &root).unwrap();
    assert_eq!(view["preview"]["shape"], "cube");
    assert!(
        app.handle_agent(
            "view.set",
            json!({"expected_revision":revision,"shape":"sphere","roughness":4.0}),
            &root
        )
        .is_err()
    );
    assert_eq!(
        app.handle_agent("view.get", json!({}), &root).unwrap()["preview"]["shape"],
        "cube"
    );
}

fn frame(app: &mut Workbench, ctx: &egui::Context, size: egui::Vec2, events: Vec<egui::Event>) {
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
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
fn region(view: &serde_json::Value, key: &str) -> egui::Rect {
    let r = &view["regions"][key];
    egui::Rect::from_min_max(
        egui::pos2(r[0].as_f64().unwrap() as f32, r[1].as_f64().unwrap() as f32),
        egui::pos2(r[2].as_f64().unwrap() as f32, r[3].as_f64().unwrap() as f32),
    )
}

#[test]
fn minimum_window_preserves_the_canvas_and_exclusive_stack_column() {
    let mut app = Workbench::demo().unwrap();
    let ctx = egui::Context::default();
    let size = egui::vec2(1150., 760.);
    frame(&mut app, &ctx, egui::vec2(1560., 960.), vec![]);
    for _ in 0..3 {
        frame(&mut app, &ctx, size, vec![]);
    }
    let v = view(&mut app);
    let stack = region(&v, "stack");
    let canvas = region(&v, "material-canvas");
    let inspector = region(&v, "inspector");
    assert!(
        canvas.width() > 350.,
        "Collapse the browser at a narrow window"
    );
    assert!(!stack.intersects(canvas));
    assert!(!stack.intersects(inspector));
    assert!(stack.height() > 650.);
    assert!(canvas.bottom() < inspector.top());
    assert!(inspector.bottom() <= size.y);
}

#[test]
fn replacing_the_source_is_a_single_undoable_material_change() {
    let mut app = Workbench::demo().unwrap();
    let before = app.document.clone();
    app.replace_source_file(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/kit/Stone.png"),
    )
    .unwrap();
    assert!(app.document.layers.is_empty());
    app.undo();
    assert_eq!(app.document, before);
}

#[test]
fn reimporting_the_identical_source_still_finishes_a_render() {
    let mut app = Workbench::demo().unwrap();
    let ctx = egui::Context::default();
    let root = std::env::current_dir().unwrap();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/kit/Stone.png");
    app.replace_source_file(path.clone()).unwrap();
    for _ in 0..150 {
        frame(&mut app, &ctx, egui::vec2(1560., 960.), vec![]);
        if app.handle_agent("render.status", json!({}), &root).unwrap()["ready"] == true {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let revision = app.revision;
    app.replace_source_file(path).unwrap();
    assert_eq!(revision, app.revision);
    for _ in 0..150 {
        frame(&mut app, &ctx, egui::vec2(1560., 960.), vec![]);
        if app.handle_agent("render.status", json!({}), &root).unwrap()["ready"] == true {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("Identical source reimport never rendered");
}

#[test]
fn save_shortcut_works_while_a_layer_name_has_keyboard_focus() {
    let mut app = Workbench::demo().unwrap();
    let ctx = egui::Context::default();
    let size = egui::vec2(1560., 960.);
    let path = std::env::temp_dir().join(format!(
        "tw-save-focus-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    app.save_editor_project(path.clone(), false).unwrap();
    for _ in 0..3 {
        frame(&mut app, &ctx, size, vec![]);
    }
    let p = region(&view(&mut app), "layer-name").center();
    frame(
        &mut app,
        &ctx,
        size,
        vec![
            egui::Event::PointerMoved(p),
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ],
    );
    frame(
        &mut app,
        &ctx,
        size,
        vec![
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            },
            egui::Event::Text(" renamed".into()),
        ],
    );
    assert!(ctx.wants_keyboard_input());
    let mods = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            modifiers: mods,
            events: vec![egui::Event::Key {
                key: egui::Key::S,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: mods,
            }],
            ..Default::default()
        },
        |ctx| app.ui(ctx),
    );
    let saved = Document::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved, app.document);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn actual_pointer_click_duplicates_from_header_and_camera_drag_orbits() {
    let mut app = Workbench::demo().unwrap();
    let ctx = egui::Context::default();
    let size = egui::vec2(1560., 960.);
    for _ in 0..3 {
        frame(&mut app, &ctx, size, vec![]);
    }
    let v = view(&mut app);
    let button = region(&v, "action-duplicate").center();
    let count = app.document.layers.len();
    frame(
        &mut app,
        &ctx,
        size,
        vec![
            egui::Event::PointerMoved(button),
            egui::Event::PointerButton {
                pos: button,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ],
    );
    frame(
        &mut app,
        &ctx,
        size,
        vec![egui::Event::PointerButton {
            pos: button,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }],
    );
    assert_eq!(app.document.layers.len(), count + 1);
    let before = view(&mut app);
    let yaw = before["preview"]["yaw"].as_f64().unwrap();
    let p = region(&before, "material-canvas").center();
    frame(
        &mut app,
        &ctx,
        size,
        vec![
            egui::Event::PointerMoved(p),
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ],
    );
    frame(
        &mut app,
        &ctx,
        size,
        vec![egui::Event::PointerMoved(p + egui::vec2(60., 20.))],
    );
    frame(
        &mut app,
        &ctx,
        size,
        vec![egui::Event::PointerButton {
            pos: p + egui::vec2(60., 20.),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }],
    );
    assert!((view(&mut app)["preview"]["yaw"].as_f64().unwrap() - yaw).abs() > 0.1);
}

#[test]
fn crop_corner_handles_receive_the_real_drag_instead_of_canvas_navigation() {
    let mut app = Workbench::demo().unwrap();
    let ctx = egui::Context::default();
    let size = egui::vec2(1560., 960.);
    let root = std::env::current_dir().unwrap();
    let ready = |app: &mut Workbench| app.handle_agent("render.status", json!({}), &root).unwrap();
    for _ in 0..200 {
        frame(&mut app, &ctx, size, vec![]);
        let r = ready(&mut app);
        if r["ready"] == true && r["presentation_ready"] == true {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    app.add_effect_at_selection(1).unwrap();
    for _ in 0..200 {
        frame(&mut app, &ctx, size, vec![]);
        let r = ready(&mut app);
        if r["ready"] == true && r["presentation_ready"] == true {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let p = region(&view(&mut app), "texture-image").left_top();
    let destination = p + egui::vec2(35., 25.);
    frame(
        &mut app,
        &ctx,
        size,
        vec![
            egui::Event::PointerMoved(p),
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ],
    );
    frame(
        &mut app,
        &ctx,
        size,
        vec![egui::Event::PointerMoved(destination)],
    );
    frame(
        &mut app,
        &ctx,
        size,
        vec![egui::Event::PointerButton {
            pos: destination,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }],
    );
    assert!(
        matches!(app.document.layers.last().unwrap().operation,Operation::Crop{rect}if rect[0]>10&&rect[1]>10),
        "Crop corner did not receive its drag"
    );
}
