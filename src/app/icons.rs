use eframe::egui::{self, Color32, Stroke, Vec2};
#[derive(Clone, Copy)]
pub enum Icon {
    Import,
    Open,
    Save,
    Export,
    Undo,
    Redo,
    Browser,
    Add,
    Copy,
    Delete,
    Up,
    Down,
    Eye,
    Hidden,
    Inspect,
    Crop,
    Warp,
    Grid,
    Cut,
    Smooth,
    Shuffle,
    Settings,
    Sphere,
    Plane,
    Cube,
    Compare,
    Fit,
    Light,
    Gray,
    Grip,
    Search,
}
pub fn draw(ui: &egui::Ui, rect: egui::Rect, icon: Icon, colour: Color32) {
    let p = ui.painter();
    let origin = rect.center() - Vec2::splat(8.);
    let at = |x: f32, y: f32| origin + egui::vec2(x, y);
    let s = Stroke::new(1.5_f32, colour);
    let line = |a: (f32, f32), b: (f32, f32)| p.line_segment([at(a.0, a.1), at(b.0, b.1)], s);
    let box_ = |x: f32, y: f32, w: f32, h: f32| {
        p.rect_stroke(
            egui::Rect::from_min_size(at(x, y), egui::vec2(w, h)),
            2.,
            s,
            egui::StrokeKind::Inside,
        )
    };
    match icon {
        Icon::Add => {
            line((8., 2.), (8., 14.));
            line((2., 8.), (14., 8.));
        }
        Icon::Copy => {
            box_(1., 1., 10., 10.);
            box_(5., 5., 10., 10.);
        }
        Icon::Delete => {
            line((2., 4.), (14., 4.));
            line((6., 1.), (10., 1.));
            box_(4., 5., 8., 10.);
            line((7., 7.), (7., 12.));
            line((10., 7.), (10., 12.));
        }
        Icon::Up | Icon::Down => {
            let (a, b) = if matches!(icon, Icon::Up) {
                (3., 12.)
            } else {
                (13., 4.)
            };
            line((8., a), (8., b));
            line((8., a), (3., 8.));
            line((8., a), (13., 8.));
        }
        Icon::Import | Icon::Export => {
            line((2., 10.), (2., 14.));
            line((2., 14.), (14., 14.));
            line((14., 14.), (14., 10.));
            let (a, b) = if matches!(icon, Icon::Import) {
                (10., 1.)
            } else {
                (1., 10.)
            };
            line((8., a), (8., b));
            line((8., a), (4., (a + b) / 2.));
            line((8., a), (12., (a + b) / 2.));
        }
        Icon::Open => {
            box_(1., 5., 14., 10.);
            line((1., 5.), (1., 2.));
            line((1., 2.), (7., 2.));
            line((7., 2.), (9., 5.));
        }
        Icon::Save => {
            box_(2., 1., 12., 14.);
            box_(5., 1., 6., 5.);
            box_(5., 10., 6., 5.);
        }
        Icon::Undo | Icon::Redo => {
            let mirror = |x: f32| {
                if matches!(icon, Icon::Redo) {
                    16. - x
                } else {
                    x
                }
            };
            line((mirror(3.), 5.), (mirror(10.), 5.));
            line((mirror(10.), 5.), (mirror(13.), 8.));
            line((mirror(13.), 8.), (mirror(13.), 13.));
            line((mirror(3.), 5.), (mirror(6.), 2.));
            line((mirror(3.), 5.), (mirror(6.), 8.));
        }
        Icon::Eye | Icon::Hidden => {
            p.add(egui::Shape::closed_line(
                vec![
                    at(1., 8.),
                    at(5., 4.),
                    at(11., 4.),
                    at(15., 8.),
                    at(11., 12.),
                    at(5., 12.),
                ],
                s,
            ));
            p.circle_stroke(at(8., 8.), 2.5, s);
            if matches!(icon, Icon::Hidden) {
                line((2., 2.), (14., 14.));
            }
        }
        Icon::Sphere | Icon::Light | Icon::Gray => {
            p.circle_stroke(at(8., 8.), 6., s);
            if matches!(icon, Icon::Sphere) {
                line((2., 8.), (14., 8.));
                p.add(egui::epaint::EllipseShape::stroke(
                    at(8., 8.),
                    egui::vec2(2.5, 6.),
                    s,
                ));
            } else if matches!(icon, Icon::Light) {
                for d in [
                    (0., 8., 2., 8.),
                    (14., 8., 16., 8.),
                    (8., 0., 8., 2.),
                    (8., 14., 8., 16.),
                ] {
                    line((d.0, d.1), (d.2, d.3));
                }
            } else {
                line((8., 2.), (8., 14.));
            }
        }
        Icon::Cube => {
            p.add(egui::Shape::closed_line(
                vec![
                    at(8., 1.),
                    at(14., 4.),
                    at(14., 12.),
                    at(8., 15.),
                    at(2., 12.),
                    at(2., 4.),
                ],
                s,
            ));
            line((2., 4.), (8., 7.));
            line((14., 4.), (8., 7.));
            line((8., 7.), (8., 15.));
        }
        Icon::Plane => {
            p.add(egui::Shape::closed_line(
                vec![at(4., 2.), at(15., 5.), at(11., 14.), at(1., 11.)],
                s,
            ));
        }
        Icon::Browser | Icon::Grid => {
            for y in [1., 9.] {
                for x in [1., 9.] {
                    box_(x, y, 6., 6.);
                }
            }
        }
        Icon::Compare => {
            box_(1., 2., 14., 12.);
            line((8., 1.), (8., 15.));
        }
        Icon::Inspect | Icon::Search => {
            p.circle_stroke(at(7., 7.), 5., s);
            line((11., 11.), (15., 15.));
            if matches!(icon, Icon::Inspect) {
                line((7., 4.), (7., 8.));
                p.circle_filled(at(7., 10.), 0.8, colour);
            }
        }
        Icon::Crop | Icon::Fit => {
            for (x, y, dx, dy) in [
                (2., 2., 1., 1.),
                (14., 2., -1., 1.),
                (2., 14., 1., -1.),
                (14., 14., -1., -1.),
            ] {
                line((x, y), (x + 4. * dx, y));
                line((x, y), (x, y + 4. * dy));
            }
        }
        Icon::Warp => {
            p.add(egui::Shape::closed_line(
                vec![at(3., 1.), at(14., 3.), at(12., 14.), at(1., 12.)],
                s,
            ));
            for pos in [(3., 1.), (14., 3.), (12., 14.), (1., 12.)] {
                p.circle_filled(at(pos.0, pos.1), 1.6, colour);
            }
        }
        Icon::Cut => {
            line((1., 3.), (15., 13.));
            line((1., 13.), (15., 3.));
            p.circle_stroke(at(3., 3.), 2., s);
            p.circle_stroke(at(3., 13.), 2., s);
        }
        Icon::Smooth => {
            for y in [4., 8., 12.] {
                line((1., y), (6., y - 2.));
                line((6., y - 2.), (11., y + 1.));
                line((11., y + 1.), (15., y));
            }
        }
        Icon::Shuffle => {
            line((1., 3.), (5., 3.));
            line((5., 3.), (11., 13.));
            line((11., 13.), (15., 13.));
            line((1., 13.), (5., 13.));
            line((5., 13.), (11., 3.));
            line((11., 3.), (15., 3.));
        }
        Icon::Settings => {
            let points = (0..32)
                .map(|i| {
                    let angle = i as f32 * std::f32::consts::TAU / 32.;
                    let radius = if i % 4 == 0 || i % 4 == 3 { 7.5 } else { 5.8 };
                    at(8. + radius * angle.cos(), 8. + radius * angle.sin())
                })
                .collect();
            p.add(egui::Shape::closed_line(points, s));
            p.circle_stroke(at(8., 8.), 2.5, s);
        }
        Icon::Grip => {
            for y in [3., 8., 13.] {
                for x in [5., 10.] {
                    p.circle_filled(at(x, y), 1., colour);
                }
            }
        }
    }
}
pub fn button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    enabled: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::splat(30.),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let colour = if !enabled {
        ui.visuals().weak_text_color()
    } else if selected {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().text_color()
    };
    if selected || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            rect.shrink(1.),
            5.,
            if selected {
                ui.visuals().selection.bg_fill
            } else {
                ui.visuals().widgets.hovered.bg_fill
            },
        );
    }
    draw(ui, rect, icon, colour);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if response.has_focus() {
        response.show_tooltip_text(label);
    }
    response.on_hover_text(label)
}
