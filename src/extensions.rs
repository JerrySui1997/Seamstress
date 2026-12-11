use crate::pixels::Pixels;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

thread_local! {
    static SCRATCH_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// A worker captures its temporary-file location when a request is queued.
pub fn with_scratch_root<T>(root: Option<&Path>, work: impl FnOnce() -> T) -> T {
    struct Restore(Option<PathBuf>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCRATCH_ROOT.with(|cell| {
                cell.replace(self.0.take());
            });
        }
    }
    let previous = SCRATCH_ROOT.with(|cell| cell.replace(root.map(Path::to_path_buf)));
    let _restore = Restore(previous);
    work()
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub api_version: u32,
    pub id: String,
    pub name: String,
    pub entry: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub parameters: serde_json::Value,
}
#[derive(Clone, Debug)]
pub struct Plugin {
    pub manifest: Manifest,
    pub entry: PathBuf,
}
pub fn discover(root: &Path) -> Result<Vec<Plugin>, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let mut plugins = vec![];
    for item in std::fs::read_dir(&root).map_err(|e| e.to_string())? {
        let folder = item.map_err(|e| e.to_string())?.path();
        let path = folder.join("plugin.json");
        if !path.is_file() {
            continue;
        }
        let manifest: Manifest =
            serde_json::from_slice(&std::fs::read(&path).map_err(|e| e.to_string())?)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        if manifest.api_version != 1 {
            return Err(format!("{}: unsupported Python API version", manifest.id));
        }
        if manifest.id.is_empty()
            || !manifest
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return Err("Invalid extension identity".into());
        }
        let base = folder.canonicalize().map_err(|e| e.to_string())?;
        let entry = folder
            .join(&manifest.entry)
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if !base.starts_with(&root)
            || !entry.starts_with(&base)
            || !entry.is_file()
            || Path::new(&manifest.entry).is_absolute()
        {
            return Err("Extension entry must stay inside its own plugin directory".into());
        }
        if plugins
            .iter()
            .any(|p: &Plugin| p.manifest.id == manifest.id)
        {
            return Err(format!("Duplicate extension identity {}", manifest.id));
        }
        plugins.push(Plugin { manifest, entry });
    }
    plugins.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    Ok(plugins)
}
pub fn sdk_directory() -> PathBuf {
    let packaged = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.join("python")));
    if let Some(path) = packaged
        && path.join("texture_workshop").is_dir()
    {
        return path;
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("python")
}
pub fn run(
    python: &Path,
    plugin: &Plugin,
    parameters: &serde_json::Value,
    input: &Pixels,
    timeout: Duration,
) -> Result<Pixels, String> {
    let root = SCRATCH_ROOT
        .with(|cell| cell.borrow().clone())
        .or_else(|| crate::settings::AppPaths::discover().ok().map(|p| p.cache))
        .unwrap_or_else(|| std::env::temp_dir().join("TextureWorkshop").join("cache"));
    let scratch = crate::storage::Scratch::new(&root)?;
    let input_path = scratch.path().join("input.png");
    let output_path = scratch.path().join("output.png");
    let request_path = scratch.path().join("request.json");
    std::fs::write(&input_path, input.png()?).map_err(|e| e.to_string())?;
    std::fs::write(&request_path,serde_json::to_vec(&serde_json::json!({"api_version":1,"input_path":input_path,"output_path":output_path,"parameters":parameters})).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    let log = scratch.path().join("plugin.log");
    let stdout = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let stderr = stdout.try_clone().map_err(|e| e.to_string())?;
    let mut command = std::process::Command::new(python);
    command
        .arg(&plugin.entry)
        .arg(&request_path)
        .current_dir(plugin.entry.parent().unwrap())
        .env("PYTHONPATH", sdk_directory())
        .env("PYTHONNOUSERSITE", "1")
        .stdin(std::process::Stdio::null())
        .stdout(stdout)
        .stderr(stderr);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("Could not launch configured Python: {e}"))?;
    let start = std::time::Instant::now();
    let exit = loop {
        if start.elapsed() > timeout || std::fs::metadata(&log).is_ok_and(|m| m.len() > 1_000_000) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Python extension exceeded its time or output limit".into());
        }
        if let Some(exit) = child.try_wait().map_err(|e| e.to_string())? {
            break exit;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    if !exit.success() {
        let message = std::fs::read_to_string(&log).unwrap_or_default();
        return Err(format!(
            "Python extension failed ({exit}): {}",
            message.chars().take(2000).collect::<String>()
        ));
    }
    let size = std::fs::metadata(&output_path)
        .map_err(|_| "Python extension did not create its output PNG".to_string())?
        .len();
    if size > 160_000_000 {
        return Err("Python extension output exceeds 160MB".into());
    }
    Pixels::decode(&std::fs::read(output_path).map_err(|e| e.to_string())?)
}
