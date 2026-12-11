use eframe::egui;
use texture_workshop::{
    app::Workbench,
    settings::{AppPaths, AppSettings, ThemePreference},
};

fn paths(name: &str) -> AppPaths {
    let root = std::env::current_dir()
        .unwrap()
        .join("outputs")
        .join(format!("settings-ui-{name}-{}", std::process::id()));
    AppPaths::for_roots(&root.join("roaming"), &root.join("local"))
}

#[test]
fn applying_preferences_persists_without_dirtying_document_and_cancel_restores_draft() {
    let mut app = Workbench::demo().unwrap();
    let paths = paths("apply");
    let _ = std::fs::remove_dir_all(paths.settings_file.parent().unwrap());
    app.configure_settings(paths.clone(), true).unwrap();
    let before = app.document.clone();
    let revision = app.revision;
    let ctx = egui::Context::default();
    let mut settings = AppSettings::default();
    settings.theme = ThemePreference::Light;
    settings.preview_max_side = 512;
    settings.export_gutter = 8;
    app.apply_settings(settings.clone(), &ctx).unwrap();
    assert_eq!(app.settings(), &settings);
    assert_eq!(app.document, before);
    assert_eq!(app.revision, revision);
    assert_eq!(
        texture_workshop::settings::load(&paths.settings_file).settings,
        settings
    );
    app.open_settings();
    assert!(app.settings_is_open());
    app.cancel_settings(&ctx);
    assert!(!app.settings_is_open());
    assert_eq!(app.settings().theme, ThemePreference::Light);
}

#[test]
fn invalid_preferences_are_atomic_and_ctrl_comma_opens_window() {
    let mut app = Workbench::demo().unwrap();
    app.configure_settings(paths("shortcut"), true).unwrap();
    let ctx = egui::Context::default();
    let before = app.settings().clone();
    let mut invalid = before.clone();
    invalid.preview_max_side = 9999;
    assert!(app.apply_settings(invalid, &ctx).is_err());
    assert_eq!(app.settings(), &before);
    let modifiers = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1150., 760.),
            )),
            modifiers,
            events: vec![egui::Event::Key {
                key: egui::Key::Comma,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        },
        |ctx| app.ui(ctx),
    );
    assert!(app.settings_is_open());
}

#[test]
fn settings_window_keeps_actions_inside_a_small_logical_viewport() {
    let mut app = Workbench::demo().unwrap();
    app.configure_settings(paths("fit"), true).unwrap();
    app.open_settings();
    let ctx = egui::Context::default();
    for _ in 0..5 {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(575., 380.),
                )),
                ..Default::default()
            },
            |ctx| app.ui(ctx),
        );
    }
    let view = app
        .handle_agent("view.get", serde_json::json!({}), std::path::Path::new("."))
        .unwrap();
    let window = &view["regions"]["settings-window"];
    assert!(
        window[2].as_f64().unwrap() <= 575. && window[3].as_f64().unwrap() <= 380.,
        "{window}"
    );
    assert!(view["regions"]["settings-apply"][3].as_f64().unwrap() <= 380.);
}
