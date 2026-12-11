use super::{PaintAction, Workbench};
use crate::asset::{AssetProject, Selection, polygroup_split::MAX_POINTS, render::ViewSettings};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Ui};
use serde_json::json;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Curve,
    Edges,
}

pub(super) struct SplitDraft {
    group: u64,
    revision: u64,
    name: String,
    tool: Tool,
    points: Vec<Pos2>,
    capture: Option<(ViewSettings, Rect)>,
    drawing: bool,
}

impl SplitDraft {
    pub(super) fn new(group: &Selection, revision: u64) -> Self {
        Self {
            group: group.id,
            revision,
            name: group.name.chars().take(112).collect::<String>() + " split",
            tool: Tool::Curve,
            points: Vec::new(),
            capture: None,
            drawing: false,
        }
    }

    fn clear(&mut self) {
        self.points.clear();
        self.capture = None;
        self.drawing = false;
    }
}

impl Workbench {
    pub(super) fn polygroup_split_controls(&mut self, ui: &mut Ui, project: &AssetProject) -> bool {
        let Some(draft) = &mut self.asset_ui.polygroup_split else {
            return false;
        };
        let Some(group) = project
            .selections
            .iter()
            .find(|group| group.id == draft.group && draft.revision == self.session.revision)
        else {
            self.asset_ui.polygroup_split = None;
            return false;
        };
        let pending = self.asset_ui.pending_command.is_some();
        ui.heading("Split polygroup");
        ui.label(&group.name);
        let mut tool = draft.tool;
        ui.horizontal(|ui| {
            let curve = ui.selectable_value(&mut tool, Tool::Curve, "Draw curve");
            self.workspace
                .regions
                .insert("polygroup-split-curve".into(), curve.rect);
            let edges = ui.selectable_value(&mut tool, Tool::Edges, "Pick edges");
            self.workspace
                .regions
                .insert("polygroup-split-edges".into(), edges.rect);
        });
        if tool != draft.tool && !pending {
            draft.clear();
            draft.tool = tool;
        }
        ui.label(match draft.tool {
            Tool::Curve => "Draw across the group between two boundaries, or close the curve. The cut follows nearby mesh edges.",
            Tool::Edges => "Click each edge in a connected cut. Zoom in to pick edges precisely.",
        });
        ui.label("Existing masks follow the larger side.");
        ui.label("New group name");
        ui.add_enabled(
            !pending,
            egui::TextEdit::singleline(&mut draft.name).char_limit(120),
        );
        let minimum = if draft.tool == Tool::Curve { 2 } else { 1 };
        let ready = !pending
            && !draft.drawing
            && draft.points.len() >= minimum
            && !draft.name.trim().is_empty()
            && draft.capture.is_some();
        let mut request = None;
        let mut close = false;
        ui.horizontal(|ui| {
            let apply = ui.add_enabled(ready, egui::Button::new("Split group"));
            self.workspace.regions.insert("polygroup-split-apply".into(), apply.rect);
            if apply.clicked()
                && let Some((settings, rect)) = &draft.capture
            {
                let size = [rect.width().round().max(1.) as u32, rect.height().round().max(1.) as u32];
                let points: Vec<_> = draft.points.iter().map(|p| [
                    (p.x - rect.left()) * size[0] as f32 / rect.width(),
                    (p.y - rect.top()) * size[1] as f32 / rect.height(),
                ]).collect();
                request = Some(json!({
                    "selection_id": draft.group, "mesh_hash": project.mesh.sha256, "name": draft.name,
                    "path":{"type":if draft.tool == Tool::Curve {"curve"} else {"pick_edges"},
                        "view":{"points":points,"viewport":size,"camera":settings.camera,
                            "hidden_parts":settings.hidden_parts,"hidden_faces":settings.hidden_faces}}
                }));
            }
            if ui.add_enabled(!pending && !draft.points.is_empty(), egui::Button::new("Clear path")).clicked() {
                draft.clear();
            }
            close = ui.add_enabled(!pending, egui::Button::new("Cancel")).clicked();
        });
        if close {
            self.asset_ui.polygroup_split = None;
        }
        if let Some(request) = request {
            self.asset_command("selection.split", request);
        }
        true
    }

    pub(super) fn polygroup_split_canvas(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        settings: &ViewSettings,
    ) {
        let ready = self.asset_view_ready();
        let actions = self.asset_paint_actions(ui, rect, ready);
        let Some(draft) = &mut self.asset_ui.polygroup_split else {
            return;
        };
        if draft.capture.as_ref().is_some_and(|(bound, screen)| {
            bound.camera != settings.camera
                || bound.hidden_parts != settings.hidden_parts
                || bound.hidden_faces != settings.hidden_faces
                || *screen != rect
        }) {
            draft.clear();
            self.workspace.notice = "The view moved. Draw or pick the cut again.".into();
        }
        for action in actions {
            let point = match action {
                PaintAction::Begin(sample, _) => {
                    if draft.tool == Tool::Curve {
                        draft.clear();
                    }
                    draft
                        .capture
                        .get_or_insert_with(|| (settings.clone(), rect));
                    draft.drawing = draft.tool == Tool::Curve;
                    sample.position
                }
                PaintAction::Sample(sample) if draft.drawing => sample.position,
                PaintAction::End => {
                    draft.drawing = false;
                    continue;
                }
                PaintAction::Cancel | PaintAction::CancelNative => {
                    if draft.drawing {
                        draft.clear();
                    }
                    continue;
                }
                _ => continue,
            };
            if !rect.contains(point) {
                continue;
            }
            if draft.points.len() == MAX_POINTS {
                draft.clear();
                self.workspace.notice =
                    "The split path exceeded 256 points. Use a shorter path.".into();
                break;
            }
            let spacing = if draft.tool == Tool::Curve { 5. } else { 0.5 };
            if draft
                .points
                .last()
                .is_none_or(|last| last.distance(point) >= spacing)
            {
                draft.points.push(point);
            }
        }
        let painter = ui.painter().with_clip_rect(rect);
        let ink = Stroke::new(2.0_f32, Color32::WHITE);
        if draft.tool == Tool::Curve && draft.points.len() > 1 {
            painter.add(egui::Shape::line(draft.points.clone(), ink));
        } else {
            for &point in &draft.points {
                painter.circle_stroke(point, 4., ink);
            }
        }
    }
}
