//! Owned scratch directories. Unknown files and reparse points are never cleanup targets.
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const OWNER: &str = ".texture-workshop-owner.json";
const LOCK: &str = ".texture-workshop.lock";
#[derive(Serialize, Deserialize)]
struct Owner {
    application: String,
    version: u32,
    kind: String,
    created_seconds: u64,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}
fn safe_path(path: &Path) -> Result<(), String> {
    for component in path.ancestors() {
        if component.as_os_str().is_empty() {
            continue;
        }
        if let Ok(m) = fs::symlink_metadata(component) {
            if linked(&m) {
                return Err("Linked paths are not managed storage".into());
            }
        }
    }
    Ok(())
}
fn owner(path: &Path) -> Result<Owner, String> {
    safe_path(path)?;
    let directory = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !directory.is_dir() {
        return Err("Managed storage must be a directory".into());
    }
    let marker = path.join(OWNER);
    let metadata =
        fs::symlink_metadata(&marker).map_err(|_| "Directory has no ownership metadata")?;
    if linked(&metadata) || !metadata.is_file() || metadata.len() > 4096 {
        return Err("Invalid storage ownership metadata".into());
    }
    let owner: Owner = serde_json::from_slice(&fs::read(marker).map_err(|e| e.to_string())?)
        .map_err(|_| "Invalid storage ownership metadata")?;
    if owner.application != "TextureWorkshop" || owner.version != 1 || owner.kind.is_empty() {
        return Err("Unknown storage ownership".into());
    }
    Ok(owner)
}
fn lock(path: &Path, create: bool) -> Result<File, String> {
    safe_path(path)?;
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if linked(&metadata) || !metadata.is_file() {
            return Err("Invalid storage lock".into());
        }
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(create);
    // Deny all other read/write handles, but permit removal while our exclusive guard is held.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(4);
    }
    let file = options
        .open(path)
        .map_err(|e| format!("Storage is active or its lock is unavailable: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        unsafe extern "C" {
            fn flock(fd: i32, operation: i32) -> i32;
        }
        if unsafe { flock(file.as_raw_fd(), 2 | 4) } != 0 {
            return Err("Storage is active".into());
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        return Err("Storage leases are unsupported on this platform".into());
    }
    Ok(file)
}

pub struct DirectoryLease {
    path: PathBuf,
    _lock: File,
}
impl DirectoryLease {
    pub fn create(root: &Path, prefix: &str) -> Result<Self, String> {
        if prefix.is_empty()
            || !prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("Invalid storage directory prefix".into());
        }
        safe_path(root)?;
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        for _ in 0..10 {
            let mut random = [0u8; 16];
            getrandom::fill(&mut random).map_err(|e| e.to_string())?;
            let id = random
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            let path = root.join(format!("{prefix}-{id}"));
            match fs::create_dir(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
            let result = (|| {
                let guard = lock(&path.join(LOCK), true)?;
                let metadata = Owner {
                    application: "TextureWorkshop".into(),
                    version: 1,
                    kind: prefix.into(),
                    created_seconds: now(),
                };
                fs::write(
                    path.join(OWNER),
                    serde_json::to_vec(&metadata).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                Ok(Self {
                    path: path.clone(),
                    _lock: guard,
                })
            })();
            if result.is_err() {
                let _ = fs::remove_dir_all(&path);
            }
            return result;
        }
        Err("Could not allocate a unique storage directory".into())
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// Locks an existing, recognized directory; never claims an unknown directory.
    pub fn acquire_inactive(path: &Path) -> Result<Self, String> {
        owner(path)?;
        let guard = lock(&path.join(LOCK), false)?;
        owner(path)?;
        Ok(Self {
            path: path.to_owned(),
            _lock: guard,
        })
    }
    /// Removes owned storage while the exclusive guard is still held.
    pub fn remove(self) -> Result<u64, String> {
        owner(&self.path)?;
        let bytes = tree_bytes(&self.path, true)?;
        fs::remove_dir_all(&self.path).map_err(|e| e.to_string())?;
        Ok(bytes)
    }
}
pub fn is_inactive(path: &Path) -> bool {
    DirectoryLease::acquire_inactive(path).is_ok()
}
pub fn remove_inactive(path: &Path) -> Result<u64, String> {
    DirectoryLease::acquire_inactive(path)?.remove()
}
pub struct Scratch {
    lease: Option<DirectoryLease>,
}
impl Scratch {
    pub fn new(root: &Path) -> Result<Self, String> {
        Ok(Self {
            lease: Some(DirectoryLease::create(root, "scratch")?),
        })
    }
    pub fn path(&self) -> &Path {
        self.lease
            .as_ref()
            .expect("scratch lease lives until drop")
            .path()
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(lease) = self.lease.take() {
            let _ = lease.remove();
        }
    }
}
fn tree_bytes(path: &Path, reject_links: bool) -> Result<u64, String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if linked(&metadata) {
        return if reject_links {
            Err("Linked content prevents safe storage removal".into())
        } else {
            Ok(0)
        };
    }
    if metadata.is_file() {
        return Ok(metadata.len());
    }
    if !metadata.is_dir() {
        return Err("Unsupported storage entry".into());
    }
    let mut bytes = 0u64;
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        bytes = bytes.saturating_add(tree_bytes(
            &entry.map_err(|e| e.to_string())?.path(),
            reject_links,
        )?);
    }
    Ok(bytes)
}
pub fn usage(root: &Path) -> Result<u64, String> {
    safe_path(root)?;
    if !root.exists() {
        return Ok(0);
    }
    tree_bytes(root, false)
}
pub fn cleanup(root: &Path, older_than_days: Option<u32>) -> Result<u64, String> {
    safe_path(root)?;
    if !root.exists() {
        return Ok(0);
    }
    let mut removed = 0u64;
    for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let Ok(lease) = DirectoryLease::acquire_inactive(&path) else {
            continue;
        };
        let Ok(metadata) = owner(&path) else { continue };
        if metadata.kind != "scratch" {
            continue;
        }
        if older_than_days.is_some_and(|days| {
            now().saturating_sub(metadata.created_seconds) < u64::from(days) * 86400
        }) {
            continue;
        }
        if let Ok(bytes) = lease.remove() {
            removed = removed.saturating_add(bytes)
        }
    }
    Ok(removed)
}
#[cfg(windows)]
pub fn free_space(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            path: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let existing = path.ancestors().find(|p| p.exists())?;
    let path: Vec<u16> = existing.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut available = 0;
    (unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } != 0)
        .then_some(available)
}
#[cfg(not(windows))]
pub fn free_space(_path: &Path) -> Option<u64> {
    None
}
