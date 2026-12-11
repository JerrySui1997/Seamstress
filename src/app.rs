use crate::{
    document::{Axes, Document, Emphasis, Operation},
    engine::{self, Evaluation},
    pixels::Pixels,
    presets,
};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, TextureHandle, Vec2};
use std::{
    io::Write,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
mod agent;
mod asset_ui;
mod blender_link;
mod live_frames;
mod live_image_drag;
pub mod asset_view;
mod icons;
pub mod material_view;
#[cfg(all(test, windows))]
mod native_barrier_tests;
mod paint_input;
mod paint_pick;
mod paint_tether;
mod preferences;
mod reconstruction_artist;
mod reconstruction_jobs;
mod reconstruction_ui;
mod settings_ui;
mod surface_preview;
mod surface_ui;
mod transfers;
mod workspace;

pub struct Workbench {
    #[cfg(test)]
    pub(super) acceptance_pick_gate: crate::acceptance::DeliveryGate,
    pub session: crate::session::EditorSession,
    asset_ui: asset_ui::AssetUi,
    pub selected: Option<u64>,
    evaluation: Option<Evaluation>,
    rendered_generation: u64,
    live_image_drag: live_image_drag::ImageDrag,
    presentation: crate::presentation::PresentationWorker,
    presented_generation: u64,
    dirty_at: Option<Instant>,
    error: Option<String>,
    source_texture: Option<TextureHandle>,
    result_texture: Option<TextureHandle>,
    repeat: usize,
    gray: bool,
    mip_level: usize,
    gutter: usize,
    boundaries: bool,
    diagnostic_overlay: bool,
    selected_output: bool,
    refresh_texture: bool,
    zoom: f32,
    pan: Vec2,
    source_size: [usize; 2],
    add_choice: usize,
    preset_choice: String,
    pub screenshot_path: Option<PathBuf>,
    pub exit_after_screenshot: bool,
    screenshot_requested: bool,
    show_extensions: bool,
    extension_plugins: Vec<crate::extensions::Plugin>,
    // Release deferred Blender replies before the bridge joins its receivers.
    blender_link: blender_link::BlenderLink,
    bridge: Option<crate::bridge::Bridge>,
    parameter_text: String,
    parameter_layer: Option<u64>,
    last_job: Option<u64>,
    show_transfers: bool,
    companion_kind: crate::pixels::MapKind,
    workspace: workspace::Workspace,
    material_renderer: Option<Arc<std::sync::Mutex<material_view::MaterialRenderer>>>,
    asset_renderer: Option<Arc<std::sync::Mutex<crate::asset::render::MeshRenderer>>>,
    material_presentation: crate::presentation::PresentationWorker,
    material_presented: u64,
    pub(super) reconstruction_worker: crate::reconstruction::runtime::ReconstructionWorker,
    pub(super) reconstruction_ui: reconstruction_ui::ReconstructionUi,
    surface_preview: surface_preview::SurfacePreviewState,
    pub(super) reconstruction_status: crate::reconstruction::runtime::ReconstructionStatus,
    pub(super) reconstruction_bundle: Option<Arc<crate::reconstruction::MaterialBundle>>,
    pub(super) reconstruction_input_hash: Option<String>,
    pub(super) reconstruction_layer: Option<u64>,
    pub(super) reconstruction_job_layer: Option<u64>,
    pub(super) reconstruction_cancelled: std::collections::BTreeSet<u64>,
    pub(super) reconstruction_statuses:
        std::collections::BTreeMap<u64, crate::reconstruction::runtime::ReconstructionStatus>,
    preferences: preferences::PreferencesState,
}
impl std::ops::Deref for Workbench {
    type Target = crate::session::EditorSession;
    fn deref(&self) -> &Self::Target {
        &self.session
    }
}
impl std::ops::DerefMut for Workbench {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.session
    }
}
impl Workbench {
    pub fn demo() -> Result<Self, String> {
        let source = engine::import_source(
            "Shikumen / Roof",
            None,
            include_bytes!("../assets/kit/Roof.png"),
        )?;
        let mut app = Self {
            #[cfg(test)]
            acceptance_pick_gate: Default::default(),
            session: crate::session::EditorSession::new(Document {
                source: Some(source),
                name: "Shikumen roof study".into(),
                ..Document::default()
            }),
            asset_ui: Default::default(),
            selected: None,
            evaluation: None,
            rendered_generation: 0,
            live_image_drag: Default::default(),
            presentation: crate::presentation::PresentationWorker::new(),
            presented_generation: 0,
            dirty_at: None,
            error: None,
            source_texture: None,
            result_texture: None,
            repeat: 3,
            gray: false,
            mip_level: 0,
            gutter: 0,
            boundaries: false,
            diagnostic_overlay: true,
            selected_output: false,
            refresh_texture: true,
            zoom: 1.,
            pan: Vec2::ZERO,
            source_size: [619, 619],
            add_choice: 0,
            preset_choice: "diagnosis".into(),
            screenshot_path: None,
            exit_after_screenshot: false,
            screenshot_requested: false,
            show_extensions: false,
            extension_plugins: vec![],
            bridge: None,
            blender_link: Default::default(),
            parameter_text: String::new(),
            parameter_layer: None,
            last_job: None,
            show_transfers: false,
            companion_kind: crate::pixels::MapKind::Data,
            workspace: Default::default(),
            material_renderer: None,
            asset_renderer: None,
            material_presentation: crate::presentation::PresentationWorker::new(),
            material_presented: 0,
            reconstruction_worker: crate::reconstruction::runtime::ReconstructionWorker::new(),
            reconstruction_ui: Default::default(),
            surface_preview: Default::default(),
            reconstruction_status: Default::default(),
            reconstruction_bundle: None,
            reconstruction_input_hash: None,
            reconstruction_layer: None,
            reconstruction_job_layer: None,
            reconstruction_cancelled: Default::default(),
            reconstruction_statuses: Default::default(),
            preferences: Default::default(),
        };
        presets::apply(&mut app.session.document, "diagnosis")?;
        app.selected = app.document.layers.last().map(|l| l.id);
        app.worker.submit(app.document.clone());
        Ok(app)
    }
    fn changed(&mut self, previous: Document) {
        if previous != self.session.document {
            if let Err(error) = self.session.reconcile_brush_tools() {
                self.error = Some(error);
                self.session.document = previous;
                return;
            }
            self.clear_surface_preview();
            self.preferences.retention_only = false;
            self.session.revision += 1;
            self.session.history.record(previous);
            self.dirty_at = Some(Instant::now());
            self.error = None;
            self.refresh_texture = true;
        }
    }
    pub fn apply_preset(&mut self, id: &str) -> Result<(), String> {
        let before = self.session.document.clone();
        presets::apply(&mut self.session.document, id)?;
        self.initialize_guides();
        self.selected = self.session.document.layers.last().map(|l| l.id);
        self.preset_choice = id.into();
        self.changed(before);
        Ok(())
    }
    pub fn bypass_selected(&mut self) {
        let before = self.session.document.clone();
        if let Some(layer) = self
            .session
            .document
            .layers
            .iter_mut()
            .find(|l| Some(l.id) == self.selected)
        {
            layer.enabled = !layer.enabled;
        }
        self.changed(before);
    }
    pub fn undo(&mut self) {
        if let Err(error) = self
            .session
            .reconcile_brush_tools()
            .and_then(|_| self.session.check_brush_epoch_capacity())
        {
            self.error = Some(error);
            return;
        }
        let binding = self.effective_extensions();
        let permissions = self.session.document.extensions.clone();
        if self.session.history.undo(&mut self.session.document) {
            if let Err(error) = self.session.reconcile_brush_tools() {
                self.error = Some(error);
                return;
            }
            self.reconcile_history_permissions(binding, permissions);
            self.preferences.retention_only = false;
            self.session.revision += 1;
            self.dirty_at = Some(Instant::now());
            self.refresh_texture = true;
            self.reconcile_selection();
        }
    }
    pub fn redo(&mut self) {
        if let Err(error) = self
            .session
            .reconcile_brush_tools()
            .and_then(|_| self.session.check_brush_epoch_capacity())
        {
            self.error = Some(error);
            return;
        }
        let binding = self.effective_extensions();
        let permissions = self.session.document.extensions.clone();
        if self.session.history.redo(&mut self.session.document) {
            if let Err(error) = self.session.reconcile_brush_tools() {
                self.error = Some(error);
                return;
            }
            self.reconcile_history_permissions(binding, permissions);
            self.preferences.retention_only = false;
            self.session.revision += 1;
            self.dirty_at = Some(Instant::now());
            self.refresh_texture = true;
            self.reconcile_selection();
        }
    }
    fn reconcile_history_permissions(
        &mut self,
        binding: (Option<String>, Option<String>),
        permissions: crate::document::Extensions,
    ) {
        // History contains legacy permission fields, but can never grant them.
        // Only carry the current open document's grant across an unchanged
        // effective interpreter/directory binding.
        if binding == self.effective_extensions() {
            self.session.document.extensions.enabled = permissions.enabled;
            self.session.document.extensions.trusted_root = permissions.trusted_root;
        } else {
            self.preferences_clear_extension_trust();
        }
    }
    fn reconcile_selection(&mut self) {
        if !self
            .session
            .document
            .layers
            .iter()
            .any(|l| Some(l.id) == self.selected)
        {
            self.selected = self.session.document.layers.last().map(|l| l.id);
        }
        self.parameter_layer = None;
    }
    fn initialize_guides(&mut self) {
        let [w, h] = self.source_size;
        for layer in &mut self.session.document.layers {
            if let Operation::Perspective { corners } = &mut layer.operation {
                *corners = [
                    [0., 0.],
                    [(w - 1) as f32, 0.],
                    [(w - 1) as f32, (h - 1) as f32],
                    [0., (h - 1) as f32],
                ];
            }
        }
    }
    fn selected_input(&self) -> Option<Arc<Pixels>> {
        let result = self.evaluation.as_ref()?;
        let index = self
            .session
            .document
            .layers
            .iter()
            .position(|l| Some(l.id) == self.selected)
            .unwrap_or(0);
        if index == 0 {
            Some(result.source.clone())
        } else {
            result.stage(self.session.document.layers[index - 1].id)
        }
    }
    pub fn import_file(&mut self, path: PathBuf) -> Result<(), String> {
        if self.session.read_only {
            return Err("Project is open read-only".into());
        }
        if self.session.document.asset.is_some() {
            return Err(
                "Import images through the selected asset layer's Image projection controls."
                    .into(),
            );
        }
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        let image = Pixels::decode(&bytes)?;
        let before = self.session.document.clone();
        self.source_size = [image.width, image.height];
        self.session.document.source = Some(engine::import_source(
            &path.file_name().unwrap_or_default().to_string_lossy(),
            Some(path.to_string_lossy().into()),
            &bytes,
        )?);
        self.session.document.name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into();
        self.evaluation = None;
        self.source_texture = None;
        self.result_texture = None;
        self.initialize_guides();
        self.changed(before);
        self.dirty_at = Some(Instant::now());
        self.error = None;
        Ok(())
    }
    fn write_new(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)
            .map_err(|e| format!("Choose a new filename; existing files are preserved. {e}"))?;
        file.write_all(bytes).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())
    }
    fn poll(&mut self, ctx: &egui::Context) {
        // Common UI polling owns bridge edits before the frame-input fence.
        if self
            .dirty_at
            .is_some_and(|t| t.elapsed() > Duration::from_millis(140))
            && !self.live_drag_evaluation_pending()
        {
            self.submit_runtime();
        } else if self.dirty_at.is_none()
            && self.rendered_generation == self.session.worker.latest()
        {
            if self.preferences.submitted_selection != self.selected {
                let selection_ready = self.evaluation.as_ref().is_some_and(|e| {
                    self.selected.is_none_or(|id| {
                        let index = self.session.document.layers.iter().position(|l| l.id == id);
                        e.stage(id).is_some()
                            && index.is_some_and(|i| {
                                i == 0 || e.stage(self.session.document.layers[i - 1].id).is_some()
                            })
                    })
                });
                if selection_ready {
                    self.preferences.submitted_selection = self.selected;
                } else {
                    self.preferences.retention_refresh = true;
                }
            }
            if self.preferences.retention_refresh {
                self.submit_retention_refresh();
            }
        }
        if let Some(result) = self.session.worker.poll() {
            self.preferences.retention_only = false;
            self.rendered_generation = result.generation;
            self.live_image_drag.finish(result.generation, result.result.is_ok());
            match result.result {
                Ok(result) => {
                    self.source_size = [result.source.width, result.source.height];
                    if self.material_renderer.is_some() {
                        self.material_presentation.submit_with_limit(
                            result.output.clone(),
                            result.output.clone(),
                            0,
                            false,
                            self.settings().preview_max_side,
                        );
                    }
                    self.evaluation = Some(result);
                    self.error = None;
                    self.refresh_texture = true;
                }
                Err(error) => self.error = Some(error),
            }
        }
        if self.refresh_texture
            && let Some(evaluation) = &self.evaluation
        {
            let input = if self.workspace.target == workspace::Target::Original {
                Some(evaluation.source.clone())
            } else {
                self.selected_input()
            };

            let result = if self.selected_output {
                self.selected.and_then(|id| evaluation.stage(id))
            } else {
                Some(evaluation.output.clone())
            };
            if let (Some(input), Some(result)) = (input, result) {
                self.presentation.submit_with_limit(
                    input,
                    result,
                    self.mip_level,
                    self.gray,
                    if self.workspace.pixel_exact {
                        ctx.input(|i| i.max_texture_side).min(8192)
                    } else {
                        self.settings().preview_max_side
                    },
                );
                self.refresh_texture = false;
            }
        }
        if let Some(result) = self.presentation.poll() {
            self.presented_generation = result.generation;
            match result.result {
                Ok((source, result)) => {
                    self.source_texture = Some(texture(ctx, "source", &source));
                    self.result_texture = Some(texture(ctx, "result", &result));
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(result) = self.material_presentation.poll() {
            self.material_presented = result.generation;
            match result.result {
                Ok((_, image)) => {
                    if !self.reconstruction_generated_active()
                        && let Some(renderer) = &self.material_renderer
                    {
                        if let Ok(mut renderer) = renderer.lock() {
                            renderer.colour(image);
                        }
                    }
                }
                Err(e) => self.workspace.gpu_error = Some(e),
            }
        }
        self.poll_reconstruction(ctx);
        self.poll_surface_preview(ctx);
        self.sync_material_maps(ctx);
        self.sync_reconstruction_display(ctx);
        ctx.request_repaint_after(Duration::from_millis(30));
    }
    fn extensions_window(&mut self, ctx: &egui::Context) {
        if !self.show_extensions {
            return;
        }
        let _ = ctx;
        self.show_extensions = false;
        self.open_settings();
        self.preferences.section = 5;
    }
    fn add_effect_for_size(&mut self, w: usize, h: usize) -> Result<(), String> {
        let (name, operation) = match self.add_choice {
            0 => (
                "Source diagnosis",
                Operation::Diagnose {
                    expected_columns: None,
                },
            ),
            1 => (
                "Crop",
                Operation::Crop {
                    rect: [0, 0, w as u32, h as u32],
                },
            ),
            2 => (
                "Perspective alignment",
                Operation::Perspective {
                    corners: [
                        [0., 0.],
                        [(w - 1) as f32, 0.],
                        [(w - 1) as f32, (h - 1) as f32],
                        [0., (h - 1) as f32],
                    ],
                },
            ),
            3 => (
                "Grid alignment",
                Operation::Grid {
                    points: (0..3)
                        .map(|y| {
                            (0..3)
                                .map(|x| {
                                    [
                                        x as f32 * (w - 1) as f32 / 2.,
                                        y as f32 * (h - 1) as f32 / 2.,
                                    ]
                                })
                                .collect()
                        })
                        .collect(),
                },
            ),
            4 => (
                "Periodic source cuts",
                Operation::Cuts {
                    overlap: [None, None],
                    axes: Axes::Both,
                    emphasis: Emphasis::Painted,
                    feather: 1,
                    mask: None,
                },
            ),
            5 => ("Periodic smooth comparison", Operation::PeriodicSmooth),
            _ => (
                "Stochastic paint variation",
                Operation::Stochastic {
                    seed: 42,
                    scale: 2,
                    sharpness: 4.,
                    restore_luminance: true,
                },
            ),
        };
        self.selected = Some(self.session.document.add(name, operation)?);
        Ok(())
    }
    pub fn ui(&mut self, ctx: &egui::Context) {
        if let Some(bridge) = &self.bridge {
            bridge.wake_on_request(|| {
                let ctx = ctx.clone();
                move || ctx.request_repaint()
            });
        }
        if self.session.document.asset.is_none() {
            self.asset_ui.cancel_asset_input();
        }
        self.asset_ui.retire_cancelled_pick();
        self.poll_agents();
        if !self.workspace.pending_input.is_empty() {
            ctx.request_repaint();
        }
        if self.asset_ui.stabilized_preparation_pending()
            || self.preferences.pending_recovery.is_some()
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        if self
            .workspace
            .pending_frame_revision
            .is_some_and(|revision| revision != self.session.revision)
        {
            let interrupted = self.asset_ui.has_captured_paint_input()
                || (self.workspace.pending_frame_events != 0
                    && ctx.input(|input| {
                        input.raw.events.iter().any(|event| {
                            !matches!(
                                event,
                                egui::Event::PointerMoved(_)
                                    | egui::Event::PointerGone
                                    | egui::Event::WindowFocused(_)
                            )
                        })
                    }));
            self.asset_ui.cancel_asset_input();
            // egui already derived clicks, drags and private touch state before polling.
            // Rebuild its input and skip all widgets for this stale frame: clearing
            // raw events alone would leave precomputed widget interactions active.
            let options = ctx.options(|options| options.input_options);
            ctx.input_mut(|input| {
                let mut raw = input.raw.clone();
                raw.events.clear();
                raw.modifiers = Default::default();
                raw.screen_rect = Some(input.viewport_rect());
                raw.time = Some(input.time);
                *input = egui::InputState::default().begin_pass(
                    raw,
                    false,
                    input.pixels_per_point,
                    options,
                );
            });
            ctx.stop_dragging();
            if let Some(frame) = &mut self.workspace.paint_frame {
                frame.discard();
            }
            self.workspace.pending_frame_events = 0;
            // Retain the stale revision across repeated egui passes. Only the
            // next raw hook may replace this frame's tombstone.
            if interrupted {
                self.workspace.notice =
                    "Input cancelled because the project changed. Repeat the action.".into();
            }
            ctx.request_repaint();
            return;
        }
        if let Some(size) = self.workspace.requested_size.take() {
            let zoom = ctx.zoom_factor();
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                size[0] / zoom,
                size[1] / zoom,
            )));
        }
        let before_widgets = self.revision;
        if self.session.document.asset.is_some() {
            self.asset_workspace_ui(ctx);
        } else {
            self.workspace_ui(ctx);
        }
        self.preferences_ui(ctx);
        self.observe_blender_control_drag(ctx, before_widgets);
        self.present_blender_link(ctx);
        self.workspace.pending_frame_events = 0;
        self.workspace.pending_frame_revision = None;
    }
}

fn texture(
    ctx: &egui::Context,
    name: &str,
    image: &crate::presentation::DisplayImage,
) -> TextureHandle {
    ctx.load_texture(
        name,
        egui::ColorImage::from_rgba_unmultiplied(image.size, &image.rgba),
        egui::TextureOptions::LINEAR,
    )
}
fn image_pane(
    ui: &mut egui::Ui,
    texture: &TextureHandle,
    size: Vec2,
    repeat: usize,
    zoom: f32,
    pan: Vec2,
    borders: bool,
    pixel_exact: bool,
) -> Rect {
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter().with_clip_rect(area);
    painter.rect_filled(area, 6., Color32::from_rgb(19, 24, 27));
    let [w, h] = texture.size();
    let fit = if pixel_exact {
        repeat as f32 / ui.ctx().pixels_per_point()
    } else {
        ((area.width() - 24.) / w as f32).min((area.height() - 24.) / h as f32) * zoom
    };
    let total = egui::vec2(w as f32 * fit, h as f32 * fit);
    let tile = total / repeat as f32;
    let rect = Rect::from_center_size(area.center() + pan, total);
    for y in 0..repeat {
        for x in 0..repeat {
            let tile_rect = Rect::from_min_size(
                rect.min + egui::vec2(x as f32 * tile.x, y as f32 * tile.y),
                tile,
            );
            painter.image(
                texture.id(),
                tile_rect,
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
            if borders {
                painter.rect_stroke(
                    tile_rect,
                    0.,
                    egui::Stroke::new(1_f32, Color32::from_rgb(222, 174, 115)),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
    rect
}
fn diagnostic_overlay(
    ui: &egui::Ui,
    rect: Rect,
    input: &Pixels,
    report: &crate::diagnostics::Report,
) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    for edge in &report.edges {
        painter.line_segment(
            [
                egui::pos2(
                    rect.left() + edge.top_x / input.width as f32 * rect.width(),
                    rect.top(),
                ),
                egui::pos2(
                    rect.left() + edge.bottom_x / input.width as f32 * rect.width(),
                    rect.bottom(),
                ),
            ],
            egui::Stroke::new(1_f32, Color32::from_rgba_unmultiplied(255, 195, 110, 170)),
        );
    }
    // Local opposite-border mismatch is evidence, not a seamlessness verdict.
    let discrepancy = |a: &[f32], b: &[f32]| {
        let a = crate::pixels::encode_work(a, crate::pixels::MapKind::Colour);
        let b = crate::pixels::encode_work(b, crate::pixels::MapKind::Colour);
        (a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.len() as f32 * 4.)
            .clamp(0., 1.)
    };
    for i in 0..64 {
        let y = (i * input.height / 64).min(input.height - 1);
        let x = (i * input.width / 64).min(input.width - 1);
        let dy = discrepancy(input.pixel(0, y), input.pixel(input.width - 1, y));
        let dx = discrepancy(input.pixel(x, 0), input.pixel(x, input.height - 1));
        let colour = |v: f32| {
            Color32::from_rgba_unmultiplied(
                (80. + 175. * v) as u8,
                (180. - 120. * v) as u8,
                90,
                210,
            )
        };
        painter.rect_filled(
            Rect::from_min_max(
                egui::pos2(rect.left(), rect.top() + i as f32 / 64. * rect.height()),
                egui::pos2(
                    rect.left() + 4.,
                    rect.top() + (i + 1) as f32 / 64. * rect.height(),
                ),
            ),
            0.,
            colour(dy),
        );
        painter.rect_filled(
            Rect::from_min_max(
                egui::pos2(rect.left() + i as f32 / 64. * rect.width(), rect.top()),
                egui::pos2(
                    rect.left() + (i + 1) as f32 / 64. * rect.width(),
                    rect.top() + 4.,
                ),
            ),
            0.,
            colour(dx),
        );
    }
    painter.text(
        rect.min + egui::vec2(10., 10.),
        egui::Align2::LEFT_TOP,
        "Candidate edges / border mismatch",
        egui::FontId::proportional(12.),
        Color32::from_rgb(255, 212, 145),
    );
}
fn edit_guides(ui: &mut egui::Ui, rect: Rect, size: [usize; 2], operation: &mut Operation) {
    if let Operation::Crop { rect: crop } = operation {
        let old = *crop;
        let area = Rect::from_min_max(
            rect.min
                + egui::vec2(
                    crop[0] as f32 / size[0] as f32 * rect.width(),
                    crop[1] as f32 / size[1] as f32 * rect.height(),
                ),
            rect.min
                + egui::vec2(
                    crop[2] as f32 / size[0] as f32 * rect.width(),
                    crop[3] as f32 / size[1] as f32 * rect.height(),
                ),
        );
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_stroke(
            area,
            0.,
            egui::Stroke::new(2_f32, Color32::from_rgb(128, 212, 199)),
            egui::StrokeKind::Inside,
        );
        for (i, pos) in [
            area.left_top(),
            area.right_top(),
            area.right_bottom(),
            area.left_bottom(),
        ]
        .into_iter()
        .enumerate()
        {
            let handle = ui.interact(
                Rect::from_center_size(pos, Vec2::splat(20.)),
                ui.id().with(("crop", i)),
                Sense::drag(),
            );
            if handle.dragged()
                && let Some(p) = handle.interact_pointer_pos()
            {
                let x = ((p.x - rect.left()) / rect.width() * size[0] as f32)
                    .round()
                    .clamp(0., size[0] as f32) as u32;
                let y = ((p.y - rect.top()) / rect.height() * size[1] as f32)
                    .round()
                    .clamp(0., size[1] as f32) as u32;
                if i == 0 || i == 3 {
                    crop[0] = x.min(old[2].saturating_sub(2));
                } else {
                    crop[2] = x.max(old[0] + 2).min(size[0] as u32);
                }
                if i == 0 || i == 1 {
                    crop[1] = y.min(old[3].saturating_sub(2));
                } else {
                    crop[3] = y.max(old[1] + 2).min(size[1] as u32);
                }
            }
            painter.circle_filled(pos, 5., Color32::from_rgb(128, 212, 199));
        }
        return;
    }
    let quad = matches!(operation, Operation::Perspective { .. });
    let columns = match operation {
        Operation::Grid { points } => points.first().map_or(0, Vec::len),
        _ => 0,
    };
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let points: Vec<&mut [f32; 2]> = match operation {
        Operation::Perspective { corners } => corners.iter_mut().collect(),
        Operation::Grid { points } => points.iter_mut().flatten().collect(),
        _ => return,
    };
    let mut screen = vec![];
    for (i, p) in points.into_iter().enumerate() {
        let position = rect.min
            + egui::vec2(
                p[0] / (size[0] - 1) as f32 * rect.width(),
                p[1] / (size[1] - 1) as f32 * rect.height(),
            );
        screen.push(position);
        let response = ui.interact(
            Rect::from_center_size(position, Vec2::splat(18.)),
            ui.id().with(("guide", i)),
            Sense::drag(),
        );
        if response.dragged()
            && let Some(pos) = response.interact_pointer_pos()
        {
            p[0] = ((pos.x - rect.left()) / rect.width() * (size[0] - 1) as f32)
                .clamp(0., (size[0] - 1) as f32);
            p[1] = ((pos.y - rect.top()) / rect.height() * (size[1] - 1) as f32)
                .clamp(0., (size[1] - 1) as f32);
        }
        painter.circle_filled(position, 5., Color32::from_rgb(245, 207, 148));
    }
    if quad {
        for i in 0..4 {
            painter.line_segment(
                [screen[i], screen[(i + 1) % 4]],
                egui::Stroke::new(1_f32, Color32::from_rgb(245, 207, 148)),
            );
        }
    } else if columns > 0 {
        for i in 0..screen.len() {
            for next in [
                if i % columns + 1 < columns {
                    Some(i + 1)
                } else {
                    None
                },
                if i + columns < screen.len() {
                    Some(i + columns)
                } else {
                    None
                },
            ]
            .into_iter()
            .flatten()
            {
                painter.line_segment(
                    [screen[i], screen[next]],
                    egui::Stroke::new(1_f32, Color32::from_rgb(245, 207, 148)),
                );
            }
        }
    }
}
fn properties(
    ui: &mut egui::Ui,
    operation: &mut Operation,
    input: Option<&Pixels>,
    proposal: Option<[[f32; 2]; 4]>,
    parameter_text: &mut String,
) {
    match operation {
        Operation::Reconstruction { .. } => {
            ui.label(
                "Select the Reconstruction tab to analyse pieces, edit IDs and generate material.",
            );
        }
        Operation::Diagnose { expected_columns } => {
            ui.label("Read-only measurements. No pixels change.");
            let mut manual = expected_columns.is_some();
            ui.checkbox(&mut manual, "Approximate column count");
            if manual {
                ui.add(egui::Slider::new(expected_columns.get_or_insert(9), 3..=40));
            } else {
                *expected_columns = None;
            }
        }
        Operation::Crop { rect } => {
            for (i, label) in ["Left", "Top", "Right", "Bottom"].iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(*label);
                    ui.add(egui::DragValue::new(&mut rect[i]).range(0..=100000));
                });
            }
        }
        Operation::Perspective { corners } => {
            ui.label("Drag the four source handles, or enter verified source-pixel positions.");
            for (i, p) in corners.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(["Top left", "Top right", "Bottom right", "Bottom left"][i]);
                    ui.add(egui::DragValue::new(&mut p[0]).speed(0.5));
                    ui.add(egui::DragValue::new(&mut p[1]).speed(0.5));
                });
            }
            if ui.button("Reset to input bounds").clicked()
                && let Some(p) = input
            {
                *corners = [
                    [0., 0.],
                    [(p.width - 1) as f32, 0.],
                    [(p.width - 1) as f32, (p.height - 1) as f32],
                    [0., (p.height - 1) as f32],
                ];
            }
            if let Some(proposal) = proposal {
                if ui.button("Apply candidate corners").clicked() {
                    *corners = proposal;
                }
                ui.small(
                    "Candidate dark edges need confirmation. This does not establish row matching.",
                );
            }
        }
        Operation::Grid { points } => {
            ui.label("Drag guides onto verified construction. Excessive distortion is rejected.");
            for (y, row) in points.iter_mut().enumerate() {
                ui.collapsing(format!("Row {}", y + 1), |ui| {
                    for p in row {
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut p[0]).speed(0.5));
                            ui.add(egui::DragValue::new(&mut p[1]).speed(0.5));
                        });
                    }
                });
            }
        }
        Operation::Cuts {
            overlap,
            axes,
            emphasis,
            feather,
            mask,
        } => {
            egui::ComboBox::from_label("Axes")
                .selected_text(format!("{axes:?}"))
                .show_ui(ui, |ui| {
                    for value in [Axes::X, Axes::Y, Axes::Both] {
                        ui.selectable_value(axes, value, format!("{value:?}"));
                    }
                });
            egui::ComboBox::from_label("Emphasis")
                .selected_text(format!("{emphasis:?}"))
                .show_ui(ui, |ui| {
                    for value in [
                        Emphasis::Painted,
                        Emphasis::Structured,
                        Emphasis::Directional,
                    ] {
                        ui.selectable_value(emphasis, value, format!("{value:?}"));
                    }
                });
            for (i, label) in ["Horizontal overlap", "Vertical overlap"]
                .iter()
                .enumerate()
            {
                let mut manual = overlap[i].is_some();
                ui.checkbox(&mut manual, *label);
                if manual {
                    ui.add(egui::DragValue::new(overlap[i].get_or_insert(16)).range(3..=4096));
                } else {
                    overlap[i] = None;
                }
            }
            ui.add(egui::Slider::new(feather, 0..=8).text("Feather px"));
            ui.small("Cuts shrink the footprint. Match construction phase before accepting.");
            ui.separator();
            ui.label("Protection mask for this cut layer");
            if let Some(asset) = mask {
                ui.small(&asset.name);
            }
            if ui.button("Load protection mask…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Mask", &["png", "tif", "tiff"])
                    .pick_file()
            {
                let result = std::fs::read(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|bytes| {
                        crate::engine::import_source(
                            "Protection mask",
                            Some(path.to_string_lossy().into()),
                            &bytes,
                        )
                    });
                match result {
                    Ok(asset) => *mask = Some(asset),
                    Err(error) => {
                        ui.colored_label(Color32::LIGHT_RED, error);
                    }
                }
            }
            if ui.button("Clear protection mask").clicked() {
                *mask = None;
            }
            ui.small("White protects this layer's input pixels. Mask dimensions must match after alignment; overlapping a cut strip is rejected. Downstream effects can still change the image.");
        }
        Operation::PeriodicSmooth => {
            ui.label("Global smooth boundary correction for comparison. Changes painted colour masses; cannot run on data maps.");
        }
        Operation::Stochastic {
            seed,
            scale,
            sharpness,
            restore_luminance,
        } => {
            ui.add(egui::DragValue::new(seed).prefix("Seed "));
            ui.add(egui::Slider::new(scale, 1..=4).text("Dimension multiplier"));
            ui.add(egui::Slider::new(sharpness, 1.0..=16.0).text("Blend sharpness"));
            ui.checkbox(restore_luminance, "Restore luminance distribution");
            ui.small("For irregular materials. Can double grain and courses; cannot repair mismatched construction.");
        }
        Operation::PythonEffect {
            plugin_id,
            parameters,
        } => {
            ui.label(format!("Python extension: {plugin_id}"));
            if let Some(values) = parameters.as_object_mut() {
                for (name, value) in values {
                    ui.horizontal(|ui| match value {
                        serde_json::Value::Bool(v) => {
                            ui.checkbox(v, name);
                        }
                        serde_json::Value::String(v) => {
                            ui.label(name);
                            ui.text_edit_singleline(v);
                        }
                        serde_json::Value::Number(v) => {
                            ui.label(name);
                            if let Some(mut n) = v.as_i64() {
                                if ui.add(egui::DragValue::new(&mut n)).changed() {
                                    *v = n.into();
                                }
                            } else if let Some(mut n) = v.as_f64() {
                                if ui.add(egui::DragValue::new(&mut n).speed(0.01)).changed()
                                    && let Some(number) = serde_json::Number::from_f64(n)
                                {
                                    *v = number;
                                }
                            }
                        }
                        _ => {
                            ui.label(name);
                            ui.small("Edit nested values in Advanced parameters.");
                        }
                    });
                }
            }
            ui.collapsing("Advanced parameters (JSON)", |ui| {
                if ui.text_edit_multiline(parameter_text).changed() {
                    match serde_json::from_str(parameter_text) {
                        Ok(value) => *parameters = value,
                        Err(error) => {
                            ui.colored_label(Color32::LIGHT_RED, error.to_string());
                        }
                    }
                } else if !ui.ctx().wants_keyboard_input() {
                    *parameter_text = serde_json::to_string_pretty(parameters).unwrap_or_default();
                }
            });
        }
    }
}
impl eframe::App for Workbench {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        let native_count = input.events.len();
        if self.workspace.pending_input_revision == Some(self.session.revision) {
            input.events.append(&mut self.workspace.pending_input);
        } else {
            self.workspace.pending_input.clear();
        }
        self.workspace.pending_input_revision = None;
        self.workspace.paint_frame = Some(paint_input::Frame::capture(input, native_count));
        self.workspace.pending_frame_events = input.events.len();
        self.workspace.pending_frame_revision = Some(self.session.revision);
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // wgpu handles release their resources when the final owner drops.
        self.material_renderer = None;
    }
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.ui(ctx);
        self.handle_close_request(ctx);
        if self.screenshot_path.is_some()
            && self.render_ready()
            && (if self.session.document.asset.is_some() {
                self.asset_view_ready()
            } else {
                !self.refresh_texture
                    && self.presented_generation == self.presentation.latest()
                    && (self.material_renderer.is_none()
                        || self.material_presented == self.material_presentation.latest())
            })
            && !self.screenshot_requested
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            self.screenshot_requested = true;
        }
        let screenshot = ctx.input(|i| {
            i.events.iter().find_map(|e| {
                if let egui::Event::Screenshot { image, .. } = e {
                    Some(image.clone())
                } else {
                    None
                }
            })
        });
        if let (Some(path), Some(image)) = (&self.screenshot_path, screenshot) {
            let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
            let capture = (|| {
                let image = ::image::RgbaImage::from_raw(
                    image.width() as u32,
                    image.height() as u32,
                    bytes,
                )
                .ok_or("Invalid capture")?;
                let mut bytes = std::io::Cursor::new(Vec::new());
                ::image::DynamicImage::ImageRgba8(image)
                    .write_to(&mut bytes, ::image::ImageFormat::Png)
                    .map_err(|e| e.to_string())?;
                Self::write_new(path, &bytes.into_inner())
            })();
            if let Err(error) = capture {
                self.error = Some(format!("Screenshot failed: {error}"));
            }
            self.screenshot_path = None;
            self.screenshot_requested = false;
            if self.exit_after_screenshot {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

#[cfg(test)]
mod window_size_tests {
    use super::*;

    #[test]
    fn stale_empty_frames_keep_success_feedback_while_real_events_are_rejected() {
        for pending_event in 0..4 {
            let mut app = Workbench::demo().unwrap();
            let mesh = crate::asset::mesh::from_obj(
                b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
                "feedback",
            )
            .unwrap();
            app.session
                .document
                .set_asset(crate::asset::AssetProject::new(mesh, [8, 8]).unwrap())
                .unwrap();
            let ctx = egui::Context::default();
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 600.),
                )),
                ..Default::default()
            };
            let event = match pending_event {
                1 => Some(egui::Event::PointerMoved(egui::pos2(10., 10.))),
                2 => Some(egui::Event::WindowFocused(false)),
                3 => Some(egui::Event::PointerButton {
                    pos: egui::pos2(10., 10.),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                }),
                _ => None,
            };
            input.events.extend(event);
            eframe::App::raw_input_hook(&mut app, &ctx, &mut input);
            app.session.command("asset.layer.add",serde_json::json!({"session_id":app.session.session_id,"request_id":"stale-frame-edit","expected_revision":0,"texture_set_id":1,"name":"Completed edit","operation":{"type":"fill"}}),&std::env::current_dir().unwrap()).unwrap();
            app.workspace.notice = "Layer updated".into();
            let before = app.session.document.clone();
            let history = app.session.history.counts();
            let repeated = input.clone();
            app.workspace.regions.clear();
            let _ = ctx.run(input, |ctx| app.ui(ctx));
            let _ = ctx.run(repeated, |ctx| app.ui(ctx));
            assert_eq!(app.session.document, before);
            assert_eq!(app.session.history.counts(), history);
            if pending_event == 3 {
                assert!(app.workspace.notice.contains("project changed"));
            } else {
                assert_eq!(app.workspace.notice, "Layer updated");
            }
            assert_eq!(app.workspace.pending_frame_revision, Some(0));
            assert!(
                app.workspace.regions.is_empty(),
                "Stale frame evaluated widgets on a repeated pass"
            );
            assert_eq!(app.workspace.pending_frame_events, 0);
            assert!(!app.workspace.paint_frame.as_ref().unwrap().pending());
        }
    }

    #[test]
    fn view_window_size_emits_one_zoom_adjusted_command_in_asset_and_tile_modes() {
        for asset_mode in [false, true] {
            for zoom in [1., 1.5] {
                let mut app = Workbench::demo().unwrap();
                if asset_mode {
                    let mesh = crate::asset::mesh::from_obj(
                        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
                        "window-size",
                    )
                    .unwrap();
                    app.session
                        .document
                        .set_asset(crate::asset::AssetProject::new(mesh, [32, 32]).unwrap())
                        .unwrap();
                }
                let before = app.session.document.clone();
                let revision = app.session.revision;
                let history = app.session.history.counts();
                app.handle_agent(
                    "view.set",
                    serde_json::json!({
                        "expected_revision": revision, "window_size": [1460, 900],
                    }),
                    &std::env::current_dir().unwrap(),
                )
                .unwrap();
                let ctx = egui::Context::default();
                ctx.set_zoom_factor(zoom);
                let raw = || egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1560., 960.),
                    )),
                    ..Default::default()
                };
                let output = ctx.run(raw(), |ctx| app.ui(ctx));
                let sizes: Vec<_> = output.viewport_output[&egui::ViewportId::ROOT]
                    .commands
                    .iter()
                    .filter_map(|command| match command {
                        egui::ViewportCommand::InnerSize(size) => Some(*size),
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    sizes,
                    vec![egui::vec2(1460. / zoom, 900. / zoom)],
                    "One actual resize command is required for asset={asset_mode}, zoom={zoom}"
                );
                assert!(app.workspace.requested_size.is_none());
                let next = ctx.run(raw(), |ctx| app.ui(ctx));
                assert!(
                    !next.viewport_output[&egui::ViewportId::ROOT]
                        .commands
                        .iter()
                        .any(|command| matches!(command, egui::ViewportCommand::InnerSize(_)))
                );
                assert_eq!(app.session.document, before);
                assert_eq!(app.session.revision, revision);
                assert_eq!(app.session.history.counts(), history);
            }
        }
    }
}
