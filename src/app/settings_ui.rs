use super::{
    Workbench,
    preferences::{bytes_label, open_folder},
};
use crate::settings::{StartupPreference, ThemePreference};
use eframe::egui::{self, RichText};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

const SECTIONS: [&str; 7] = [
    "General & Interface",
    "Storage & Cache",
    "Performance & Memory",
    "Saving & Recovery",
    "Export Defaults",
    "Extensions",
    "About & Diagnostics",
];
const SEARCH: [&str; 7] = [
    "theme appearance dark light system scale window layout startup recent project history",
    "cache storage folder temporary cleanup disk location free space",
    "performance memory ram preview resolution undo history budget",
    "saving recovery autosave snapshots interval restore",
    "export defaults png padding gutter normal opengl directx folder",
    "extensions python interpreter plugin trusted executable directory",
    "about diagnostics logs version gpu graphics jobs",
];

impl Workbench {
    pub(super) fn preferences_ui(&mut self, ctx: &egui::Context) {
        let viewport = ctx.content_rect().size();
        self.preferences.viewport_size = [viewport.x, viewport.y];
        self.poll_preferences();
        self.apply_appearance(ctx);
        if self.preferences.open {
            self.settings_window(ctx);
        }
        self.recovery_window(ctx);
        self.close_confirmation(ctx);
    }
    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let available = ctx.content_rect().size();
        let width = (available.x - 24.).clamp(320., 820.);
        // Resize bounds cover the content; leave room for the title, frame and footer.
        let height = (available.y - 100.).clamp(180., 640.);
        let shown = egui::Window::new("Settings")
            .id(egui::Id::new("workshop-settings"))
            .open(&mut open)
            .default_width(width)
            .max_width(width)
            .default_height(height)
            .max_height(height)
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.preferences.search)
                        .hint_text("Search settings…")
                        .desired_width(ui.available_width()),
                );
                self.workspace
                    .regions
                    .insert("settings-search".into(), search.rect);
                let query = self.preferences.search.trim().to_lowercase();
                let matches: Vec<_> = (0..SECTIONS.len())
                    .filter(|i| {
                        query.split_whitespace().all(|word| {
                            SEARCH[*i].contains(word) || SECTIONS[*i].to_lowercase().contains(word)
                        })
                    })
                    .collect();
                if !matches.contains(&self.preferences.section)
                    && let Some(first) = matches.first()
                {
                    self.preferences.section = *first;
                }
                ui.separator();
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((width * 0.24).clamp(95., 185.));
                        egui::ScrollArea::vertical()
                            .id_salt("settings-navigation")
                            .max_height((height - 170.).max(100.))
                            .show(ui, |ui| {
                                for index in &matches {
                                    let r = ui.selectable_label(
                                        self.preferences.section == *index,
                                        SECTIONS[*index],
                                    );
                                    self.workspace
                                        .regions
                                        .insert(format!("settings-section-{index}"), r.rect);
                                    if r.clicked() {
                                        self.preferences.section = *index;
                                    }
                                }
                            });
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_width((width - (width * 0.24).clamp(95., 185.) - 48.).max(180.));
                        egui::ScrollArea::vertical()
                            .id_salt("settings-content")
                            .max_height((height - 170.).max(100.))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width().max(180.));
                                if matches.is_empty() {
                                    ui.label("No matching settings.");
                                    return;
                                }
                                ui.heading(SECTIONS[self.preferences.section]);
                                ui.add_space(8.);
                                match self.preferences.section {
                                    0 => self.general_settings(ui, ctx),
                                    1 => self.storage_settings(ui),
                                    2 => self.performance_settings(ui),
                                    3 => self.recovery_settings(ui),
                                    4 => self.export_settings(ui),
                                    5 => self.extension_settings(ui),
                                    _ => self.about_settings(ui, ctx),
                                }
                            });
                    });
                });
                ui.separator();
                if !self.preferences.message.is_empty() {
                    ui.label(&self.preferences.message);
                }
                let valid = self.preferences.draft.validate();
                if let Err(error) = &valid {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Reset section…").clicked() {
                        self.preferences.confirm_reset = Some(false);
                    }
                    if ui.button("Reset all preferences…").clicked() {
                        self.preferences.confirm_reset = Some(true);
                    }
                    let apply = ui.add_enabled(
                        valid.is_ok() && self.preferences.paths.is_some(),
                        egui::Button::new("Apply"),
                    );
                    self.workspace
                        .regions
                        .insert("settings-apply".into(), apply.rect);
                    if apply.clicked() {
                        let result = self.apply_settings(self.preferences.draft.clone(), ctx);
                        if let Err(e) = result {
                            self.preferences.message = e;
                        }
                    }
                    let cancel = ui.button("Cancel");
                    self.workspace
                        .regions
                        .insert("settings-cancel".into(), cancel.rect);
                    if cancel.clicked() {
                        self.cancel_settings(ctx);
                    }
                });
            });
        if let Some(shown) = shown {
            self.workspace
                .regions
                .insert("settings-window".into(), shown.response.rect);
        }
        if !open {
            self.cancel_settings(ctx);
        }
        if let Some(all) = self.preferences.confirm_reset {
            egui::Window::new("Reset preferences?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER,egui::Vec2::ZERO).show(ctx,|ui| {
                ui.label(if all{"Reset all preference values?"}else{"Reset this section's preference values?"});
                ui.small("Changes take effect when you Apply. Projects and recovery snapshots are preserved.");
                ui.horizontal(|ui| {
                    if ui.button("Reset preferences").clicked(){
                        if all {for index in 0..7{self.preferences.draft.reset_section(index);}}else{self.preferences.draft.reset_section(self.preferences.section);}
                        self.preferences.confirm_reset=None;
                    }
                    if ui.button("Keep preferences").clicked(){self.preferences.confirm_reset=None;}
                });
            });
        }
    }
    fn general_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let draft = &mut self.preferences.draft;
        let appearance = egui::ComboBox::from_label("Appearance")
            .selected_text(format!("{:?}", draft.theme))
            .show_ui(ui, |ui| {
                for (theme, label, key) in [
                    (ThemePreference::Dark, "Dark", "dark"),
                    (ThemePreference::Light, "Light", "light"),
                    (ThemePreference::System, "System", "system"),
                ] {
                    let response = ui.selectable_value(&mut draft.theme, theme, label);
                    self.workspace
                        .regions
                        .insert(format!("settings-theme-{key}"), response.rect);
                }
            });
        self.workspace
            .regions
            .insert("settings-appearance".into(), appearance.response.rect);
        let scale = egui::ComboBox::from_label("UI scale")
            .selected_text(
                draft
                    .ui_scale
                    .map_or("System".into(), |s| format!("{:.0}%", s * 100.)),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut draft.ui_scale, None, "System");
                for scale in [0.75, 1., 1.25, 1.5, 1.75, 2.] {
                    let response = ui.selectable_value(
                        &mut draft.ui_scale,
                        Some(scale),
                        format!("{:.0}%", scale * 100.),
                    );
                    self.workspace.regions.insert(
                        format!("settings-scale-{}", (scale * 100.) as u32),
                        response.rect,
                    );
                }
            });
        self.workspace
            .regions
            .insert("settings-scale".into(), scale.response.rect);
        ui.checkbox(
            &mut draft.remember_layout,
            "Remember window and panel layout",
        );
        if ui.button("Reset workspace layout").clicked() {
            draft.layout = Default::default();
        }
        egui::ComboBox::from_label("On startup")
            .selected_text(if draft.startup == StartupPreference::Demo {
                "Show starter material"
            } else {
                "Reopen last saved project"
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut draft.startup,
                    StartupPreference::Demo,
                    "Show starter material",
                );
                ui.selectable_value(
                    &mut draft.startup,
                    StartupPreference::LastProject,
                    "Reopen last saved project",
                );
            });
        ui.separator();
        ui.strong("Recent projects");
        for path in self.preferences.draft.recent_projects.clone() {
            if ui.link(path.display().to_string()).clicked() {
                self.workspace.pending_file = Some((path, true));
                self.cancel_settings(ctx);
            }
        }
        if ui.button("Clear recent projects").clicked() {
            self.preferences.draft.recent_projects.clear();
            self.preferences.draft.last_project = None;
        }
    }
    fn storage_settings(&mut self, ui: &mut egui::Ui) {
        let Some(paths) = self.preferences.paths.clone() else {
            ui.label("User storage is unavailable.");
            return;
        };
        ui.label("Temporary-file folder");
        optional_folder(ui, &mut self.preferences.draft.cache_dir, &paths.cache);
        ui.small("New jobs use the applied location. Running jobs finish in their original folder. Old locations can be opened and cleaned separately.");
        egui::ComboBox::from_label("Clean abandoned temporary files")
            .selected_text(
                self.preferences
                    .draft
                    .cleanup_days
                    .map_or("Off".into(), |d| format!("After {d} days")),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.preferences.draft.cleanup_days, None, "Off");
                for days in [1, 7, 30] {
                    ui.selectable_value(
                        &mut self.preferences.draft.cleanup_days,
                        Some(days),
                        format!("After {days} days"),
                    );
                }
            });
        ui.separator();
        ui.label(format!(
            "Temporary storage: {}",
            bytes_label(self.preferences.stats.cache_bytes)
        ));
        if let Some(free) = self.preferences.stats.free_bytes {
            ui.label(format!("Available disk space: {}", bytes_label(free)));
        }
        ui.label(format!(
            "Recovery snapshots: {}",
            bytes_label(self.preferences.stats.recovery_bytes)
        ));
        if self.preferences.stats.removed_bytes > 0 {
            ui.label(format!(
                "Last cleanup removed {}",
                bytes_label(self.preferences.stats.removed_bytes)
            ));
        }
        if self.preferences.maintenance.is_some() {
            ui.spinner();
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Refresh usage").clicked() {
                self.refresh_storage(false);
            }
            if ui.button("Open applied cache folder").clicked() {
                let result = open_folder(&paths.effective_cache(self.settings()));
                self.preference_result(result);
            }
            if ui
                .add_enabled(
                    self.preferences.maintenance.is_none(),
                    egui::Button::new("Clear inactive temporary files"),
                )
                .clicked()
            {
                self.clear_temporary_files();
            }
        });
        ui.small("Cleanup preserves current jobs, projects, exports, recovery snapshots and session files.");
        ui.separator();
        for (label, path) in [
            ("Preferences", paths.settings_file),
            ("Recovery", paths.recovery),
            ("Logs", paths.logs),
        ] {
            ui.label(format!("{label}: {}", path.display()));
        }
    }
    fn performance_settings(&mut self, ui: &mut egui::Ui) {
        let draft = &mut self.preferences.draft;
        egui::ComboBox::from_label("Preview maximum side")
            .selected_text(format!("{} px", draft.preview_max_side))
            .show_ui(ui, |ui| {
                for limit in [512, 1024, 2048] {
                    ui.selectable_value(&mut draft.preview_max_side, limit, format!("{limit} px"));
                }
            });
        ui.small("Applies to 2D, 3D and reconstruction display. Exports use native resolution; 1:1 inspection uses the graphics limit.");
        egui::ComboBox::from_label("Intermediate-image cache budget")
            .selected_text(format!("{} MiB", draft.cache_budget_mib))
            .show_ui(ui, |ui| {
                for limit in [256, 512, 1024, 2048] {
                    ui.selectable_value(&mut draft.cache_budget_mib, limit, format!("{limit} MiB"));
                }
            });
        ui.small("A soft limit for reusable intermediates. Active source, final image, selected layer, Python boundaries and running jobs need additional memory.");
        ui.add(egui::Slider::new(&mut draft.undo_steps, 25..=200).text("Undo steps"));
        egui::ComboBox::from_label("Reconstruction history budget")
            .selected_text(format!("{} MiB", draft.history_budget_mib))
            .show_ui(ui, |ui| {
                for limit in [128, 256, 512] {
                    ui.selectable_value(
                        &mut draft.history_budget_mib,
                        limit,
                        format!("{limit} MiB"),
                    );
                }
            });
        ui.small("Undo and redo share this budget. The nearest previous state is retained.");
        ui.separator();
        ui.label(format!(
            "Retained image estimate: {}",
            bytes_label(self.evaluation.as_ref().map_or(0, |e| e.retained_bytes()) as u64)
        ));
        ui.label(format!(
            "Reconstruction history estimate: {}",
            bytes_label(self.session.history.retained_bytes() as u64)
        ));
        ui.small("These estimates count shared image allocations once; they are not total process RAM or measured graphics memory.");
        if ui.button("Clear releasable memory").clicked() {
            let policy = crate::engine::CachePolicy {
                budget_bytes: 0,
                selected: self.selected,
            };
            self.session.worker.clear_cache(policy);
            self.preferences.clear_refresh = true;
            self.preferences.retention_refresh = true;
            self.preferences.message =
                "Releasing optional intermediates. Current images and undo history are retained."
                    .into();
        }
    }
    fn recovery_settings(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(
            &mut self.preferences.draft.recovery_enabled,
            "Save recovery snapshots",
        );
        egui::ComboBox::from_label("Snapshot interval")
            .selected_text(format!(
                "{} minutes",
                self.preferences.draft.recovery_interval_minutes
            ))
            .show_ui(ui, |ui| {
                for minutes in [1, 2, 5, 10] {
                    ui.selectable_value(
                        &mut self.preferences.draft.recovery_interval_minutes,
                        minutes,
                        format!("{minutes} minutes"),
                    );
                }
            });
        ui.add(
            egui::Slider::new(&mut self.preferences.draft.recovery_snapshots, 1..=20)
                .text("Snapshots per document"),
        );
        ui.small("Snapshots capture changed documents separately. They do not overwrite your project or clear its unsaved marker.");
        ui.separator();
        if ui.button("Inspect available recovery snapshots…").clicked() {
            if let Some(paths) = &self.preferences.paths {
                match crate::recovery::candidates(&paths.recovery) {
                    Ok(c) => {
                        self.preferences.candidates = c;
                        self.preferences.show_recovery = true;
                    }
                    Err(e) => self.preferences.message = e,
                }
            }
        }
        if let Some(paths) = &self.preferences.paths {
            let path = paths.recovery.clone();
            if ui.button("Open recovery folder").clicked() {
                let result = open_folder(&path);
                self.preference_result(result);
            }
        }
    }
    fn export_settings(&mut self, ui: &mut egui::Ui) {
        ui.label("Default export folder");
        let default = self
            .preferences
            .settings
            .last_export_dir
            .clone()
            .unwrap_or_default();
        optional_folder(ui, &mut self.preferences.draft.export_dir, &default);
        ui.small("Use the remembered export folder when no default is selected.");
        ui.add(
            egui::Slider::new(&mut self.preferences.draft.export_gutter, 0..=64)
                .text("Wrap padding (pixels)"),
        );
        egui::ComboBox::from_label("Reconstruction normal export")
            .selected_text(if self.preferences.draft.normal_flip_y {
                "DirectX −Y"
            } else {
                "OpenGL +Y"
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut self.preferences.draft.normal_flip_y,
                    false,
                    "OpenGL +Y",
                );
                ui.selectable_value(
                    &mut self.preferences.draft.normal_flip_y,
                    true,
                    "DirectX −Y",
                );
            });
        ui.small("PNG export. Dialog choices and explicit scripting parameters override these defaults. Existing output files are preserved.");
    }
    fn extension_settings(&mut self, ui: &mut egui::Ui) {
        ui.label("Default Python executable");
        optional_file(ui, &mut self.preferences.draft.python_executable, true);
        ui.label("Default extension folder");
        optional_file(ui, &mut self.preferences.draft.extension_dir, false);
        if ui
            .add_enabled(
                self.preferences.interpreter_check.is_none(),
                egui::Button::new("Test Python interpreter"),
            )
            .clicked()
        {
            let python = self
                .preferences
                .draft
                .python_executable
                .clone()
                .or(self.effective_extensions().0);
            if let Some(python) = python {
                let (tx, rx) = mpsc::channel();
                self.preferences.interpreter_check = Some(rx);
                std::thread::spawn(move || {
                    let _ = tx.send(test_python(&python));
                });
            } else {
                self.preferences.message = "Choose a Python executable first.".into();
            }
        }
        if self.preferences.interpreter_check.is_some() {
            ui.spinner();
        }
        ui.separator();
        ui.strong("Current document");
        let (python, root) = self.effective_extensions();
        ui.label(format!(
            "Python: {} ({})",
            python.as_deref().unwrap_or("not configured"),
            if self
                .session
                .document
                .extensions
                .python_executable
                .as_ref()
                .is_some_and(|p| !p.is_empty())
            {
                "project override"
            } else {
                "user default"
            }
        ));
        ui.label(format!(
            "Extensions: {} ({})",
            root.as_deref().unwrap_or("not configured"),
            if self
                .session
                .document
                .extensions
                .search_path
                .as_ref()
                .is_some_and(|p| !p.is_empty())
            {
                "project override"
            } else {
                "user default"
            }
        ));
        ui.small("Apply changed defaults before rescanning. Each opened or recovered project requires explicit trust.");
        ui.collapsing("Project path overrides", |ui| {
            let before = self.session.document.clone();
            optional_file(
                ui,
                &mut self.session.document.extensions.python_executable,
                true,
            );
            optional_file(ui, &mut self.session.document.extensions.search_path, false);
            if before.extensions.python_executable
                != self.session.document.extensions.python_executable
                || before.extensions.search_path != self.session.document.extensions.search_path
            {
                self.preferences_clear_extension_trust();
                self.changed(before);
            }
        });
        if ui.button("Rescan extensions").clicked() {
            let result = root
                .as_deref()
                .ok_or("Choose an extension folder".to_string())
                .and_then(|root| crate::extensions::discover(Path::new(root)));
            match result {
                Ok(plugins) => {
                    self.extension_plugins = plugins;
                    self.session.document.extensions.trusted_root = root
                        .as_deref()
                        .and_then(|p| std::fs::canonicalize(p).ok())
                        .map(|p| p.to_string_lossy().into_owned());
                    self.preferences.message =
                        "Extensions scanned. Enable only trusted code.".into();
                }
                Err(e) => self.preferences.message = e,
            }
        }
        for plugin in self.extension_plugins.clone() {
            ui.separator();
            ui.label(RichText::new(&plugin.manifest.name).strong());
            ui.small(&plugin.manifest.description);
            let mut enabled = self
                .session
                .document
                .extensions
                .enabled
                .contains(&plugin.manifest.id);
            if ui
                .checkbox(&mut enabled, "Enable trusted extension")
                .changed()
            {
                self.session
                    .document
                    .extensions
                    .enabled
                    .retain(|id| id != &plugin.manifest.id);
                if enabled {
                    self.session
                        .document
                        .extensions
                        .enabled
                        .push(plugin.manifest.id.clone());
                }
                self.submit_runtime();
            }
            if ui
                .add_enabled(enabled, egui::Button::new("Add effect layer"))
                .clicked()
            {
                let before = self.session.document.clone();
                match self.session.document.add(
                    &plugin.manifest.name,
                    crate::document::Operation::PythonEffect {
                        plugin_id: plugin.manifest.id,
                        parameters: plugin.manifest.parameters,
                    },
                ) {
                    Ok(id) => self.selected = Some(id),
                    Err(e) => self.preferences.message = e,
                }
                self.changed(before);
            }
        }
        // Trust is per-open-document runtime state; it does not make a saved document dirty.
        if let Some(saved) = &mut self.workspace.saved {
            saved.extensions.enabled = self.session.document.extensions.enabled.clone();
            saved.extensions.trusted_root = self.session.document.extensions.trusted_root.clone();
        }
    }
    fn about_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(self.diagnostic_text());
        ui.horizontal_wrapped(|ui| {
            if ui.button("Copy diagnostics").clicked() {
                ctx.copy_text(self.diagnostic_text());
                self.preferences.message = "Diagnostics copied.".into();
            }
            if ui.button("Open logs").clicked()
                && let Some(paths) = &self.preferences.paths
            {
                let result = open_folder(&paths.logs);
                self.preference_result(result);
            }
        });
        ui.small("Local logs rotate at 5 MiB each, up to five files. Copied diagnostics omit access tokens and image bytes.");
    }
    fn preference_result(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            self.preferences.message = e;
        }
    }
    fn recovery_window(&mut self, ctx: &egui::Context) {
        if !self.preferences.show_recovery {
            return;
        }
        let mut open = true;
        egui::Window::new("Recover unsaved work")
            .open(&mut open)
            .collapsible(false)
            .default_width(560.)
            .show(ctx, |ui| {
                ui.label("Recovery snapshots are separate from saved projects. Recovering replaces the current document.");
                let pending = self.preferences.pending_recovery.is_some();
                if let Some(recovery) = &self.preferences.pending_recovery {
                    let cancelled = self.session.native_preparation_status(recovery.id)
                        .is_some_and(|status| status.cancel_requested);
                    ui.label(if cancelled { "Cancelling recovery…" } else { "Preparing recovery…" });
                    let response = ui.add_enabled(!cancelled, egui::Button::new("Cancel recovery"));
                    self.workspace.regions.insert("recovery-cancel-preparation".into(), response.rect);
                    if response.clicked() {
                        self.cancel_native_recovery();
                    }
                }
                if self.preferences.candidates.is_empty() {
                    ui.label("No inactive recovery snapshots are available.");
                }
                let mut remove = None;
                for (index, candidate) in self.preferences.candidates.clone().iter().enumerate() {
                    ui.separator();
                    ui.strong(&candidate.name);
                    ui.small(format!("Revision {} · timestamp {}", candidate.revision, candidate.timestamp));
                    if let Some(path) = &candidate.project_path {
                        ui.small(path.display().to_string());
                    }
                    ui.horizontal(|ui| {
                        let response = ui.add_enabled(!pending, egui::Button::new("Recover and replace"));
                        self.workspace.regions.insert(format!("recovery-prepare-{index}"), response.rect);
                        if response.clicked() {
                            let result = self.request_native_recovery(candidate.clone());
                            self.preference_result(result);
                        }
                        if ui.add_enabled(!pending, egui::Button::new("Discard snapshot")).clicked() {
                            match crate::recovery::discard(candidate) {
                                Ok(()) => remove = Some(index),
                                Err(error) => self.preferences.message = error,
                            }
                        }
                    });
                }
                if let Some(index) = remove {
                    self.preferences.candidates.remove(index);
                }
                if ui.button("Later").clicked() {
                    self.cancel_native_recovery();
                    self.preferences.show_recovery = false;
                }
            });
        if !open {
            self.cancel_native_recovery();
            self.preferences.show_recovery = false;
        }
    }
    pub(super) fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.preferences.allow_close {
            return;
        }
        if !self.preferences.unattended
            && self.workspace.saved.as_ref() != Some(&self.session.document)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.preferences.confirm_close = true;
        } else {
            self.finish_close(ctx);
        }
    }
    fn finish_close(&mut self, ctx: &egui::Context) {
        if let Some(manager) = &mut self.preferences.recovery
            && let Err(e) = manager.retire()
        {
            self.preferences.message = e;
        }
        self.remember_layout(ctx);
        self.log_event("INFO", "Seamstress closed");
        self.preferences.allow_close = true;
        self.preferences.confirm_close = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    fn close_confirmation(&mut self, ctx: &egui::Context) {
        if !self.preferences.confirm_close {
            return;
        }
        egui::Window::new("Save changes before closing?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("The current material has unsaved changes.");
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        self.choose_save(false);
                        if self.workspace.saved.as_ref() == Some(&self.session.document) {
                            self.finish_close(ctx);
                        }
                    }
                    if ui.button("Discard changes").clicked() {
                        if let Some(candidate) = self.preferences.recovered_source.take() {
                            let _ = crate::recovery::discard(&candidate);
                        }
                        self.finish_close(ctx);
                    }
                    if ui.button("Cancel").clicked() {
                        self.preferences.confirm_close = false;
                    }
                });
            });
    }
}

fn optional_folder(ui: &mut egui::Ui, value: &mut Option<PathBuf>, default: &Path) {
    let mut text = value
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        if ui
            .add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text(if default.as_os_str().is_empty() {
                        "Remember last folder".into()
                    } else {
                        default.display().to_string()
                    })
                    .desired_width(240.),
            )
            .changed()
        {
            *value = if text.trim().is_empty() {
                None
            } else {
                Some(PathBuf::from(&text))
            };
        }
        if ui.button("Browse…").clicked()
            && let Some(path) = rfd::FileDialog::new().pick_folder()
        {
            *value = Some(path);
        }
        if ui.button("Use default").clicked() {
            *value = None;
        }
    });
}
fn optional_file(ui: &mut egui::Ui, value: &mut Option<String>, executable: bool) {
    let mut text = value.clone().unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        if ui
            .add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text(if executable {
                        "Python executable"
                    } else {
                        "Extension folder"
                    })
                    .desired_width(240.),
            )
            .changed()
        {
            *value = if text.trim().is_empty() {
                None
            } else {
                Some(text.clone())
            };
        }
        if ui.button("Browse…").clicked() {
            let path = if executable {
                rfd::FileDialog::new()
                    .add_filter("Executable", &["exe"])
                    .pick_file()
            } else {
                rfd::FileDialog::new().pick_folder()
            };
            if let Some(path) = path {
                *value = Some(path.to_string_lossy().into_owned());
            }
        }
        if ui.button("Clear").clicked() {
            *value = None;
        }
    });
}
fn test_python(path: &str) -> Result<String, String> {
    let mut command = std::process::Command::new(path);
    command
        .arg("--version")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let start = Instant::now();
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            let output = child.wait_with_output().map_err(|e| e.to_string())?;
            if !output.status.success() {
                return Err("Python interpreter check failed".into());
            }
            return Ok(format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
            .chars()
            .take(500)
            .collect());
        }
        if start.elapsed() > Duration::from_secs(3) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Python interpreter check timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
