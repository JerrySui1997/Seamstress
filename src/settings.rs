use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StartupPreference {
    #[default]
    Demo,
    LastProject,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedLayout {
    pub window_size: Option<[f32; 2]>,
    pub browser: bool,
    pub inspector: usize,
    pub mode: String,
}
impl Default for SavedLayout {
    fn default() -> Self {
        Self {
            window_size: None,
            browser: true,
            inspector: 0,
            mode: "split".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub schema_version: u32,
    pub theme: ThemePreference,
    pub ui_scale: Option<f32>,
    pub remember_layout: bool,
    pub startup: StartupPreference,
    pub recent_projects: Vec<PathBuf>,
    pub last_project: Option<PathBuf>,
    pub layout: SavedLayout,
    pub last_import_dir: Option<PathBuf>,
    pub last_export_dir: Option<PathBuf>,
    pub cache_dir: Option<PathBuf>,
    pub cleanup_days: Option<u32>,
    pub preview_max_side: usize,
    pub cache_budget_mib: usize,
    pub undo_steps: usize,
    pub history_budget_mib: usize,
    pub recovery_enabled: bool,
    pub recovery_interval_minutes: u64,
    pub recovery_snapshots: usize,
    pub export_dir: Option<PathBuf>,
    pub export_gutter: usize,
    pub normal_flip_y: bool,
    pub python_executable: Option<String>,
    pub extension_dir: Option<String>,
}
impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: 1,
            theme: ThemePreference::Dark,
            ui_scale: None,
            remember_layout: true,
            startup: StartupPreference::Demo,
            recent_projects: vec![],
            last_project: None,
            layout: SavedLayout::default(),
            last_import_dir: None,
            last_export_dir: None,
            cache_dir: None,
            cleanup_days: Some(7),
            preview_max_side: 2048,
            cache_budget_mib: 1024,
            undo_steps: 100,
            history_budget_mib: 256,
            recovery_enabled: true,
            recovery_interval_minutes: 2,
            recovery_snapshots: 5,
            export_dir: None,
            export_gutter: 0,
            normal_flip_y: false,
            python_executable: None,
            extension_dir: None,
        }
    }
}
impl AppSettings {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err("Unsupported settings schema version".into());
        }
        if self
            .ui_scale
            .is_some_and(|v| !v.is_finite() || !(0.75..=2.0).contains(&v))
        {
            return Err("UI scale must be between 0.75 and 2".into());
        }
        if ![512, 1024, 2048].contains(&self.preview_max_side) {
            return Err("Unsupported preview size".into());
        }
        if ![256, 512, 1024, 2048].contains(&self.cache_budget_mib) {
            return Err("Unsupported cache budget".into());
        }
        if !(25..=200).contains(&self.undo_steps) {
            return Err("Undo steps must be between 25 and 200".into());
        }
        if ![128, 256, 512].contains(&self.history_budget_mib) {
            return Err("Unsupported history budget".into());
        }
        if ![1, 2, 5, 10].contains(&self.recovery_interval_minutes) {
            return Err("Unsupported recovery interval".into());
        }
        if !(1..=20).contains(&self.recovery_snapshots) {
            return Err("Recovery snapshot count must be between 1 and 20".into());
        }
        if self.export_gutter > 64 {
            return Err("Export gutter must be between 0 and 64".into());
        }
        if self.cleanup_days.is_some_and(|v| ![1, 7, 30].contains(&v)) {
            return Err("Unsupported cleanup age".into());
        }
        if self
            .layout
            .window_size
            .is_some_and(|s| s.iter().any(|v| !v.is_finite() || *v <= 0.0))
        {
            return Err("Window size must be positive and finite".into());
        }
        for path in self
            .recent_projects
            .iter()
            .chain(self.last_project.iter())
            .chain(self.last_import_dir.iter())
            .chain(self.last_export_dir.iter())
            .chain(self.cache_dir.iter())
            .chain(self.export_dir.iter())
        {
            validate_path(path)?;
        }
        for path in [&self.python_executable, &self.extension_dir]
            .into_iter()
            .flatten()
        {
            validate_path(Path::new(path))?;
        }
        Ok(())
    }
    pub fn note_project(&mut self, path: &Path) {
        self.recent_projects.retain(|p| p != path);
        self.recent_projects.insert(0, path.to_owned());
        self.recent_projects.truncate(10);
        self.last_project = Some(path.to_owned());
    }
    pub fn reset_section(&mut self, index: usize) {
        let d = Self::default();
        match index {
            0 => {
                self.theme = d.theme;
                self.ui_scale = d.ui_scale;
                self.remember_layout = d.remember_layout;
                self.startup = d.startup;
                self.layout = d.layout;
            }
            1 => {
                self.cache_dir = d.cache_dir;
                self.cleanup_days = d.cleanup_days;
            }
            2 => {
                self.preview_max_side = d.preview_max_side;
                self.cache_budget_mib = d.cache_budget_mib;
                self.undo_steps = d.undo_steps;
                self.history_budget_mib = d.history_budget_mib;
            }
            3 => {
                self.recovery_enabled = d.recovery_enabled;
                self.recovery_interval_minutes = d.recovery_interval_minutes;
                self.recovery_snapshots = d.recovery_snapshots;
            }
            4 => {
                self.export_dir = d.export_dir;
                self.export_gutter = d.export_gutter;
                self.normal_flip_y = d.normal_flip_y;
            }
            5 => {
                self.python_executable = d.python_executable;
                self.extension_dir = d.extension_dir;
            }
            _ => {}
        }
    }
}
fn validate_path(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() || !path.is_absolute() {
        Err("Settings paths must be nonempty absolute paths".into())
    } else {
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub settings_file: PathBuf,
    pub cache: PathBuf,
    pub recovery: PathBuf,
    pub logs: PathBuf,
}
impl AppPaths {
    pub fn discover() -> Result<Self, String> {
        #[cfg(windows)]
        {
            let config = std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .ok_or("APPDATA is unavailable")?;
            let local = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .ok_or("LOCALAPPDATA is unavailable")?;
            validate_path(&config)?;
            validate_path(&local)?;
            Ok(Self::for_roots(&config, &local))
        }
        #[cfg(not(windows))]
        {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .ok_or("HOME is unavailable")?;
            validate_path(&home)?;
            let config = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(".config"));
            let local = std::env::var_os("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(".cache"));
            Ok(Self::for_roots(&config, &local))
        }
    }
    pub fn for_roots(config_root: &Path, local_root: &Path) -> Self {
        let local = local_root.join("TextureWorkshop");
        Self {
            settings_file: config_root.join("TextureWorkshop/settings.json"),
            cache: local.join("cache"),
            recovery: local.join("recovery"),
            logs: local.join("logs"),
        }
    }
    pub fn effective_cache(&self, settings: &AppSettings) -> PathBuf {
        settings
            .cache_dir
            .clone()
            .unwrap_or_else(|| self.cache.clone())
    }
    pub fn ensure(&self) -> Result<(), String> {
        for path in [
            self.settings_file
                .parent()
                .ok_or("Settings path has no parent")?,
            &self.cache,
            &self.recovery,
            &self.logs,
        ] {
            fs::create_dir_all(path)
                .map_err(|e| format!("Cannot create {}: {e}", path.display()))?;
        }
        Ok(())
    }
}
pub struct SettingsLoad {
    pub settings: AppSettings,
    pub warning: Option<String>,
}
pub fn load(path: &Path) -> SettingsLoad {
    let result = (|| {
        let metadata = match fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(AppSettings::default()),
            Err(e) => return Err(e.to_string()),
        };
        if metadata.len() > 1024 * 1024 {
            return Err("Settings file exceeds 1 MiB".into());
        }
        let settings: AppSettings =
            serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        settings.validate()?;
        Ok(settings)
    })();
    match result {
        Ok(settings) => SettingsLoad {
            settings,
            warning: None,
        },
        Err(error) => SettingsLoad {
            settings: AppSettings::default(),
            warning: Some(format!(
                "Settings were not loaded; the original file was preserved: {error}"
            )),
        },
    }
}
pub fn save(path: &Path, settings: &AppSettings) -> Result<(), String> {
    settings.validate()?;
    let bytes = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    let name = random
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let temporary = parent.join(format!(".settings-{name}.tmp"));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|e| e.to_string())?;
        file.write_all(&bytes).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        replace(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}
#[cfg(not(windows))]
fn replace(source: &Path, destination: &Path) -> Result<(), String> {
    fs::rename(source, destination).map_err(|e| e.to_string())
}
#[cfg(windows)]
fn replace(source: &Path, destination: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 1 | 8) } == 0 {
        Err(std::io::Error::last_os_error().to_string())
    } else {
        Ok(())
    }
}
