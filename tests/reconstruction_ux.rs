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
fn reconstruction_uses_layer_properties_and_progressive_controls() {
    let (mut app, ctx) = fixture();
    app.add_effect_at_selection(8).unwrap();
    surface_ready(&mut app, &ctx);
    let view = app
        .handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    assert_eq!(view["inspector"], 0);
    assert!(view["regions"]["reconstruction-tab"].is_null());
    assert!(view["regions"]["surface-mode-legacy"].is_null());
    assert!(view["regions"]["surface-relief-amount"].is_array());
    assert!(view["regions"]["surface-roundness"].is_array());
    assert!(view["regions"]["surface-edge-softness"].is_array());
    assert!(view["regions"]["surface-profile"].is_null());
    click(&mut app, &ctx, "reconstruction-advanced");
    assert_eq!(
        app.reconstruction_view_state()["surface"]["advanced_open"],
        true
    );
    let view = app
        .handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
        .unwrap();
    assert!(view["regions"]["surface-profile"].is_array());
}

fn edit_slider(app: &mut Workbench, ctx: &egui::Context, key: &str, x: f32) {
    reveal(app, ctx, key);
    let r = region(app, key);
    let pos = egui::pos2(r.left() + x, r.center().y);
    pointer(app, ctx, pos, true);
    pointer(app, ctx, pos, false);
    frame(app, ctx, vec![]);
}

#[test]
fn basic_shape_preview_compare_revert_apply_and_undo_preserve_accepted_document() {
    let (mut app, ctx) = fixture();
    app.add_effect_at_selection(8).unwrap();
    surface_ready(&mut app, &ctx);
    let id = app.selected.unwrap();
    let before = app.document.clone();
    let revision = app.revision;
    edit_slider(&mut app, &ctx, "surface-relief-amount", 20.);
    edit_slider(&mut app, &ctx, "surface-roundness", 75.);
    edit_slider(&mut app, &ctx, "surface-edge-softness", 60.);
    assert_eq!(app.document, before);
    assert_eq!(app.revision, revision);
    let draft = app.reconstruction_view_state()["surface"]["draft"]["prototype"].clone();
    assert!(draft.is_object());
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
    assert_eq!(app.document, before);
    click(&mut app, &ctx, "surface-compare-saved");
    assert_eq!(
        app.reconstruction_view_state()["live_preview"]["compare_saved"],
        true
    );
    click(&mut app, &ctx, "surface-compare-draft");
    assert_eq!(
        app.reconstruction_view_state()["live_preview"]["compare_saved"],
        false
    );
    click(&mut app, &ctx, "surface-revert");
    assert_eq!(app.reconstruction_view_state()["surface"]["dirty"], false);
    assert_eq!(app.document, before);
    edit_slider(&mut app, &ctx, "surface-roundness", 75.);
    let applied = app.reconstruction_view_state()["surface"]["draft"]["prototype"].clone();
    click(&mut app, &ctx, "surface-apply");
    surface_ready(&mut app, &ctx);
    assert_eq!(
        json!(
            app.document
                .reconstruction_settings(id)
                .unwrap()
                .surface
                .as_ref()
                .unwrap()
                .prototype
        ),
        applied
    );
    assert_eq!(app.reconstruction_view_state()["surface"]["dirty"], false);
    app.undo();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(
        app.document.reconstruction_settings(id),
        before.reconstruction_settings(id)
    );
}

#[test]
fn roundness_preserves_custom_patch_baseline_shape_and_schema_headroom() {
    use texture_workshop::reconstruction::surface::SurfacePrototype;
    for baseline in [1.2, 9.98, -9.98] {
        let (mut app, ctx) = fixture();
        app.add_effect_at_selection(8).unwrap();
        surface_ready(&mut app, &ctx);
        let id = app.selected.unwrap();
        let patch = SurfacePrototype {
            control: [[
                baseline - 0.002,
                baseline + 0.001,
                baseline + 0.003,
                baseline - 0.001,
            ]; 4],
            depth_gain: 4.,
            edge_width: 0.5,
            thickness: 0.4,
        };
        let mut settings = app.document.reconstruction_settings(id).unwrap().clone();
        settings.surface.as_mut().unwrap().prototype = Some(patch.clone());
        app.update_reconstruction_settings(settings).unwrap();
        surface_ready(&mut app, &ctx);
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        assert_eq!(
            app.reconstruction_view_state()["surface"]["draft"]["prototype"],
            json!(patch)
        );
        edit_slider(&mut app, &ctx, "surface-roundness", 75.);
        let edited: SurfacePrototype = serde_json::from_value(
            app.reconstruction_view_state()["surface"]["draft"]["prototype"].clone(),
        )
        .unwrap();
        for row in 0..4 {
            let a = patch.control[row];
            let b = edited.control[row];
            assert!((a.iter().sum::<f32>() - b.iter().sum::<f32>()).abs() < 1e-5);
            assert!(((b[2] - b[1]) - (a[2] - a[1])).abs() < 1e-5);
            assert!(((b[3] - b[0]) - (a[3] - a[0])).abs() < 1e-5);
            assert!(b.iter().all(|h| h.abs() <= 10.));
            assert!(
                b[1] > a[1],
                "positive roundness must use available headroom"
            );
        }
        assert_eq!(edited.depth_gain, patch.depth_gain);
        assert_eq!(edited.edge_width, patch.edge_width);
        assert_eq!(edited.thickness, patch.thickness);
        assert_eq!(
            app.document
                .reconstruction_settings(id)
                .unwrap()
                .surface
                .as_ref()
                .unwrap()
                .prototype
                .as_ref(),
            Some(&patch)
        );
    }
}

#[test]
fn imported_geometry_keeps_its_maps_and_disables_basic_shape_edits() {
    use texture_workshop::{preview::MapSlot, reconstruction::ReconstructionSettings};
    let (mut app, ctx) = fixture();
    let height = Pixels::new(48, 32, 1, vec![0.4; 48 * 32]).unwrap();
    app.document.material.maps.insert(
        MapSlot::Height,
        texture_workshop::engine::import_source("Aligned height", None, &height.png().unwrap())
            .unwrap(),
    );
    let id = app
        .add_reconstruction_layer(ReconstructionSettings {
            imported_geometry: true,
            ..Default::default()
        })
        .unwrap();
    ready(&mut app, &ctx);
    let until = Instant::now() + Duration::from_secs(10);
    while app.reconstruction_summary()["status"]["state"] != "complete" {
        frame(&mut app, &ctx, vec![]);
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        app.reconstruction_view_state()["surface"]["basic_ready"],
        false
    );
    let settings = app.document.reconstruction_settings(id).unwrap().clone();
    let maps = app.document.reconstruction_sources(id).unwrap().clone();
    edit_slider(&mut app, &ctx, "surface-roundness", 75.);
    click(&mut app, &ctx, "surface-reset");
    assert_eq!(app.reconstruction_view_state()["surface"]["dirty"], false);
    click(&mut app, &ctx, "surface-apply");
    assert_eq!(app.document.reconstruction_settings(id), Some(&settings));
    assert_eq!(app.document.reconstruction_sources(id), Some(&maps));
    assert!(settings.surface.is_none());
}

#[test]
fn saved_legacy_result_is_preserved_until_a_shape_draft_is_applied() {
    use std::sync::Arc;
    use texture_workshop::{
        document::Operation,
        reconstruction::{self as r, ReconstructionBranch, ReconstructionSettings},
    };
    let (mut app, ctx) = fixture();
    let pixels = Pixels::new(48, 32, 3, vec![0.4; 48 * 32 * 3]).unwrap();
    let settings = ReconstructionSettings::default();
    let graph = Arc::new(r::analysis::analyze(&pixels, &settings.analysis, &|| false).unwrap());
    let bundle =
        r::relief::generate(&pixels, &graph, &settings, &[], None, None, &|| false).unwrap();
    let id = app
        .document
        .add(
            "Saved Reconstruction",
            Operation::Reconstruction {
                settings: settings.clone(),
                state: None,
                sources: Default::default(),
            },
        )
        .unwrap();
    let mut branch = ReconstructionBranch {
        enabled: true,
        input_hash: r::input_hash(&pixels),
        stack_hash: String::new(),
        input: app.document.source.clone().unwrap(),
        graph: graph.clone(),
        settings: settings.clone(),
        repairs: vec![],
        bundle: None,
    };
    branch.stack_hash =
        texture_workshop::engine::reconstruction_binding(&app.document, id, &settings).unwrap();
    branch.bundle = Some(Arc::new(
        r::export::store(&bundle, &r::settings_hash(&branch)).unwrap(),
    ));
    let saved = Arc::new(branch);
    app.document
        .set_reconstruction_state(id, Some(saved.clone()))
        .unwrap();
    app.select_reconstruction_layer(id).unwrap();
    app.worker.submit(app.document.clone());
    ready(&mut app, &ctx);
    let until = Instant::now() + Duration::from_secs(10);
    while app.reconstruction_view_state()["display_ready"] != true {
        frame(&mut app, &ctx, vec![]);
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.document.reconstruction_settings(id), Some(&settings));
    assert_eq!(
        app.reconstruction_view_state()["surface"]["legacy_saved"],
        true
    );
    edit_slider(&mut app, &ctx, "surface-roundness", 75.);
    assert_eq!(app.document.reconstruction_settings(id), Some(&settings));
    assert_eq!(
        app.document.reconstruction_state(id).unwrap().bundle,
        saved.bundle
    );
    click(&mut app, &ctx, "surface-revert");
    assert_eq!(app.reconstruction_view_state()["surface"]["dirty"], false);
    edit_slider(&mut app, &ctx, "surface-roundness", 75.);
    click(&mut app, &ctx, "surface-apply");
    surface_ready(&mut app, &ctx);
    assert!(
        app.document
            .reconstruction_settings(id)
            .unwrap()
            .surface
            .is_some()
    );
    assert_eq!(
        app.document.reconstruction_state(id).unwrap().graph.labels,
        graph.labels
    );
}

#[test]
fn changing_representative_never_seeds_basic_edits_from_the_previous_piece() {
    use texture_workshop::reconstruction::{ReconstructionSettings, RegionRole};
    let (mut app, ctx) = fixture();
    let pixels = Pixels::new(
        48,
        32,
        3,
        (0..48 * 32)
            .flat_map(|i| [if i % 48 < 24 { 0.2 } else { 0.8 }; 3])
            .collect(),
    )
    .unwrap();
    app.document.source = Some(
        texture_workshop::engine::import_source("Two pieces", None, &pixels.png().unwrap())
            .unwrap(),
    );
    app.worker.submit(app.document.clone());
    ready(&mut app, &ctx);
    let id = app
        .add_reconstruction_layer(ReconstructionSettings::default())
        .unwrap();
    surface_ready(&mut app, &ctx);
    let other = app
        .document
        .reconstruction_state(id)
        .unwrap()
        .graph
        .regions
        .iter()
        .find(|r| r.id != 0 && r.role != RegionRole::Structural)
        .expect("separate colour region")
        .id;
    app.edit_reconstruction(json!({"type":"region","id":other,"role":"structural"}))
        .unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        frame(&mut app, &ctx, vec![]);
        if app
            .document
            .reconstruction_state(id)
            .unwrap()
            .graph
            .regions
            .iter()
            .any(|r| r.id == other && r.role == RegionRole::Structural)
            && app.reconstruction_view_state()["surface"]["editing_ready"] == true
        {
            break;
        }
        assert!(Instant::now() < until, "piece role edit was not accepted");
        std::thread::sleep(Duration::from_millis(5));
    }
    let summary = app.reconstruction_view_state()["surface"]["summary"].clone();
    let previous = summary["representative_id"].as_u64().unwrap() as u32;
    let other = app
        .document
        .reconstruction_state(id)
        .unwrap()
        .graph
        .regions
        .iter()
        .find(|r| r.id != previous && r.id != 0 && r.role == RegionRole::Structural)
        .expect("two structural pieces")
        .id;
    click(&mut app, &ctx, "reconstruction-advanced");
    click(&mut app, &ctx, "surface-representative");
    let p = region(&mut app, &format!("surface-representative-{other}")).center();
    pointer(&mut app, &ctx, p, true);
    pointer(&mut app, &ctx, p, false);
    frame(&mut app, &ctx, vec![]);
    assert_eq!(
        app.reconstruction_view_state()["surface"]["draft"]["representative_id"],
        other
    );
    assert_eq!(
        app.reconstruction_view_state()["surface"]["basic_ready"],
        false,
        "previous representative's automatic patch must not seed a new representative"
    );
    edit_slider(&mut app, &ctx, "surface-roundness", 75.);
    assert!(app.reconstruction_view_state()["surface"]["draft"]["prototype"].is_null());
    reveal(&mut app, &ctx, "surface-apply");
    let apply = region(&mut app, "surface-apply").center();
    pointer(&mut app, &ctx, apply, true);
    pointer(&mut app, &ctx, apply, false);
    let pending = app.reconstruction_view_state();
    assert!(
        pending["surface"]["summary"].is_null(),
        "Apply clears the accepted fit before its worker result is consumed"
    );
    assert_eq!(
        pending["surface"]["basic_ready"], false,
        "an automatic patch must remain unavailable between Apply and worker acceptance"
    );
    edit_slider(&mut app, &ctx, "surface-relief-amount", 20.);
    let fast_edit = app.reconstruction_view_state();
    if !fast_edit["surface"]["draft"]["prototype"].is_null() {
        assert_eq!(
            fast_edit["surface"]["summary"]["representative_id"], other,
            "a fast edit needs the selected piece's accepted fit"
        );
        assert_eq!(
            fast_edit["surface"]["draft"]["prototype"]["control"],
            fast_edit["surface"]["summary"]["automatic"]["control"],
            "Relief amount must preserve B's fitted patch instead of a default patch"
        );
    }
    surface_ready(&mut app, &ctx);
    assert_eq!(
        app.reconstruction_view_state()["surface"]["summary"]["representative_id"],
        other
    );
    assert_eq!(
        app.reconstruction_view_state()["surface"]["basic_ready"],
        true
    );
}

#[test]
fn lighting_and_diagnostics_tabs_preserve_selected_layer_saved_and_live_geometry() {
    let (mut app, ctx) = fixture();
    app.add_effect_at_selection(8).unwrap();
    surface_ready(&mut app, &ctx);
    let id = app.selected.unwrap();
    for live in [false, true] {
        if live {
            edit_slider(&mut app, &ctx, "surface-roundness", 75.);
        }
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            frame(&mut app, &ctx, vec![]);
            let state = app.reconstruction_view_state();
            if state["display_ready"] == true && state["display_is_live"] == live {
                break;
            }
            assert!(
                Instant::now() < until,
                "selected layer display not ready: {state}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let accepted = app.document.clone();
        let display = app.reconstruction_view_state()["display_size"].clone();
        for inspector in [1, 2, 0] {
            let p = region(&mut app, &format!("inspector-tab-{inspector}")).center();
            pointer(&mut app, &ctx, p, true);
            pointer(&mut app, &ctx, p, false);
            frame(&mut app, &ctx, vec![]);
            let state = app.reconstruction_view_state();
            assert_eq!(
                state["display_ready"], true,
                "opening inspector {inspector} must retain the selected layer's material frame"
            );
            assert_eq!(state["display_is_live"], live);
            assert_eq!(state["display_size"], display);
            assert_eq!(app.selected, Some(id));
            assert_eq!(app.document, accepted);
            if live {
                assert_eq!(state["live_preview"]["state"], "ready");
            }
            if inspector != 0 {
                assert!(
                    app.handle_agent("view.get", json!({}), &std::env::current_dir().unwrap())
                        .unwrap()["regions"]["reconstruction-image"]
                        .is_null(),
                    "piece editing is limited to Layer properties"
                );
            }
        }
    }
}
