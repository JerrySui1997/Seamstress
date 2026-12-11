//! A captured screen-area draft assists the selected layer's existing mask.
use super::*;
use crate::asset::{
    AssetProject,
    geometry::Camera,
    selection::{ScreenRegion, ScreenSelection},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Rectangle,
    Lasso,
    PolygonLoop,
}

struct Capture {
    hidden_parts: Vec<u32>,
    hidden_faces: Vec<u32>,
    revision: u64,
    camera: Camera,
    rect: egui::Rect,
    viewport: [u32; 2],
    scale: f32,
}
pub(super) struct ScreenDraft {
    target: Option<(u64, u64, u64, String)>,
    pub(super) enabled: bool,
    shape: Shape,
    direction: u8,
    name: String,
    visible_only: bool,
    respect_opacity: bool,
    include_backfaces: bool,
    capture: Option<Capture>,
    points: Vec<[f32; 2]>,
    active: bool,
    preparing: Option<String>,
}
impl Default for ScreenDraft {
    fn default() -> Self {
        Self {
            target: None,
            enabled: false,
            shape: Shape::Rectangle,
            direction: 0,
            name: "Screen selection".into(),
            visible_only: true,
            respect_opacity: true,
            include_backfaces: true,
            capture: None,
            points: Vec::new(),
            active: false,
            preparing: None,
        }
    }
}
impl ScreenDraft {
    #[cfg(test)]
    pub(super) fn pending_fixture(request: Option<&str>) -> Self {
        Self {
            preparing: request.map(str::to_owned),
            ..Default::default()
        }
    }

    fn reconcile(&mut self, revision: u64, camera: Option<&Camera>, mesh_view: bool) {
        if self.capture.as_ref().is_some_and(|capture| {
            !mesh_view || capture.revision != revision || Some(&capture.camera) != camera
        }) {
            self.clear();
        }
    }
    fn reconcile_visibility(&mut self, parts: &[u32], faces: &[u32]) {
        if self
            .capture
            .as_ref()
            .is_some_and(|capture| capture.hidden_parts != parts || capture.hidden_faces != faces)
        {
            self.clear();
        }
    }
    fn clear(&mut self) {
        self.capture = None;
        self.points.clear();
        self.active = false;
    }
    fn ready(&self) -> bool {
        !self.active
            && self.capture.is_some()
            && match self.shape {
                Shape::Rectangle => {
                    self.points.len() == 2
                        && (self.points[0][0] - self.points[1][0]).abs() >= 1.
                        && (self.points[0][1] - self.points[1][1]).abs() >= 1.
                }
                Shape::Lasso => self.points.len() >= 3,
                Shape::PolygonLoop => self.points.len() == 1,
            }
    }
    pub(super) fn summary(&self) -> Value {
        json!({"enabled":self.enabled,"ready":self.ready(),"active":self.active,"preparing":self.preparing.is_some(),"point_count":self.points.len(),
        "shape":match self.shape{Shape::Rectangle=>"rectangle",Shape::Lasso=>"lasso",Shape::PolygonLoop=>"polygon_loop"},"direction":self.direction,"source_revision":self.capture.as_ref().map(|c|c.revision)})
    }
    fn request(&self, material: u32) -> Option<ScreenSelection> {
        if !self.ready() {
            return None;
        }
        let capture = self.capture.as_ref()?;
        let region = match self.shape {
            Shape::Rectangle => {
                let a = self.points[0];
                let b = self.points[1];
                ScreenRegion::Rectangle {
                    bounds: [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[0].max(b[0]),
                        a[1].max(b[1]),
                    ],
                }
            }
            Shape::Lasso => ScreenRegion::Lasso {
                points: self.points.clone(),
            },
            Shape::PolygonLoop => {
                let point = self.points[0];
                let x = point[0]
                    .floor()
                    .min(capture.viewport[0].saturating_sub(1) as f32);
                let y = point[1]
                    .floor()
                    .min(capture.viewport[1].saturating_sub(1) as f32);
                ScreenRegion::Rectangle {
                    bounds: [x, y, x + 1., y + 1.],
                }
            }
        };
        Some(ScreenSelection {
            hidden_parts: capture.hidden_parts.clone(),
            hidden_faces: capture.hidden_faces.clone(),
            camera: capture.camera.clone(),
            viewport: capture.viewport,
            region,
            visible_only: self.shape == Shape::PolygonLoop || self.visible_only,
            respect_opacity: self.respect_opacity,
            include_backfaces: self.include_backfaces,
            materials: Some(vec![material]),
        })
    }
    fn sample(&mut self, point: egui::Pos2) -> Result<(), String> {
        let capture = self.capture.as_ref().ok_or("Start a new selection")?;
        let local = point - capture.rect.min;
        let point = [
            (local.x / capture.rect.width() * capture.viewport[0] as f32)
                .clamp(0., capture.viewport[0] as f32),
            (local.y / capture.rect.height() * capture.viewport[1] as f32)
                .clamp(0., capture.viewport[1] as f32),
        ];
        if self.shape == Shape::PolygonLoop {
            self.points.clear();
            self.points.push(point);
        } else if self.shape == Shape::Rectangle {
            if self.points.len() < 2 {
                self.points.push(point);
            } else {
                self.points[1] = point;
            }
        } else if self
            .points
            .last()
            .is_none_or(|p| (p[0] - point[0]).hypot(p[1] - point[1]) >= 2.)
        {
            if self.points.len() >= 256 {
                return Err("Selection point limit reached. Draw a shorter lasso.".into());
            }
            self.points.push(point);
        }
        Ok(())
    }
}

impl Workbench {
    pub(super) fn screen_selection_pending_controls(
        &mut self,
        ui: &mut egui::Ui,
        request: &str,
    ) -> bool {
        if self.asset_ui.screen_selection.preparing.as_deref() != Some(request) {
            return false;
        }
        let button = ui.button("Cancel preparing selection");
        self.workspace
            .regions
            .insert("asset-selection-cancel-preparation".into(), button.rect);
        if button.clicked() {
            let root = std::env::current_dir().unwrap_or_default();
            match self.session.command("paint.preparation.cancel", json!({"expected_revision":self.session.revision,"session_id":self.session.session_id,"target_request_id":request}), &root) {
                Ok(_) => self.workspace.notice="Selection cancellation requested. Waiting for the worker to finish.".into(),
                Err(error) => self.workspace.notice=error,
            }
        }
        true
    }
    pub(super) fn screen_selection_active(&self, project: &AssetProject, set: u64) -> bool {
        self.asset_ui.screen_selection.enabled
            && self
                .asset_ui
                .screen_selection
                .target
                .as_ref()
                .is_some_and(|target| {
                    target.0 == self.session.brush_document_epoch()
                        && target.1 == set
                        && Some(target.2) == self.selected
                        && target.3 == project.mesh.sha256
                })
    }
    pub(super) fn screen_selection_controls(
        &mut self,
        ui: &mut egui::Ui,
        project: &AssetProject,
        set: u64,
        layer: u64,
    ) {
        let target = (
            self.session.brush_document_epoch(),
            set,
            layer,
            project.mesh.sha256.clone(),
        );
        let mut toggle = false;
        let mut apply = None;
        let pending = self.asset_ui.pending_command.is_some();
        {
            let draft = &mut self.asset_ui.screen_selection;
            if !pending {
                draft.preparing = None;
            }
            if draft.target.as_ref() != Some(&target) {
                *draft = ScreenDraft {
                    target: Some(target),
                    ..Default::default()
                };
            }
            draft.reconcile(
                self.session.revision,
                self.asset_ui.view.as_ref().map(|view| &view.camera),
                self.asset_ui.mesh_view,
            );
            if let Some(view) = &self.asset_ui.view {
                draft.reconcile_visibility(&view.hidden_parts, &view.hidden_faces);
            }
            let section=ui.collapsing("Select screen region",|ui|{
                let r=ui.checkbox(&mut draft.enabled,"Draw area in 3D view");self.workspace.regions.insert("asset-selection-enable".into(),r.rect);
                toggle=r.changed();
                if !draft.enabled{return;}
                if !self.asset_ui.mesh_view { ui.colored_label(Color32::YELLOW,"Switch to 3D view to select an area, or Cancel area to paint in UV view."); }
                ui.small(if draft.shape==Shape::PolygonLoop{"Click inside a quad, choose its loop direction, then Apply to mask."}else{"Drag a rectangle or lasso, then Apply to mask. Secondary drag still orbits. Geometry and other mask inputs stay unchanged."});
                let before=draft.shape;
                ui.horizontal(|ui|{for (shape,label,key) in [(Shape::Rectangle,"Rectangle","rectangle"),(Shape::Lasso,"Lasso","lasso"),(Shape::PolygonLoop,"Polygon loop","polygon-loop")] {
                    let r=ui.selectable_value(&mut draft.shape,shape,label);self.workspace.regions.insert(format!("asset-selection-{key}"),r.rect);
                }});
                if before!=draft.shape{draft.clear();}
                if draft.shape==Shape::PolygonLoop {
                    ui.horizontal(|ui|{
                        ui.label("Loop direction");
                        for (direction,label) in [(0,"A"),(1,"B")] {
                            let response=ui.selectable_value(&mut draft.direction,direction,label);
                            self.workspace.regions.insert(format!("asset-selection-loop-direction-{direction}"),response.rect);
                        }
                    });
                }
                let mut loop_visible=true;
                let r=if draft.shape==Shape::PolygonLoop{ui.add_enabled(false,egui::Checkbox::new(&mut loop_visible,"Visible faces only"))}
                    else{ui.checkbox(&mut draft.visible_only,"Visible faces only")};
                self.workspace.regions.insert("asset-selection-visible-only".into(),r.rect);
                let r=ui.checkbox(&mut draft.respect_opacity,"Respect material opacity");self.workspace.regions.insert("asset-selection-opacity".into(),r.rect);
                let r=ui.checkbox(&mut draft.include_backfaces,"Include back faces");self.workspace.regions.insert("asset-selection-backfaces".into(),r.rect);
                ui.horizontal(|ui|{ui.label("Selection name");let r=ui.add(egui::TextEdit::singleline(&mut draft.name).char_limit(128));self.workspace.regions.insert("asset-selection-name".into(),r.rect);});
                let request=project.texture_set(set).ok().and_then(|set|draft.request(set.material));
                let valid=request.as_ref().map(|request|{
                    if draft.shape==Shape::PolygonLoop && project.mesh.source_topology.is_none(){
                        Err("This mesh has no retained source polygons. Choose Rectangle/Lasso, or import an OBJ with quads.".into())
                    }else{request.validate(&project.mesh)}
                });
                if let Some(Err(error))=&valid{ui.colored_label(Color32::YELLOW,error);}
                ui.horizontal(|ui|{
                    let r=ui.add_enabled(!pending&&!draft.name.trim().is_empty()&&valid.as_ref().is_some_and(Result::is_ok),egui::Button::new("Apply to mask"));
                    self.workspace.regions.insert("asset-selection-apply".into(),r.rect);
                    if r.clicked(){apply=Some((draft.name.clone(),request.unwrap(),(draft.shape==Shape::PolygonLoop).then_some(draft.direction)));}
                    let r=ui.button("Cancel area");self.workspace.regions.insert("asset-selection-cancel".into(),r.rect);
                    if r.clicked(){draft.clear();draft.enabled=false;toggle=true;}
                });
                if pending{ui.label("Preparing selection…");}
            });
            self.workspace.regions.insert(
                "asset-selection-section".into(),
                section.header_response.rect,
            );
        }
        if toggle {
            self.asset_ui.cancel_input();
            self.asset_ui.pick_color = false;
            self.asset_ui.polygon_tool = false;
            if self.asset_ui.screen_selection.enabled {
                self.asset_ui.mesh_view = true;
            } else {
                self.asset_ui.screen_selection.clear();
            }
        }
        if let Some((name, request, direction)) = apply {
            let mut params = json!({"name":name,"mesh_hash":project.mesh.sha256,"screen":request});
            if let Some(direction) = direction {
                params["polygon_loop"] = json!({"direction":direction});
            }
            self.asset_command("transaction.apply",json!({"expected_revision":self.session.revision,"commands":[
                {"as":"region","method":"selection.create","params":params},
                {"method":"asset.layer.mask.update","params":{"texture_set_id":set,"layer_id":layer,"selection":{"$ref":"region.selection_id"}}}
            ]}));
            if self.asset_ui.pending_command.is_some() {
                self.asset_ui.screen_selection.preparing =
                    Some(format!("native-layer-{}", self.asset_ui.next_command_id));
            }
        }
    }
    pub(super) fn screen_selection_canvas(
        &mut self,
        ui: &mut egui::Ui,
        project: &AssetProject,
        set: u64,
        rect: egui::Rect,
        settings: &ViewSettings,
    ) {
        let actions = self.asset_paint_actions(ui, rect, self.asset_ui.pending_command.is_none());
        let viewport = [
            rect.width().round().max(1.) as u32,
            rect.height().round().max(1.) as u32,
        ];
        let scale = ui.ctx().pixels_per_point();
        let revision = self.session.revision;
        let current = self.screen_selection_active(project, set);
        let draft = &mut self.asset_ui.screen_selection;
        if !current {
            return;
        }
        if draft.capture.as_ref().is_some_and(|capture| {
            capture.revision != revision
                || capture.camera != settings.camera
                || capture.hidden_parts != settings.hidden_parts
                || capture.hidden_faces != settings.hidden_faces
                || capture.rect != rect
                || capture.viewport != viewport
                || capture.scale != scale
        }) {
            draft.clear();
            self.workspace.notice="Selection draft reset because its camera, viewport or source changed. Draw the area again.".into();
        }
        for action in actions {
            let result = match action {
                PaintAction::Begin(sample, _) => {
                    if self.asset_ui.scene_revision != Some(revision) {
                        self.workspace.notice =
                            "Wait for the current mesh view before selecting.".into();
                        continue;
                    }
                    draft.clear();
                    self.workspace.notice.clear();
                    draft.capture = Some(Capture {
                        hidden_parts: settings.hidden_parts.clone(),
                        hidden_faces: settings.hidden_faces.clone(),
                        revision,
                        camera: settings.camera.clone(),
                        rect,
                        viewport,
                        scale,
                    });
                    draft.active = true;
                    draft.sample(sample.position)
                }
                PaintAction::Sample(sample) if draft.active => draft.sample(sample.position),
                PaintAction::End => {
                    draft.active = false;
                    Ok(())
                }
                PaintAction::Cancel | PaintAction::CancelNative => {
                    draft.clear();
                    Ok(())
                }
                _ => Ok(()),
            };
            if let Err(error) = result {
                draft.clear();
                self.workspace.notice = error;
            }
        }
        let points = draft
            .points
            .iter()
            .map(|point| {
                rect.min
                    + egui::vec2(
                        point[0] / viewport[0] as f32 * rect.width(),
                        point[1] / viewport[1] as f32 * rect.height(),
                    )
            })
            .collect::<Vec<_>>();
        let painter = ui.painter().with_clip_rect(rect);
        let stroke = egui::Stroke::new(1.5_f32, Color32::from_rgb(70, 200, 255));
        if draft.shape == Shape::PolygonLoop && points.len() == 1 {
            ui.painter().circle_stroke(points[0], 5., stroke);
        } else if draft.shape == Shape::Rectangle && points.len() == 2 {
            let area = egui::Rect::from_two_pos(points[0], points[1]);
            painter.rect_filled(area, 0., Color32::from_rgba_unmultiplied(70, 200, 255, 20));
            painter.rect_stroke(area, 0., stroke, egui::StrokeKind::Inside);
        } else if points.len() >= 2 {
            let mut outline = points;
            if draft.ready() {
                outline.push(outline[0]);
            }
            painter.add(egui::Shape::line(outline, stroke));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_draft_requires_its_captured_view_and_revision_before_apply() {
        let camera = Camera {
            eye: [0., 0., 2.],
            target: [0., 0., 0.],
            up: [0., 1., 0.],
            vertical_fov_degrees: 90.,
            near: 0.1,
            far: 10.,
        };
        for reason in 0..5 {
            let mut draft = ScreenDraft {
                capture: Some(Capture {
                    hidden_parts: Vec::new(),
                    hidden_faces: Vec::new(),
                    revision: 7,
                    camera: camera.clone(),
                    rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(16., 16.)),
                    viewport: [16, 16],
                    scale: 1.,
                }),
                points: vec![[1., 1.], [12., 12.]],
                enabled: true,
                ..Default::default()
            };
            draft.reconcile(7, Some(&camera), true);
            assert!(draft.ready());
            let mut changed = camera.clone();
            changed.eye[0] = 1.;
            match reason {
                0 => draft.reconcile(8, Some(&camera), true),
                1 => draft.reconcile(7, Some(&changed), true),
                2 => draft.reconcile(7, Some(&camera), false),
                3 => draft.reconcile_visibility(&[0], &[]),
                _ => draft.reconcile_visibility(&[], &[0]),
            };
            assert!(!draft.ready());
            assert!(draft.request(0).is_none());
            assert!(draft.enabled, "UV view must not silently enable painting");
        }
    }
}
