use super::{
    Workbench,
    icons::{self, Icon},
    material_view,
};
use crate::{
    document::{Document, Operation},
    presets,
    preview::{MapSlot, PreviewSettings, Shape},
};
use eframe::egui::{self, Color32, RichText, Vec2};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    Split,
    Texture,
    Material,
    Compare,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Final,
    Original,
    Input,
    Layer,
}
pub struct Workspace {
    pub preview: PreviewSettings,
    pub mode: ViewMode,
    pub target: Target,
    pub browser: bool,
    pub category: usize,
    pub search: String,
    pub inspector: usize,
    pub notice: String,
    pub project_path: Option<PathBuf>,
    pub saved: Option<Document>,
    pending_preset: Option<String>,
    pub(super) pending_file: Option<(PathBuf, bool)>,
    pub regions: BTreeMap<String, egui::Rect>,
    thumbs: Vec<(String, egui::TextureHandle)>,
    pub map_textures: BTreeMap<MapSlot, (String, egui::TextureHandle)>,
    pub channel: Option<MapSlot>,
    pub gpu_error: Option<String>,
    pub gpu_device: Option<String>,
    pub pixel_exact: bool,
    narrow_initialized: bool,
    previous_width: f32,
    pending_sample: Option<String>,
    pub requested_size: Option<[f32; 2]>,
    pub pending_input: Vec<egui::Event>,
    pub pending_input_revision: Option<u64>,
    pub pending_frame_events: usize,
    pub pending_frame_revision: Option<u64>,
    pub(super) paint_frame: Option<super::paint_input::Frame>,
    source_thumb: Option<(String, egui::TextureHandle)>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            preview: Default::default(),
            mode: ViewMode::Split,
            target: Target::Final,
            browser: true,
            category: 0,
            search: String::new(),
            inspector: 0,
            notice: String::new(),
            project_path: None,
            saved: None,
            pending_preset: None,
            pending_file: None,
            regions: Default::default(),
            thumbs: vec![],
            map_textures: Default::default(),
            channel: None,
            gpu_error: None,
            gpu_device: None,
            pixel_exact: false,
            narrow_initialized: false,
            previous_width: 0.,
            pending_sample: None,
            requested_size: None,
            pending_input: vec![],
            pending_input_revision: None,
            pending_frame_events: 0,
            pending_frame_revision: None,
            paint_frame: None,
            source_thumb: None,
        }
    }
}

const EFFECTS: [(&str, &str, Icon, usize); 8] = [
    (
        "Analyse source",
        "Find boundary mismatches and construction drift.",
        Icon::Inspect,
        1,
    ),
    (
        "Crop",
        "Choose the usable area with handles or pixel bounds.",
        Icon::Crop,
        2,
    ),
    (
        "Perspective alignment",
        "Straighten one coherent plane with four corners.",
        Icon::Warp,
        2,
    ),
    (
        "Grid alignment",
        "Correct local construction drift with a control grid.",
        Icon::Grid,
        2,
    ),
    (
        "Seam cuts",
        "Find source-preserving paths through overlapping edges.",
        Icon::Cut,
        3,
    ),
    (
        "Smooth boundaries",
        "Compare global colour correction at the borders.",
        Icon::Smooth,
        3,
    ),
    (
        "Stochastic variation",
        "Reduce repetition on irregular surfaces.",
        Icon::Shuffle,
        4,
    ),
    (
        "Reconstruction",
        "Find pieces and shape their shared surface; preview changes before applying.",
        Icon::Grid,
        1,
    ),
];
pub fn operation_icon(operation: &Operation) -> Icon {
    match operation {
        Operation::Diagnose { .. } => Icon::Inspect,
        Operation::Crop { .. } => Icon::Crop,
        Operation::Perspective { .. } => Icon::Warp,
        Operation::Grid { .. } => Icon::Grid,
        Operation::Cuts { .. } => Icon::Cut,
        Operation::PeriodicSmooth => Icon::Smooth,
        Operation::Stochastic { .. } => Icon::Shuffle,
        Operation::PythonEffect { .. } => Icon::Settings,
        Operation::Reconstruction { .. } => Icon::Grid,
    }
}

impl Workbench {
    pub(super) fn sync_material_maps(&mut self, ctx: &egui::Context) {
        if let Some(asset) = &self.session.document.source
            && self
                .workspace
                .source_thumb
                .as_ref()
                .is_none_or(|(id, _)| id != &asset.sha256)
        {
            use base64::Engine as _;
            let image = base64::engine::general_purpose::STANDARD
                .decode(&asset.encoded_base64)
                .ok()
                .and_then(|b| image::load_from_memory(&b).ok());
            if let Some(image) = image {
                let image = image.thumbnail(64, 64).to_rgba8();
                let texture = ctx.load_texture(
                    "source-thumbnail",
                    egui::ColorImage::from_rgba_unmultiplied(
                        [image.width() as usize, image.height() as usize],
                        &image,
                    ),
                    egui::TextureOptions::LINEAR,
                );
                self.workspace.source_thumb = Some((asset.sha256.clone(), texture));
            }
        }
        for slot in MapSlot::ALL {
            let asset = self.session.document.material.maps.get(&slot);
            let identity = asset.map_or("", |a| a.sha256.as_str());
            let current = self
                .workspace
                .map_textures
                .get(&slot)
                .map_or("", |(id, _)| id.as_str());
            if current == identity {
                continue;
            }
            if let Some(asset) = asset {
                use base64::Engine as _;
                let image = base64::engine::general_purpose::STANDARD
                    .decode(&asset.encoded_base64)
                    .map_err(|e| e.to_string())
                    .and_then(|b| image::load_from_memory(&b).map_err(|e| e.to_string()));
                match image {
                    Ok(image) => {
                        let bound = self.settings().preview_max_side as u32;
                        let image = image.thumbnail(bound, bound).to_rgba8();
                        let display = std::sync::Arc::new(crate::presentation::DisplayImage {
                            size: [image.width() as usize, image.height() as usize],
                            rgba: image.into_raw(),
                        });
                        let texture = super::texture(ctx, slot.label(), &display);
                        self.workspace
                            .map_textures
                            .insert(slot, (identity.into(), texture));
                        if let Some(renderer) = &self.material_renderer
                            && let Ok(mut renderer) = renderer.lock()
                        {
                            renderer.map(slot, Some(display), identity.into());
                        }
                    }
                    Err(e) => self.workspace.notice = e,
                }
            } else {
                self.workspace.map_textures.remove(&slot);
                if self.workspace.channel == Some(slot) {
                    self.workspace.channel = None;
                }
                if let Some(renderer) = &self.material_renderer
                    && let Ok(mut renderer) = renderer.lock()
                {
                    renderer.map(slot, None, String::new());
                }
            }
        }
    }
    /// Compatibility hook for hosts without a wgpu render state.
    pub fn initialize_graphics(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.material_renderer = None;
    }
    pub fn initialize_wgpu(&mut self, state: Option<&eframe::egui_wgpu::RenderState>) {
        let Some(state) = state else {
            self.workspace.gpu_error = Some("No wgpu render state was supplied".into());
            return;
        };
        let gpu = crate::gpu::GpuContext::from_render_state(state);
        match crate::asset::render::MeshRenderer::new(gpu.clone(), state.target_format) {
            Ok(renderer) => {
                self.asset_renderer = Some(std::sync::Arc::new(std::sync::Mutex::new(renderer)))
            }
            Err(error) => self.workspace.gpu_error = Some(error),
        }
        self.session.attach_gpu(gpu.clone());
        self.workspace.gpu_device = Some(format!(
            "{} · {:?}",
            gpu.adapter_info.name, gpu.adapter_info.backend
        ));
        match material_view::MaterialRenderer::new(gpu, state.target_format) {
            Ok(renderer) => {
                self.material_renderer = Some(std::sync::Arc::new(std::sync::Mutex::new(renderer)));
                self.workspace.gpu_error = None;
            }
            Err(error) => {
                self.workspace.notice = format!("3D preview unavailable: {error}");
                self.workspace.gpu_error = Some(error);
            }
        }
    }
    pub fn add_effect_at_selection(&mut self, choice: usize) -> Result<(), String> {
        if !self.render_ready() {
            return Err("Wait for the current image before adding an effect".into());
        }
        if choice == 8 || choice == 9 {
            let mut settings = crate::reconstruction::ReconstructionSettings::default();
            settings.surface = Some(Default::default());
            self.add_reconstruction_layer(settings)?;
            return Ok(());
        }
        let index = self
            .session
            .document
            .layers
            .iter()
            .position(|l| Some(l.id) == self.selected)
            .map(|i| i + 1)
            .unwrap_or(self.session.document.layers.len());
        let size = self
            .evaluation
            .as_ref()
            .and_then(|e| {
                if index == 0 {
                    Some([e.source.width, e.source.height])
                } else {
                    e.stage_metadata
                        .iter()
                        .find(|(id, _)| *id == self.session.document.layers[index - 1].id)
                        .map(|(_, size)| *size)
                }
            })
            .ok_or("No evaluated input at the insertion point")?;
        let before = self.session.document.clone();
        self.add_choice = choice;
        self.add_effect_for_size(size[0], size[1])?;
        let id = self.selected.unwrap();
        self.session.document.move_layer(id, index)?;
        self.changed(before);
        self.workspace.inspector = 0;
        self.workspace.target = Target::Input;
        self.selected_output = false;
        self.refresh_texture = true;
        Ok(())
    }
    pub fn workspace_action(&mut self, action: &str) -> Result<(), String> {
        let before = self.session.document.clone();
        let id = self.selected;
        match action {
            "duplicate" => {
                self.selected = Some(
                    self.session
                        .document
                        .duplicate(id.ok_or("Select a layer")?)?,
                )
            }
            "delete" => {
                let id = id.ok_or("Select a layer")?;
                let i = self
                    .session
                    .document
                    .layers
                    .iter()
                    .position(|l| l.id == id)
                    .ok_or("Select a layer")?;
                self.session.document.remove(id)?;
                self.selected = self
                    .session
                    .document
                    .layers
                    .get(i.saturating_sub(1))
                    .or(self.session.document.layers.last())
                    .map(|l| l.id);
            }
            "up" | "down" => {
                let id = id.ok_or("Select a layer")?;
                let i = self
                    .session
                    .document
                    .layers
                    .iter()
                    .position(|l| l.id == id)
                    .ok_or("Select a layer")?;
                let dest = if action == "up" {
                    (i + 1).min(self.session.document.layers.len() - 1)
                } else {
                    i.saturating_sub(1)
                };
                self.session.document.move_layer(id, dest)?;
            }
            "bypass" => {
                self.bypass_selected();
                return Ok(());
            }
            _ => return Err("Unknown layer action".into()),
        }
        self.changed(before);
        self.parameter_layer = None;
        if let Some(id) = self.selected
            && self.session.document.reconstruction_settings(id).is_some()
        {
            self.select_reconstruction_layer(id)?;
        }
        Ok(())
    }
    pub(super) fn ui_result(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            self.log_event("ERROR", &e);
            self.workspace.notice = e;
        }
    }
    fn choose_import(&mut self) {
        let mut dialog = rfd::FileDialog::new();
        if let Some(path) = &self.settings().last_import_dir {
            dialog = dialog.set_directory(path);
        }
        if let Some(path) = dialog
            .add_filter("UV-ready mesh", &["obj", "gltf", "glb"])
            .add_filter("Texture", &["png", "jpg", "jpeg", "webp", "tif", "tiff"])
            .pick_file()
        {
            self.workspace.pending_file = Some((path, false));
        }
    }
    fn choose_open(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Workshop project", &["twproj", "json"])
            .pick_file()
        {
            self.workspace.pending_file = Some((path, true));
        }
    }
    pub fn save_editor_project(&mut self, path: PathBuf, replace: bool) -> Result<(), String> {
        if self.session.document.asset.is_some() {
            let root = path.parent().ok_or("Project needs a parent directory")?;
            let replace = replace && self.workspace.project_path.as_ref() == Some(&path);
            self.session.command("project.save",serde_json::json!({"expected_revision":self.session.revision,"path":path,"replace":replace}),root)?;
            self.workspace.project_path = Some(path.clone());
            self.workspace.saved = Some(self.session.document.clone());
            self.preferences_saved(&path);
            self.workspace.notice = format!(
                "Saved {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            );
            return Ok(());
        }
        let bytes = serde_json::to_vec_pretty(&self.session.document).map_err(|e| e.to_string())?;
        if replace && self.workspace.project_path.as_ref() == Some(&path) {
            let temp = path.with_extension(format!("tw-saving-{}", std::process::id()));
            Self::write_new(&temp, &bytes)?;
            if let Err(e) = std::fs::rename(&temp, &path) {
                let _ = std::fs::remove_file(&temp);
                return Err(e.to_string());
            }
        } else {
            Self::write_new(&path, &bytes)?;
        }
        self.workspace.project_path = Some(path.clone());
        self.workspace.saved = Some(self.session.document.clone());
        self.preferences_saved(&path);
        self.workspace.notice = format!(
            "Saved {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        Ok(())
    }
    pub(super) fn choose_save(&mut self, save_as: bool) {
        let path = if !save_as {
            self.workspace.project_path.clone()
        } else {
            None
        }
        .or_else(|| {
            rfd::FileDialog::new()
                .set_file_name(format!(
                    "{}.{}",
                    self.session.document.name,
                    if self.session.document.asset.is_some() {
                        "twproj"
                    } else {
                        "twproj.json"
                    }
                ))
                .save_file()
        });
        if let Some(path) = path {
            let result = self.save_editor_project(path, !save_as);
            self.ui_result(result);
        }
    }
    pub(super) fn load_editor_file(&mut self, path: PathBuf, project: bool) -> Result<(), String> {
        let extension = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !project && matches!(extension.as_str(), "obj" | "gltf" | "glb") {
            return self.import_asset_file(&path);
        }
        if project && (extension == "twproj" || self.session.document.asset.is_some()) {
            let root = path
                .parent()
                .unwrap_or(std::path::Path::new("."))
                .to_path_buf();
            return self.defer_native_asset_completion(
                "project.open",
                serde_json::json!({"path": path,"read_only":false}),
                root,
                super::asset_ui::stabilized::CommandCompletion::Open(path),
            );
        }
        if project {
            let mut doc =
                Document::from_json(&std::fs::read_to_string(&path).map_err(|e| e.to_string())?)?;
            doc.extensions.enabled.clear();
            let before = self.session.document.clone();
            self.session.document = doc;
            self.reset_reconstruction_runtime();
            self.selected = self.session.document.layers.last().map(|l| l.id);
            self.evaluation = None;
            self.parameter_layer = None;
            self.extension_plugins.clear();
            self.changed(before);
            self.dirty_at = Some(std::time::Instant::now());
            self.workspace.project_path = Some(path.clone());
            self.workspace.saved = Some(self.session.document.clone());
            self.preferences_document_opened(Some(&path));
        } else {
            self.replace_source_file(path)?;
        }
        self.workspace.notice.clear();
        Ok(())
    }
    pub fn replace_source_file(&mut self, path: PathBuf) -> Result<(), String> {
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        let pixels = crate::pixels::Pixels::decode(&bytes)?;
        let asset = crate::engine::import_source(
            &path.file_name().unwrap_or_default().to_string_lossy(),
            Some(path.to_string_lossy().into()),
            &bytes,
        )?;
        let before = self.session.document.clone();
        self.session.document.source = Some(asset);
        self.session.document.name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into();
        self.session.document.layers.clear();
        self.session.document.material.maps.clear();
        self.source_size = [pixels.width, pixels.height];
        self.selected = None;
        self.evaluation = None;
        self.source_texture = None;
        self.result_texture = None;
        self.parameter_layer = None;
        self.workspace.project_path = None;
        self.workspace.saved = None;
        self.workspace.target = Target::Final;
        self.selected_output = false;
        self.changed(before);
        self.dirty_at = Some(std::time::Instant::now());
        self.error = None;
        self.preferences_document_opened(None);
        self.preferences.settings.last_import_dir = path.parent().map(std::path::Path::to_path_buf);
        self.persist_session_preferences();
        Ok(())
    }
    fn confirmation_windows(&mut self, ctx: &egui::Context) {
        if let Some(name) = self.workspace.pending_sample.clone() {
            egui::Window::new("Use a starter image?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(format!("Replace the current material with {name}?"));
                    ui.small("Undo can restore the current material.");
                    ui.horizontal(|ui| {
                        if ui.button("Use image").clicked() {
                            if let Some((_, bytes)) =
                                samples().into_iter().find(|(n, _)| *n == name)
                            {
                                let before = self.session.document.clone();
                                match crate::engine::import_source(&name, None, bytes) {
                                    Ok(asset) => {
                                        self.session.document.source = Some(asset);
                                        self.session.document.layers.clear();
                                        self.session.document.material.maps.clear();
                                        self.session.document.name = format!("{name} material");
                                        self.selected = None;
                                        self.evaluation = None;
                                        self.workspace.project_path = None;
                                        self.workspace.saved = None;
                                        self.workspace.target = Target::Final;
                                        self.selected_output = false;
                                        self.changed(before);
                                        self.preferences_document_opened(None);
                                    }
                                    Err(e) => self.workspace.notice = e,
                                }
                            }
                            self.workspace.pending_sample = None;
                        }
                        if ui.button("Cancel").clicked() {
                            self.workspace.pending_sample = None;
                        }
                    });
                });
        }
        if let Some(id) = self.workspace.pending_preset.clone() {
            let name = presets::catalog()
                .into_iter()
                .find(|p| p.id == id)
                .map(|p| p.name)
                .unwrap_or("Workflow");
            egui::Window::new("Replace the layer stack?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(format!(
                        "{name} replaces all current effects and keeps the source."
                    ));
                    ui.small("Undo restores your previous layers.");
                    ui.horizontal(|ui| {
                        if ui.button("Replace layers").clicked() {
                            let result = self.apply_preset(&id);
                            self.ui_result(result);
                            self.workspace.pending_preset = None;
                        }
                        if ui.button("Cancel").clicked() {
                            self.workspace.pending_preset = None;
                        }
                    });
                });
        }
        if let Some((path, project)) = self.workspace.pending_file.clone() {
            let dirty = self.workspace.saved.as_ref() != Some(&self.session.document);
            if dirty {
                egui::Window::new("Save the current material?")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.label("Opening an image or project replaces the current material.");
                        ui.horizontal(|ui| {
                            if ui.button("Save current").clicked() {
                                self.choose_save(false);
                            }
                            if ui.button("Continue without saving").clicked() {
                                let result = self.load_editor_file(path.clone(), project);
                                self.ui_result(result);
                                self.workspace.pending_file = None;
                            }
                            if ui.button("Cancel").clicked() {
                                self.workspace.pending_file = None;
                            }
                        });
                    });
            } else {
                let result = self.load_editor_file(path, project);
                self.ui_result(result);
                self.workspace.pending_file = None;
            }
        }
    }
    fn workspace_header(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("workspace-header")
            .exact_height(54.)
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(8.),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if icons::button(
                        ui,
                        Icon::Browser,
                        "Content browser · Ctrl+B",
                        self.workspace.browser,
                        true,
                    )
                    .clicked()
                    {
                        self.workspace.browser = !self.workspace.browser;
                    }
                    ui.label(RichText::new("Seamstress").strong().size(17.));
                    self.blender_link_button(ui);
                    ui.separator();
                    if icons::button(ui, Icon::Import, "Import a new image · Ctrl+I", false, true)
                        .clicked()
                    {
                        self.choose_import();
                    }
                    if icons::button(ui, Icon::Open, "Open project · Ctrl+O", false, true).clicked()
                    {
                        self.choose_open();
                    }
                    if icons::button(
                        ui,
                        Icon::Save,
                        "Save project · Ctrl+S\nShift+Ctrl+S saves a new copy.",
                        false,
                        true,
                    )
                    .clicked()
                    {
                        self.choose_save(false);
                    }
                    if icons::button(
                        ui,
                        Icon::Export,
                        "Export texture and companion maps · Ctrl+E",
                        false,
                        self.render_ready(),
                    )
                    .clicked()
                    {
                        self.show_transfers = true;
                    }
                    ui.separator();
                    let undo = icons::button(ui, Icon::Undo, "Undo (Ctrl+Z)", false, true);
                    self.workspace
                        .regions
                        .insert("action-undo".into(), undo.rect);
                    if undo.clicked() {
                        self.undo();
                    }
                    let redo = icons::button(ui, Icon::Redo, "Redo (Ctrl+Shift+Z)", false, true);
                    self.workspace
                        .regions
                        .insert("action-redo".into(), redo.rect);
                    if redo.clicked() {
                        self.redo();
                    }
                    ui.separator();
                    let dirty = self.workspace.saved.as_ref() != Some(&self.session.document);
                    let settings_button = icons::button(
                        ui,
                        Icon::Settings,
                        "Settings · Ctrl+,",
                        self.settings_is_open(),
                        true,
                    );
                    self.workspace
                        .regions
                        .insert("action-settings".into(), settings_button.rect);
                    if settings_button.clicked() {
                        self.open_settings();
                    }
                    ui.label(
                        RichText::new(format!(
                            "{}{}",
                            self.session.document.name,
                            if dirty { " •" } else { "" }
                        ))
                        .color(ui.visuals().text_color()),
                    );
                });
            });
    }
    fn workspace_status(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("workspace-status")
            .exact_height(28.)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(error) = &self.error {
                        ui.colored_label(Color32::LIGHT_RED, error);
                    } else if !self.render_ready() {
                        ui.spinner();
                        ui.label("Updating layers… showing the last completed image");
                    } else if !self.preferences.message.is_empty() && !self.preferences.open {
                        ui.label(&self.preferences.message);
                        if ui.small_button("Settings").clicked() {
                            self.open_settings();
                        }
                        if ui.small_button("Dismiss").clicked() {
                            self.preferences.message.clear();
                        }
                    } else if !self.workspace.notice.is_empty() {
                        ui.label(&self.workspace.notice);
                        if ui.small_button("Dismiss").clicked() {
                            self.workspace.notice.clear();
                        }
                    } else if let Some(id) = self.last_job
                        && let Ok(job) = self.session.jobs.status(id)
                    {
                        if job.state == "complete" {
                            ui.colored_label(
                                Color32::from_rgb(128, 212, 199),
                                format!("Exported {}", job.path),
                            );
                        } else if job.state == "error" {
                            ui.colored_label(Color32::LIGHT_RED, job.error.unwrap_or_default());
                        } else {
                            ui.spinner();
                            ui.label("Exporting…");
                        }
                    } else {
                        ui.label("Ready");
                        if let Some(e) = &self.evaluation {
                            ui.separator();
                            ui.label(format!("{} × {} px", e.output.width, e.output.height));
                        }
                        ui.separator();
                        ui.small(
                            "3D: drag to orbit · Shift+drag light · right-drag pan · wheel zoom",
                        );
                    }
                });
            });
    }
    fn content_browser(&mut self, ctx: &egui::Context) {
        if !self.workspace.browser {
            return;
        }
        egui::SidePanel::left("content-browser").default_width(228.).width_range(205.0..=300.0).show(ctx,|ui|{
            self.workspace.regions.insert("browser".into(),ui.max_rect());ui.add_space(10.);ui.label(RichText::new("CONTENT").strong().size(12.));ui.add_space(8.);
            ui.horizontal(|ui|{let(r,_)=ui.allocate_exact_size(Vec2::splat(20.),egui::Sense::hover());icons::draw(ui,r,Icon::Search,Color32::from_rgb(145,164,186));ui.add(egui::TextEdit::singleline(&mut self.workspace.search).hint_text("Search content…").desired_width(ui.available_width()));});
            ui.add_space(8.);egui::ComboBox::from_id_salt("browser-category").width(ui.available_width()).selected_text(["All effects","Analysis","Alignment","Seam correction","Variation","Source images","Workflows","Extensions"][self.workspace.category]).show_ui(ui,|ui|{for(i,name)in ["All effects","Analysis","Alignment","Seam correction","Variation","Source images","Workflows","Extensions"].iter().enumerate(){ui.selectable_value(&mut self.workspace.category,i,*name);}});ui.separator();
            egui::ScrollArea::vertical().id_salt("browser-items").show(ui,|ui|{
                let query=self.workspace.search.to_lowercase();let category=self.workspace.category;
                if category<=4 {for (i,(name,desc,icon,group)) in EFFECTS.iter().enumerate(){let i=if i>=7{i+1}else{i};if(category!=0&&category!=*group)||!format!("{name} {desc}").to_lowercase().contains(&query){continue;}
                    let card=egui::Frame::new().fill(ui.visuals().widgets.noninteractive.bg_fill).inner_margin(9.).corner_radius(5.).show(ui,|ui|{
                        ui.set_width(ui.available_width());ui.horizontal(|ui|{let(r,_)=ui.allocate_exact_size(Vec2::splat(24.),egui::Sense::hover());icons::draw(ui,r,*icon,Color32::from_rgb(128,212,199));ui.label(RichText::new(*name).strong());});ui.small(*desc);
                        let response=icons::button(ui,Icon::Add,"Insert this effect above the selected layer",false,self.render_ready());self.workspace.regions.insert(format!("add-effect-{i}"),response.rect);if response.clicked(){let result=self.add_effect_at_selection(i);self.ui_result(result);}
                    });
                    card.response.on_hover_text("Choose + to insert above the selected layer.");ui.add_space(7.);
                }}
                if category==5 {
                    if ui.button("Import source image…").clicked(){self.choose_import();}ui.small("Starter textures from the Shikumen kit");
                    if self.workspace.thumbs.is_empty(){for(name,bytes)in samples(){if let Ok(image)=image::load_from_memory(bytes){let image=image.thumbnail(96,96).to_rgba8();let tex=ctx.load_texture(name,egui::ColorImage::from_rgba_unmultiplied([image.width() as usize,image.height() as usize],&image),egui::TextureOptions::LINEAR);self.workspace.thumbs.push((name.into(),tex));}}}
                    let mut chosen=None;for(name,texture)in &self.workspace.thumbs{if !name.to_lowercase().contains(&query){continue;}ui.horizontal(|ui|{ui.image((texture.id(),Vec2::splat(52.)));if ui.button(name).clicked(){chosen=Some(name.clone());}});ui.add_space(5.);}
                    if let Some(name)=chosen{self.workspace.pending_sample=Some(name);}
                }
                if category==6 {ui.small("Complete starting stacks. Applying one replaces the current effects.");for preset in presets::catalog(){if !format!("{} {}",preset.name,preset.description).to_lowercase().contains(&query){continue;}ui.add_space(9.);ui.label(RichText::new(preset.name).strong());ui.small(preset.description);if ui.button("Replace stack…").clicked(){self.workspace.pending_preset=Some(preset.id.into());}}ui.separator();if ui.button("Workflow files…").clicked(){self.show_transfers=true;}}
                if category==7 {ui.small("Custom effects run only after you trust their source.");if ui.button("Manage extensions…").clicked(){self.show_extensions=true;}let plugins=self.extension_plugins.clone();for plugin in plugins {if !plugin.manifest.name.to_lowercase().contains(&query){continue;}ui.separator();ui.label(&plugin.manifest.name);ui.small(&plugin.manifest.description);let enabled=self.session.document.extensions.enabled.contains(&plugin.manifest.id);if ui.add_enabled(enabled,egui::Button::new("Add layer")).clicked(){let before=self.session.document.clone();match self.session.document.add(&plugin.manifest.name,Operation::PythonEffect{plugin_id:plugin.manifest.id,parameters:plugin.manifest.parameters}){Ok(id)=>self.selected=Some(id),Err(e)=>self.workspace.notice=e}self.changed(before);}}}
            });
        });
    }
    fn stack_column(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("layer-column")
            .default_width(252.)
            .width_range(230.0..=340.0)
            .show(ctx, |ui| {
                self.workspace.regions.insert("stack".into(), ui.max_rect());
                ui.add_space(10.);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("LAYERS").strong().size(12.));
                    ui.weak(format!("{}", self.session.document.layers.len()));
                });
                ui.horizontal(|ui| {
                    if icons::button(
                        ui,
                        Icon::Add,
                        "Add layer · opens the content browser",
                        false,
                        true,
                    )
                    .clicked()
                    {
                        self.workspace.browser = true;
                        self.workspace.category = 0;
                    }
                    let selected = self.selected.is_some();
                    for (icon, tip, action) in [
                        (Icon::Copy, "Duplicate layer · Ctrl+D", "duplicate"),
                        (Icon::Delete, "Delete layer · Delete", "delete"),
                        (Icon::Up, "Move layer up", "up"),
                        (Icon::Down, "Move layer down", "down"),
                    ] {
                        let response = icons::button(ui, icon, tip, false, selected);
                        self.workspace
                            .regions
                            .insert(format!("action-{action}"), response.rect);
                        if response.clicked() {
                            let result = self.workspace_action(action);
                            self.ui_result(result);
                        }
                    }
                });
                ui.small("Output at top · drag layers to reorder");
                ui.separator();
                let before = self.session.document.clone();
                let layers = self.session.document.layers.clone();
                let mut moving = None;
                let mut toggle = None;
                egui::ScrollArea::vertical()
                    .id_salt("active-layers")
                    .show(ui, |ui| {
                        for (i, layer) in layers.iter().enumerate().rev() {
                            let selected = self.selected == Some(layer.id);
                            let (r, response) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 48.),
                                egui::Sense::click_and_drag(),
                            );
                            self.workspace
                                .regions
                                .insert(format!("layer-{}", layer.id), r);
                            ui.painter().rect_filled(
                                r.shrink(1.),
                                4.,
                                if selected {
                                    ui.visuals().selection.bg_fill
                                } else {
                                    ui.visuals().widgets.noninteractive.bg_fill
                                },
                            );
                            if selected {
                                ui.painter().rect_filled(
                                    egui::Rect::from_min_size(
                                        r.min + egui::vec2(1., 4.),
                                        egui::vec2(3., 40.),
                                    ),
                                    2.,
                                    Color32::from_rgb(128, 212, 199),
                                );
                            }
                            icons::draw(
                                ui,
                                egui::Rect::from_min_size(
                                    r.min + egui::vec2(8., 15.),
                                    Vec2::splat(18.),
                                ),
                                operation_icon(&layer.operation),
                                if layer.enabled {
                                    ui.visuals().text_color()
                                } else {
                                    Color32::GRAY
                                },
                            );
                            let text_rect = egui::Rect::from_min_max(
                                r.min + egui::vec2(34., 5.),
                                r.max - egui::vec2(32., 5.),
                            );
                            let painter = ui.painter().with_clip_rect(text_rect);
                            painter.text(
                                text_rect.left_top() + egui::vec2(0., 3.),
                                egui::Align2::LEFT_TOP,
                                &layer.name,
                                egui::FontId::proportional(12.5),
                                if layer.enabled {
                                    ui.visuals().text_color()
                                } else {
                                    Color32::GRAY
                                },
                            );
                            painter.text(
                                text_rect.left_bottom() - egui::vec2(0., 3.),
                                egui::Align2::LEFT_BOTTOM,
                                if layer.enabled { "Active" } else { "Bypassed" },
                                egui::FontId::proportional(10.),
                                if layer.enabled {
                                    ui.visuals().weak_text_color()
                                } else {
                                    Color32::from_rgb(214, 175, 110)
                                },
                            );
                            let eye = egui::Rect::from_center_size(
                                egui::pos2(r.right() - 17., r.center().y),
                                Vec2::splat(27.),
                            );
                            icons::draw(
                                ui,
                                eye,
                                if layer.enabled {
                                    Icon::Eye
                                } else {
                                    Icon::Hidden
                                },
                                Color32::from_gray(160),
                            );
                            if ui
                                .interact(
                                    eye,
                                    ui.id().with(("eye", layer.id)),
                                    egui::Sense::click(),
                                )
                                .on_hover_text("Enable or bypass this layer")
                                .clicked()
                            {
                                toggle = Some(layer.id);
                            }
                            if response.clicked() {
                                if matches!(layer.operation, Operation::Reconstruction { .. }) {
                                    let result = self.select_reconstruction_layer(layer.id);
                                    self.ui_result(result);
                                } else {
                                    self.selected = Some(layer.id);
                                    self.parameter_layer = None;
                                    self.refresh_texture = true;
                                    self.workspace.inspector = 0;
                                }
                            }
                            if response.hovered() {
                                icons::draw(
                                    ui,
                                    egui::Rect::from_center_size(
                                        egui::pos2(r.right() - 42., r.center().y),
                                        Vec2::splat(16.),
                                    ),
                                    Icon::Grip,
                                    Color32::GRAY,
                                );
                            }
                            response.dnd_set_drag_payload(layer.id);
                            if response.dnd_hover_payload::<u64>().is_some() {
                                let above = ui.input(|i| {
                                    i.pointer.hover_pos().is_some_and(|p| p.y < r.center().y)
                                });
                                let y = if above { r.top() } else { r.bottom() };
                                ui.painter().hline(
                                    r.x_range(),
                                    y,
                                    egui::Stroke::new(2_f32, Color32::from_rgb(128, 212, 199)),
                                );
                                if let Some(id) = response.dnd_release_payload::<u64>() {
                                    let src = layers.iter().position(|l| l.id == *id).unwrap_or(i);
                                    let insert = i + usize::from(above);
                                    let dest = if src < insert { insert - 1 } else { insert };
                                    moving = Some((*id, dest.min(layers.len() - 1)));
                                }
                            }
                            response.on_hover_text(&layer.name);
                            ui.add_space(3.);
                        }
                        ui.add_space(8.);
                        ui.separator();
                        ui.horizontal(|ui| {
                            if let Some((_, tex)) = &self.workspace.source_thumb {
                                ui.image((tex.id(), Vec2::splat(36.)));
                            }
                            ui.vertical(|ui| {
                                ui.label(RichText::new("Source image").strong());
                                if let Some(source) = &self.session.document.source {
                                    ui.small(&source.name);
                                }
                                ui.weak(format!(
                                    "{} × {}",
                                    self.source_size[0], self.source_size[1]
                                ));
                            });
                        });
                    });
                if let Some(id) = toggle
                    && let Some(layer) =
                        self.session.document.layers.iter_mut().find(|l| l.id == id)
                {
                    layer.enabled = !layer.enabled;
                }
                if let Some((id, dest)) = moving {
                    let result = self.session.document.move_layer(id, dest);
                    self.ui_result(result);
                }
                self.changed(before);
            });
    }
    fn inspector(&mut self, ui: &mut egui::Ui) {
        self.workspace
            .regions
            .insert("inspector".into(), ui.max_rect());
        ui.horizontal(|ui| {
            for (i, label) in ["Layer properties", "Material preview", "Image issues"]
                .iter()
                .enumerate()
            {
                let response = ui.selectable_value(&mut self.workspace.inspector, i, *label);
                self.workspace
                    .regions
                    .insert(format!("inspector-tab-{i}"), response.rect);
            }
        });
        ui.separator();
        if self.workspace.inspector == 0
            && self
                .selected
                .is_some_and(|id| self.session.document.reconstruction_settings(id).is_some())
        {
            self.reconstruction_artist_header(ui);
        }
        egui::ScrollArea::vertical().id_salt("context-inspector").show(ui,|ui|{match self.workspace.inspector{
            0=>{let input=self.selected_input();let before=self.session.document.clone();if self.parameter_layer!=self.selected{self.parameter_text=self.session.document.layers.iter().find(|l|Some(l.id)==self.selected).and_then(|l|if let Operation::PythonEffect{parameters,..}=&l.operation{serde_json::to_string_pretty(parameters).ok()}else{None}).unwrap_or_default();self.parameter_layer=self.selected;}
                let proposal=self.selected.and_then(|id|self.session.document.layers.iter().position(|l|l.id==id)).and_then(|index|self.evaluation.as_ref().and_then(|e|e.diagnostics.iter().find(|(id,_)|index>0&&self.session.document.layers[index-1].id==*id).and_then(|(_,r)|r.proposed_corners)));
                if let Some(layer)=self.session.document.layers.iter_mut().find(|l|Some(l.id)==self.selected){ui.horizontal(|ui|{let response=ui.add(egui::TextEdit::singleline(&mut layer.name).desired_width(260.));self.workspace.regions.insert("layer-name".into(),response.rect);let enabled=ui.checkbox(&mut layer.enabled,"Enabled");self.workspace.regions.insert("reconstruction-enable".into(),enabled.rect);if !layer.enabled{ui.colored_label(Color32::from_rgb(229,185,117),"Bypassed — edits do not affect the result");}});if !matches!(layer.operation,Operation::Reconstruction{..}){super::properties(ui,&mut layer.operation,input.as_deref(),proposal,&mut self.parameter_text);}}else{ui.label("Choose an effect in the content browser, then select its layer to edit it.");}self.changed(before);
                if self.selected.is_some_and(|id|self.session.document.reconstruction_settings(id).is_some()){self.reconstruction_properties(ui);}
            },
            1=>self.material_properties(ui),
            _=>{if let Some(e)=&self.evaluation{let reports=e.diagnostics.clone();if reports.is_empty(){ui.label("Add Analyse source to inspect boundary mismatches and construction drift.");}for(id,report)in reports{ui.horizontal(|ui|{ui.label(RichText::new("Construction and boundaries").strong());if ui.small_button("Show on image").clicked(){self.selected=Some(id);self.workspace.target=Target::Input;self.workspace.mode=ViewMode::Texture;self.diagnostic_overlay=true;self.refresh_texture=true;}});ui.small(format!("Spacing estimate confidence: {:.0}% · this is not a seamlessness score",report.spacing_confidence*100.));for issue in &report.issues{ui.collapsing(&issue.title,|ui|{ui.label(&issue.action);});}ui.small("Overlay: green = smaller opposite-edge colour difference; red = larger. Gold lines are candidate construction edges.");}}}
        }});
    }
    fn material_properties(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.workspace.preview;
        ui.horizontal_wrapped(|ui| {
            ui.label("Lighting");
            egui::ComboBox::from_id_salt("lighting")
                .selected_text(["Studio", "Daylight", "Raking light"][s.light as usize])
                .show_ui(ui, |ui| {
                    for (i, label) in ["Studio", "Daylight", "Raking light"].iter().enumerate() {
                        ui.selectable_value(&mut s.light, i as u32, *label);
                    }
                });
            ui.selectable_value(&mut s.unlit, false, "PBR material");
            ui.selectable_value(&mut s.unlit, true, "Base colour channel")
                .on_hover_text("Inspect base colour without material lighting.");
            ui.add(egui::Slider::new(&mut s.exposure, -3.0..=3.0).text("Exposure"));
            ui.add(
                egui::Slider::new(
                    &mut s.light_angle,
                    -std::f32::consts::PI..=std::f32::consts::PI,
                )
                .text("Light rotation"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::Slider::new(&mut s.tiling, 0.25..=8.0).text("UV repeats"));
            ui.add(egui::Slider::new(&mut s.roughness, 0.04..=1.0).text("Roughness fallback"));
            ui.add(egui::Slider::new(&mut s.metallic, 0.0..=1.0).text("Metallic fallback"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::Slider::new(&mut s.normal_strength, 0.0..=3.0).text("Normal strength"));
            ui.add(egui::Slider::new(&mut s.height_strength, 0.0..=0.15).text("Height bump"));
        });
        ui.small("Use maps aligned to the final tile. Data maps use linear values; normals use OpenGL +Y. Sphere, plane and cube use height for bump; Relief plane intersects the heightfield. Generated normals suppress additional height bump. Preview controls do not alter exports.");
        let before = self.session.document.clone();
        let mut remove = None;
        let mut import = None;
        ui.horizontal_wrapped(|ui| {
            for slot in MapSlot::ALL {
                ui.allocate_ui_with_layout(
                    egui::vec2(146., 100.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        egui::Frame::group(ui.style())
                            .inner_margin(7.)
                            .show(ui, |ui| {
                                ui.set_width(130.);
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(slot.label()).strong());
                                    let asset = self.session.document.material.maps.get(&slot);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(
                                                asset.map_or("Neutral fallback", |a| {
                                                    a.name.as_str()
                                                }),
                                            )
                                            .small(),
                                        )
                                        .truncate(),
                                    );
                                    ui.horizontal(|ui| {
                                        if icons::button(
                                            ui,
                                            Icon::Import,
                                            "Load an aligned material map",
                                            false,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            import = Some(slot);
                                        }
                                        if icons::button(
                                            ui,
                                            Icon::Delete,
                                            "Remove map and use fallback",
                                            false,
                                            asset.is_some(),
                                        )
                                        .clicked()
                                        {
                                            remove = Some(slot);
                                        }
                                    });
                                });
                            });
                    },
                );
            }
        });
        if let Some(slot) = remove {
            self.session.document.material.maps.remove(&slot);
        }
        if let Some(slot) = import
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Material map", &["png", "tif", "tiff", "jpg", "webp"])
                .pick_file()
        {
            let result = self.import_preview_map(slot, &path);
            self.ui_result(result);
        }
        if remove.is_some() {
            self.changed(before);
        }
    }
    pub fn import_preview_map(
        &mut self,
        slot: MapSlot,
        path: &std::path::Path,
    ) -> Result<(), String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let pixels = crate::pixels::Pixels::decode(&bytes)?;
        if slot == MapSlot::Normal && pixels.channels < 3 {
            return Err("Normal maps need RGB channels".into());
        }
        let asset = crate::engine::import_source(
            &path.file_name().unwrap_or_default().to_string_lossy(),
            Some(path.to_string_lossy().into()),
            &bytes,
        )?;
        let before = self.session.document.clone();
        self.session.document.material.maps.insert(slot, asset);
        self.changed(before);
        self.workspace.notice =
            "Material map loaded. Verify alignment against the final tile.".into();
        Ok(())
    }
    pub(super) fn workspace_ui(&mut self, ctx: &egui::Context) {
        let width = ctx.content_rect().width();
        if width < 1320.
            && (!self.workspace.narrow_initialized || self.workspace.previous_width >= 1320.)
        {
            self.workspace.browser = false;
        }
        self.workspace.previous_width = width;
        self.workspace.narrow_initialized = true;
        self.poll(ctx);
        self.extensions_window(ctx);
        self.transfers_window(ctx);
        self.workspace.regions.clear();
        let cmd = ctx.input(|i| i.modifiers.command);
        let shift = ctx.input(|i| i.modifiers.shift);
        if cmd {
            if ctx.input(|i| i.key_pressed(egui::Key::Comma)) {
                self.open_settings();
            }
        }
        if cmd && !self.preferences.open {
            if ctx.input(|i| i.key_pressed(egui::Key::B)) {
                self.workspace.browser = !self.workspace.browser;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::S)) {
                self.choose_save(shift);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::O)) {
                self.choose_open();
            }
            if ctx.input(|i| i.key_pressed(egui::Key::I)) {
                self.choose_import();
            }
            if ctx.input(|i| i.key_pressed(egui::Key::E)) {
                self.show_transfers = true;
            }
        }
        if !ctx.wants_keyboard_input() && !self.preferences.open {
            if cmd {
                if ctx.input(|i| i.key_pressed(egui::Key::D)) {
                    let result = self.workspace_action("duplicate");
                    self.ui_result(result);
                }
                if ctx.input(|i| i.key_pressed(egui::Key::Z)) {
                    if shift { self.redo() } else { self.undo() }
                }
            } else if ctx.input(|i| i.key_pressed(egui::Key::Delete)) && self.selected.is_some() {
                let result = self.workspace_action("delete");
                self.ui_result(result);
            }
        }
        self.workspace_header(ctx);
        self.workspace_status(ctx);
        self.stack_column(ctx);
        self.content_browser(ctx);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.faint_bg_color)
                    .inner_margin(10.),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (mode, icon, tip) in [
                        (ViewMode::Split, Icon::Compare, "Material + 2D texture"),
                        (ViewMode::Texture, Icon::Plane, "2D texture"),
                        (ViewMode::Material, Icon::Sphere, "3D material"),
                        (
                            ViewMode::Compare,
                            Icon::Compare,
                            "Compare layer input and final output",
                        ),
                    ] {
                        if icons::button(ui, icon, tip, self.workspace.mode == mode, true).clicked()
                        {
                            self.workspace.mode = mode;
                        }
                    }
                    ui.separator();
                    for (shape, icon, tip) in [
                        (
                            Shape::Sphere,
                            Icon::Sphere,
                            "Sphere · inspect curvature and UV wrap",
                        ),
                        (
                            Shape::Plane,
                            Icon::Plane,
                            "Plane · inspect scale and grazing light",
                        ),
                        (
                            Shape::Cube,
                            Icon::Cube,
                            "Cube · inspect faces and hard edges",
                        ),
                    ] {
                        icons::button(ui, icon, tip, self.workspace.preview.shape == shape, true)
                            .clicked()
                            .then(|| self.workspace.preview.shape = shape);
                    }
                    let reconstruct =
                        ui.selectable_label(self.reconstruction_authoring_view(), "Reconstruct");
                    self.workspace
                        .regions
                        .insert("reconstruction-open".into(), reconstruct.rect);
                    if reconstruct.clicked() {
                        let result = if let Some(id) = self.selected.filter(|id| {
                            self.session.document.reconstruction_settings(*id).is_some()
                        }) {
                            self.select_reconstruction_layer(id)
                        } else {
                            self.add_reconstruction_layer(Default::default())
                                .map(|_| ())
                        };
                        self.ui_result(result);
                        self.workspace.channel = None;
                        self.refresh_texture = true;
                    }
                    if ui
                        .selectable_label(
                            self.workspace.preview.shape == Shape::Relief,
                            "Relief plane",
                        )
                        .clicked()
                    {
                        self.workspace.preview.shape = Shape::Relief;
                    }
                    if icons::button(
                        ui,
                        Icon::Fit,
                        "Reset camera and fit 2D texture",
                        false,
                        true,
                    )
                    .clicked()
                    {
                        self.workspace.preview.reset_camera();
                        self.zoom = 1.;
                        self.pan = Vec2::ZERO;
                        self.workspace.pixel_exact = false;
                        self.refresh_texture = true;
                    }
                    if icons::button(
                        ui,
                        Icon::Light,
                        "Material and lighting controls",
                        self.workspace.inspector == 1,
                        true,
                    )
                    .clicked()
                    {
                        self.workspace.inspector = 1;
                    }
                    if icons::button(
                        ui,
                        Icon::Inspect,
                        "Image issues and diagnostic overlays",
                        self.workspace.inspector == 2,
                        true,
                    )
                    .clicked()
                    {
                        self.workspace.inspector = 2;
                    }
                });
                ui.separator();
                let inspector_height = if self.workspace.inspector == 0
                    && self.selected.is_some_and(|id| {
                        self.session.document.reconstruction_settings(id).is_some()
                    }) {
                    (ui.available_height() * 0.52).clamp(280., 540.)
                } else if ui.available_height() < 550. {
                    190.
                } else {
                    228.
                };
                let size = egui::vec2(
                    ui.available_width(),
                    (ui.available_height() - inspector_height - 12.).max(120.),
                );
                let gap = 10.;
                let split = matches!(self.workspace.mode, ViewMode::Split | ViewMode::Compare);
                let width = if split { (size.x - gap) * 0.5 } else { size.x };
                ui.horizontal_top(|ui| {
                    if matches!(self.workspace.mode, ViewMode::Split | ViewMode::Material) {
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("MATERIAL").small().strong());
                                ui.weak(format!("{:?}", self.workspace.preview.shape));
                            });
                            let rect = material_view::canvas(
                                ui,
                                &self.material_renderer,
                                egui::vec2(width, size.y - 32.),
                                &mut self.workspace.preview,
                            );
                            if let Some(renderer) = &self.material_renderer
                                && let Ok(renderer) = renderer.lock()
                            {
                                self.workspace.gpu_error = renderer.last_error.clone();
                            }
                            self.workspace
                                .regions
                                .insert("material-canvas".into(), rect);
                        });
                    }
                    if self.workspace.mode == ViewMode::Compare {
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ui.label(
                                RichText::new(if self.workspace.target == Target::Original {
                                    "ORIGINAL SOURCE"
                                } else {
                                    "LAYER INPUT"
                                })
                                .small()
                                .strong(),
                            );
                            self.texture_canvas(ui, egui::vec2(width, size.y - 32.), true);
                        });
                    }
                    if self.workspace.mode != ViewMode::Material {
                        if split {
                            ui.add_space(2.);
                        }
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("2D").small().strong());
                                let previous = self.workspace.target;
                                egui::ComboBox::from_id_salt("texture-target")
                                    .width(112.)
                                    .selected_text(match self.workspace.target {
                                        Target::Final => "Final result",
                                        Target::Original => "Original",
                                        Target::Input => "Layer input",
                                        Target::Layer => "Layer output",
                                    })
                                    .show_ui(ui, |ui| {
                                        for (t, l) in [
                                            (Target::Final, "Final result"),
                                            (Target::Original, "Original"),
                                            (Target::Input, "Layer input"),
                                            (Target::Layer, "Layer output"),
                                        ] {
                                            ui.selectable_value(&mut self.workspace.target, t, l);
                                        }
                                    });
                                if previous != self.workspace.target {
                                    self.selected_output = self.workspace.target == Target::Layer;
                                    self.refresh_texture = true;
                                }
                                let old = self.workspace.channel;
                                egui::ComboBox::from_id_salt("view-channel")
                                    .width(100.)
                                    .selected_text(
                                        self.workspace.channel.map_or("Base colour", |s| s.label()),
                                    )
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut self.workspace.channel,
                                            None,
                                            "Base colour",
                                        );
                                        for slot in MapSlot::ALL {
                                            if self
                                                .session
                                                .document
                                                .material
                                                .maps
                                                .contains_key(&slot)
                                            {
                                                ui.selectable_value(
                                                    &mut self.workspace.channel,
                                                    Some(slot),
                                                    slot.label(),
                                                );
                                            }
                                        }
                                    });
                                if old != self.workspace.channel {
                                    self.refresh_texture = true;
                                }
                            });
                            self.texture_canvas(ui, egui::vec2(width, size.y - 32.), false);
                        });
                    }
                });
                ui.separator();
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), inspector_height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        self.inspector(ui);
                    },
                );
            });
        self.confirmation_windows(ctx);
    }
    fn texture_canvas(&mut self, ui: &mut egui::Ui, size: Vec2, force_input: bool) {
        let show_input = force_input
            || (self.workspace.mode != ViewMode::Compare
                && matches!(self.workspace.target, Target::Original | Target::Input));
        let tex = if !force_input && let Some(slot) = self.workspace.channel {
            self.workspace
                .map_textures
                .get(&slot)
                .map(|(_, t)| t.clone())
        } else if show_input {
            self.source_texture.clone()
        } else if self.reconstruction_requires_raw_map() {
            // A pending or stale normal/height/ID channel must not be labelled
            // with an unrelated colour image while its thumbnail is unavailable.
            self.reconstruction_texture()
        } else {
            self.reconstruction_texture()
                .or_else(|| self.result_texture.clone())
        };
        let height = (size.y - 38.).max(50.);
        let start = ui.cursor().min;
        if let Some(texture) = tex {
            let repeat = if show_input
                || self.workspace.channel.is_some()
                || self.reconstruction_texture().is_some()
            {
                1
            } else {
                self.repeat
            };
            let rect = super::image_pane(
                ui,
                &texture,
                egui::vec2(size.x, height),
                repeat,
                self.zoom,
                self.pan,
                self.boundaries,
                self.workspace.pixel_exact,
            );
            self.workspace.regions.insert(
                if force_input {
                    "input-image"
                } else {
                    "texture-image"
                }
                .into(),
                rect,
            );
            let area = egui::Rect::from_min_size(start, egui::vec2(size.x, height));
            self.workspace.regions.insert(
                if force_input {
                    "input-canvas"
                } else {
                    "texture-canvas"
                }
                .into(),
                area,
            );
            let editing = show_input
                && self.workspace.target != Target::Original
                && self.workspace.channel.is_none();
            let input = self.selected_input();
            if editing {
                let before = self.session.document.clone();
                let mut clipped = ui.new_child(egui::UiBuilder::new().max_rect(area));
                clipped.set_clip_rect(area.intersect(ui.clip_rect()));
                if let Some(layer) = self
                    .session
                    .document
                    .layers
                    .iter_mut()
                    .find(|l| Some(l.id) == self.selected)
                    && let Some(input) = &input
                {
                    super::edit_guides(
                        &mut clipped,
                        rect,
                        [input.width, input.height],
                        &mut layer.operation,
                    );
                }
                self.changed(before);
            }
            if show_input
                && self.diagnostic_overlay
                && let Some(input) = input
                && let Some(report) = self.evaluation.as_ref().and_then(|e| {
                    e.diagnostics
                        .iter()
                        .find(|(id, _)| Some(*id) == self.selected)
                        .map(|(_, r)| r)
                })
            {
                let mut clipped = ui.new_child(egui::UiBuilder::new().max_rect(area));
                clipped.set_clip_rect(area.intersect(ui.clip_rect()));
                super::diagnostic_overlay(&clipped, rect, &input, report);
            }
            let response = ui.interact(
                area,
                ui.id().with("2d-navigation"),
                if !show_input
                    && self.workspace.channel.is_none()
                    && self.reconstruction_authoring_view()
                {
                    egui::Sense::click_and_drag()
                } else {
                    // Preserve the crop/perspective handles' primary-button priority.
                    egui::Sense::drag()
                },
            );
            if !show_input && self.workspace.channel.is_none() {
                self.reconstruction_canvas(ui, rect, area, &response);
            }
            if response.dragged_by(egui::PointerButton::Middle)
                || response.dragged_by(egui::PointerButton::Secondary)
            {
                self.pan += ui.input(|i| i.pointer.delta());
            }
            if response.hovered() {
                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                self.zoom = (self.zoom * (scroll * 0.002).exp()).clamp(0.25, 8.);
            }
        } else {
            let (r, _) = ui.allocate_exact_size(egui::vec2(size.x, height), egui::Sense::hover());
            ui.painter()
                .rect_filled(r, 5., Color32::from_rgb(16, 20, 25));
        }
        ui.horizontal_wrapped(|ui|{if ui.selectable_label(self.workspace.pixel_exact,"1:1").on_hover_text("One display texel per physical screen pixel. Enables full-resolution inspection up to the GPU limit (8192 maximum).").clicked(){self.workspace.pixel_exact=!self.workspace.pixel_exact;self.refresh_texture=true;}for n in [1,3,5]{ui.selectable_value(&mut self.repeat,n,format!("{n}×{n}"));}if icons::button(ui,Icon::Grid,"Show tile boundaries",self.boundaries,true).clicked(){self.boundaries=!self.boundaries;}if icons::button(ui,Icon::Gray,"Grayscale inspection",self.gray,true).clicked(){self.gray=!self.gray;self.refresh_texture=true;}let old=self.mip_level;egui::ComboBox::from_id_salt(ui.id().with("mip")).width(65.).selected_text(if self.mip_level==0{"Base".into()}else{format!("Mip {}",self.mip_level)}).show_ui(ui,|ui|{for n in 0..=4{ui.selectable_value(&mut self.mip_level,n,if n==0{"Base".into()}else{format!("Mip {n}")});}});if old!=self.mip_level{self.refresh_texture=true;}});
    }
}

fn samples() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("Brick", include_bytes!("../../assets/kit/Brick.png")),
        ("Plaster", include_bytes!("../../assets/kit/Plaster.png")),
        ("Roof", include_bytes!("../../assets/kit/Roof.png")),
        ("Stone", include_bytes!("../../assets/kit/Stone.png")),
        ("Wood", include_bytes!("../../assets/kit/Wood.png")),
        ("Paving", include_bytes!("../../assets/kit/Paving.png")),
        ("Reed", include_bytes!("../../assets/kit/Reed.png")),
        ("Iron", include_bytes!("../../assets/kit/Iron.png")),
    ]
}
