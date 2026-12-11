pub(super) const PARTICLE_UV_NOTICE: &str =
    "Particle flow needs a 3D brush. Switch to 3D or disable Particle flow.";
use super::*;
use crate::asset::particles::{Boundary, ParticleSettings};
use crate::asset::procedural_alpha::{AlphaGraph, AlphaNode, Combine};
fn node_name(node: &AlphaNode) -> &'static str {
    match node {
        AlphaNode::Constant { .. } => "Value",
        AlphaNode::Ellipse { .. } => "Ellipse",
        AlphaNode::Rectangle { .. } => "Rectangle",
        AlphaNode::Noise { .. } => "Grain",
        AlphaNode::Stripes { .. } => "Stripes",
        AlphaNode::Levels { .. } => "Levels",
        AlphaNode::Combine { .. } => "Combine",
    }
}
fn pair(ui: &mut egui::Ui, label: &str, v: &mut [f32; 2], range: std::ops::RangeInclusive<f32>) {
    ui.horizontal(|ui| {
        ui.label(label);
        for a in v {
            ui.add(egui::DragValue::new(a).speed(0.01).range(range.clone()));
        }
    });
}
fn link(ui: &mut egui::Ui, label: &str, input: &mut u32, names: &[&str], limit: usize) {
    egui::ComboBox::from_id_salt(label)
        .selected_text(format!("{label}: {}", names[*input as usize]))
        .show_ui(ui, |ui| {
            for (i, name) in names.iter().take(limit).enumerate() {
                ui.selectable_value(input, i as u32, format!("{} {name}", i + 1));
            }
        });
}
impl Workbench {
    pub(super) fn procedural_alpha_controls(
        &mut self,
        ui: &mut egui::Ui,
        brush: &mut crate::asset::Brush,
        set: u64,
        layer: u64,
    ) {
        let mut enabled = brush.procedural_alpha.is_some();
        let response = ui.checkbox(&mut enabled, "Procedural alpha");
        self.workspace
            .regions
            .insert("asset-procedural-enabled".into(), response.rect);
        if response.changed() {
            brush.procedural_alpha = enabled.then(AlphaGraph::soft_spot);
        }
        let Some(graph) = &mut brush.procedural_alpha else {
            return;
        };
        ui.small("Editable coverage graph; multiplies a bitmap alpha when one is bound.");
        ui.horizontal_wrapped(|ui| {
            for (label, key, template) in [
                ("Soft spot", "spot", AlphaGraph::soft_spot()),
                ("Grain", "grain", AlphaGraph::grain(0)),
                ("Stripes", "stripes", AlphaGraph::stripes()),
            ] {
                let response = ui.button(label);
                self.workspace
                    .regions
                    .insert(format!("asset-procedural-{key}"), response.rect);
                if response.clicked() {
                    *graph = template;
                }
            }
        });
        let id = egui::Id::new((
            "alpha-component",
            set,
            layer,
            self.session.brush_document_epoch(),
        ));
        let mut selected = ui
            .data(|data| data.get_temp::<usize>(id))
            .unwrap_or(0)
            .min(graph.nodes.len() - 1);
        let names = graph.nodes.iter().map(node_name).collect::<Vec<_>>();
        egui::ComboBox::from_id_salt(id)
            .selected_text(format!("Component {}: {}", selected + 1, names[selected]))
            .show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    ui.selectable_value(&mut selected, i, format!("{} {name}", i + 1));
                }
            });
        ui.data_mut(|data| data.insert_temp(id, selected));
        ui.push_id(id, |ui| match &mut graph.nodes[selected] {
            AlphaNode::Constant { value } => {
                ui.add(
                    egui::Slider::new(value, 0. ..=1.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Coverage"),
                );
            }
            AlphaNode::Ellipse {
                center,
                radii,
                rotation_degrees,
                feather,
            }
            | AlphaNode::Rectangle {
                center,
                half_size: radii,
                rotation_degrees,
                feather,
            } => {
                pair(ui, "Center", center, -4. ..=4.);
                pair(ui, "Half size", radii, 0.0001..=4.);
                ui.add(
                    egui::Slider::new(rotation_degrees, -180. ..=180.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Angle"),
                );
                ui.add(
                    egui::Slider::new(feather, 0. ..=1.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Soft edge"),
                );
            }
            AlphaNode::Stripes {
                frequency,
                rotation_degrees,
                phase,
                width,
                feather,
            } => {
                let response = ui.add(
                    egui::Slider::new(frequency, 0.1..=64.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Stripe frequency"),
                );
                self.workspace
                    .regions
                    .insert("asset-procedural-frequency".into(), response.rect);
                ui.add(
                    egui::Slider::new(rotation_degrees, -180. ..=180.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Angle"),
                );
                ui.add(
                    egui::Slider::new(phase, -1. ..=1.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Phase"),
                );
                ui.add(
                    egui::Slider::new(width, 0.0001..=1.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Stripe width"),
                );
                ui.add(
                    egui::Slider::new(feather, 0. ..=1.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Soft edge"),
                );
            }
            AlphaNode::Noise {
                scale,
                seed,
                octaves,
                persistence,
            } => {
                pair(ui, "Grain scale", scale, 0.1..=256.);
                ui.add(
                    egui::Slider::new(octaves, 1..=6)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Detail layers"),
                );
                ui.add(
                    egui::Slider::new(persistence, 0. ..=1.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Fine detail"),
                );
                ui.horizontal(|ui| {
                    ui.label("Seed");
                    ui.add(egui::DragValue::new(seed));
                });
            }
            AlphaNode::Levels {
                input,
                low,
                high,
                invert,
            } => {
                link(ui, "Source", input, &names, selected);
                ui.add(
                    egui::Slider::new(low, 0. ..=(*high - 0.0001).max(0.))
                        .clamping(egui::SliderClamping::Edits)
                        .text("Black point"),
                );
                ui.add(
                    egui::Slider::new(high, (*low + 0.0001).min(1.)..=1.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("White point"),
                );
                ui.checkbox(invert, "Invert");
            }
            AlphaNode::Combine { a, b, operation } => {
                link(ui, "First", a, &names, selected);
                link(ui, "Second", b, &names, selected);
                egui::ComboBox::from_id_salt("combine")
                    .selected_text(format!("{operation:?}"))
                    .show_ui(ui, |ui| {
                        for op in [
                            Combine::Multiply,
                            Combine::Add,
                            Combine::Subtract,
                            Combine::Minimum,
                            Combine::Maximum,
                            Combine::Average,
                        ] {
                            ui.selectable_value(operation, op, format!("{op:?}"));
                        }
                    });
            }
        });
        egui::ComboBox::from_id_salt((id, "output"))
            .selected_text(format!(
                "Output: {}",
                node_name(&graph.nodes[graph.output as usize])
            ))
            .show_ui(ui, |ui| {
                for (i, node) in graph.nodes.iter().enumerate() {
                    ui.selectable_value(
                        &mut graph.output,
                        i as u32,
                        format!("{} {}", i + 1, node_name(node)),
                    );
                }
            });
        ui.add_enabled_ui(graph.nodes.len() < 32, |ui| {
            egui::ComboBox::from_id_salt((id, "add"))
                .selected_text("Add component…")
                .show_ui(ui, |ui| {
                    let previous = graph.output;
                    for (label, node) in [
                        ("Ellipse", AlphaGraph::soft_spot().nodes.remove(0)),
                        (
                            "Rectangle",
                            AlphaNode::Rectangle {
                                center: [0.5; 2],
                                half_size: [0.4; 2],
                                rotation_degrees: 0.,
                                feather: 0.1,
                            },
                        ),
                        ("Value", AlphaNode::Constant { value: 0.5 }),
                        (
                            "Levels",
                            AlphaNode::Levels {
                                input: previous,
                                low: 0.,
                                high: 1.,
                                invert: false,
                            },
                        ),
                        (
                            "Grain",
                            AlphaNode::Noise {
                                scale: [20., 20.],
                                seed: 0,
                                octaves: 3,
                                persistence: 0.5,
                            },
                        ),
                        (
                            "Stripes",
                            AlphaNode::Stripes {
                                frequency: 6.,
                                rotation_degrees: 0.,
                                phase: 0.,
                                width: 0.45,
                                feather: 0.1,
                            },
                        ),
                        (
                            "Multiply",
                            AlphaNode::Combine {
                                a: previous,
                                b: previous,
                                operation: Combine::Multiply,
                            },
                        ),
                    ] {
                        if ui.button(label).clicked() {
                            graph.output = graph.nodes.len() as u32;
                            graph.nodes.push(node);
                            ui.close();
                        }
                    }
                });
        });
        if graph.nodes.len() > 1 && ui.button("Remove last component").clicked() {
            graph.nodes.pop();
            graph.output = graph.output.min(graph.nodes.len() as u32 - 1);
        }
        ui.separator();
    }
    pub(super) fn particle_controls(
        &mut self,
        ui: &mut egui::Ui,
        settings: &mut Option<ParticleSettings>,
    ) {
        let mut enabled = settings.is_some();
        let response = ui.checkbox(&mut enabled, "Particle flow");
        self.workspace
            .regions
            .insert("asset-particles-enabled".into(), response.rect);
        if response.changed() {
            *settings = enabled.then(ParticleSettings::default);
        }
        if self.workspace.notice == PARTICLE_UV_NOTICE
            && (settings.is_none()
                || self.asset_ui.mesh_view
                    && !self.asset_ui.polygon_tool
                    && matches!(self.asset_ui.mode, PaintMode::Paint | PaintMode::Erase))
        {
            self.workspace.notice.clear();
        }
        let Some(s) = settings else {
            return;
        };
        ui.small(
            "3D Paint/Erase only. Surface flow uses object units; save stores its resolved trail.",
        );
        ui.add(
            egui::Slider::new(&mut s.count, 1..=128)
                .clamping(egui::SliderClamping::Edits)
                .text("Particles"),
        );
        ui.add(
            egui::Slider::new(&mut s.duration, 0.01..=10.)
                .clamping(egui::SliderClamping::Edits)
                .text("Duration (s)"),
        );
        let radius = ui.add(
            egui::Slider::new(&mut s.radius_world, 0.000001..=1.)
                .logarithmic(true)
                .clamping(egui::SliderClamping::Edits)
                .text("Trail radius (object units)"),
        );
        self.workspace
            .regions
            .insert("asset-particles-radius".into(), radius.rect);
        ui.add(
            egui::Slider::new(&mut s.spread_world, 0. ..=1.)
                .clamping(egui::SliderClamping::Edits)
                .text("Emitter spread"),
        );
        ui.add(
            egui::Slider::new(&mut s.initial_speed, 0. ..=2.)
                .clamping(egui::SliderClamping::Edits)
                .text("Initial speed"),
        );
        for (label, values) in [
            ("Gravity / acceleration", &mut s.acceleration),
            ("Wind acceleration", &mut s.wind),
        ] {
            ui.horizontal(|ui| {
                ui.label(label);
                for v in values {
                    ui.add(egui::DragValue::new(v).speed(0.01).range(-100. ..=100.));
                }
            });
        }
        ui.add(
            egui::Slider::new(&mut s.drag, 0. ..=10.)
                .clamping(egui::SliderClamping::Edits)
                .text("Drag"),
        );
        ui.add(
            egui::Slider::new(&mut s.fade, 0. ..=1.)
                .clamping(egui::SliderClamping::Edits)
                .text("Lifetime fade"),
        );
        egui::ComboBox::from_id_salt("particle-boundary")
            .selected_text(format!("Boundary: {:?}", s.boundary))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut s.boundary, Boundary::Stop, "Stop");
                ui.selectable_value(&mut s.boundary, Boundary::Bounce, "Bounce");
            });
        if s.boundary == Boundary::Bounce {
            ui.add(
                egui::Slider::new(&mut s.restitution, 0. ..=1.)
                    .clamping(egui::SliderClamping::Edits)
                    .text("Bounce retention"),
            );
        }
        egui::CollapsingHeader::new("Simulation details").show(ui, |ui| {
            ui.add(
                egui::Slider::new(&mut s.steps, 1..=256)
                    .clamping(egui::SliderClamping::Edits)
                    .text("Simulation steps"),
            );
            ui.horizontal(|ui| {
                ui.label("Seed");
                ui.add(egui::DragValue::new(&mut s.seed));
            });
        });
        if !self.asset_ui.mesh_view
            || !matches!(self.asset_ui.mode, PaintMode::Paint | PaintMode::Erase)
            || self.asset_ui.polygon_tool
        {
            ui.colored_label(
                Color32::YELLOW,
                "Switch to 3D, choose Brush and Paint/Erase, or disable Particle flow.",
            );
        }
    }
}
