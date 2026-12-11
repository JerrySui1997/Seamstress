//! Representative surface drafts. Proposals come only from accepted worker metrics.
use super::Workbench;
use crate::reconstruction::surface::{self, SurfacePrototype, SurfaceSummary};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use serde_json::{Value, json};

impl Workbench {
    fn surface_summary(&self) -> Option<&SurfaceSummary> {
        let layer = self.reconstruction_layer?;
        let branch = self.session.document.reconstruction_state(layer)?;
        if branch.stack_hash != self.reconstruction_binding(&branch.settings) {
            return None;
        }
        branch.bundle.as_ref()?.metrics.surface.as_ref()
    }

    fn surface_summary_current(&self) -> bool {
        let Some(summary) = self.surface_summary() else {
            return false;
        };
        let Some(draft) = &self.reconstruction_ui.settings.surface else {
            return false;
        };
        let Some(accepted) = self
            .reconstruction_layer
            .and_then(|id| self.session.document.reconstruction_settings(id))
        else {
            return false;
        };
        // A changed representative needs a new CPU fit; never reuse another piece's guess.
        draft.representative_id == accepted.surface.as_ref().and_then(|s| s.representative_id)
            && draft
                .representative_id
                .is_none_or(|id| id == summary.representative_id)
            && self.reconstruction_ui.settings.analysis == accepted.analysis
    }

    pub(super) fn surface_view_state(&self) -> Value {
        let accepted = self
            .reconstruction_layer
            .and_then(|id| self.session.document.reconstruction_settings(id));
        let draft = &self.reconstruction_ui.settings;
        json!({
            "mode":"representative",
            "legacy_saved":accepted.is_some_and(|s|s.surface.is_none()),
            "dirty":accepted.is_some_and(|s| s != draft),
            "draft":draft.surface,
            "accepted":accepted.and_then(|s| s.surface.as_ref()),
            "summary":self.surface_summary(),
            "summary_current":self.surface_summary_current(),
            "editing_ready":self.surface_summary_current(),
            "row":self.reconstruction_ui.surface_row,
            "advanced_open":self.reconstruction_ui.advanced_open,
            "basic_ready":self.surface_basic_ready(),
            "effective_prototype":draft.surface.as_ref().and_then(|s|s.prototype.as_ref()).or_else(||self.surface_summary().filter(|_|self.surface_summary_current()).map(|s|&s.automatic)),
            "imported_geometry":draft.imported_geometry,
            "manual":draft.surface.as_ref().is_some_and(|s| s.prototype.is_some()),
        })
    }

    pub(super) fn surface_properties(&mut self, ui: &mut egui::Ui) {
        let accepted = self
            .reconstruction_layer
            .and_then(|id| self.session.document.reconstruction_settings(id))
            .cloned();
        ui.horizontal_wrapped(|ui| {
            ui.label("Material");
            let s = &mut self.reconstruction_ui.settings.analysis;
            let combo = egui::ComboBox::from_id_salt("surface-material-family")
                .selected_text(format!("{:?}", s.family))
                .show_ui(ui, |ui| {
                    for family in [
                        crate::reconstruction::MaterialFamily::Auto,
                        crate::reconstruction::MaterialFamily::Roof,
                        crate::reconstruction::MaterialFamily::Masonry,
                        crate::reconstruction::MaterialFamily::Weave,
                        crate::reconstruction::MaterialFamily::Wood,
                        crate::reconstruction::MaterialFamily::Continuous,
                    ] {
                        let r = ui.selectable_value(&mut s.family, family, format!("{family:?}"));
                        self.workspace.regions.insert(
                            format!("surface-family-{}", format!("{family:?}").to_lowercase()),
                            r.rect,
                        );
                    }
                });
            self.workspace
                .regions
                .insert("surface-material-family".into(), combo.response.rect);
            let r = ui.button("Find pieces");
            self.workspace
                .regions
                .insert("surface-find-pieces".into(), r.rect);
            if r.clicked() {
                if !self.reconstruction_ui.settings.imported_geometry {
                    self.reconstruction_ui
                        .settings
                        .surface
                        .get_or_insert_with(Default::default);
                }
                self.clear_surface_preview();
                if let Err(error) =
                    self.start_reconstruction_analysis(self.reconstruction_ui.settings.clone())
                {
                    self.workspace.notice = error;
                }
            }
        });
        let summary = self
            .surface_summary()
            .filter(|_| self.surface_summary_current())
            .cloned();
        let ready = self.surface_basic_ready();
        let mut prototype = self
            .reconstruction_ui
            .settings
            .surface
            .as_ref()
            .and_then(|s| s.prototype.clone())
            .or_else(|| summary.as_ref().map(|s| s.automatic.clone()))
            .unwrap_or_default();
        let before = prototype.clone();
        ui.add_enabled_ui(ready, |ui| {
            let r = ui.add(
                egui::Slider::new(&mut prototype.depth_gain, 0.0..=3.0)
                    .clamping(egui::SliderClamping::Edits)
                    .text("Relief amount"),
            );
            self.workspace
                .regions
                .insert("surface-relief-amount".into(), r.rect);
            ui.small("Raise or flatten the depth of every piece.");
            let mut crown = roundness(&prototype);
            let r = ui.add(
                egui::Slider::new(&mut crown, -0.5..=0.8)
                    .clamping(egui::SliderClamping::Edits)
                    .text("Roundness"),
            );
            self.workspace
                .regions
                .insert("surface-roundness".into(), r.rect);
            if r.changed() {
                set_roundness(&mut prototype, crown);
            }
            ui.small("Curve the middle of each piece relative to its edges.");
            let r = ui.add(
                egui::Slider::new(&mut prototype.edge_width, 0.0..=0.3)
                    .clamping(egui::SliderClamping::Edits)
                    .text("Edge softness"),
            );
            self.workspace
                .regions
                .insert("surface-edge-softness".into(), r.rect);
            ui.small("Blend the rim into the surrounding surface.");
        });
        if prototype != before {
            self.reconstruction_ui
                .settings
                .surface
                .get_or_insert_with(Default::default)
                .prototype = Some(prototype);
            self.set_surface_compare_saved(false);
        }
        if self.reconstruction_ui.settings.imported_geometry {
            ui.small("Aligned imported maps supply this layer's geometry. Advanced contains the geometry source controls.");
        } else if !ready {
            if accepted.as_ref().is_some_and(|s| {
                s.surface.is_some()
                    && s.analysis == self.reconstruction_ui.settings.analysis
                    && s.surface.as_ref().and_then(|s| s.representative_id)
                        == self
                            .reconstruction_ui
                            .settings
                            .surface
                            .as_ref()
                            .and_then(|s| s.representative_id)
            }) && self
                .reconstruction_layer
                .and_then(|id| self.session.document.reconstruction_state(id))
                .is_some()
                && self.surface_summary().is_none()
            {
                ui.small("Updating selected shape... Basic controls will be ready when its fit is accepted.");
            } else if accepted.as_ref().is_some_and(|s| {
                s.analysis == self.reconstruction_ui.settings.analysis
                    && s.surface.as_ref().and_then(|s| s.representative_id)
                        != self
                            .reconstruction_ui
                            .settings
                            .surface
                            .as_ref()
                            .and_then(|s| s.representative_id)
            }) {
                ui.small(
                    "Apply changes to fit the selected representative before editing its shape.",
                );
            } else {
                ui.small("Find pieces first, then shape their relief.");
            }
        }
        if accepted
            .as_ref()
            .is_some_and(|s| s.surface.is_none() && !s.imported_geometry)
        {
            ui.small("Saved geometry is preserved. Shape edits and Apply changes use the current Reconstruction method.");
        }
        self.surface_edit_actions(ui);
    }

    /// Shared draft status and actions, drawn once in the active properties pane.
    pub(super) fn surface_edit_actions(&mut self, ui: &mut egui::Ui) {
        let accepted = self
            .reconstruction_layer
            .and_then(|id| self.session.document.reconstruction_settings(id))
            .cloned();
        let dirty = accepted
            .as_ref()
            .is_some_and(|s| s != &self.reconstruction_ui.settings);
        let live = self.surface_preview_state();
        let status = if let Some(error) = live["error"]
            .as_str()
            .or(self.reconstruction_status.error.as_deref())
        {
            format!("Error: {error}")
        } else if self.reconstruction_status.state == "stale" {
            "Input changed - Find pieces to update".into()
        } else if self.reconstruction_status.state == "running" {
            if self.reconstruction_status.operation == "analyze" {
                "Finding pieces..."
            } else {
                "Updating saved result..."
            }
            .into()
        } else if live["compare_saved"] == true {
            "Saved result".into()
        } else if live["state"] == "pending" {
            "Updating preview...".into()
        } else if dirty && live["state"] == "ready" {
            "Preview of unapplied changes".into()
        } else if dirty {
            "Unapplied changes - Apply changes to update".into()
        } else {
            "Saved result".into()
        };
        if !self.reconstruction_ui.advanced_open {
            let r = ui.label(&status);
            self.workspace
                .regions
                .insert("surface-status".into(), r.rect);
        }
        ui.horizontal_wrapped(|ui| {
            if self.reconstruction_ui.advanced_open {
                let r = ui.label(&status);
                self.workspace
                    .regions
                    .insert("surface-status".into(), r.rect);
            }
            let r = ui.button("Apply changes");
            self.workspace
                .regions
                .insert("surface-apply".into(), r.rect);
            if r.clicked() {
                if !self.reconstruction_ui.settings.imported_geometry {
                    self.reconstruction_ui
                        .settings
                        .surface
                        .get_or_insert_with(Default::default);
                }
                self.clear_surface_preview();
                if let Err(error) =
                    self.update_reconstruction_settings(self.reconstruction_ui.settings.clone())
                {
                    self.workspace.notice = error;
                }
            }
            let r = ui.add_enabled(dirty, egui::Button::new("Revert"));
            self.workspace
                .regions
                .insert("surface-revert".into(), r.rect);
            if r.clicked() {
                if let Some(settings) = accepted.clone() {
                    self.reconstruction_ui.settings = settings;
                }
                self.clear_surface_preview();
            }
            let r = ui.add_enabled(
                !self.reconstruction_ui.settings.imported_geometry,
                egui::Button::new("Reset shape"),
            );
            self.workspace
                .regions
                .insert("surface-reset".into(), r.rect);
            if r.clicked() {
                self.reconstruction_ui
                    .settings
                    .surface
                    .get_or_insert_with(Default::default)
                    .prototype = None;
                self.set_surface_compare_saved(false);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let clay = self.reconstruction_ui.view == super::reconstruction_ui::Channel::Clay;
            for (key, label, choose_clay) in [
                ("surface-clay-preview", "Neutral clay", true),
                ("surface-material-preview", "Material", false),
            ] {
                let r = ui.selectable_label(clay == choose_clay, label);
                self.workspace.regions.insert(key.into(), r.rect);
                if r.clicked() {
                    self.reconstruction_ui.view = if choose_clay {
                        super::reconstruction_ui::Channel::Clay
                    } else {
                        super::reconstruction_ui::Channel::Colour
                    };
                    self.workspace.mode = super::workspace::ViewMode::Split;
                    self.workspace.target = super::workspace::Target::Layer;
                    self.workspace.preview.shape = crate::preview::Shape::Relief;
                    self.workspace.preview.unlit = false;
                    self.workspace.channel = None;
                }
            }
            let saved = live["compare_saved"] == true;
            for (key, label, value) in [
                ("surface-compare-draft", "Draft preview", false),
                ("surface-compare-saved", "Saved result", true),
            ] {
                let r = ui.selectable_label(saved == value, label);
                self.workspace.regions.insert(key.into(), r.rect);
                if r.clicked() {
                    self.set_surface_compare_saved(value);
                }
            }
        });
    }

    fn surface_basic_ready(&self) -> bool {
        if self.reconstruction_ui.settings.imported_geometry {
            return false;
        }
        self.reconstruction_layer.and_then(|id|self.session.document.reconstruction_state(id)).is_some_and(|b|
            b.stack_hash == self.reconstruction_binding(&b.settings)
            && b.settings.analysis == self.reconstruction_ui.settings.analysis
            && b.settings.surface.as_ref().and_then(|s|s.representative_id)
                == self.reconstruction_ui.settings.surface.as_ref().and_then(|s|s.representative_id)
            && (self.reconstruction_ui.settings.surface.as_ref().is_some_and(|s|s.prototype.is_some())
                || self.surface_summary_current()
                // Saved legacy layers have no representative fit. Their explicit
                // upgrade-to-edit path starts with a neutral patch deliberately.
                || b.settings.surface.is_none()))
    }

    pub(super) fn surface_advanced_properties(&mut self, ui: &mut egui::Ui) {
        if self.reconstruction_ui.settings.surface.is_none() {
            return;
        }
        let summary = self.surface_summary().cloned();
        let current = self.surface_summary_current();
        let pieces: Vec<_> = self
            .reconstruction_layer
            .and_then(|id| self.session.document.reconstruction_state(id))
            .map(|b| {
                b.graph
                    .regions
                    .iter()
                    .filter(|piece| {
                        piece.id != 0 && piece.role == crate::reconstruction::RegionRole::Structural
                    })
                    .map(|piece| (piece.id, piece.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let piece_name = |id| {
            pieces
                .iter()
                .find(|(piece, _)| *piece == id)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| "Unavailable piece".into())
        };
        let mut selected = self
            .reconstruction_ui
            .settings
            .surface
            .as_ref()
            .unwrap()
            .representative_id;
        ui.label("Guide piece");
        ui.small("Choose a piece whose shape should guide the whole material.");
        let combo = egui::ComboBox::from_id_salt("surface-representative")
            .selected_text(selected.map_or_else(|| "Choose automatically".into(), piece_name))
            .show_ui(ui, |ui| {
                let r = ui.selectable_value(&mut selected, None, "Choose automatically");
                self.workspace
                    .regions
                    .insert("surface-representative-auto".into(), r.rect);
                for (id, name) in &pieces {
                    let r = ui.selectable_value(&mut selected, Some(*id), name);
                    self.workspace
                        .regions
                        .insert(format!("surface-representative-{id}"), r.rect);
                }
            });
        self.workspace
            .regions
            .insert("surface-representative".into(), combo.response.rect);
        let picked = self.reconstruction_ui.selected_id;
        let can_use = pieces.iter().any(|(id, _)| *id == picked);
        let r = ui
            .add_enabled(can_use, egui::Button::new("Use selected piece as guide"))
            .on_disabled_hover_text("Pick a structural piece on the canvas first.");
        self.workspace
            .regions
            .insert("surface-use-selected-guide".into(), r.rect);
        if r.clicked() {
            selected = Some(picked);
            self.artist_shape_view();
        }
        let s = self.reconstruction_ui.settings.surface.as_mut().unwrap();
        if selected != s.representative_id {
            s.representative_id = selected;
            s.prototype = None;
        }
        ui.horizontal_wrapped(|ui| {
            let r = ui.selectable_label(s.prototype.is_none(), "Use suggested shape");
            self.workspace
                .regions
                .insert("surface-automatic".into(), r.rect);
            if r.clicked() {
                s.prototype = None;
            }
            ui.weak(if s.prototype.is_some() {
                "Custom shape"
            } else {
                "Suggested from piece outlines"
            });
        });
        // Selection changed within this frame, so recheck before offering its patch.
        let current = current
            && selected
                == self
                    .reconstruction_layer
                    .and_then(|id| self.session.document.reconstruction_settings(id))
                    .and_then(|s| s.surface.as_ref())
                    .and_then(|s| s.representative_id);
        if let Some(summary) = summary.as_ref() {
            let evidence = ui.collapsing("Shape assumptions and evidence", |ui| {
                ui.small(format!(
                    "{}Guide ID {} · confidence {:.0}%",
                    if current { "" } else { "Last accepted: " },
                    summary.representative_id,
                    summary.confidence * 100.
                ));
                for note in &summary.evidence {
                    ui.small(note);
                }
            });
            self.workspace
                .regions
                .insert("surface-evidence".into(), evidence.header_response.rect);
        }
        if !current {
            ui.small("Apply changes to fit this guide piece, then wait for the shape controls to become ready.");
            // Keep the familiar controls visible but inert while this guide has
            // no accepted fit. Drawing these local values cannot seed a draft
            // from the previous piece or from a neutral default.
            let mut pending = s.prototype.clone().unwrap_or_default();
            let mut crown = roundness(&pending);
            ui.add_enabled_ui(false, |ui| {
                for (key, alias, label, value, range) in [
                    (
                        "surface-depth-gain",
                        "surface-relief-amount",
                        "Relief amount",
                        &mut pending.depth_gain,
                        0.0..=3.0,
                    ),
                    (
                        "surface-roundness",
                        "surface-roundness",
                        "Roundness",
                        &mut crown,
                        -0.5..=0.8,
                    ),
                    (
                        "surface-edge-width",
                        "surface-edge-softness",
                        "Edge softness",
                        &mut pending.edge_width,
                        0.0..=0.3,
                    ),
                ] {
                    let r = ui.add(
                        egui::Slider::new(value, range)
                            .clamping(egui::SliderClamping::Edits)
                            .text(label),
                    );
                    self.workspace.regions.insert(key.into(), r.rect);
                    self.workspace.regions.insert(alias.into(), r.rect);
                }
            });
            return;
        }
        let mut prototype = s
            .prototype
            .clone()
            .unwrap_or_else(|| summary.as_ref().unwrap().automatic.clone());
        let before = prototype.clone();
        let r = orientation_diagram(ui, self.reconstruction_ui.surface_row);
        self.workspace
            .regions
            .insert("surface-orientation".into(), r);
        ui.label("Shape across the piece");
        ui.small("Choose where along the piece to adjust its cross-section.");
        ui.horizontal_wrapped(|ui| {
            for (row, label) in ["Back", "Middle back", "Middle front", "Front"]
                .iter()
                .enumerate()
            {
                let r = ui.selectable_value(&mut self.reconstruction_ui.surface_row, row, *label);
                self.workspace
                    .regions
                    .insert(format!("surface-row-{row}"), r.rect);
            }
        });
        let row = self.reconstruction_ui.surface_row;
        let (rect, edit) = profile_editor(ui, &prototype, row);
        self.workspace
            .regions
            .insert("surface-profile".into(), rect);
        if let Some((column, height)) = edit {
            prototype.control[row][column] = height;
        }
        ui.small("Drag the gold handles up or down to shape the width. Back to Front follows the shared piece direction, not the camera.");
        let exact = ui.collapsing("Exact control points", |ui| {
            ui.small("Heights as a fraction of piece width (0.10 = 10%). Rows go Back to Front; columns go across.");
            egui::Grid::new("surface-patch")
            .spacing([5., 3.])
            .show(ui, |ui| {
                for row in 0..4 {
                    for col in 0..4 {
                        let r = ui.add(
                            egui::DragValue::new(&mut prototype.control[row][col])
                                .speed(0.003)
                                .range(-0.7..=0.7)
                                .clamp_existing_to_range(false)
                                .fixed_decimals(3),
                        );
                        self.workspace
                            .regions
                            .insert(format!("surface-control-{row}-{col}"), r.rect);
                    }
                    ui.end_row();
                }
            });
        });
        self.workspace.regions.insert(
            "surface-exact-control-points".into(),
            exact.header_response.rect,
        );
        for (key, name, value, range) in [
            (
                "surface-depth-gain",
                "Relief amount",
                &mut prototype.depth_gain,
                0.0..=3.0,
            ),
            (
                "surface-edge-width",
                "Edge softness",
                &mut prototype.edge_width,
                0.0..=0.3,
            ),
            (
                "surface-thickness",
                "Piece thickness",
                &mut prototype.thickness,
                0.0..=0.3,
            ),
        ] {
            let slider = egui::Slider::new(value, range)
                .clamping(egui::SliderClamping::Edits)
                .text(name);
            let slider = if key == "surface-depth-gain" {
                slider
            } else {
                slider
                    .custom_formatter(|value, _| format!("{:.1}% width", value * 100.))
                    .custom_parser(|text| {
                        text.trim()
                            .trim_end_matches("% width")
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .map(|value| value / 100.)
                    })
            };
            let r = ui.add(slider);
            self.workspace.regions.insert(key.into(), r.rect);
            if key == "surface-depth-gain" {
                self.workspace
                    .regions
                    .insert("surface-relief-amount".into(), r.rect);
            } else if key == "surface-edge-width" {
                self.workspace
                    .regions
                    .insert("surface-edge-softness".into(), r.rect);
            }
        }
        let mut crown = roundness(&prototype);
        let r = ui.add(
            egui::Slider::new(&mut crown, -0.5..=0.8)
                .clamping(egui::SliderClamping::Edits)
                .text("Roundness"),
        );
        self.workspace
            .regions
            .insert("surface-roundness".into(), r.rect);
        if r.changed() {
            set_roundness(&mut prototype, crown);
        }
        let mut rise = front_rise(&prototype);
        let r = ui.add(
            egui::Slider::new(&mut rise, -0.3..=0.3)
                .clamping(egui::SliderClamping::Edits)
                .custom_formatter(|value, _| format!("{:+.1}% width", value * 100.))
                .custom_parser(|text| {
                    text.trim()
                        .trim_end_matches("% width")
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .map(|value| value / 100.)
                })
                .text("Front lift"),
        );
        self.workspace
            .regions
            .insert("surface-front-rise".into(), r.rect);
        if r.changed() {
            set_front_rise(&mut prototype, rise);
        }
        ui.small("Positive lift raises the Front relative to the Back. Thickness and lift are relative to piece width, scaled by Relief amount.");
        if prototype != before {
            s.prototype = Some(prototype);
            self.set_surface_compare_saved(false);
        }
    }
}

/// A schematic of the shared piece frame; camera navigation cannot change it.
fn orientation_diagram(ui: &mut egui::Ui, row: usize) -> Rect {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 96.), Sense::hover());
    let painter = ui.painter_at(rect);
    let body = Rect::from_min_max(
        rect.min + egui::vec2(52., 22.),
        rect.max - egui::vec2(64., 21.),
    );
    let colour = Color32::from_rgb(83, 198, 192);
    painter.rect_filled(body, 6., Color32::from_gray(44));
    let y = egui::lerp(body.y_range(), row as f32 / 3.);
    painter.line_segment(
        [egui::pos2(body.left(), y), egui::pos2(body.right(), y)],
        Stroke::new(2_f32, colour),
    );
    painter.arrow(
        body.center(),
        egui::vec2(body.width() * 0.42, 0.),
        Stroke::new(1_f32, colour),
    );
    painter.arrow(
        egui::pos2(body.right() + 12., body.top()),
        egui::vec2(0., body.height()),
        Stroke::new(1_f32, Color32::from_gray(160)),
    );
    for (position, anchor, text) in [
        (
            egui::pos2(body.center().x, rect.top() + 4.),
            egui::Align2::CENTER_TOP,
            "Back",
        ),
        (
            egui::pos2(body.center().x, rect.bottom() - 3.),
            egui::Align2::CENTER_BOTTOM,
            "Front",
        ),
        (
            egui::pos2(body.left() - 5., body.center().y),
            egui::Align2::RIGHT_CENTER,
            "Across",
        ),
        (
            egui::pos2(body.right() + 17., body.center().y),
            egui::Align2::LEFT_CENTER,
            "Along",
        ),
    ] {
        painter.text(
            position,
            anchor,
            text,
            egui::FontId::proportional(11.),
            Color32::from_gray(195),
        );
    }
    rect
}

fn roundness(p: &SurfacePrototype) -> f32 {
    p.control
        .iter()
        .map(|row| (row[1] + row[2] - row[0] - row[3]) * 0.5)
        .sum::<f32>()
        / 4.
}

fn set_roundness(p: &mut SurfacePrototype, target: f32) {
    // Move inner and outer controls equally in opposite directions. One feasible
    // delta keeps every row's custom shape and the patch's mean height intact.
    let mut minimum = f32::NEG_INFINITY;
    let mut maximum = f32::INFINITY;
    for row in &p.control {
        for (col, h) in row.iter().enumerate() {
            let factor = if col == 1 || col == 2 { 0.5 } else { -0.5 };
            let a = (-10. - h) / factor;
            let b = (10. - h) / factor;
            minimum = minimum.max(a.min(b));
            maximum = maximum.min(a.max(b));
        }
    }
    let delta = (target - roundness(p)).clamp(minimum, maximum);
    for row in &mut p.control {
        for (col, h) in row.iter_mut().enumerate() {
            *h = (*h + delta * if col == 1 || col == 2 { 0.5 } else { -0.5 }).clamp(-10., 10.);
        }
    }
}

fn front_rise(p: &SurfacePrototype) -> f32 {
    (p.control[3].iter().sum::<f32>() - p.control[0].iter().sum::<f32>()) / 4.
}

fn set_front_rise(p: &mut SurfacePrototype, target: f32) {
    // Match surface::validate_prototype's full control bounds. A shared feasible
    // delta preserves the patch baseline and existing shape even near the limits.
    const LIMIT: f32 = 10.;
    let mut minimum = f32::NEG_INFINITY;
    let mut maximum = f32::INFINITY;
    for (row, controls) in p.control.iter().enumerate() {
        let factor = row as f32 / 3. - 0.5;
        for h in controls {
            let a = (-LIMIT - h) / factor;
            let b = (LIMIT - h) / factor;
            minimum = minimum.max(a.min(b));
            maximum = maximum.min(a.max(b));
        }
    }
    let delta = (target - front_rise(p)).clamp(minimum, maximum);
    for (row, controls) in p.control.iter_mut().enumerate() {
        let offset = delta * (row as f32 / 3. - 0.5);
        for h in controls {
            // Guard only floating-point rounding at the schema boundary.
            *h = (*h + offset).clamp(-LIMIT, LIMIT);
        }
    }
}

/// Edits a row of the same patch shown in the 4 by 4 numeric controls.
fn profile_editor(
    ui: &mut egui::Ui,
    p: &SurfacePrototype,
    row: usize,
) -> (Rect, Option<(usize, f32)>) {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 105.),
        Sense::click_and_drag(),
    );
    let plot = rect.shrink2(Vec2::new(13., 12.));
    let point = |x: f32, h: f32| {
        Pos2::new(
            egui::lerp(plot.x_range(), x),
            egui::lerp(plot.y_range(), (0.7 - h) / 1.4),
        )
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 5., Color32::from_gray(22));
    painter.line_segment(
        [point(0., 0.), point(1., 0.)],
        Stroke::new(1_f32, Color32::from_gray(80)),
    );
    let curve = (0..=80)
        .map(|i| {
            let u = i as f32 / 80.;
            point(u, surface::evaluate_patch(p, u, row as f32 / 3.))
        })
        .collect();
    painter.add(egui::Shape::line(
        curve,
        Stroke::new(2_f32, Color32::from_rgb(83, 198, 192)),
    ));
    for col in 0..4 {
        painter.circle_filled(
            point(col as f32 / 3., p.control[row][col]),
            5.,
            Color32::from_rgb(246, 187, 99),
        );
    }
    let edit = if response.dragged() || response.clicked() {
        response.interact_pointer_pos().map(|pos| {
            let col =
                (((pos.x - plot.left()) / plot.width() * 3.).round() as i32).clamp(0, 3) as usize;
            (
                col,
                (0.7 - (pos.y - plot.top()) / plot.height() * 1.4).clamp(-0.7, 0.7),
            )
        })
    } else {
        None
    };
    (rect, edit)
}
