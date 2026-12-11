use super::{Workbench, workspace::ViewMode};
use crate::{
    engine::CachePolicy,
    recovery::{self, RecoveryCandidate, RecoveryManager},
    settings::{self, AppPaths, AppSettings, ThemePreference},
};
use eframe::egui;
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct StorageStats {
    pub cache_bytes: u64,
    pub recovery_bytes: u64,
    pub free_bytes: Option<u64>,
    pub removed_bytes: u64,
}

pub(super) struct PendingRecovery {
    pub id: crate::session::stabilized_paint::PreparationId,
    reply: mpsc::Receiver<crate::bridge::SharedReply>,
    candidate: RecoveryCandidate,
    epoch: u64,
    revision: u64,
}

pub(super) struct PreferencesState {
    pub settings: AppSettings,
    pub draft: AppSettings,
    pub paths: Option<AppPaths>,
    pub open: bool,
    pub section: usize,
    pub search: String,
    pub message: String,
    pub confirm_reset: Option<bool>,
    pub stats: StorageStats,
    pub maintenance: Option<mpsc::Receiver<Result<StorageStats, String>>>,
    pub interpreter_check: Option<mpsc::Receiver<Result<String, String>>>,
    pub recovery: Option<RecoveryManager>,
    pub candidates: Vec<RecoveryCandidate>,
    pub show_recovery: bool,
    pub recovered_source: Option<RecoveryCandidate>,
    pub recovered_revision: Option<u64>,
    pub pending_recovery: Option<PendingRecovery>,
    pub last_snapshot: Instant,
    pub snapshot_revision: Option<u64>,
    pub submitted_selection: Option<u64>,
    pub unattended: bool,
    pub confirm_close: bool,
    pub allow_close: bool,
    pub appearance: Option<(ThemePreference, Option<f32>)>,
    pub auto_persist: bool,
    pub retention_refresh: bool,
    pub clear_refresh: bool,
    pub retention_only: bool,
    pub viewport_size: [f32; 2],
}
impl Default for PreferencesState {
    fn default() -> Self {
        let settings = AppSettings::default();
        Self {
            draft: settings.clone(),
            settings,
            paths: None,
            open: false,
            section: 0,
            search: String::new(),
            message: String::new(),
            confirm_reset: None,
            stats: StorageStats::default(),
            maintenance: None,
            interpreter_check: None,
            recovery: None,
            candidates: vec![],
            show_recovery: false,
            recovered_source: None,
            recovered_revision: None,
            pending_recovery: None,
            last_snapshot: Instant::now(),
            snapshot_revision: None,
            submitted_selection: None,
            unattended: false,
            confirm_close: false,
            allow_close: false,
            appearance: None,
            auto_persist: true,
            retention_refresh: false,
            clear_refresh: false,
            retention_only: false,
            viewport_size: [0.; 2],
        }
    }
}

impl Workbench {
    pub(super) fn request_native_recovery(
        &mut self,
        candidate: RecoveryCandidate,
    ) -> Result<(), String> {
        if self.preferences.pending_recovery.is_some() {
            return Err(
                "Recovery is still finishing. Wait for it or cancel before another recovery."
                    .into(),
            );
        }
        let epoch = self.session.brush_document_epoch();
        let revision = self.session.revision;
        let (id, reply) = self
            .session
            .defer_native_recovery(revision, epoch, candidate.clone())?;
        self.preferences.pending_recovery = Some(PendingRecovery {
            id,
            reply,
            candidate,
            epoch,
            revision,
        });
        Ok(())
    }

    pub(super) fn cancel_native_recovery(&mut self) {
        if let Some(pending) = &self.preferences.pending_recovery {
            self.session.cancel_native_preparation(pending.id);
        }
    }

    pub(super) fn poll_native_recovery(&mut self) {
        let Some(pending) = &self.preferences.pending_recovery else {
            return;
        };
        let result = match pending.reply.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => crate::bridge::SharedReply::from_owned(Err(
                "Recovery preparation disconnected. Retry the snapshot.".into(),
            )),
        };
        let pending = self.preferences.pending_recovery.take().unwrap();
        match result.success_fields() {
            Some(value)
                if pending.epoch.checked_add(1) == Some(self.session.brush_document_epoch())
                    && value["revision"].as_u64() == Some(self.session.revision)
                    && (self.session.revision == pending.revision
                        || pending.revision.checked_add(1) == Some(self.session.revision)) =>
            {
                self.asset_ui.reset_document_view();
                self.selected = self.session.document.layers.last().map(|layer| layer.id);
                self.evaluation = None;
                self.workspace.project_path = pending.candidate.project_path.clone();
                self.workspace.saved = None;
                self.reset_reconstruction_runtime();
                self.preferences_document_opened(None);
                self.preferences.recovered_source = Some(pending.candidate);
                self.preferences.recovered_revision = value["recovered_revision"].as_u64();
                self.dirty_at = Some(Instant::now());
                self.preferences.show_recovery = false;
                self.preferences.message = format!(
                    "Recovered revision {}; save the project to keep it.",
                    value["recovered_revision"]
                );
            }
            None if pending.epoch == self.session.brush_document_epoch() => {
                if let Some(error) = result.error() {
                    self.preferences.message = error.to_owned();
                }
            }
            _ => {}
        }
    }

    pub fn settings(&self) -> &AppSettings {
        &self.preferences.settings
    }
    pub(super) fn recovery_view_state(&self) -> serde_json::Value {
        serde_json::json!({
            "visible":self.preferences.show_recovery,
            "pending":self.preferences.pending_recovery.is_some(),
            "cancel_requested":self.preferences.pending_recovery.as_ref().is_some_and(|pending|self.session.native_preparation_status(pending.id).is_some_and(|status|status.cancel_requested)),
            "unsaved_recovery":self.preferences.recovered_source.is_some() && self.workspace.saved.is_none(),
            "source_revision":self.preferences.recovered_revision,
            "message":self.preferences.message,
        })
    }
    pub fn show_preferences_warning(&mut self, message: String) {
        self.log_event("WARN", &message);
        self.preferences.message = message;
    }
    pub fn suppress_startup_recovery(&mut self) {
        self.preferences.show_recovery = false;
    }
    pub fn settings_is_open(&self) -> bool {
        self.preferences.open
    }
    pub fn open_settings(&mut self) {
        if !self.preferences.open {
            self.preferences.draft = self.preferences.settings.clone();
        }
        self.preferences.open = true;
        self.refresh_storage(false);
    }
    pub fn cancel_settings(&mut self, ctx: &egui::Context) {
        self.preferences.draft = self.preferences.settings.clone();
        self.preferences.open = false;
        self.preferences.confirm_reset = None;
        self.apply_appearance(ctx);
    }
    pub fn configure_settings(&mut self, paths: AppPaths, unattended: bool) -> Result<(), String> {
        paths.ensure()?;
        let loaded = settings::load(&paths.settings_file);
        self.preferences.auto_persist = loaded.warning.is_none();
        self.preferences.message = loaded.warning.unwrap_or_default();
        self.preferences.settings = loaded.settings;
        self.preferences.draft = self.preferences.settings.clone();
        self.preferences.unattended = unattended;
        self.preferences.recovery = Some(RecoveryManager::new(&paths.recovery)?);
        self.preferences.candidates = recovery::candidates(&paths.recovery)?;
        self.preferences.show_recovery = !unattended && !self.preferences.candidates.is_empty();
        let _ = crate::local_logs::write(&paths.logs, "INFO", "Seamstress started");
        self.preferences.paths = Some(paths);
        self.apply_runtime_preferences();
        if self.settings().remember_layout && !unattended {
            let layout = self.settings().layout.clone();
            self.workspace.browser = layout.browser;
            self.workspace.inspector = layout.inspector;
            self.workspace.mode = match layout.mode.as_str() {
                "texture" => ViewMode::Texture,
                "material" => ViewMode::Material,
                "compare" => ViewMode::Compare,
                _ => ViewMode::Split,
            };
            self.workspace.requested_size = layout.window_size;
        }
        if self.settings().cleanup_days.is_some() {
            self.refresh_storage(true);
        }
        self.preferences.retention_refresh = true;
        Ok(())
    }
    pub fn apply_settings(
        &mut self,
        settings: AppSettings,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        settings.validate()?;
        let paths = self
            .preferences
            .paths
            .as_ref()
            .ok_or("Settings storage is unavailable")?;
        let cache = paths.effective_cache(&settings);
        // Use the same writable, non-linked ownership contract as Python jobs.
        drop(crate::storage::Scratch::new(&cache).map_err(|e| format!("Cache folder: {e}"))?);
        settings::save(&paths.settings_file, &settings)?;
        self.preferences.auto_persist = true;
        let old_effective = self.effective_extensions();
        let old_preview = self.settings().preview_max_side;
        let reset_layout = self.settings().layout != settings.layout;
        self.preferences.settings = settings.clone();
        self.preferences.draft = settings;
        self.apply_runtime_preferences();
        if reset_layout {
            let layout = &self.settings().layout;
            let (browser, inspector, mode, size) = (
                layout.browser,
                layout.inspector,
                layout.mode.clone(),
                layout.window_size,
            );
            self.workspace.browser = browser;
            self.workspace.inspector = inspector;
            self.workspace.mode = match mode.as_str() {
                "texture" => ViewMode::Texture,
                "material" => ViewMode::Material,
                "compare" => ViewMode::Compare,
                _ => ViewMode::Split,
            };
            self.workspace.requested_size = Some(size.unwrap_or([1560., 960.]));
        }
        if old_effective != self.effective_extensions() {
            self.preferences_clear_extension_trust();
        }
        if old_preview != self.settings().preview_max_side {
            self.workspace.map_textures.clear();
            self.reconstruction_ui.invalidate_display();
            self.material_presented = 0;
            if let Some(e) = &self.evaluation {
                self.material_presentation.submit_with_limit(
                    e.output.clone(),
                    e.output.clone(),
                    0,
                    false,
                    self.settings().preview_max_side,
                );
            }
        }
        self.session.worker.clear_cache(self.cache_policy());
        self.preferences.retention_refresh = true;
        self.preferences.message = "Settings saved.".into();
        self.log_event("INFO", "Preferences applied");
        self.apply_appearance(ctx);
        self.refresh_storage(false);
        Ok(())
    }
    fn apply_runtime_preferences(&mut self) {
        self.session.history.configure(
            self.settings().undo_steps,
            self.settings().history_budget_mib * 1024 * 1024,
        );
        self.gutter = self.settings().export_gutter;
        self.reconstruction_ui.export_gutter = self.settings().export_gutter;
        self.reconstruction_ui.export_flip = self.settings().normal_flip_y;
        self.refresh_texture = true;
    }
    pub(super) fn cache_policy(&self) -> CachePolicy {
        CachePolicy {
            budget_bytes: self.settings().cache_budget_mib * 1024 * 1024,
            selected: self.selected,
        }
    }
    pub(super) fn effective_extensions(&self) -> (Option<String>, Option<String>) {
        let present = |s: &Option<String>| s.clone().filter(|v| !v.trim().is_empty());
        (
            present(&self.session.document.extensions.python_executable)
                .or_else(|| present(&self.settings().python_executable)),
            present(&self.session.document.extensions.search_path)
                .or_else(|| present(&self.settings().extension_dir)),
        )
    }
    pub(super) fn submit_runtime(&mut self) {
        self.preferences.retention_only = false;
        self.submit_runtime_with_policy(self.cache_policy());
    }
    pub(super) fn submit_retention_refresh(&mut self) {
        let mut policy = self.cache_policy();
        if self.preferences.clear_refresh {
            policy.budget_bytes = 0;
        }
        self.preferences.retention_only = true;
        self.preferences.retention_refresh = false;
        self.preferences.clear_refresh = false;
        self.submit_runtime_with_policy(policy);
    }
    fn submit_runtime_with_policy(&mut self, policy: CachePolicy) {
        let mut extensions = self.session.document.extensions.clone();
        let (python, root) = self.effective_extensions();
        extensions.python_executable = python;
        extensions.search_path = root;
        let scratch = self
            .preferences
            .paths
            .as_ref()
            .map(|p| p.effective_cache(self.settings()));
        let generation = self.session.worker.submit_with_options(
            self.session.document.clone(),
            policy,
            scratch,
            Some(extensions),
        );
        self.bind_live_image_evaluation(generation);
        self.preferences.submitted_selection = self.selected;
        self.dirty_at = None;
    }
    pub(super) fn preferences_clear_extension_trust(&mut self) {
        // Enabled/trusted fields are legacy runtime permission state, not authored pixels.
        self.session.document.extensions.enabled.clear();
        self.session.document.extensions.trusted_root = None;
        if let Some(saved) = &mut self.workspace.saved {
            saved.extensions.enabled.clear();
            saved.extensions.trusted_root = None;
        }
        self.extension_plugins.clear();
        self.dirty_at = Some(Instant::now());
    }
    pub(super) fn apply_appearance(&mut self, ctx: &egui::Context) {
        let settings = if self.preferences.open {
            &self.preferences.draft
        } else {
            self.settings()
        };
        let appearance = (settings.theme.clone(), settings.ui_scale);
        if self.preferences.appearance.as_ref() == Some(&appearance) {
            return;
        }
        match appearance.0 {
            ThemePreference::Dark => ctx.set_theme(egui::Theme::Dark),
            ThemePreference::Light => ctx.set_theme(egui::Theme::Light),
            ThemePreference::System => ctx.set_theme(egui::ThemePreference::System),
        }
        ctx.set_zoom_factor(appearance.1.unwrap_or(1.));
        self.preferences.appearance = Some(appearance);
    }
    pub fn restore_startup_project(&mut self) -> Result<(), String> {
        if self.preferences.unattended {
            return Ok(());
        }
        if self.settings().startup == settings::StartupPreference::LastProject
            && let Some(path) = self.settings().last_project.clone()
        {
            self.load_editor_file(path, true)?;
        }
        Ok(())
    }
    pub(super) fn preferences_document_opened(&mut self, path: Option<&Path>) {
        self.blender_link.document_opened();
        if let Some(manager) = &mut self.preferences.recovery
            && let Err(e) = manager.begin_document()
        {
            self.preferences.message = format!("Recovery disabled for this document: {e}");
            self.preferences.recovery = None;
        }
        self.preferences.last_snapshot = Instant::now();
        self.preferences.snapshot_revision = None;
        self.preferences.recovered_source = None;
        self.preferences.recovered_revision = None;
        if let Some(path) = path {
            self.preferences.settings.note_project(path);
            self.preferences.settings.last_import_dir = path.parent().map(Path::to_path_buf);
            self.persist_session_preferences();
        }
        self.preferences_clear_extension_trust();
    }
    pub(super) fn preferences_saved(&mut self, path: &Path) {
        self.preferences.recovered_revision = None;
        if let Some(manager) = &mut self.preferences.recovery
            && let Err(e) = manager.retire()
        {
            self.preferences.message = format!("Project saved; recovery cleanup failed: {e}");
        }
        if let Some(candidate) = self.preferences.recovered_source.take()
            && let Err(e) = recovery::discard(&candidate)
        {
            self.preferences.message = format!("Project saved; old recovery preserved: {e}");
        }
        self.preferences.snapshot_revision = Some(self.session.revision);
        self.preferences.last_snapshot = Instant::now();
        self.preferences.settings.note_project(path);
        self.persist_session_preferences();
    }
    pub(super) fn persist_session_preferences(&mut self) {
        if !self.preferences.auto_persist {
            return;
        }
        if let Some(paths) = &self.preferences.paths
            && let Err(e) = settings::save(&paths.settings_file, self.settings())
        {
            self.preferences.message = format!("Could not save preferences: {e}");
        }
    }
    pub(super) fn remember_layout(&mut self, ctx: &egui::Context) {
        if self.preferences.unattended || !self.settings().remember_layout {
            return;
        }
        let size = ctx.content_rect().size() * ctx.zoom_factor();
        if size.x >= 1150. && size.y >= 760. {
            self.preferences.settings.layout.window_size = Some([size.x, size.y]);
        }
        self.preferences.settings.layout.browser = self.workspace.browser;
        self.preferences.settings.layout.inspector = self.workspace.inspector;
        self.preferences.settings.layout.mode = format!("{:?}", self.workspace.mode).to_lowercase();
        self.persist_session_preferences();
    }
    pub(super) fn poll_preferences(&mut self) {
        if let Some(rx) = &self.preferences.maintenance
            && let Ok(result) = rx.try_recv()
        {
            match result {
                Ok(stats) => {
                    self.preferences.stats = stats;
                }
                Err(e) => self.preferences.message = e,
            }
            self.preferences.maintenance = None;
        }
        if let Some(rx) = &self.preferences.interpreter_check
            && let Ok(result) = rx.try_recv()
        {
            self.preferences.message = result.unwrap_or_else(|e| e);
            self.preferences.interpreter_check = None;
        }
        if let Some(manager) = &mut self.preferences.recovery
            && let Some(result) = manager.poll()
            && let Err(e) = result
        {
            self.preferences.message = format!("Recovery snapshot failed: {e}");
            self.preferences.snapshot_revision = None;
        }
        let interval = Duration::from_secs(self.settings().recovery_interval_minutes * 60);
        if self.settings().recovery_enabled
            && self.preferences.last_snapshot.elapsed() >= interval
            && self.preferences.snapshot_revision != Some(self.session.revision)
            && self.workspace.saved.as_ref() != Some(&self.session.document)
            && let Some(manager) = &mut self.preferences.recovery
        {
            match manager.request(
                &self.session.document,
                self.workspace.project_path.as_deref(),
                self.session.revision,
                self.preferences.settings.recovery_snapshots,
            ) {
                Ok(()) => {
                    self.preferences.snapshot_revision = Some(self.session.revision);
                    self.preferences.last_snapshot = Instant::now();
                }
                Err(e) => {
                    self.preferences.message = e;
                    self.preferences.last_snapshot = Instant::now();
                }
            }
        }
    }
    pub(super) fn refresh_storage(&mut self, cleanup: bool) {
        if self.preferences.maintenance.is_some() {
            return;
        }
        let Some(paths) = self.preferences.paths.clone() else {
            return;
        };
        let cache = paths.effective_cache(self.settings());
        let days = self.settings().cleanup_days;
        let (tx, rx) = mpsc::channel();
        self.preferences.maintenance = Some(rx);
        std::thread::spawn(move || {
            let result = (|| {
                Ok(StorageStats {
                    removed_bytes: if cleanup {
                        crate::storage::cleanup(&cache, days)?
                    } else {
                        0
                    },
                    cache_bytes: crate::storage::usage(&cache)?,
                    recovery_bytes: crate::storage::usage(&paths.recovery)?,
                    free_bytes: crate::storage::free_space(&cache),
                })
            })();
            let _ = tx.send(result);
        });
    }
    pub(super) fn clear_temporary_files(&mut self) {
        if self.preferences.maintenance.is_some() {
            return;
        }
        let Some(paths) = self.preferences.paths.clone() else {
            return;
        };
        let cache = paths.effective_cache(self.settings());
        let (tx, rx) = mpsc::channel();
        self.preferences.maintenance = Some(rx);
        std::thread::spawn(move || {
            let result = (|| {
                Ok(StorageStats {
                    removed_bytes: crate::storage::cleanup(&cache, None)?,
                    cache_bytes: crate::storage::usage(&cache)?,
                    recovery_bytes: crate::storage::usage(&paths.recovery)?,
                    free_bytes: crate::storage::free_space(&cache),
                })
            })();
            let _ = tx.send(result);
        });
    }
    pub(super) fn default_export_dialog(&self) -> rfd::FileDialog {
        let directory = self
            .settings()
            .export_dir
            .as_ref()
            .or(self.settings().last_export_dir.as_ref());
        let dialog = rfd::FileDialog::new();
        if let Some(path) = directory {
            dialog.set_directory(path)
        } else {
            dialog
        }
    }
    pub(super) fn remember_export(&mut self, path: &Path) {
        self.preferences.settings.last_export_dir = path.parent().map(Path::to_path_buf);
        self.persist_session_preferences();
    }
    pub(super) fn diagnostic_text(&self) -> String {
        let paths = self
            .preferences
            .paths
            .as_ref()
            .map(|p| {
                format!(
                    "Preferences: {}\nCache: {}\nRecovery: {}\nLogs: {}",
                    p.settings_file.display(),
                    p.effective_cache(self.settings()).display(),
                    p.recovery.display(),
                    p.logs.display()
                )
            })
            .unwrap_or_default();
        let jobs = self
            .last_job
            .and_then(|id| self.session.jobs.status(id).ok())
            .map(|s| s.state)
            .unwrap_or_else(|| "idle".into());
        crate::local_logs::redact(&format!(
            "Seamstress {}\nOS: {}\nGPU: {}\nGraphics status: {}\nJobs: {}\nPreview: {} px\nRetained image memory estimate: {} bytes\n{}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            self.workspace
                .gpu_device
                .as_deref()
                .unwrap_or("unavailable"),
            self.workspace.gpu_error.as_deref().unwrap_or("ready"),
            jobs,
            self.settings().preview_max_side,
            self.evaluation.as_ref().map_or(0, |e| e.retained_bytes()),
            paths
        ))
    }
    pub(super) fn log_event(&self, level: &str, message: &str) {
        if let Some(paths) = &self.preferences.paths {
            let _ = crate::local_logs::write(&paths.logs, level, message);
        }
    }
}

pub(super) fn open_folder(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let mut command = std::process::Command::new("explorer.exe");
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    command
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub(super) fn bytes_label(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024. * 1024.))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn paths(name: &str) -> AppPaths {
        let mut id = [0u8; 8];
        getrandom::fill(&mut id).unwrap();
        let root = std::env::current_dir()
            .unwrap()
            .join("outputs")
            .join(format!(
                "settings-integration-{name}-{:x}",
                u64::from_le_bytes(id)
            ));
        AppPaths::for_roots(&root.join("roaming"), &root.join("local"))
    }
    fn snapshot(app: &mut Workbench) {
        app.preferences.last_snapshot = Instant::now() - Duration::from_secs(121);
        app.poll_preferences();
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.preferences.recovery.as_ref().unwrap().busy() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        app.poll_preferences();
    }
    #[test]
    fn recovery_uses_changed_document_and_failed_save_keeps_snapshot() {
        let paths = paths("failed-save");
        let mut app = Workbench::demo().unwrap();
        app.configure_settings(paths.clone(), true).unwrap();
        let original = paths.recovery.parent().unwrap().join("existing.json");
        std::fs::write(&original, b"keep").unwrap();
        let revision = app.revision;
        snapshot(&mut app);
        assert!(app.save_editor_project(original.clone(), false).is_err());
        assert_eq!(std::fs::read(original).unwrap(), b"keep");
        assert_eq!(app.revision, revision);
        drop(app);
        let candidates = recovery::candidates(&paths.recovery).unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(
            recovery::load(&candidates[0]).unwrap().name,
            "Shikumen roof study"
        );
    }
    #[test]
    fn successful_manual_save_retires_recovery_without_an_autosave_dirty_marker() {
        let paths = paths("saved");
        let mut app = Workbench::demo().unwrap();
        app.configure_settings(paths.clone(), true).unwrap();
        snapshot(&mut app);
        assert!(app.workspace.saved.is_none());
        let project = paths.recovery.parent().unwrap().join("saved.twproj.json");
        app.save_editor_project(project.clone(), false).unwrap();
        assert_eq!(app.workspace.saved.as_ref(), Some(&app.document));
        assert!(project.exists());
        drop(app);
        assert!(recovery::candidates(&paths.recovery).unwrap().is_empty());
    }
    #[test]
    fn corrupt_preferences_survive_automatic_recent_project_updates() {
        let paths = paths("corrupt");
        paths.ensure().unwrap();
        std::fs::write(&paths.settings_file, b"broken preferences").unwrap();
        let mut app = Workbench::demo().unwrap();
        app.configure_settings(paths.clone(), true).unwrap();
        app.preferences_saved(&paths.recovery.parent().unwrap().join("example.json"));
        assert_eq!(
            std::fs::read(&paths.settings_file).unwrap(),
            b"broken preferences"
        );
        assert!(!app.preferences.message.is_empty());
    }
    #[test]
    fn appearance_draft_cancel_restores_committed_theme_without_touching_document() {
        let mut app = Workbench::demo().unwrap();
        let ctx = egui::Context::default();
        app.apply_appearance(&ctx);
        let document = app.document.clone();
        app.open_settings();
        app.preferences.draft.theme = ThemePreference::Light;
        app.apply_appearance(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        assert!(!ctx.style().visuals.dark_mode);
        app.cancel_settings(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        assert!(ctx.style().visuals.dark_mode);
        assert_eq!(document, app.document);
    }
    fn grant(app: &mut Workbench) {
        app.document.extensions.enabled = vec!["test-plugin".into()];
        app.document.extensions.trusted_root = Some("trusted-directory".into());
    }
    fn assert_disabled(app: &Workbench) {
        assert!(
            app.document.extensions.enabled.is_empty(),
            "history restored execution permission"
        );
        assert!(app.document.extensions.trusted_root.is_none());
    }
    #[test]
    fn invalidated_default_trust_cannot_return_through_undo_or_redo() {
        let paths = paths("trust-default");
        let mut app = Workbench::demo().unwrap();
        app.configure_settings(paths, true).unwrap();
        grant(&mut app);
        app.bypass_selected();
        app.workspace.saved = Some(app.document.clone());
        let settings_revision = app.revision;
        let mut settings = app.settings().clone();
        settings.python_executable = Some(
            std::env::current_dir()
                .unwrap()
                .join("new-python.exe")
                .to_string_lossy()
                .into(),
        );
        app.apply_settings(settings, &egui::Context::default())
            .unwrap();
        assert_eq!(app.revision, settings_revision);
        assert_eq!(app.workspace.saved.as_ref(), Some(&app.document));
        assert_disabled(&app);
        let revision = app.revision;
        app.undo();
        assert_eq!(app.revision, revision + 1);
        assert_disabled(&app);
        app.redo();
        assert_disabled(&app);
        assert_eq!(app.workspace.saved.as_ref(), Some(&app.document));
    }
    #[test]
    fn unchanged_binding_undo_keeps_current_permission_without_reviving_historical_grants() {
        let mut app = Workbench::demo().unwrap();
        app.bypass_selected(); // History predates the explicit current grant.
        grant(&mut app);
        app.undo();
        assert_eq!(app.document.extensions.enabled, ["test-plugin"]);
        assert_eq!(
            app.document.extensions.trusted_root.as_deref(),
            Some("trusted-directory")
        );
        app.redo();
        assert_eq!(app.document.extensions.enabled, ["test-plugin"]);
        app.workspace.saved = Some(app.document.clone());
        app.bypass_selected();
        app.undo();
        assert_eq!(app.workspace.saved.as_ref(), Some(&app.document));
    }
    #[test]
    fn changed_project_binding_and_project_load_cannot_restore_permission() {
        let paths = paths("trust-project");
        let mut app = Workbench::demo().unwrap();
        app.configure_settings(paths.clone(), true).unwrap();
        grant(&mut app);
        let before = app.document.clone();
        app.document.extensions.python_executable = Some("different-python.exe".into());
        app.changed(before);
        app.preferences_clear_extension_trust();
        app.undo();
        assert_disabled(&app);
        app.redo();
        assert_disabled(&app);
        grant(&mut app);
        app.bypass_selected();
        let project = paths.recovery.parent().unwrap().join("new-project.json");
        std::fs::write(&project, serde_json::to_vec(&app.document).unwrap()).unwrap();
        app.load_editor_file(project, true).unwrap();
        assert_disabled(&app);
        app.undo();
        assert_disabled(&app);
        app.redo();
        assert_disabled(&app);
    }
}
