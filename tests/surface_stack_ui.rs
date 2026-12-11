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
#[test]
fn surface_add_effect_is_independent_and_undoable() {
    let (mut app, ctx) = fixture();
    app.add_effect_at_selection(9)
        .expect("Surface reconstruction is an Add Effect choice");
    frame(&mut app, &ctx, vec![]);
    let first = app.selected.unwrap();
    assert_eq!(
        app.reconstruction_view_state()["surface"]["mode"],
        "representative"
    );
    ready(&mut app, &ctx);
    app.add_effect_at_selection(9).unwrap();
    frame(&mut app, &ctx, vec![]);
    assert_ne!(app.selected, Some(first));
    assert_eq!(app.document.layers.len(), 2);
    app.undo();
    assert_eq!(app.document.layers.len(), 1);
}
#[test]
fn shape_edit_is_a_draft_until_apply_and_survives_layer_switch() {
    let (mut app, ctx) = fixture();
    let first = app.add_reconstruction_layer(Default::default()).unwrap();
    surface_ready(&mut app, &ctx);
    let revision = app.revision;
    let accepted = app.document.reconstruction_settings(first).unwrap().clone();
    let r = region(&mut app, "surface-relief-amount");
    let pos = egui::pos2(r.left() + 20., r.center().y);
    pointer(&mut app, &ctx, pos, true);
    pointer(&mut app, &ctx, pos, false);
    assert_eq!(app.reconstruction_view_state()["surface"]["dirty"], true);
    assert_eq!(
        app.document.reconstruction_settings(first).unwrap(),
        &accepted
    );
    assert_eq!(app.revision, revision);
    let second = app.add_reconstruction_layer(Default::default()).unwrap();
    surface_ready(&mut app, &ctx);
    assert_eq!(app.reconstruction_view_state()["surface"]["dirty"], false);
    app.select_reconstruction_layer(first).unwrap();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.reconstruction_view_state()["surface"]["dirty"], true);
    click(&mut app, &ctx, "surface-apply");
    surface_ready(&mut app, &ctx);
    assert_eq!(app.reconstruction_view_state()["surface"]["dirty"], false);
    app.undo();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(
        app.document.reconstruction_settings(first).unwrap(),
        &accepted
    );
    app.select_reconstruction_layer(second).unwrap();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.reconstruction_view_state()["surface"]["dirty"], false);
}

#[test]
fn real_profile_drag_creates_manual_draft_apply_and_reset_are_undoable() {
    let (mut app, ctx) = fixture();
    app.add_effect_at_selection(9).unwrap();
    surface_ready(&mut app, &ctx);
    let id = app.selected.unwrap();
    let before = app.document.clone();
    let revision = app.revision;
    let automatic = app.reconstruction_view_state()["surface"]["summary"]["automatic"].clone();
    click(&mut app, &ctx, "reconstruction-advanced");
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
    assert_eq!(
        app.document, before,
        "drag must not mutate accepted maps or IDs"
    );
    assert_eq!(app.revision, revision);
    let state = app.reconstruction_view_state();
    assert_eq!(state["surface"]["manual"], true);
    assert_ne!(state["surface"]["draft"]["prototype"], automatic);
    let patch = state["surface"]["draft"]["prototype"].clone();
    let second = app.add_reconstruction_layer(Default::default()).unwrap();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(
        app.reconstruction_view_state()["surface"]["mode"],
        "representative"
    );
    app.select_reconstruction_layer(id).unwrap();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(
        app.reconstruction_view_state()["surface"]["draft"]["prototype"],
        patch,
        "manual patch must survive switching layers"
    );
    assert!(
        app.document
            .reconstruction_settings(second)
            .unwrap()
            .surface
            .is_some()
    );
    click(&mut app, &ctx, "surface-apply");
    surface_ready(&mut app, &ctx);
    assert!(
        app.document
            .reconstruction_settings(id)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .prototype
            .is_some()
    );
    assert_eq!(app.reconstruction_view_state()["surface"]["dirty"], false);
    let edited = app.document.reconstruction_settings(id).unwrap().clone();
    click(&mut app, &ctx, "surface-reset");
    assert_eq!(app.document.reconstruction_settings(id).unwrap(), &edited);
    assert_eq!(app.reconstruction_view_state()["surface"]["manual"], false);
    assert_eq!(app.reconstruction_view_state()["surface"]["dirty"], true);
    click(&mut app, &ctx, "surface-apply");
    surface_ready(&mut app, &ctx);
    assert!(
        app.document
            .reconstruction_settings(id)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .prototype
            .is_none()
    );
    app.undo();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.document.reconstruction_settings(id).unwrap(), &edited);
}

#[test]
fn representative_picker_excludes_non_structural_pieces() {
    let (mut app, ctx) = fixture();
    app.add_effect_at_selection(9).unwrap();
    surface_ready(&mut app, &ctx);
    let id = app.selected.unwrap();
    let piece = app
        .document
        .reconstruction_state(id)
        .unwrap()
        .graph
        .regions
        .iter()
        .find(|r| r.role == texture_workshop::reconstruction::RegionRole::Structural)
        .unwrap()
        .id;
    app.edit_reconstruction(json!({"type":"region","id":piece,"role":"appearance"}))
        .unwrap();
    frame(&mut app, &ctx, vec![]);
    click(&mut app, &ctx, "reconstruction-advanced");
    click(&mut app, &ctx, "surface-representative");
    let v = app
        .handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    assert!(v["regions"]["surface-representative-auto"].is_array());
    assert!(v["regions"][format!("surface-representative-{piece}")].is_null());
}

fn install_sdk_patch(
    app: &mut Workbench,
    ctx: &egui::Context,
    prototype: texture_workshop::reconstruction::surface::SurfacePrototype,
) -> u64 {
    app.add_effect_at_selection(9).unwrap();
    surface_ready(app, ctx);
    let id = app.selected.unwrap();
    let mut settings = app.document.reconstruction_settings(id).unwrap().clone();
    settings.surface.as_mut().unwrap().prototype = Some(prototype);
    app.handle_agent(
        "reconstruction.settings",
        json!({"expected_revision":app.revision,"layer_id":id,"settings":settings}),
        &std::env::current_dir().unwrap(),
    )
    .unwrap();
    surface_ready(app, ctx);
    id
}

#[test]
fn no_input_frames_preserve_valid_sdk_patch_outside_suggested_edit_ranges() {
    use texture_workshop::reconstruction::surface::SurfacePrototype;
    let (mut app, ctx) = fixture();
    let prototype = SurfacePrototype {
        control: [[1.2; 4]; 4],
        depth_gain: 4.,
        edge_width: 0.5,
        thickness: 0.4,
    };
    let id = install_sdk_patch(&mut app, &ctx, prototype.clone());
    let revision = app.revision;
    for _ in 0..3 {
        frame(&mut app, &ctx, vec![]);
    }
    let state = app.reconstruction_view_state();
    assert_eq!(
        state["surface"]["draft"]["prototype"],
        json!(prototype),
        "rendering must preserve valid SDK values beyond suggested UI edit ranges"
    );
    assert_eq!(state["surface"]["dirty"], false);
    assert_eq!(app.revision, revision);

    // Deliberately edit one bounded slider, then Apply: unrelated saved values stay intact.
    click(&mut app, &ctx, "reconstruction-advanced");
    reveal(&mut app, &ctx, "surface-depth-gain");
    let slider = region(&mut app, "surface-depth-gain");
    let pos = egui::pos2(slider.left() + 20., slider.center().y);
    pointer(&mut app, &ctx, pos, true);
    pointer(&mut app, &ctx, pos, false);
    let draft = app.reconstruction_view_state()["surface"]["draft"]["prototype"].clone();
    assert_ne!(draft["depth_gain"], json!(prototype.depth_gain));
    assert_eq!(draft["control"], json!(prototype.control));
    assert_eq!(draft["edge_width"], json!(prototype.edge_width));
    assert_eq!(draft["thickness"], json!(prototype.thickness));
    click(&mut app, &ctx, "surface-apply");
    surface_ready(&mut app, &ctx);
    let accepted = app
        .document
        .reconstruction_settings(id)
        .unwrap()
        .surface
        .as_ref()
        .unwrap()
        .prototype
        .as_ref()
        .unwrap();
    assert_eq!(
        json!(accepted),
        draft,
        "Apply must not truncate unrelated values"
    );
}

#[test]
fn no_input_frames_preserve_native_patch_with_front_rise_above_slider_range() {
    use texture_workshop::reconstruction::surface::SurfacePrototype;
    let (mut app, ctx) = fixture();
    let prototype = SurfacePrototype {
        control: [[-0.4; 4], [-0.1; 4], [0.1; 4], [0.4; 4]],
        ..Default::default()
    };
    install_sdk_patch(&mut app, &ctx, prototype.clone());
    click(&mut app, &ctx, "reconstruction-advanced");
    reveal(&mut app, &ctx, "surface-front-rise");
    let revision = app.revision;
    for _ in 0..3 {
        frame(&mut app, &ctx, vec![]);
    }
    let state = app.reconstruction_view_state();
    assert_eq!(
        state["surface"]["draft"]["prototype"],
        json!(prototype),
        "a valid 0.8 row-average front rise must not be passively clamped to 0.3"
    );
    assert_eq!(state["surface"]["dirty"], false);
    assert_eq!(app.revision, revision);
}

#[test]
fn front_rise_pointer_edit_preserves_patch_baseline_and_schema_bounds() {
    use texture_workshop::reconstruction::surface::SurfacePrototype;
    for baseline in [1.2, 9.98, -9.98] {
        let (mut app, ctx) = fixture();
        let original = SurfacePrototype {
            control: [[baseline; 4]; 4],
            depth_gain: 4.,
            edge_width: 0.5,
            thickness: 0.4,
        };
        let id = install_sdk_patch(&mut app, &ctx, original.clone());
        let revision = app.revision;
        click(&mut app, &ctx, "reconstruction-advanced");
        reveal(&mut app, &ctx, "surface-front-rise");
        let slider = region(&mut app, "surface-front-rise");
        // Click the positive side of egui's 100px slider track (approximately +0.1).
        let pos = egui::pos2(slider.left() + 65., slider.center().y);
        pointer(&mut app, &ctx, pos, true);
        pointer(&mut app, &ctx, pos, false);
        let edited: SurfacePrototype = serde_json::from_value(
            app.reconstruction_view_state()["surface"]["draft"]["prototype"].clone(),
        )
        .unwrap();
        let mean = edited.control.iter().flatten().sum::<f32>() / 16.;
        let rise =
            (edited.control[3].iter().sum::<f32>() - edited.control[0].iter().sum::<f32>()) / 4.;
        assert!(
            (mean - baseline).abs() < 1e-5,
            "front-rise edit must preserve the valid base height {baseline}, got {mean}"
        );
        assert!(
            rise > 0.01,
            "requested positive rise must survive at base {baseline}, got {rise}"
        );
        if baseline.abs() > 9.9 {
            assert!(
                rise <= 0.04001,
                "rise must share the available schema headroom, got {rise}"
            );
        }
        assert!(
            edited.control.iter().flatten().all(|h| h.abs() <= 10.),
            "shared rise adjustment must stay within schema bounds"
        );
        assert_eq!(edited.depth_gain, original.depth_gain);
        assert_eq!(edited.edge_width, original.edge_width);
        assert_eq!(edited.thickness, original.thickness);
        assert_eq!(
            app.revision, revision,
            "front rise remains an unapplied draft"
        );
        assert_eq!(
            app.document
                .reconstruction_settings(id)
                .unwrap()
                .surface
                .as_ref()
                .unwrap()
                .prototype
                .as_ref(),
            Some(&original)
        );
        click(&mut app, &ctx, "surface-apply");
        surface_ready(&mut app, &ctx);
        assert_eq!(
            app.document
                .reconstruction_settings(id)
                .unwrap()
                .surface
                .as_ref()
                .unwrap()
                .prototype
                .as_ref(),
            Some(&edited)
        );
    }
}
