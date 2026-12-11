//! Lightweight selected-effect controls. Apply performs prepared map validation.
use super::*;
use crate::asset::mesh_generators::{Axis, Generator, PositionMode};

fn slider(
    ui: &mut egui::Ui,
    regions: &mut BTreeMap<String, egui::Rect>,
    prefix: &str,
    key: &str,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) {
    let response = ui.add(egui::Slider::new(value, range).text(label));
    regions.insert(format!("{prefix}-generator-{key}"), response.rect);
}
pub(super) fn controls(
    ui: &mut egui::Ui,
    regions: &mut BTreeMap<String, egui::Rect>,
    prefix: &str,
    generator: &mut Generator,
) {
    match generator {
        Generator::CavityDirt {
            ao_weight,
            curvature_weight,
            curvature_sensitivity,
            threshold,
            softness,
            ..
        } => {
            slider(
                ui,
                regions,
                prefix,
                "ao-weight",
                "Occlusion",
                ao_weight,
                0. ..=1.,
            );
            slider(
                ui,
                regions,
                prefix,
                "curvature-weight",
                "Cavity curvature",
                curvature_weight,
                0. ..=1.,
            );
            if *curvature_weight > 0. {
                let response = ui.add(
                    egui::Slider::new(curvature_sensitivity, 0. ..=1000.)
                        .logarithmic(true)
                        .text("Curvature sensitivity"),
                );
                regions.insert(
                    format!("{prefix}-generator-curvature-sensitivity"),
                    response.rect,
                );
            }
            slider(
                ui,
                regions,
                prefix,
                "threshold",
                "Threshold",
                threshold,
                0. ..=1.,
            );
            slider(
                ui,
                regions,
                prefix,
                "softness",
                "Falloff",
                softness,
                0.001..=2.,
            );
        }
        Generator::ConvexEdges {
            sensitivity,
            threshold,
            softness,
            ..
        } => {
            let response = ui.add(
                egui::Slider::new(sensitivity, 0. ..=1000.)
                    .logarithmic(true)
                    .text("Edge sensitivity"),
            );
            regions.insert(format!("{prefix}-generator-sensitivity"), response.rect);
            slider(
                ui,
                regions,
                prefix,
                "threshold",
                "Threshold",
                threshold,
                0. ..=1.,
            );
            slider(
                ui,
                regions,
                prefix,
                "softness",
                "Falloff",
                softness,
                0.001..=2.,
            );
        }
        Generator::Direction {
            direction,
            threshold,
            softness,
            ..
        } => {
            let directions = [
                ("Up (+Y)", [0., 1., 0.]),
                ("Down (-Y)", [0., -1., 0.]),
                ("Front (+Z)", [0., 0., 1.]),
                ("Back (-Z)", [0., 0., -1.]),
                ("Right (+X)", [1., 0., 0.]),
                ("Left (-X)", [-1., 0., 0.]),
            ];
            let selected = directions
                .iter()
                .find(|(_, v)| *v == *direction)
                .map_or("Custom direction", |(label, _)| *label);
            let response = egui::ComboBox::from_id_salt((prefix, "generator-direction"))
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (i, (label, value)) in directions.into_iter().enumerate() {
                        let response = ui.selectable_value(direction, value, label);
                        regions.insert(format!("{prefix}-generator-direction-{i}"), response.rect);
                    }
                });
            regions.insert(
                format!("{prefix}-generator-direction"),
                response.response.rect,
            );
            ui.horizontal(|ui| {
                for (axis, value) in direction.iter_mut().enumerate() {
                    ui.label(["X", "Y", "Z"][axis]);
                    let response =
                        ui.add(egui::DragValue::new(value).speed(0.01).range(-1e6..=1e6));
                    regions.insert(
                        format!("{prefix}-generator-direction-axis-{axis}"),
                        response.rect,
                    );
                }
            });
            slider(
                ui,
                regions,
                prefix,
                "threshold",
                "Facing cutoff",
                threshold,
                -1. ..=1.,
            );
            slider(
                ui,
                regions,
                prefix,
                "softness",
                "Falloff",
                softness,
                0.001..=2.,
            );
        }
        Generator::Position {
            axis,
            mode,
            range,
            softness,
            ..
        } => {
            let response = egui::ComboBox::from_id_salt((prefix, "generator-axis"))
                .selected_text(match axis {
                    Axis::X => "X",
                    Axis::Y => "Y (up)",
                    Axis::Z => "Z",
                })
                .show_ui(ui, |ui| {
                    for (label, value) in [("X", Axis::X), ("Y (up)", Axis::Y), ("Z", Axis::Z)] {
                        let response = ui.selectable_value(axis, value, label);
                        regions.insert(
                            format!("{prefix}-generator-axis-{}", value.index()),
                            response.rect,
                        );
                    }
                });
            regions.insert(format!("{prefix}-generator-axis"), response.response.rect);
            let response = egui::ComboBox::from_id_salt((prefix, "generator-position-mode"))
                .selected_text(match mode {
                    PositionMode::Above => "Above",
                    PositionMode::Below => "Below",
                    PositionMode::Band => "Band",
                })
                .show_ui(ui, |ui| {
                    for (i, (label, value)) in [
                        ("Above", PositionMode::Above),
                        ("Below", PositionMode::Below),
                        ("Band", PositionMode::Band),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let response = ui.selectable_value(mode, value, label);
                        regions.insert(
                            format!("{prefix}-generator-position-mode-{i}"),
                            response.rect,
                        );
                    }
                });
            regions.insert(
                format!("{prefix}-generator-position-mode"),
                response.response.rect,
            );
            slider(
                ui,
                regions,
                prefix,
                "range-low",
                "Start",
                &mut range[0],
                0. ..=1.,
            );
            slider(
                ui,
                regions,
                prefix,
                "range-high",
                "End",
                &mut range[1],
                0. ..=1.,
            );
            if *mode == PositionMode::Band {
                slider(
                    ui,
                    regions,
                    prefix,
                    "softness",
                    "Band falloff",
                    softness,
                    0.001..=2.,
                );
            }
            ui.small("Positions span the full object's bounds. Start must be below End.");
        }
    }
    let required: Vec<_> = generator
        .required_inputs()
        .kinds()
        .map(|kind| kind.label())
        .collect();
    if required.is_empty() {
        ui.small("All structural terms are off; this source produces zero coverage.");
    } else {
        ui.small(format!("Requires: {}. Add Mesh maps, then Generate or Import for this texture set. Apply checks current mesh bindings.",required.join(", ")));
    }
    let breakup = generator.breakup_mut();
    slider(
        ui,
        regions,
        prefix,
        "breakup",
        "Breakup (optional)",
        &mut breakup.amount,
        0. ..=1.,
    );
    ui.small("Breakup only reduces the structural mask. Keep it low for deliberate material wear.");
    let advanced = egui::CollapsingHeader::new("Advanced variation")
        .id_salt((prefix, "generator-advanced"))
        .show(ui, |ui| {
            slider(
                ui,
                regions,
                prefix,
                "frequency",
                "Object-space frequency",
                &mut breakup.frequency,
                0.25..=256.,
            );
            ui.horizontal(|ui| {
                ui.label("Variation seed");
                let response = ui.add(egui::DragValue::new(&mut breakup.seed));
                regions.insert(format!("{prefix}-generator-seed"), response.rect);
            });
        });
    regions.insert(
        format!("{prefix}-generator-advanced"),
        advanced.header_response.rect,
    );
}
