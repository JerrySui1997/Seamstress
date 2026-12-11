//! Scoped filesystem handles for preset reads and publication.
use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

#[cfg(windows)]
const DELETE: u32 = 0x0001_0000;
#[cfg(windows)]
const GENERIC_READ: u32 = 0x8000_0000;
#[cfg(windows)]
const GENERIC_WRITE: u32 = 0x4000_0000;
#[cfg(windows)]
const FILE_READ_ATTRIBUTES: u32 = 0x0000_0080;
#[cfg(windows)]
const FILE_TRAVERSE: u32 = 0x0000_0020;
#[cfg(windows)]
const FILE_SHARE_READ: u32 = 1;
#[cfg(windows)]
const FILE_SHARE_WRITE: u32 = 2;
#[cfg(windows)]
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

pub(super) struct DirectoryPins {
    handles: Vec<File>,
    directory: PathBuf,
}
impl DirectoryPins {
    pub(super) fn empty() -> Self {
        Self {
            handles: Vec::new(),
            directory: PathBuf::new(),
        }
    }
    pub(super) fn new(directory: &Path) -> Result<Self, String> {
        if !directory.is_absolute() {
            return Err("Preset directory must be absolute".into());
        }
        let mut pins = Self {
            handles: Vec::new(),
            directory: directory.to_owned(),
        };
        for ancestor in directory.ancestors().collect::<Vec<_>>().into_iter().rev() {
            pins.push(ancestor)?;
        }
        Ok(pins)
    }

    /// The caller already holds the parent while creating this next directory.
    pub(super) fn push(&mut self, directory: &Path) -> Result<(), String> {
        let handle = open(directory, true)?;
        self.handles.push(handle);
        self.directory = directory.to_owned();
        Ok(())
    }
    fn last(&self) -> &File {
        self.handles
            .last()
            .expect("Absolute directory has an ancestor")
    }

    /// Publication opens its target parent for writing internally. A retained
    /// owned child prevents this directory becoming empty and gaining a reparse tag.
    pub(super) fn publication(directory: &Path) -> Result<Self, String> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options
                .access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let handle = options.open(directory).map_err(|e| e.to_string())?;
        validate(&handle, directory, true)?;
        Ok(Self {
            handles: vec![handle],
            directory: directory.to_owned(),
        })
    }

    pub(super) fn contains(&self, child: &OwnedFile) -> bool {
        child.path.starts_with(&self.directory) && child.path != self.directory
    }

    /// The retained owned child and ancestor pins protect the directory name
    /// throughout the transition from publication sharing to DELETE ownership.
    pub(super) fn into_cleanup(self, child: &OwnedFile) -> Result<OwnedStage, String> {
        self.cleanup_with(child, || {})
    }

    fn cleanup_with(
        self,
        child: &OwnedFile,
        transition: impl FnOnce(),
    ) -> Result<OwnedStage, String> {
        if self.handles.len() != 1 || !self.contains(child) {
            return Err("Cleanup requires an owned pinned descendant".into());
        }
        #[cfg(windows)]
        let identity = file_identity(self.last())?;
        let directory = self.directory.clone();
        drop(self);
        transition();
        let owned = OwnedStage::open(&directory)?;
        #[cfg(windows)]
        if file_identity(&owned.handle)? != identity {
            return Err("Preset cleanup directory identity changed".into());
        }
        Ok(owned)
    }
}

#[cfg(windows)]
fn file_identity(file: &File) -> Result<FileIdentity, String> {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            file: *mut c_void,
            class: i32,
            information: *mut c_void,
            size: u32,
        ) -> i32;
    }
    let mut identity = FileIdentity {
        volume_serial: 0,
        file_id: [0; 16],
    };
    const FILE_ID_INFO_CLASS: i32 = 18;
    // SAFETY: FILE_ID_INFO is a repr(C) ULONGLONG followed by FILE_ID_128.
    // The writable initialized structure and source handle live through this call.
    let result = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FILE_ID_INFO_CLASS,
            (&mut identity as *mut FileIdentity).cast(),
            std::mem::size_of::<FileIdentity>() as u32,
        )
    };
    if result == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(identity)
}
#[cfg(windows)]
#[derive(PartialEq, Eq)]
#[repr(C)]
struct FileIdentity {
    volume_serial: u64,
    file_id: [u8; 16],
}

pub(super) fn open_read(path: &Path) -> Result<File, String> {
    open(path, false)
}

pub(super) fn open_immutable(path: &Path) -> Result<File, String> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).map_err(|e| e.to_string())?;
    validate(&file, path, false)?;
    Ok(file)
}

pub(super) struct OwnedStage {
    handle: File,
    #[cfg(not(windows))]
    path: PathBuf,
}
impl OwnedStage {
    pub(super) fn open(path: &Path) -> Result<Self, String> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // DELETE permits renaming through this exact retained directory handle.
            options
                .access_mode(DELETE | FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let handle = options.open(path).map_err(|e| e.to_string())?;
        validate(&handle, path, true)?;
        Ok(Self {
            handle,
            #[cfg(not(windows))]
            path: path.to_owned(),
        })
    }
    pub(super) fn remove_empty(&self) -> Result<(), String> {
        #[cfg(windows)]
        {
            dispose_handle(&self.handle)
        }
        #[cfg(not(windows))]
        {
            std::fs::remove_dir(&self.path).map_err(|e| e.to_string())
        }
    }
}

/// Retains the exact create_new identity across writing, verification and cleanup.
pub(super) struct OwnedFile {
    handle: File,
    path: PathBuf,
}
impl OwnedFile {
    pub(super) fn create(path: &Path) -> Result<Self, String> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options
                .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let handle = options.open(path).map_err(|e| e.to_string())?;
        validate(&handle, path, false)?;
        Ok(Self {
            handle,
            path: path.to_owned(),
        })
    }
    pub(super) fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.handle.write_all(bytes).map_err(|e| e.to_string())?;
        self.handle
            .seek(SeekFrom::Start(0))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub(super) fn remove(&self) -> Result<(), String> {
        #[cfg(windows)]
        {
            dispose_handle(&self.handle)
        }
        #[cfg(not(windows))]
        {
            std::fs::remove_file(&self.path).map_err(|e| e.to_string())
        }
    }
    pub(super) fn publish(
        &mut self,
        parent: &DirectoryPins,
        destination: &Path,
    ) -> Result<(), String> {
        if !destination.is_absolute() {
            return Err("Preset publication destination must be absolute".into());
        }
        #[cfg(windows)]
        rename_handle(&self.handle, parent.last(), destination)?;
        #[cfg(not(windows))]
        {
            let _ = parent;
            if destination.exists() {
                return Err("Preset publication destination already exists".into());
            }
            std::fs::rename(&self.path, destination).map_err(|e| e.to_string())?;
        }
        self.path = destination.to_owned();
        Ok(())
    }
}
impl Read for OwnedFile {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.handle.read(buffer)
    }
}

#[cfg(windows)]
#[repr(C)]
struct FileDispositionInfo {
    delete_file: u8,
}

#[cfg(windows)]
fn dispose_handle(file: &File) -> Result<(), String> {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetFileInformationByHandle(
            file: *mut c_void,
            class: i32,
            information: *mut c_void,
            size: u32,
        ) -> i32;
    }
    let information = FileDispositionInfo { delete_file: 1 };
    const FILE_DISPOSITION_INFO_CLASS: i32 = 4;
    // SAFETY: this exact retained owned handle has DELETE access. The repr(C)
    // structure contains the documented one-byte BOOLEAN and lives through the call.
    let result = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FILE_DISPOSITION_INFO_CLASS,
            (&information as *const FileDispositionInfo)
                .cast_mut()
                .cast(),
            std::mem::size_of::<FileDispositionInfo>() as u32,
        )
    };
    if result == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

#[cfg(windows)]
fn rename_handle(source: &File, parent: &File, destination: &Path) -> Result<(), String> {
    use std::{
        ffi::c_void,
        mem::{offset_of, size_of},
        os::windows::{ffi::OsStrExt, io::AsRawHandle},
    };
    #[repr(C)]
    struct FileRenameInfo {
        replace_or_flags: u32,
        root_directory: *mut c_void,
        file_name_length: u32,
        file_name: [u16; 1],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetFileInformationByHandle(
            file: *mut c_void,
            class: i32,
            information: *mut c_void,
            size: u32,
        ) -> i32;
    }
    let _ = parent;
    let name = destination.as_os_str().encode_wide().collect::<Vec<_>>();
    let name_bytes = name
        .len()
        .checked_mul(size_of::<u16>())
        .ok_or("Preset rename name is too long")?;
    let offset = offset_of!(FileRenameInfo, file_name);
    let bytes = offset
        .checked_add(name_bytes)
        .and_then(|bytes| bytes.checked_add(size_of::<u16>()))
        .ok_or("Preset rename buffer is too large")?
        .max(size_of::<FileRenameInfo>());
    let byte_count =
        u32::try_from(bytes).map_err(|_| "Preset rename buffer exceeds Windows limit")?;
    // usize storage has the same alignment as the pointer-bearing Windows structure.
    let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let buffer = storage.as_mut_ptr().cast::<u8>();
    // SAFETY: repr(C) matches FILE_RENAME_INFO's union, HANDLE, DWORD and WCHAR
    // fields. Computed offsets/checked sizes fit the aligned, initialized buffer.
    // Both File handles and the UTF-16 source remain alive through the synchronous call.
    let result = unsafe {
        buffer.cast::<FileRenameInfo>().write(FileRenameInfo {
            replace_or_flags: 0,
            root_directory: std::ptr::null_mut(),
            file_name_length: u32::try_from(name_bytes)
                .map_err(|_| "Preset rename name exceeds Windows limit")?,
            file_name: [0],
        });
        std::ptr::copy_nonoverlapping(name.as_ptr(), buffer.add(offset).cast::<u16>(), name.len());
        const FILE_RENAME_INFO_CLASS: i32 = 3;
        SetFileInformationByHandle(
            source.as_raw_handle(),
            FILE_RENAME_INFO_CLASS,
            buffer.cast(),
            byte_count,
        )
    };
    if result == 0 {
        return Err(format!(
            "Could not publish preset: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn open(path: &Path, directory: bool) -> Result<File, String> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if directory {
            // Ancestors need identity/attribute queries, not directory enumeration rights.
            options.access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE);
        }
        options
            .share_mode(if directory {
                FILE_SHARE_READ
            } else {
                FILE_SHARE_READ | FILE_SHARE_WRITE
            })
            .custom_flags(
                FILE_FLAG_OPEN_REPARSE_POINT
                    | if directory {
                        FILE_FLAG_BACKUP_SEMANTICS
                    } else {
                        0
                    },
            );
    }
    let handle = options
        .open(path)
        .map_err(|e| format!("Cannot pin preset path {}: {e}", path.display()))?;
    validate(&handle, path, directory)?;
    Ok(handle)
}
fn validate(handle: &File, path: &Path, directory: bool) -> Result<(), String> {
    let metadata = handle.metadata().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err("Preset paths cannot be reparse aliases".into());
        }
    }
    #[cfg(not(windows))]
    if std::fs::symlink_metadata(path)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_symlink()
    {
        return Err("Preset paths cannot be symbolic links".into());
    }
    if metadata.is_dir() != directory || (!directory && !metadata.is_file()) {
        return Err("Preset path has an unexpected file type".into());
    }
    let _ = path;
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn disposition_info_matches_windows_boolean_layout() {
        assert_eq!(std::mem::size_of::<FileDispositionInfo>(), 1);
        assert_eq!(std::mem::align_of::<FileDispositionInfo>(), 1);
        assert_eq!(std::mem::offset_of!(FileDispositionInfo, delete_file), 0);
    }
    fn junction(path: &Path, target: &Path) -> std::io::Result<()> {
        use std::{
            ffi::c_void,
            os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        };
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn DeviceIoControl(
                file: *mut c_void,
                code: u32,
                input: *const u8,
                input_bytes: u32,
                output: *mut c_void,
                output_bytes: u32,
                returned: *mut u32,
                overlapped: *mut c_void,
            ) -> i32;
        }
        let file = OpenOptions::new()
            .access_mode(GENERIC_WRITE)
            .share_mode(7)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let target = target.as_os_str().encode_wide().collect::<Vec<_>>();
        let target = String::from_utf16(&target).unwrap();
        let substitute = format!("\\??\\{}", target.trim_start_matches("\\\\?\\"))
            .encode_utf16()
            .collect::<Vec<_>>();
        let name_bytes = (substitute.len() * 2) as u16;
        let mut data = Vec::new();
        data.extend_from_slice(&0xa0000003u32.to_le_bytes());
        data.extend_from_slice(&(8 + name_bytes + 4).to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&name_bytes.to_le_bytes());
        data.extend_from_slice(&(name_bytes + 2).to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        for character in substitute {
            data.extend_from_slice(&character.to_le_bytes());
        }
        data.extend_from_slice(&[0; 4]);
        let mut returned = 0;
        // SAFETY: synchronous test-only mount-point control uses the complete
        // length-delimited REPARSE_DATA_BUFFER and a live directory handle.
        let result = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                0x000900a4,
                data.as_ptr(),
                data.len() as u32,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if result == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    #[test]
    fn readonly_capture_then_pinned_child_blocks_in_place_junction_mutation() {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let root = std::env::temp_dir().join(format!(
            "tw-preset-reparse-{:x}",
            u64::from_le_bytes(random)
        ));
        let directory = root.join("directory");
        let outside = root.join("outside");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("sentinel"), b"outside").unwrap();
        let capture = DirectoryPins::new(&directory).unwrap();
        assert_eq!(
            junction(&directory, &outside).unwrap_err().raw_os_error(),
            Some(32)
        );
        let anchor = OwnedFile::create(&directory.join("anchor")).unwrap();
        let publication = DirectoryPins::publication(&directory).unwrap();
        drop(capture);
        assert_eq!(
            junction(&directory, &outside).unwrap_err().raw_os_error(),
            Some(145)
        );
        assert!(std::fs::rename(&directory, root.join("moved")).is_err());
        anchor.remove().unwrap();
        drop(anchor);
        drop(publication);
        junction(&directory, &outside)
            .expect("The same fixture can mutate an unlocked empty directory");
        assert_eq!(
            std::fs::read(directory.join("sentinel")).unwrap(),
            b"outside"
        );
        std::fs::remove_dir(&directory).unwrap();
        assert_eq!(std::fs::read(outside.join("sentinel")).unwrap(), b"outside");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn retained_owned_leaf_moves_without_overwriting_and_cleans_only_its_identity() {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let root =
            std::env::temp_dir().join(format!("tw-preset-owned-{:x}", u64::from_le_bytes(random)));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let source = root.join("source");
        let destination = root.join("destination");
        let mut owned = OwnedFile::create(&source).unwrap();
        owned.write(b"owned").unwrap();
        assert!(std::fs::write(&source, b"changed").is_err());
        assert!(std::fs::rename(&source, root.join("moved")).is_err());
        std::fs::write(&destination, b"foreign").unwrap();
        let pins = DirectoryPins::publication(&root).unwrap();
        assert!(owned.publish(&pins, &destination).is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), b"foreign");
        owned.publish(&pins, &root.join("published")).unwrap();
        assert!(std::fs::write(root.join("published"), b"changed").is_err());
        owned.remove().unwrap();
        drop(owned);
        assert!(!root.join("published").exists());
        assert_eq!(std::fs::read(&destination).unwrap(), b"foreign");
        drop(pins);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cleanup_reopens_same_directory_while_owned_child_protects_transition() {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let root = std::env::temp_dir().join(format!(
            "tw-preset-cleanup-{:x}",
            u64::from_le_bytes(random)
        ));
        let directory = root.join("directory");
        let outside = root.join("outside");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("sentinel"), b"outside").unwrap();
        let owned = OwnedFile::create(&directory.join("owned")).unwrap();
        let pins = DirectoryPins::publication(&directory).unwrap();
        let cleanup = pins
            .cleanup_with(&owned, || {
                assert!(std::fs::rename(&directory, root.join("moved")).is_err());
                assert_eq!(
                    junction(&directory, &outside).unwrap_err().raw_os_error(),
                    Some(145)
                );
            })
            .unwrap();
        owned.remove().unwrap();
        drop(owned);
        cleanup.remove_empty().unwrap();
        drop(cleanup);
        assert!(!directory.exists());
        assert_eq!(std::fs::read(outside.join("sentinel")).unwrap(), b"outside");
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn characterize_directory_rename_sharing() {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let root =
            std::env::temp_dir().join(format!("tw-preset-handle-{:x}", u64::from_le_bytes(random)));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let parent = root.join("managed");
        let staging = root.join("stage");
        std::fs::create_dir(&parent).unwrap();
        std::fs::create_dir(&staging).unwrap();
        use std::os::windows::fs::OpenOptionsExt;
        let pins = DirectoryPins {
            directory: parent.clone(),
            handles: vec![
                OpenOptions::new()
                    .access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                    .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(&parent)
                    .unwrap(),
            ],
        };
        let stage = OwnedStage::open(&staging).unwrap();
        let name = "a".repeat(64);
        let destination = parent.join(&name);
        let empty = rename_handle(&stage.handle, pins.last(), &destination);
        eprintln!("empty stage with target pins: {empty:?}");
        drop(pins);
        drop(stage);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(empty.is_ok());
    }

    #[test]
    fn characterize_directory_rename_with_locked_leaf() {
        use std::os::windows::fs::OpenOptionsExt;
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let root =
            std::env::temp_dir().join(format!("tw-preset-leaf-{:x}", u64::from_le_bytes(random)));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let parent = root.join("managed");
        let staging = root.join("stage");
        std::fs::create_dir(&parent).unwrap();
        std::fs::create_dir(&staging).unwrap();
        std::fs::write(staging.join("leaf"), b"owned").unwrap();
        let pins = DirectoryPins {
            directory: parent.clone(),
            handles: vec![
                OpenOptions::new()
                    .access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                    .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(&parent)
                    .unwrap(),
            ],
        };
        let stage = OwnedStage::open(&staging).unwrap();
        let leaf = open_immutable(&staging.join("leaf")).unwrap();
        let name = "b".repeat(64);
        let destination = parent.join(&name);
        let locked = rename_handle(&stage.handle, pins.last(), &destination);
        eprintln!("stage with immutable leaf: {locked:?}");
        drop(leaf);
        assert!(locked.is_err());
        rename_handle(&stage.handle, pins.last(), &destination).unwrap();
        drop(stage);
        drop(pins);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            std::mem::size_of::<usize>(),
            8,
            "Characterized Windows x64 ABI"
        );
    }
}
