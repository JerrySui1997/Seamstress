use eframe::egui;
use texture_workshop::app::Workbench;
#[test]
fn native_editor_renders_and_actions_change_the_real_document() {
    let mut app = Workbench::demo().unwrap();
    app.apply_preset("organic").unwrap();
    assert_eq!(app.document.layers.len(), 3);
    let selected = app.selected.unwrap();
    app.bypass_selected();
    assert!(
        !app.document
            .layers
            .iter()
            .find(|l| l.id == selected)
            .unwrap()
            .enabled
    );
    app.undo();
    assert!(
        app.document
            .layers
            .iter()
            .find(|l| l.id == selected)
            .unwrap()
            .enabled
    );
    app.redo();
    assert!(
        !app.document
            .layers
            .iter()
            .find(|l| l.id == selected)
            .unwrap()
            .enabled
    );
    let context = egui::Context::default();
    let output = context.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1500., 920.),
            )),
            ..Default::default()
        },
        |ctx| app.ui(ctx),
    );
    assert!(
        output.shapes.len() > 25,
        "Native editor should render its panels and controls"
    );
}
