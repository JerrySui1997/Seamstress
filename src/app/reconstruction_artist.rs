//! Focused, transient artist tasks. Authored edits still use Workbench transactions.
use super::{
    Workbench,
    reconstruction_ui::{Channel, Tool},
    workspace::{Target, ViewMode},
};
use crate::{
    preview::{MapSlot, Shape},
    reconstruction::*,
};
use eframe::egui::{self, Color32, Pos2, Rect};
use serde_json::json;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ArtistTask {
    #[default]
    Shape,
    Pieces,
    Ink,
    Repair,
    Export,
}
impl ArtistTask {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Shape => "shape",
            Self::Pieces => "pieces",
            Self::Ink => "ink",
            Self::Repair => "repair",
            Self::Export => "export",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Shape => "Shape a piece",
            Self::Pieces => "Fix piece outlines",
            Self::Ink => "Draw lines",
            Self::Repair => "Repair artwork",
            Self::Export => "Export maps",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CanvasAction {
    RepairArea,
    RepairSource,
    OverlapArea,
}
impl CanvasAction {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::RepairArea => "repair_area",
            Self::RepairSource => "repair_source",
            Self::OverlapArea => "overlap_area",
        }
    }
}
#[derive(Default)]
pub(super) struct ArtistState {
    pub task: ArtistTask,
    pub action: Option<CanvasAction>,
    start: Option<[f32; 2]>,
    pub(super) binding: Option<(Option<u64>, u64)>,
    pub target_ready: bool,
    pub source_ready: bool,
    pub overlap_rect: Option<[u32; 4]>,
}
impl ArtistState {
    pub(super) fn invalidate(&mut self) {
        let task = self.task;
        *self = Self {
            task,
            ..Default::default()
        };
    }
}
/// Convert a drag, in either direction, to a nonempty exclusive pixel rectangle.
fn drag_box(a: [f32; 2], b: [f32; 2], size: [usize; 2]) -> Option<[u32; 4]> {
    if size.contains(&0) || a.iter().chain(b.iter()).any(|v| !v.is_finite()) {
        return None;
    }
    let x = a[0].min(b[0]).floor().clamp(0., size[0] as f32 - 1.) as u32;
    let y = a[1].min(b[1]).floor().clamp(0., size[1] as f32 - 1.) as u32;
    let r = (a[0].max(b[0]).floor() + 1.).clamp(x as f32 + 1., size[0] as f32) as u32;
    let d = (a[1].max(b[1]).floor() + 1.).clamp(y as f32 + 1., size[1] as f32) as u32;
    Some([x, y, r, d])
}
fn piece_name(graph: &PatternGraph, id: u32) -> String {
    graph
        .regions
        .iter()
        .find(|r| r.id == id)
        .map_or_else(|| "Select a piece".into(), |r| r.name.clone())
}
fn piece_picker(
    ui: &mut egui::Ui,
    graph: &PatternGraph,
    id: &mut u32,
    key: &str,
    regions: &mut std::collections::BTreeMap<String, Rect>,
) -> egui::Response {
    egui::ComboBox::from_id_salt(key)
        .selected_text(piece_name(graph, *id))
        .show_ui(ui, |ui| {
            for r in &graph.regions {
                let response = ui.selectable_value(id, r.id, &r.name);
                regions.insert(
                    format!("reconstruction-{key}-option-{}", r.id),
                    response.rect,
                );
            }
        })
        .response
}
fn slider(
    ui: &mut egui::Ui,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    label: &str,
) -> egui::Response {
    ui.add(
        egui::Slider::new(v, range)
            .clamping(egui::SliderClamping::Edits)
            .text(label),
    )
}
fn parse_clearance_percent(text: &str) -> Option<f64> {
    text.trim()
        .trim_end_matches('%')
        .trim()
        .parse::<f64>()
        .ok()
        .map(|v| v / 100.)
}
impl Workbench {
    pub(super) fn reconstruction_artist_header(&mut self, ui: &mut egui::Ui) {
        let top = ui.cursor().min;
        ui.horizontal_wrapped(|ui| {
            let r = ui.selectable_label(
                self.reconstruction_ui.advanced_open,
                if self.reconstruction_ui.advanced_open {
                    "- Advanced"
                } else {
                    "+ Advanced"
                },
            );
            self.workspace
                .regions
                .insert("reconstruction-advanced".into(), r.rect);
            if r.clicked() {
                self.reconstruction_ui.advanced_open = !self.reconstruction_ui.advanced_open;
                self.reconstruction_ui.artist.action = None;
                self.reconstruction_ui.stroke.clear();
                self.reconstruction_ui.tool = Tool::Pick;
                if !self.reconstruction_ui.advanced_open {
                    self.artist_shape_view();
                }
            }
            if self.reconstruction_ui.advanced_open {
                for task in [
                    ArtistTask::Shape,
                    ArtistTask::Pieces,
                    ArtistTask::Ink,
                    ArtistTask::Repair,
                    ArtistTask::Export,
                ] {
                    let r = ui
                        .selectable_label(self.reconstruction_ui.artist.task == task, task.label());
                    self.workspace
                        .regions
                        .insert(format!("reconstruction-task-{}", task.key()), r.rect);
                    if r.clicked() {
                        self.reconstruction_ui.artist.task = task;
                        self.reconstruction_ui.artist.action = None;
                        self.reconstruction_ui.stroke.clear();
                        self.reconstruction_ui.tool = Tool::Pick;
                        if task == ArtistTask::Shape {
                            self.artist_shape_view();
                        }
                        if matches!(
                            task,
                            ArtistTask::Pieces | ArtistTask::Repair | ArtistTask::Ink
                        ) {
                            self.artist_canvas_view();
                            if task == ArtistTask::Ink {
                                self.reconstruction_ui.view = Channel::Ink;
                            }
                        }
                    }
                }
            }
        });
        if !self.reconstruction_ui.advanced_open {
            return;
        }
        self.surface_edit_actions(ui);
        if self.reconstruction_status.state == "running" {
            let r = ui.button("Cancel update");
            self.workspace
                .regions
                .insert("reconstruction-cancel".into(), r.rect);
            if r.clicked() {
                self.cancel_reconstruction();
            }
        }
        ui.separator();
        self.workspace.regions.insert(
            "reconstruction-pinned-header".into(),
            Rect::from_min_max(top, Pos2::new(ui.max_rect().right(), ui.cursor().min.y)),
        );
    }
    pub(super) fn reconstruction_artist_properties(&mut self, ui: &mut egui::Ui) {
        self.workspace.regions.insert(
            "reconstruction-task-body".into(),
            ui.available_rect_before_wrap().intersect(ui.clip_rect()),
        );
        match self.reconstruction_ui.artist.task {
            ArtistTask::Shape => {
                ui.heading("Shape a piece");
                let r = ui.button("Select piece on canvas");
                self.workspace
                    .regions
                    .insert("reconstruction-select-piece".into(), r.rect);
                if r.clicked() {
                    self.artist_canvas_view();
                    self.reconstruction_ui.tool = Tool::Pick;
                }
                self.surface_advanced_properties(ui);
            }
            ArtistTask::Pieces => self.artist_pieces(ui),
            ArtistTask::Ink => self.artist_ink(ui),
            ArtistTask::Repair => self.artist_repairs(ui),
            ArtistTask::Export => self.artist_export(ui),
        }
        ui.separator();
        let r = ui.collapsing("Inspect result", |ui| self.artist_views(ui));
        self.workspace.regions.insert(
            "reconstruction-inspect-result".into(),
            r.header_response.rect,
        );
    }
    pub(super) fn artist_shape_view(&mut self) {
        self.reconstruction_ui.view = Channel::Clay;
        self.workspace.mode = ViewMode::Split;
        self.workspace.preview.shape = Shape::Relief;
        self.workspace.preview.unlit = false;
        self.workspace.target = Target::Layer;
        self.workspace.channel = None;
        self.selected_output = true;
        self.refresh_texture = true;
    }
    fn artist_canvas_view(&mut self) {
        self.workspace.target = Target::Layer;
        self.selected_output = true;
        self.workspace.mode = ViewMode::Texture;
        self.workspace.channel = None;
        self.repeat = 1;
        self.reconstruction_ui.view = Channel::Colour;
        self.refresh_texture = true;
    }
    fn artist_views(&mut self, ui: &mut egui::Ui) {
        let r = ui.checkbox(&mut self.reconstruction_ui.active, "Show reconstruction");
        self.workspace
            .regions
            .insert("reconstruction-preview-toggle".into(), r.rect);
        ui.horizontal_wrapped(|ui| {
            for ch in Channel::ALL {
                let r = ui.selectable_label(self.reconstruction_ui.view == ch, ch.label());
                self.workspace.regions.insert(
                    format!(
                        "reconstruction-channel-{}",
                        format!("{ch:?}").to_lowercase()
                    ),
                    r.rect,
                );
                if r.clicked() {
                    self.reconstruction_ui.view = ch;
                    self.workspace.channel = None;
                    if ch == Channel::Clay {
                        self.workspace.mode = ViewMode::Split;
                        self.workspace.preview.shape = Shape::Relief;
                        self.workspace.preview.unlit = false;
                    }
                }
            }
        });
        let r = ui.button("Compare original");
        self.workspace
            .regions
            .insert("reconstruction-compare".into(), r.rect);
        if r.clicked() {
            self.workspace.mode = ViewMode::Compare;
            self.workspace.target = Target::Original;
            self.refresh_texture = true;
        }
        let r = ui.button("Edit result");
        self.workspace
            .regions
            .insert("reconstruction-edit-result".into(), r.rect);
        if r.clicked() {
            self.artist_canvas_view();
        }
    }
    fn load_artist_group(&mut self, graph: &PatternGraph, default: &RegionModifier) {
        if let Some(g) = graph
            .groups
            .iter()
            .find(|g| g.id == self.reconstruction_ui.group_id)
        {
            let modifier = g.modifier.clone().unwrap_or_else(|| default.clone());
            self.reconstruction_ui.group_name = g.name.clone();
            self.reconstruction_ui.group_modifier = modifier.clone();
            self.reconstruction_ui.group_base = Some((g.clone(), modifier));
        } else {
            self.reconstruction_ui.group_id = 0;
            self.reconstruction_ui.group_name = "New group".into();
            self.reconstruction_ui.group_modifier = default.clone();
            self.reconstruction_ui.group_base = None;
        }
    }
    pub(super) fn reconcile_artist_group(&mut self) {
        if self.reconstruction_ui.group_id == 0 {
            self.reconstruction_ui.group_base = None;
            return;
        }
        if let Some(b) = self.session.document.reconstruction.clone() {
            let current = b
                .graph
                .groups
                .iter()
                .find(|g| g.id == self.reconstruction_ui.group_id)
                .map(|g| {
                    (
                        g.clone(),
                        g.modifier
                            .clone()
                            .unwrap_or_else(|| b.settings.modifier.clone()),
                    )
                });
            if current != self.reconstruction_ui.group_base {
                self.load_artist_group(&b.graph, &b.settings.modifier);
            }
        } else {
            self.reconstruction_ui.group_id = 0;
            self.reconstruction_ui.group_name = "New group".into();
            self.reconstruction_ui.group_modifier = Default::default();
            self.reconstruction_ui.group_base = None;
        }
    }
    fn save_artist_group(&mut self) {
        let Some(next) = self
            .session
            .document
            .reconstruction
            .as_ref()
            .map(|b| b.graph.next_id)
        else {
            return;
        };
        let mut action = json!({"type":"group","name":self.reconstruction_ui.group_name,"modifier":self.reconstruction_ui.group_modifier});
        if self.reconstruction_ui.group_id > 0 {
            action["id"] = json!(self.reconstruction_ui.group_id);
        }
        let result = self.edit_reconstruction(action);
        if result.is_ok() && self.reconstruction_ui.group_id == 0 {
            self.reconstruction_ui.group_id = next;
        }
        self.reconstruction_result(result);
    }
    fn artist_pieces(&mut self, ui: &mut egui::Ui) {
        ui.heading("Fix piece outlines");
        ui.label("Select a piece, then paint its outline or cut it into separate pieces. Changes commit when you release the mouse.");
        ui.horizontal_wrapped(|ui| {
            for (tool, label) in [
                (Tool::Pick, "Select"),
                (Tool::Paint, "Paint piece"),
                (Tool::Split, "Cut piece"),
                (Tool::Seed, "Piece centre hint"),
                (Tool::BoundaryGuide, "Seam hint"),
            ] {
                let r = ui.selectable_label(self.reconstruction_ui.tool == tool, label);
                self.workspace.regions.insert(
                    format!("reconstruction-tool-{}", format!("{tool:?}").to_lowercase()),
                    r.rect,
                );
                if r.clicked() {
                    self.artist_canvas_view();
                    self.reconstruction_ui.tool = tool;
                    self.reconstruction_ui.artist.action = None;
                }
            }
        });
        slider(
            ui,
            &mut self.reconstruction_ui.brush_radius,
            1.0..=128.,
            "Brush radius (px)",
        );
        ui.checkbox(&mut self.reconstruction_ui.overlay, "Show piece colours");
        ui.small(match self.reconstruction_ui.tool {Tool::Pick=>"Click a piece to select it. Right drag pans; wheel zooms.",Tool::Paint=>"Drag to give pixels to the selected piece. Locked pieces are preserved.",Tool::Split=>"Drag across the selected piece to cut a new piece from it.",Tool::Seed=>"Click inside a piece to hint its centre. Use Find pieces to apply hints; this replaces the current outline analysis.",Tool::BoundaryGuide=>"Drag along a seam to guide the next Find pieces analysis."});
        let editable = self.artist_canvas_ready();
        if !editable {
            ui.colored_label(Color32::YELLOW,"Apply changes or Revert, then wait for generation before editing pieces or groups.");
        }
        ui.add_enabled_ui(editable,|ui|{
        if let Some(branch)=self.session.document.reconstruction.clone() {
            let graph=&branch.graph;
            let r=piece_picker(ui,graph,&mut self.reconstruction_ui.selected_id,"piece",&mut self.workspace.regions);self.workspace.regions.insert("reconstruction-piece-picker".into(),r.rect);
            let id=self.reconstruction_ui.selected_id;
            if self.reconstruction_ui.region_draft.as_ref().is_none_or(|r|r.id!=id){self.reconstruction_ui.region_draft=graph.regions.iter().find(|r|r.id==id).cloned();}
            let mut action=None;
            if let Some(region)=&mut self.reconstruction_ui.region_draft {
                let r=ui.text_edit_singleline(&mut region.name);self.workspace.regions.insert("reconstruction-piece-name".into(),r.rect);
                ui.checkbox(&mut region.locked,"Protect this piece from painting");
                let role_label=|role|match role {RegionRole::Structural=>"Raised piece",RegionRole::Appearance=>"Painted detail only",RegionRole::Unknown=>"Undecided"};
                egui::ComboBox::from_id_salt("region-role").selected_text(role_label(region.role)).show_ui(ui,|ui|{for role in [RegionRole::Structural,RegionRole::Appearance,RegionRole::Unknown]{let r=ui.selectable_value(&mut region.role,role,role_label(role));self.workspace.regions.insert(format!("reconstruction-role-{}",format!("{role:?}").to_lowercase()),r.rect);}});
                let name=region.group.and_then(|id|graph.groups.iter().find(|g|g.id==id)).map_or("No group",|g|g.name.as_str());
                let r=egui::ComboBox::from_id_salt("region-group").selected_text(name).show_ui(ui,|ui|{ui.selectable_value(&mut region.group,None,"No group");for g in &graph.groups{let r=ui.selectable_value(&mut region.group,Some(g.id),&g.name);self.workspace.regions.insert(format!("reconstruction-piece-group-{}",g.id),r.rect);}}).response;self.workspace.regions.insert("reconstruction-piece-group".into(),r.rect);
                ui.collapsing("Piece line emphasis",|ui|{let mut on=region.modifier.is_some();if ui.checkbox(&mut on,"Custom line emphasis").changed(){region.modifier=if on {Some(effective_modifier(region,graph,&branch.settings).clone())}else{None};}if let Some(m)=&mut region.modifier {slider(ui,&mut m.line_weight,0.0..=4.,"Line emphasis");}});
                let r=ui.button("Apply piece");self.workspace.regions.insert("reconstruction-apply-piece".into(),r.rect);
                if r.clicked(){action=Some(json!({"type":"region","id":region.id,"name":region.name,"role":region.role,"group":region.group,"locked":region.locked,"modifier":region.modifier}));}
            }else{ui.small("Select a piece on the canvas or from the list above.");}
            if let Some(action)=action{let result=self.edit_reconstruction(action);self.reconstruction_result(result);}
            ui.collapsing("Join pieces",|ui|{
                if ui.button("Include selected piece").clicked() && graph.regions.iter().any(|r|r.id==id){self.reconstruction_ui.merge_ids.insert(id);}
                let names=self.reconstruction_ui.merge_ids.iter().map(|id|piece_name(graph,*id)).collect::<Vec<_>>().join(", ");ui.label(format!("Included: {names}"));
                if ui.button("Clear included pieces").clicked(){self.reconstruction_ui.merge_ids.clear();}
                if ui.add_enabled(self.reconstruction_ui.merge_ids.len()>1,egui::Button::new(format!("Join into {}",piece_name(graph,id)))).clicked(){let result=self.edit_reconstruction(json!({"type":"merge","ids":self.reconstruction_ui.merge_ids,"target":id}));self.reconstruction_result(result);}
            });
            let manage=ui.collapsing("Manage groups",|ui|{
                let old=self.reconstruction_ui.group_id;
                let label=graph.groups.iter().find(|g|g.id==old).map_or("New group",|g|g.name.as_str());
                let r=egui::ComboBox::from_id_salt("artist-group").selected_text(label).show_ui(ui,|ui|{ui.selectable_value(&mut self.reconstruction_ui.group_id,0,"New group");for g in &graph.groups{ui.selectable_value(&mut self.reconstruction_ui.group_id,g.id,&g.name);}}).response;self.workspace.regions.insert("reconstruction-group-picker".into(),r.rect);
                if old!=self.reconstruction_ui.group_id {self.load_artist_group(graph,&branch.settings.modifier);}

                let r=ui.text_edit_singleline(&mut self.reconstruction_ui.group_name);self.workspace.regions.insert("reconstruction-group-name".into(),r.rect);
                slider(ui,&mut self.reconstruction_ui.group_modifier.line_weight,0.0..=4.,"Group line emphasis");
                let r=ui.button("Save group");self.workspace.regions.insert("reconstruction-group-save".into(),r.rect);if r.clicked(){self.save_artist_group();}
            });
            self.workspace.regions.insert("reconstruction-manage-groups".into(),manage.header_response.rect);
        }else {ui.label("Find pieces first, then select and refine their outlines.");}
        });
        ui.separator();
        let r = ui.button("Find pieces / apply hints");
        self.workspace
            .regions
            .insert("reconstruction-analyse".into(), r.rect);
        if r.clicked() {
            let result =
                self.start_reconstruction_analysis(self.reconstruction_ui.settings.clone());
            self.reconstruction_result(result);
        }
        ui.small(
            "Finding pieces again replaces the current piece analysis. Use Undo to restore it.",
        );
        self.artist_analysis(ui);
    }
    fn artist_ink(&mut self, ui: &mut egui::Ui) {
        ui.heading("Draw lines");
        ui.label("Generate ink along piece edges, relief and painted details. Apply, then inspect Colour + ink.");
        let s = &mut self.reconstruction_ui.settings.lines;
        let old = s.preset;
        let name = |p| match p {
            LinePreset::StructuralInk => "Clean piece outlines",
            LinePreset::DetailedInk => "Outlines and detail",
            LinePreset::SoftSketch => "Soft sketch",
        };
        let r = egui::ComboBox::from_id_salt("reconstruction-line-preset")
            .selected_text(name(old))
            .show_ui(ui, |ui| {
                for p in [
                    LinePreset::StructuralInk,
                    LinePreset::DetailedInk,
                    LinePreset::SoftSketch,
                ] {
                    let r = ui.selectable_value(&mut s.preset, p, name(p));
                    self.workspace.regions.insert(
                        format!(
                            "reconstruction-ink-preset-{}",
                            format!("{p:?}").to_lowercase()
                        ),
                        r.rect,
                    );
                }
            })
            .response;
        self.workspace
            .regions
            .insert("reconstruction-ink-preset".into(), r.rect);
        if old != s.preset {
            *s = LineSettings::preset(s.preset);
        }
        let r = slider(ui, &mut s.width, 0.0..=16., "Stroke width (px)");
        self.workspace
            .regions
            .insert("reconstruction-ink-width".into(), r.rect);
        let r = slider(ui, &mut s.opacity, 0.0..=1., "Ink opacity");
        self.workspace
            .regions
            .insert("reconstruction-ink-opacity".into(), r.rect);
        let mut colour = s.colour;
        if ui.color_edit_button_rgb(&mut colour).changed() {
            s.colour = colour;
        }
        ui.collapsing("Line sources and sensitivity",|ui|{
            for (name,v) in [("Piece edges",&mut s.boundaries),("Relief changes",&mut s.height),("Surface turns",&mut s.normal),("Outward ridges",&mut s.convex),("Inward grooves",&mut s.concave),("Painted image detail",&mut s.painted)]{slider(ui,v,0.0..=2.,name);}
            slider(ui,&mut s.threshold,0.0..=1.,"Edge cutoff (higher = fewer lines)");slider(ui,&mut s.detail,0.0..=2.,"Detail scale for image lines").on_hover_text("Changes image-detail sampling and the blend between each line source and a one-pixel offset. Larger values are not a general detail-strength control.");
            ui.checkbox(&mut s.retain_features,"Export separate line-source masks");
        });
        let r = ui.button("Apply line settings");
        self.workspace
            .regions
            .insert("reconstruction-apply-settings".into(), r.rect);
        if r.clicked() {
            let result =
                self.update_reconstruction_settings(self.reconstruction_ui.settings.clone());
            self.reconstruction_result(result);
        }
        let r = ui.button("View colour + ink");
        self.workspace
            .regions
            .insert("reconstruction-view-ink".into(), r.rect);
        if r.clicked() {
            self.artist_canvas_view();
            self.reconstruction_ui.view = Channel::Ink;
        }
    }
    pub(super) fn artist_canvas_ready(&self) -> bool {
        self.reconstruction_ui.active
            && self
                .session
                .document
                .layers
                .iter()
                .any(|l| Some(l.id) == self.reconstruction_layer && l.enabled)
            && self
                .session
                .document
                .reconstruction
                .as_ref()
                .is_some_and(|b| {
                    b.stack_hash == self.reconstruction_binding(&b.settings)
                        && b.settings == self.reconstruction_ui.settings
                })
            && self.reconstruction_status.state != "stale"
            && self.reconstruction_status.state != "running"
            && self.surface_live_preview().is_none()
    }
    fn artist_arm(&mut self, action: CanvasAction) {
        if action == CanvasAction::RepairSource && !self.artist_target_valid() {
            self.reconstruction_ui.artist.action = None;
            self.workspace.notice =
                "Choose a nonempty repair area inside the image before picking a source patch."
                    .into();
            return;
        }

        self.artist_canvas_view();
        self.reconstruction_ui.tool = Tool::Pick;
        self.reconstruction_ui.artist.action = Some(action);
        self.reconstruction_ui.artist.start = None;
        self.reconstruction_ui.artist.binding =
            Some((self.reconstruction_layer, self.session.revision));
    }
    fn artist_target_valid(&self) -> bool {
        let Some(b) = &self.session.document.reconstruction else {
            return false;
        };
        let r = self.reconstruction_ui.repair_rect;
        r[0] < r[2]
            && r[1] < r[3]
            && r[2] as usize <= b.graph.width
            && r[3] as usize <= b.graph.height
    }
    fn artist_repair_bounds_valid(&self) -> bool {
        let Some(b) = &self.session.document.reconstruction else {
            return false;
        };
        let r = self.reconstruction_ui.repair_rect;
        let o = self.reconstruction_ui.repair_offset;
        let valid = r[0] < r[2]
            && r[1] < r[3]
            && r[2] as usize <= b.graph.width
            && r[3] as usize <= b.graph.height;
        valid
            && (b.graph.periodic
                || (r[0] as i64 + o[0] as i64 >= 0
                    && r[1] as i64 + o[1] as i64 >= 0
                    && r[2] as i64 + o[0] as i64 <= b.graph.width as i64
                    && r[3] as i64 + o[1] as i64 <= b.graph.height as i64))
    }
    fn artist_repairs(&mut self, ui: &mut egui::Ui) {
        ui.heading("Repair artwork");
        ui.label("Borrow a clean patch of the original artwork, or set which piece crosses in front. Each Apply is one undoable change.");
        let ready = self.artist_canvas_ready();
        if !ready {
            ui.colored_label(Color32::YELLOW,"Use Apply changes or Revert first, then wait for generation. Canvas edits need this layer's saved, full-size result.");
        }
        ui.strong("Copy a source patch");
        ui.small("1. Drag the orange target area. 2. Click the centre of a clean source patch. 3. Apply repair. Source pixels are preserved.");
        if self
            .session
            .document
            .reconstruction
            .as_ref()
            .is_some_and(|b| b.graph.periodic)
        {
            ui.small("Source patches wrap across texture edges.");
        } else {
            ui.small("Keep the entire source patch inside this non-wrapping image.");
        }
        ui.horizontal_wrapped(|ui| {
            let r = ui.add_enabled(ready, egui::Button::new("Choose repair area"));
            self.workspace
                .regions
                .insert("reconstruction-repair-area".into(), r.rect);
            if r.clicked() {
                self.artist_arm(CanvasAction::RepairArea);
            }
            let r = ui.add_enabled(
                ready && self.reconstruction_ui.artist.target_ready && self.artist_target_valid(),
                egui::Button::new("Choose source patch"),
            );
            self.workspace
                .regions
                .insert("reconstruction-repair-source".into(), r.rect);
            if r.clicked() {
                self.artist_arm(CanvasAction::RepairSource);
            }
        });
        if self.reconstruction_ui.artist.target_ready && !self.artist_target_valid() {
            ui.colored_label(Color32::YELLOW,"Repair area must have positive width and height and stay inside the image. Choose the area again or correct Exact placement.");
        }
        if self.reconstruction_ui.artist.source_ready && !self.artist_repair_bounds_valid() {
            ui.colored_label(Color32::YELLOW,"The patch is outside the image. Choose a smaller area or a source centre farther from the edge.");
        }
        ui.checkbox(
            &mut self.reconstruction_ui.repair_selected,
            "Repair only the selected piece",
        );
        if let Some(branch) = &self.session.document.reconstruction {
            ui.small(format!(
                "Selected: {}",
                piece_name(&branch.graph, self.reconstruction_ui.selected_id)
            ));
        }
        let r = ui.add_enabled(
            ready
                && self.artist_repair_bounds_valid()
                && self.reconstruction_ui.artist.target_ready
                && self.reconstruction_ui.artist.source_ready,
            egui::Button::new("Apply repair"),
        );
        self.workspace
            .regions
            .insert("reconstruction-repair-apply".into(), r.rect);
        if r.clicked() {
            let repair = Repair {
                rect: self.reconstruction_ui.repair_rect,
                offset: self.reconstruction_ui.repair_offset,
                region: self
                    .reconstruction_ui
                    .repair_selected
                    .then_some(self.reconstruction_ui.selected_id),
            };
            let result = self.add_reconstruction_repair(repair);
            self.reconstruction_result(result);
            self.reconstruction_ui.artist.action = None;
        }
        ui.separator();
        ui.strong("Set a crossing");
        ui.small("Choose the front and back pieces, then drag the crossing area. A piece cannot cross itself.");
        if let Some(branch) = self.session.document.reconstruction.clone() {
            let g = &branch.graph;
            ui.label("Front piece");
            let r = piece_picker(
                ui,
                g,
                &mut self.reconstruction_ui.overlap_upper,
                "overlap-front",
                &mut self.workspace.regions,
            );
            self.workspace
                .regions
                .insert("reconstruction-overlap-front".into(), r.rect);
            let r = ui.button("Use selected as front");
            self.workspace
                .regions
                .insert("reconstruction-overlap-use-front".into(), r.rect);
            if r.clicked() {
                self.reconstruction_ui.overlap_upper = self.reconstruction_ui.selected_id;
            }
            ui.label("Back piece");
            let r = piece_picker(
                ui,
                g,
                &mut self.reconstruction_ui.overlap_lower,
                "overlap-back",
                &mut self.workspace.regions,
            );
            self.workspace
                .regions
                .insert("reconstruction-overlap-back".into(), r.rect);
            let r = ui.button("Use selected as back");
            self.workspace
                .regions
                .insert("reconstruction-overlap-use-back".into(), r.rect);
            if r.clicked() {
                self.reconstruction_ui.overlap_lower = self.reconstruction_ui.selected_id;
            }
        }
        let r = ui.add_enabled(ready, egui::Button::new("Choose crossing area"));
        self.workspace
            .regions
            .insert("reconstruction-overlap-area".into(), r.rect);
        if r.clicked() {
            self.artist_arm(CanvasAction::OverlapArea);
        }
        let shaped = self.reconstruction_ui.settings.surface.is_some();
        let control = egui::Slider::new(&mut self.reconstruction_ui.overlap_height, 0.0..=1.)
            .clamping(egui::SliderClamping::Edits);
        if shaped {
            ui.add(control.text("Front-piece clearance").custom_formatter(|v,_|format!("{:.1}%",v*100.)).custom_parser(parse_clearance_percent)).on_hover_text("Percentage of front-piece width, scaled by relief amount. For example, 5% raises the crossing by 0.05 times its width times relief amount.");
        } else {
            ui.add(control.text("Clearance (height units)"));
        }

        let r = ui.add_enabled(
            ready && self.reconstruction_ui.artist.overlap_rect.is_some(),
            egui::Button::new("Apply crossing"),
        );
        self.workspace
            .regions
            .insert("reconstruction-overlap-apply".into(), r.rect);
        if r.clicked() {
            let result=self.edit_reconstruction(json!({"type":"overlap","upper":self.reconstruction_ui.overlap_upper,"lower":self.reconstruction_ui.overlap_lower,"rect":self.reconstruction_ui.artist.overlap_rect,"height":self.reconstruction_ui.overlap_height}));
            self.reconstruction_result(result);
            self.reconstruction_ui.artist.action = None;
        }
        ui.collapsing("Exact placement", |ui| {
            ui.label("Repair area: left, top, right, bottom (exclusive)");
            let old = self.reconstruction_ui.repair_rect;
            for v in &mut self.reconstruction_ui.repair_rect {
                ui.add(egui::DragValue::new(v));
            }
            if old != self.reconstruction_ui.repair_rect {
                self.reconstruction_ui.artist.target_ready = true;
                self.reconstruction_ui.artist.source_ready = false;
                self.reconstruction_ui.artist.binding =
                    Some((self.reconstruction_layer, self.session.revision));
            }
            ui.label("Source offset: x, y");
            let old = self.reconstruction_ui.repair_offset;
            for v in &mut self.reconstruction_ui.repair_offset {
                ui.add(egui::DragValue::new(v));
            }
            if old != self.reconstruction_ui.repair_offset {
                self.reconstruction_ui.artist.source_ready = true;
            }
            if let Some(r) = &mut self.reconstruction_ui.artist.overlap_rect {
                ui.label("Crossing: left, top, right, bottom (exclusive)");
                for v in r {
                    ui.add(egui::DragValue::new(v));
                }
            }
        });
        if let Some(branch) = self.session.document.reconstruction.clone() {
            ui.small(format!(
                "{} source repairs. Use Undo to remove your last change.",
                branch.repairs.len()
            ));
            for (index, o) in branch.graph.overlaps.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "{} in front of {}",
                        piece_name(&branch.graph, o.upper),
                        piece_name(&branch.graph, o.lower)
                    ));
                    if ui
                        .add_enabled(ready, egui::Button::new("Remove crossing"))
                        .clicked()
                    {
                        let result = self
                            .edit_reconstruction(json!({"type":"remove_overlap","index":index}));
                        self.reconstruction_result(result);
                    }
                });
            }
        }
    }
    fn artist_export(&mut self, ui: &mut egui::Ui) {
        ui.heading("Export maps");
        ui.label("Save the accepted full-resolution material maps in a fresh folder. Unapplied previews are excluded.");
        egui::ComboBox::from_id_salt("reconstruction-normal-format")
            .selected_text(if self.reconstruction_ui.export_flip {
                "DirectX (normal green down)"
            } else {
                "OpenGL (normal green up)"
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut self.reconstruction_ui.export_flip,
                    false,
                    "OpenGL (normal green up)",
                );
                ui.selectable_value(
                    &mut self.reconstruction_ui.export_flip,
                    true,
                    "DirectX (normal green down)",
                );
            });
        ui.add(
            egui::DragValue::new(&mut self.reconstruction_ui.export_gutter)
                .range(0..=256)
                .prefix("Edge padding (px) "),
        );
        let r = ui.add_enabled(
            self.reconstruction_generated_active(),
            egui::Button::new("Export maps to new folder…"),
        );
        self.workspace
            .regions
            .insert("reconstruction-export-maps".into(), r.rect);
        if r.clicked()
            && let Some(parent) = self.default_export_dialog().pick_folder()
        {
            let path = parent.join(format!("material-{}", self.reconstruction_status.id));
            let result = self.export_reconstruction(
                path,
                self.reconstruction_ui.export_flip,
                self.reconstruction_ui.export_gutter,
            );
            self.reconstruction_result(result);
        }
        ui.small("Includes colour, height, normals, lines and editable reconstruction metadata. Existing files are preserved.");
        self.artist_sources(ui);
        ui.collapsing("Use map geometry", |ui| {
            let s = &mut self.reconstruction_ui.settings;
            if ui
                .checkbox(&mut s.imported_geometry, "Use these maps for geometry")
                .changed()
            {
                s.surface = if s.imported_geometry {
                    None
                } else {
                    Some(Default::default())
                };
            }
            slider(
                ui,
                &mut s.relief_scale,
                0.000001..=0.15,
                "Physical relief scale",
            );
        });
    }
    pub(super) fn reconstruction_artist_canvas(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        area: Rect,
        response: &egui::Response,
        graph: &PatternGraph,
    ) -> bool {
        let binding = (self.reconstruction_layer, self.session.revision);
        if self
            .reconstruction_ui
            .artist
            .binding
            .is_some_and(|b| b != binding)
            || !self.artist_canvas_ready()
        {
            self.reconstruction_ui.artist.action = None;
            self.reconstruction_ui.artist.start = None;
            self.reconstruction_ui.artist.binding = None;
            self.reconstruction_ui.artist.target_ready = false;
            self.reconstruction_ui.artist.source_ready = false;
            self.reconstruction_ui.artist.overlap_rect = None;
        }
        if !self.reconstruction_ui.advanced_open
            || self.reconstruction_ui.artist.task != ArtistTask::Repair
        {
            return false;
        }
        self.workspace
            .regions
            .insert("reconstruction-image".into(), rect);
        self.workspace
            .regions
            .insert("reconstruction-canvas".into(), area);
        let point = response
            .interact_pointer_pos()
            .filter(|p| {
                area.contains(*p)
                    && (rect.contains(*p) || self.reconstruction_ui.artist.start.is_some())
            })
            .map(|p| {
                [
                    ((p.x - rect.left()) / rect.width() * graph.width as f32)
                        .clamp(0., graph.width as f32 - 0.001),
                    ((p.y - rect.top()) / rect.height() * graph.height as f32)
                        .clamp(0., graph.height as f32 - 0.001),
                ]
            });
        if self.reconstruction_ui.artist.action == Some(CanvasAction::RepairSource)
            && !self.artist_target_valid()
        {
            self.reconstruction_ui.artist.action = None;
            self.reconstruction_ui.artist.source_ready = false;
            self.workspace.notice="Repair area is invalid. Choose an area inside the image before picking the source.".into();
        }
        let captured = self.reconstruction_ui.artist.action.is_some();
        if let Some(action) = self.reconstruction_ui.artist.action {
            let message = match action {
                CanvasAction::RepairArea => "Drag a box around the artwork to replace (orange).",
                CanvasAction::RepairSource => "Click the centre of a clean donor patch (blue).",
                CanvasAction::OverlapArea => "Drag a box around the crossing (orange).",
            };
            let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
            painter.text(
                area.left_top() + egui::vec2(10., 10.),
                egui::Align2::LEFT_TOP,
                message,
                egui::FontId::proportional(14.),
                Color32::WHITE,
            );
            if action == CanvasAction::RepairSource {
                if response.clicked_by(egui::PointerButton::Primary)
                    && let Some(p) = point
                {
                    let target = self.reconstruction_ui.repair_rect;
                    self.reconstruction_ui.repair_offset = [
                        p[0].floor() as i32
                            - ((target[2].saturating_sub(target[0])) / 2) as i32
                            - target[0] as i32,
                        p[1].floor() as i32
                            - ((target[3].saturating_sub(target[1])) / 2) as i32
                            - target[1] as i32,
                    ];
                    self.reconstruction_ui.artist.source_ready = true;
                    self.reconstruction_ui.artist.action = None;
                }
            } else {
                if response.drag_started_by(egui::PointerButton::Primary)
                    && self.reconstruction_ui.artist.start.is_none()
                {
                    self.reconstruction_ui.artist.start = ui
                        .input(|i| i.pointer.press_origin())
                        .filter(|p| rect.contains(*p) && area.contains(*p))
                        .map(|p| {
                            [
                                (p.x - rect.left()) / rect.width() * graph.width as f32,
                                (p.y - rect.top()) / rect.height() * graph.height as f32,
                            ]
                        });
                }
                if ui.input(|i| i.pointer.primary_down())
                    && response.is_pointer_button_down_on()
                    && self.reconstruction_ui.artist.start.is_none()
                {
                    self.reconstruction_ui.artist.start = point;
                }
                if let (Some(a), Some(b)) = (self.reconstruction_ui.artist.start, point)
                    && let Some(r) = drag_box(a, b, [graph.width, graph.height])
                {
                    if action == CanvasAction::RepairArea {
                        self.reconstruction_ui.repair_rect = r;
                        self.reconstruction_ui.artist.target_ready = true;
                        self.reconstruction_ui.artist.source_ready = false;
                    } else {
                        self.reconstruction_ui.artist.overlap_rect = Some(r);
                    }
                }
                if !ui.input(|i| i.pointer.primary_down())
                    && self.reconstruction_ui.artist.start.take().is_some()
                {
                    self.reconstruction_ui.artist.action = None;
                }
            }
        }
        let painter = ui
            .painter()
            .with_clip_rect(area.intersect(rect).intersect(ui.clip_rect()));
        let draw = |r: [f32; 4], c: Color32| {
            let to = |x: f32, y: f32| {
                Pos2::new(
                    rect.left() + x / graph.width as f32 * rect.width(),
                    rect.top() + y / graph.height as f32 * rect.height(),
                )
            };
            painter.rect_stroke(
                Rect::from_min_max(to(r[0], r[1]), to(r[2], r[3])),
                0.,
                egui::Stroke::new(2_f32, c),
                egui::StrokeKind::Inside,
            );
        };
        if self.reconstruction_ui.artist.target_ready {
            let r = self.reconstruction_ui.repair_rect;
            draw(r.map(|v| v as f32), Color32::from_rgb(255, 160, 45));
            if self.reconstruction_ui.artist.source_ready {
                let o = self.reconstruction_ui.repair_offset;
                let mut x = r[0] as i64 + o[0] as i64;
                let mut y = r[1] as i64 + o[1] as i64;
                if graph.periodic {
                    x = x.rem_euclid(graph.width as i64);
                    y = y.rem_euclid(graph.height as i64);
                }
                let dxs = if graph.periodic {
                    vec![-(graph.width as f32), 0.]
                } else {
                    vec![0.]
                };
                let dys = if graph.periodic {
                    vec![-(graph.height as f32), 0.]
                } else {
                    vec![0.]
                };
                for dx in dxs {
                    for dy in &dys {
                        draw(
                            [
                                x as f32 + dx,
                                y as f32 + dy,
                                x as f32 + dx + r[2].saturating_sub(r[0]) as f32,
                                y as f32 + dy + r[3].saturating_sub(r[1]) as f32,
                            ],
                            Color32::from_rgb(70, 170, 255),
                        );
                    }
                }
            }
        }
        if let Some(r) = self.reconstruction_ui.artist.overlap_rect {
            draw(r.map(|v| v as f32), Color32::from_rgb(255, 160, 45));
        }
        captured || self.reconstruction_ui.artist.start.is_some()
    }

    fn artist_sources(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Use existing maps", |ui| {
            ui.small("Height and normal inputs belong to this layer and match its input frame.");
            if let Some(input) = self.reconstruction_layer_input() {
                ui.small(format!(
                    "Layer input: {} × {} pixels",
                    input.width, input.height
                ));
            }
            for slot in [MapSlot::Height, MapSlot::Normal] {
                let asset = self
                    .reconstruction_layer
                    .and_then(|id| self.session.document.reconstruction_sources(id))
                    .and_then(|sources| sources.maps.get(&slot))
                    .cloned();
                ui.horizontal(|ui| {
                    ui.label(slot.label());
                    ui.small(asset.as_ref().map_or("None", |asset| asset.name.as_str()));
                    let response = ui.button("Import…");
                    self.workspace.regions.insert(
                        format!("reconstruction-import-{}", slot.label().to_lowercase()),
                        response.rect,
                    );
                    if response.clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("Geometry map", &["png", "tif", "tiff", "exr"])
                            .pick_file()
                    {
                        let result = self.import_reconstruction_map(slot, path);
                        self.reconstruction_result(result);
                    }
                    if ui
                        .add_enabled(asset.is_some(), egui::Button::new("Remove"))
                        .clicked()
                    {
                        let result = self.remove_reconstruction_map(slot);
                        self.reconstruction_result(result);
                    }
                });
            }
        });
    }
    fn artist_analysis(&mut self, ui: &mut egui::Ui) {
        let disclosure=ui.collapsing("Find outlines options", |ui| {
            let s = &mut self.reconstruction_ui.settings.analysis;
            egui::ComboBox::from_id_salt("reconstruction-family")
                .selected_text(format!("{:?}", s.family))
                .show_ui(ui, |ui| {
                    for family in [
                        MaterialFamily::Auto,
                        MaterialFamily::Roof,
                        MaterialFamily::Masonry,
                        MaterialFamily::Weave,
                        MaterialFamily::Wood,
                        MaterialFamily::Continuous,
                    ] {
                        ui.selectable_value(&mut s.family, family, format!("{family:?}"));
                    }
                });
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut s.periodic, "Wrap across texture edges");
                ui.add(
                    egui::Slider::new(&mut s.edge_threshold, 0.01..=1.).clamping(egui::SliderClamping::Edits).text("Seam cutoff"),
                );
                ui.add(
                    egui::DragValue::new(&mut s.min_region_area)
                        .range(1..=100000).clamp_existing_to_range(false)
                        .prefix("Ignore tiny pieces (square px) "),
                );
            });
            ui.horizontal(|ui| {
                for (name, value) in [
                    ("Estimated columns", &mut s.expected_columns),
                    ("Estimated rows", &mut s.expected_rows),
                ] {
                    let mut enabled = value.is_some();
                    if ui.checkbox(&mut enabled, name).changed() {
                        *value = if enabled { Some(4) } else { None };
                    }
                    if let Some(n) = value {
                        ui.add(egui::DragValue::new(n).range(1..=256).clamp_existing_to_range(false));
                    }
                }
            });
            ui.small("Higher seam cutoff ignores weaker seams. Column and row estimates guide analysis; leave them off for irregular pieces.");
            ui.label(format!(
                "{} seeds, {} boundary guides",
                s.seeds.len(),
                s.guides.len()
            ));
            if ui.button("Clear seeds and guides").clicked() {
                s.seeds.clear();
                s.guides.clear();
            }
            ui.collapsing("Technical details",|ui|{
            if let Some(b) = &self.session.document.reconstruction {
                ui.label(format!(
                    "Orientation {:.1}° · confidence {:.0}% · {} regions",
                    b.graph.evidence.orientation.to_degrees(),
                    b.graph.evidence.confidence * 100.,
                    b.graph.regions.len()
                ));
                for note in &b.graph.evidence.notes {
                    ui.small(note);
                }
            }
            });
        });
        self.workspace.regions.insert(
            "reconstruction-outlines-options".into(),
            disclosure.header_response.rect,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boxes_are_exclusive_reversible_and_bounded_in_non_square_frame() {
        assert_eq!(
            drag_box([10.8, 6.2], [3.1, 2.9], [32, 8]),
            Some([3, 2, 11, 7])
        );
        assert_eq!(
            drag_box([-2., -4.], [40., 20.], [32, 8]),
            Some([0, 0, 32, 8])
        );
        assert_eq!(
            drag_box([31., 7.], [31., 7.], [32, 8]),
            Some([31, 7, 32, 8])
        );
        assert_eq!(drag_box([f32::NAN, 0.], [1., 1.], [32, 8]), None);
        assert_eq!(drag_box([0., 0.], [1., 1.], [0, 8]), None);
    }
    fn fixture() -> (Workbench, egui::Context) {
        use std::sync::Arc;
        let mut app = Workbench::demo().unwrap();
        let ctx = egui::Context::default();
        let p = crate::pixels::Pixels::new(32, 16, 3, vec![0.5; 32 * 16 * 3]).unwrap();
        let input =
            crate::engine::import_source("Review fixture", None, &p.png().unwrap()).unwrap();
        app.document.source = Some(input.clone());
        app.document.layers.clear();
        let settings = ReconstructionSettings::default();
        let id = app
            .document
            .add(
                "Reconstruction",
                crate::document::Operation::Reconstruction {
                    settings: settings.clone(),
                    state: None,
                    sources: Default::default(),
                },
            )
            .unwrap();
        app.select_reconstruction_layer(id).unwrap();
        let graph = Arc::new(
            crate::reconstruction::analysis::analyze(&p, &settings.analysis, &|| false).unwrap(),
        );
        let b = Arc::new(ReconstructionBranch {
            enabled: true,
            input_hash: crate::reconstruction::input_hash(&p),
            stack_hash: app.reconstruction_binding(&settings),
            input,
            graph,
            settings,
            repairs: vec![],
            bundle: None,
        });
        app.document.set_reconstruction_state(id, Some(b)).unwrap();
        app.document.sync_reconstruction_alias(Some(id));
        app.sync_reconstruction_display(&ctx);
        app.reconstruction_ui.advanced_open = true;
        app.reconstruction_ui.artist.task = ArtistTask::Repair;
        app.artist_canvas_view();
        (app, ctx)
    }
    #[test]
    fn invalid_exact_target_cannot_arm_source_and_does_not_author() {
        let (mut app, _ctx) = fixture();
        let before = serde_json::to_value(&app.document).unwrap();
        for r in [
            [20, 12, 5, 6],
            [0, 0, 33, 16],
            [0, 4, 20, 4],
            [0, 0, u32::MAX, u32::MAX],
        ] {
            app.reconstruction_ui.repair_rect = r;
            app.reconstruction_ui.artist.target_ready = true;
            app.artist_arm(CanvasAction::RepairSource);
            assert_eq!(
                app.reconstruction_ui.artist.action, None,
                "Invalid exact area cannot arm donor picking"
            );
            assert_eq!(serde_json::to_value(&app.document).unwrap(), before);
        }
    }
    #[test]
    fn removed_selected_group_becomes_new_group_after_undo() {
        let (mut app, ctx) = fixture();
        app.edit_reconstruction(
            json!({"type":"group","name":"Created","modifier":RegionModifier::default()}),
        )
        .unwrap();
        let id = app.document.reconstruction.as_ref().unwrap().graph.groups[0].id;
        app.reconstruction_ui.group_id = id;
        app.reconstruction_ui.group_name = "Created".into();
        app.sync_reconstruction_display(&ctx);
        app.undo();
        app.sync_reconstruction_display(&ctx);
        assert_eq!(
            app.reconstruction_ui.group_id, 0,
            "Undo of creation must leave a usable New group editor"
        );
    }

    #[test]
    fn removed_group_can_be_saved_again_and_group_base_tracks_history_and_api() {
        let (mut app, ctx) = fixture();
        app.reconstruction_ui.group_name = "Created".into();
        app.save_artist_group();
        app.sync_reconstruction_display(&ctx);
        app.undo();
        app.sync_reconstruction_display(&ctx);
        app.save_artist_group();
        app.sync_reconstruction_display(&ctx);
        assert_eq!(
            app.document
                .reconstruction
                .as_ref()
                .unwrap()
                .graph
                .groups
                .len(),
            1
        );
        let id = app.reconstruction_ui.group_id;
        let original = app.reconstruction_ui.group_name.clone();
        app.reconstruction_ui.group_name = "Edited".into();
        app.reconstruction_ui.group_modifier.line_weight = 2.;
        app.save_artist_group();
        app.sync_reconstruction_display(&ctx);
        app.undo();
        app.sync_reconstruction_display(&ctx);
        assert_eq!(app.reconstruction_ui.group_name, original);
        assert_eq!(app.reconstruction_ui.group_modifier.line_weight, 1.);
        app.edit_reconstruction(
            json!({"type":"group","id":id,"name":"API accepted","modifier":{"line_weight":3.}}),
        )
        .unwrap();
        app.sync_reconstruction_display(&ctx);
        assert_eq!(app.reconstruction_ui.group_name, "API accepted");
        assert_eq!(app.reconstruction_ui.group_modifier.line_weight, 3.);
        app.reconstruction_ui.group_name = "Intentional pending draft".into();
        let region = app.document.reconstruction.as_ref().unwrap().graph.regions[0].id;
        app.edit_reconstruction(
            json!({"type":"region","id":region,"name":"Unrelated piece rename"}),
        )
        .unwrap();
        app.sync_reconstruction_display(&ctx);
        assert_eq!(
            app.reconstruction_ui.group_name, "Intentional pending draft",
            "Unrelated graph edits must preserve a draft with an unchanged accepted group base"
        );
    }
    #[test]
    fn malformed_exact_target_during_source_click_is_cancelled_and_recovers() {
        let (mut app, ctx) = fixture();
        let before = serde_json::to_value(&app.document).unwrap();
        let graph = app.document.reconstruction.as_ref().unwrap().graph.clone();
        for target in [[20, 12, 5, 6], [0, 0, 33, 16], [0, 0, u32::MAX, u32::MAX]] {
            app.reconstruction_ui.repair_rect = target;
            app.reconstruction_ui.artist.target_ready = true;
            app.reconstruction_ui.artist.action = Some(CanvasAction::RepairSource);
            app.reconstruction_ui.artist.binding = Some((app.reconstruction_layer, app.revision));
            for pressed in [true, false] {
                let pos = Pos2::new(40., 40.);
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(400., 240.))),
                        events: vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: Default::default(),
                            },
                        ],
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let (r, response) = ui.allocate_exact_size(
                                egui::vec2(320., 160.),
                                egui::Sense::click_and_drag(),
                            );
                            app.reconstruction_artist_canvas(ui, r, r, &response, &graph);
                        });
                    },
                );
            }
            assert_eq!(app.reconstruction_ui.artist.action, None);
            assert!(!app.reconstruction_ui.artist.source_ready);
            assert_eq!(serde_json::to_value(&app.document).unwrap(), before);
        }
        app.reconstruction_ui.repair_rect = [4, 4, 12, 10];
        app.artist_arm(CanvasAction::RepairSource);
        assert_eq!(
            app.reconstruction_ui.artist.action,
            Some(CanvasAction::RepairSource)
        );
        let b = std::sync::Arc::make_mut(app.document.reconstruction.as_mut().unwrap());
        std::sync::Arc::make_mut(&mut b.graph).periodic = false;
        app.reconstruction_ui.repair_offset = [-8, -8];
        assert!(!app.artist_repair_bounds_valid());
        app.reconstruction_ui.repair_offset = [1, 1];
        assert!(app.artist_repair_bounds_valid());
    }
    #[test]
    fn crossing_percent_text_round_trips_display_units() {
        for value in [0., 0.05, 0.135, 1.] {
            let displayed = format!("{:.1}%", value * 100.);
            assert!((parse_clearance_percent(&displayed).unwrap() - value).abs() < 1e-9);
        }
        assert_eq!(parse_clearance_percent("5"), Some(0.05));
        assert_eq!(parse_clearance_percent("not a number"), None);
    }

    #[test]
    fn group_without_override_refreshes_when_accepted_default_changes() {
        let (mut app, ctx) = fixture();
        app.edit_reconstruction(json!({"type":"group","name":"Uses defaults"}))
            .unwrap();
        app.reconstruction_ui.group_id =
            app.document.reconstruction.as_ref().unwrap().graph.groups[0].id;
        app.sync_reconstruction_display(&ctx);
        app.reconstruction_ui.group_name = "Draft name".into();
        let mut settings = app
            .document
            .reconstruction
            .as_ref()
            .unwrap()
            .settings
            .clone();
        settings.modifier.line_weight = 2.5;
        app.update_reconstruction_settings(settings).unwrap();
        app.sync_reconstruction_display(&ctx);
        assert_eq!(app.reconstruction_ui.group_name, "Uses defaults");
        assert_eq!(app.reconstruction_ui.group_modifier.line_weight, 2.5);
    }
}
