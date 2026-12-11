//! Crash recovery is isolated per live application instance and per document.
//! A single worker owns serialization and disk writes; retirement drains that
//! worker before deleting a document, so a late write cannot resurrect it.
use crate::{document::Document, storage::DirectoryLease};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{BufReader, Write},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};

const FORMAT: &str = "texture-workshop-recovery-v1";
const OWNER: &str = ".recovery-document.json";

#[derive(Clone, Debug)]
pub struct RecoveryCandidate {
    pub path: PathBuf,
    pub name: String,
    pub project_path: Option<PathBuf>,
    pub revision: u64,
    pub timestamp: u64,
    root: PathBuf,
    instance: PathBuf,
    document_id: String,
    snapshot: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Owner {
    format: String,
    document_id: String,
}
#[derive(Serialize, Deserialize)]
struct Snapshot {
    format: String,
    document_id: String,
    revision: u64,
    timestamp: u64,
    name: String,
    project_path: Option<PathBuf>,
    document: Document,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asset_archive: Option<String>,
}

// Scanning and rotation only need ownership/display metadata. IgnoredAny and a
// streaming reader skip embedded image/geometry data without allocating it.
#[derive(Deserialize)]
struct SnapshotHeader {
    format: String,
    document_id: String,
    revision: u64,
    timestamp: u64,
    name: String,
    project_path: Option<PathBuf>,
    #[serde(rename = "document")]
    _document: serde::de::IgnoredAny,
}
struct Job {
    document: Document,
    project: Option<PathBuf>,
    revision: u64,
    keep: usize,
    id: String,
}
#[derive(Default)]
struct State {
    pending: Option<Job>,
    active: bool,
    stop: bool,
    result: Option<Result<(), String>>,
    committed_revision: Option<u64>,
}
type Shared = Arc<(Mutex<State>, Condvar)>;

pub struct RecoveryManager {
    lease: DirectoryLease,
    id: String,
    revision: Option<u64>,
    shared: Shared,
    worker: Option<JoinHandle<()>>,
}

impl RecoveryManager {
    pub fn new(root: &Path) -> Result<Self, String> {
        let lease = DirectoryLease::create(root, "recovery")?;
        let id = unique_id()?;
        let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let worker_shared = shared.clone();
        let instance = lease.path().to_path_buf();
        let worker = thread::Builder::new()
            .name("document-recovery".into())
            .spawn(move || run_worker(worker_shared, instance))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            lease,
            id,
            revision: None,
            shared,
            worker: Some(worker),
        })
    }

    pub fn request(
        &mut self,
        document: &Document,
        project: Option<&Path>,
        revision: u64,
        keep: usize,
    ) -> Result<(), String> {
        if !(1..=20).contains(&keep) {
            return Err("Keep between 1 and 20 recovery snapshots".into());
        }
        if self.revision.is_some_and(|previous| revision < previous) {
            return Ok(());
        }
        let (mutex, wake) = &*self.shared;
        let mut state = mutex
            .lock()
            .map_err(|_| "Recovery worker state is unavailable")?;
        if self.revision == Some(revision)
            && (state.active
                || state.pending.is_some()
                || state.committed_revision == Some(revision))
        {
            return Ok(());
        }
        state.pending = Some(Job {
            document: document.clone(),
            project: project.map(Path::to_path_buf),
            revision,
            keep,
            id: self.id.clone(),
        });
        self.revision = Some(revision);
        wake.notify_one();
        Ok(())
    }

    pub fn poll(&mut self) -> Option<Result<(), String>> {
        self.shared.0.lock().ok()?.result.take()
    }

    pub fn busy(&self) -> bool {
        self.shared
            .0
            .lock()
            .map(|s| s.active || s.pending.is_some())
            .unwrap_or(false)
    }

    pub fn retire(&mut self) -> Result<(), String> {
        let (mutex, wake) = &*self.shared;
        let mut state = mutex
            .lock()
            .map_err(|_| "Recovery worker state is unavailable")?;
        while state.active || state.pending.is_some() {
            state = wake
                .wait(state)
                .map_err(|_| "Recovery worker state is unavailable")?;
        }
        // A failed snapshot does not prevent explicit save/discard retirement.
        state.result = None;
        state.committed_revision = None;
        let directory = self.lease.path().join(&self.id);
        if directory.try_exists().map_err(|e| e.to_string())? {
            validate_document(&directory, &self.id)?;
            validate_document_contents(&directory, &self.id)?;
            fs::remove_dir_all(directory).map_err(|e| e.to_string())?;
        }
        self.revision = None;
        Ok(())
    }

    pub fn begin_document(&mut self) -> Result<(), String> {
        let id = unique_id()?;
        self.retire()?;
        self.id = id;
        Ok(())
    }
}

impl Drop for RecoveryManager {
    fn drop(&mut self) {
        let (mutex, wake) = &*self.shared;
        if let Ok(mut state) = mutex.lock() {
            state.stop = true;
            wake.notify_one();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        // The instance lease releases after the worker joins. Unretired data stays.
    }
}

fn run_worker(shared: Shared, instance: PathBuf) {
    let (mutex, wake) = &*shared;
    loop {
        let job = {
            let mut state = mutex.lock().unwrap();
            while state.pending.is_none() && !state.stop {
                state = wake.wait(state).unwrap();
            }
            if state.pending.is_none() && state.stop {
                break;
            }
            state.active = true;
            state.pending.take().unwrap()
        };
        let revision = job.revision;
        let result = write_snapshot(&instance, job);
        let mut state = mutex.lock().unwrap();
        state.active = false;
        if result.is_ok() {
            state.committed_revision = Some(revision);
        }
        // Bound completion storage too, preserving an unobserved failure.
        if !matches!(state.result, Some(Err(_))) {
            state.result = Some(result);
        }
        wake.notify_all();
    }
}

fn unique_id() -> Result<String, String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(format!("doc-{:032x}", u128::from_le_bytes(bytes)))
}

fn write_snapshot(instance: &Path, job: Job) -> Result<(), String> {
    plain_directory(instance)?;
    let directory = instance.join(&job.id);
    initialize_document_with(&directory, &job.id, atomic_new)?;
    validate_document(&directory, &job.id)?;
    let asset_archive = if job.document.asset.is_some() {
        Some(
            base64::engine::general_purpose::STANDARD
                .encode(crate::asset::archive::encode(&job.document)?),
        )
    } else {
        None
    };
    let legacy_document = if asset_archive.is_some() {
        Document::default()
    } else {
        job.document.clone()
    };
    let snapshot = Snapshot {
        format: FORMAT.into(),
        document_id: job.id.clone(),
        revision: job.revision,
        timestamp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        name: job.document.name.clone(),
        project_path: job.project,
        document: legacy_document,
        asset_archive,
    };
    let path = directory.join(format!("snapshot-{:020}.json", snapshot.revision));
    atomic_new(
        &path,
        &serde_json::to_vec(&snapshot).map_err(|e| e.to_string())?,
    )?;
    // Rotation occurs only after a durable replacement has been committed.
    let mut snapshots = read_snapshots(&directory, &job.id)?;
    snapshots.sort_by_key(|(_, snapshot)| std::cmp::Reverse(snapshot.revision));
    for (path, _) in snapshots.into_iter().skip(job.keep) {
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn initialize_document_with(
    directory: &Path,
    id: &str,
    commit: impl FnOnce(&Path, &[u8]) -> Result<(), String>,
) -> Result<(), String> {
    if !directory.try_exists().map_err(|e| e.to_string())? {
        let owner = Owner {
            format: FORMAT.into(),
            document_id: id.into(),
        };
        let bytes = serde_json::to_vec(&owner).map_err(|e| e.to_string())?;
        fs::create_dir(directory).map_err(|e| e.to_string())?;
        if let Err(error) = commit(&directory.join(OWNER), &bytes) {
            // Only this call created the directory. Remove it only if it is
            // still a plain, empty directory; any unexpected data is preserved.
            // atomic_new cleans up the temporary file it created on failure.
            if plain_directory(directory).is_ok() {
                let _ = fs::remove_dir(directory);
            }
            return Err(error);
        }
    }
    Ok(())
}

fn atomic_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if path.exists() {
        return Err("Recovery snapshot already exists".into());
    }
    let temporary = path.with_extension(format!("{}.tmp", unique_id()?));
    let result = (|| {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)
            .map_err(|e| e.to_string())?;
        file.write_all(bytes).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        fs::rename(&temporary, path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

/// Lists the newest complete snapshot for each inactive owned document.
pub fn candidates(root: &Path) -> Result<Vec<RecoveryCandidate>, String> {
    if !root.try_exists().map_err(|e| e.to_string())? {
        return Ok(vec![]);
    }
    plain_directory(root)?;
    let root = fs::canonicalize(root).map_err(|e| e.to_string())?;
    let mut found = vec![];
    for entry in fs::read_dir(&root).map_err(|e| e.to_string())? {
        let instance = entry.map_err(|e| e.to_string())?.path();
        if !is_recovery_instance(&instance) {
            continue;
        }
        let Ok(_lease) = DirectoryLease::acquire_inactive(&instance) else {
            continue;
        };
        for entry in fs::read_dir(&instance).map_err(|e| e.to_string())? {
            let directory = entry.map_err(|e| e.to_string())?.path();
            let Some(id) = directory.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if validate_document(&directory, id).is_err() {
                continue;
            }
            let Ok(mut snapshots) = read_snapshots(&directory, id) else {
                continue;
            };
            snapshots.sort_by_key(|(_, snapshot)| std::cmp::Reverse(snapshot.revision));
            if let Some((path, snapshot)) = snapshots.into_iter().next() {
                found.push(RecoveryCandidate {
                    path: path.clone(),
                    snapshot: path,
                    name: snapshot.name,
                    project_path: snapshot.project_path,
                    revision: snapshot.revision,
                    timestamp: snapshot.timestamp,
                    root: root.clone(),
                    instance: instance.clone(),
                    document_id: id.into(),
                });
            }
        }
    }
    found.sort_by_key(|c| std::cmp::Reverse((c.timestamp, c.revision)));
    Ok(found)
}

pub fn load(candidate: &RecoveryCandidate) -> Result<Document, String> {
    load_with_revision(candidate).map(|(document, _)| document)
}

/// Tries the selected snapshot, then older revisions of this same owned
/// document. The lease stays held throughout, and failed decodes are dropped
/// before the next attempt. Returns the revision actually recovered.
pub fn load_with_revision(candidate: &RecoveryCandidate) -> Result<(Document, u64), String> {
    load_prepared(candidate, &|| false).map(|(document, revision, _lease)| (document, revision))
}

pub(crate) fn load_prepared(
    candidate: &RecoveryCandidate,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Document, u64, DirectoryLease), String> {
    load_prepared_controlled(
        candidate,
        cancelled,
        &crate::asset::stabilization::control::Counters::default(),
    )
}
pub(crate) fn load_prepared_controlled(
    candidate: &RecoveryCandidate,
    cancelled: &dyn Fn() -> bool,
    counters: &crate::asset::stabilization::control::Counters,
) -> Result<(Document, u64, DirectoryLease), String> {
    let (document, revision, lease, _capacity) =
        load_prepared_capacity(candidate, cancelled, counters, &Default::default())?;
    Ok((document, revision, lease))
}
pub(crate) fn load_prepared_work(
    candidate: &RecoveryCandidate,
    cancelled: &dyn Fn() -> bool,
    control: &mut crate::asset::stabilization::control::WorkControl,
) -> Result<(Document, u64, DirectoryLease), String> {
    let (document, revision, lease, capacity) =
        load_prepared_capacity(candidate, cancelled, &control.counters, &control.scratch)?;
    control.retain(capacity);
    Ok((document, revision, lease))
}
fn load_prepared_capacity(
    candidate: &RecoveryCandidate,
    cancelled: &dyn Fn() -> bool,
    counters: &crate::asset::stabilization::control::Counters,
    budget: &crate::asset::stabilization::control::ScratchBudget,
) -> Result<
    (
        Document,
        u64,
        DirectoryLease,
        crate::asset::stabilization::control::ScratchPermit,
    ),
    String,
> {
    if cancelled() {
        return Err("Recovery preparation cancelled".into());
    }
    let (lease, directory) = protect_candidate(candidate)?;
    let selected = read_snapshot_header(&candidate.path, &candidate.document_id)?;
    match load_document(
        &candidate.path,
        &candidate.document_id,
        cancelled,
        counters,
        budget,
    ) {
        Ok((document, capacity)) => Ok((document, selected.revision, lease, capacity)),
        Err(selected_error) => {
            let mut older = read_snapshots(&directory, &candidate.document_id)?;
            older.retain(|(_, header)| header.revision < selected.revision);
            older.sort_by_key(|(_, header)| std::cmp::Reverse(header.revision));
            for (path, header) in older {
                if cancelled() {
                    return Err("Recovery preparation cancelled".into());
                }
                if let Ok((document, capacity)) =
                    load_document(&path, &candidate.document_id, cancelled, counters, budget)
                {
                    return Ok((document, header.revision, lease, capacity));
                }
            }
            Err(format!(
                "Recovery revision {} is invalid and no older valid snapshot exists: {selected_error}",
                selected.revision
            ))
        }
    }
}

fn load_document(
    path: &Path,
    id: &str,
    cancelled: &dyn Fn() -> bool,
    counters: &crate::asset::stabilization::control::Counters,
    budget: &crate::asset::stabilization::control::ScratchBudget,
) -> Result<
    (
        Document,
        crate::asset::stabilization::control::ScratchPermit,
    ),
    String,
> {
    if cancelled() {
        return Err("Recovery preparation cancelled".into());
    }
    let snapshot = read_snapshot(path, id)?;
    let (mut document, capacity) = if let Some(archive) = snapshot.asset_archive {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(archive)
            .map_err(|e| e.to_string())?;
        crate::asset::archive::decode_with_capacity(&bytes, cancelled, counters, budget)?
    } else {
        (
            Document::from_json(
                &serde_json::to_string(&snapshot.document).map_err(|e| e.to_string())?,
            )?,
            budget.reserve(0)?,
        )
    };
    if cancelled() {
        return Err("Recovery preparation cancelled".into());
    }
    document.extensions.enabled.clear();
    document.extensions.trusted_root = None;
    Ok((document, capacity))
}

pub fn discard(candidate: &RecoveryCandidate) -> Result<(), String> {
    let (_lease, directory) = protect_candidate(candidate)?;
    // Validate the selected snapshot too, never trusting a path supplied by a caller.
    read_snapshot_header(&candidate.path, &candidate.document_id)?;
    validate_document_contents(&directory, &candidate.document_id)?;
    fs::remove_dir_all(directory).map_err(|e| e.to_string())
}

fn protect_candidate(candidate: &RecoveryCandidate) -> Result<(DirectoryLease, PathBuf), String> {
    if candidate.path != candidate.snapshot
        || candidate.instance.parent() != Some(candidate.root.as_path())
    {
        return Err("Invalid recovery candidate ownership".into());
    }
    plain_directory(&candidate.root)?;
    if !is_recovery_instance(&candidate.instance) {
        return Err("Recovery instance is not owned".into());
    }
    let lease = DirectoryLease::acquire_inactive(&candidate.instance)?;
    let directory = candidate.instance.join(&candidate.document_id);
    validate_document(&directory, &candidate.document_id)?;
    if candidate.path.parent() != Some(directory.as_path()) {
        return Err("Invalid recovery snapshot location".into());
    }
    Ok((lease, directory))
}

fn is_recovery_instance(path: &Path) -> bool {
    if plain_directory(path).is_err() {
        return false;
    }
    let owner = path.join(".texture-workshop-owner.json");
    if plain_file(&owner).is_err() {
        return false;
    }
    fs::read(owner)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|owner| owner["version"] == 1 && owner["kind"] == "recovery")
}

fn validate_document(path: &Path, id: &str) -> Result<(), String> {
    if !id
        .strip_prefix("doc-")
        .is_some_and(|hex| hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err("Invalid recovery document identity".into());
    }
    plain_directory(path)?;
    let owner_path = path.join(OWNER);
    plain_file(&owner_path)?;
    let owner: Owner = serde_json::from_slice(&fs::read(owner_path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if owner.format != FORMAT || owner.document_id != id {
        return Err("Unowned recovery document".into());
    }
    Ok(())
}

fn read_snapshots(directory: &Path, id: &str) -> Result<Vec<(PathBuf, SnapshotHeader)>, String> {
    let mut found = vec![];
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if let Ok(snapshot) = read_snapshot_header(&path, id) {
            found.push((path, snapshot));
        }
    }
    Ok(found)
}

fn read_snapshot(path: &Path, id: &str) -> Result<Snapshot, String> {
    let revision = snapshot_path_revision(path)?;
    let snapshot: Snapshot = serde_json::from_reader(BufReader::new(
        fs::File::open(path).map_err(|e| e.to_string())?,
    ))
    .map_err(|e| e.to_string())?;
    if snapshot.format != FORMAT || snapshot.document_id != id || snapshot.revision != revision {
        return Err("Recovery snapshot ownership does not match".into());
    }
    Ok(snapshot)
}

fn read_snapshot_header(path: &Path, id: &str) -> Result<SnapshotHeader, String> {
    let revision = snapshot_path_revision(path)?;
    let header: SnapshotHeader = serde_json::from_reader(BufReader::new(
        fs::File::open(path).map_err(|e| e.to_string())?,
    ))
    .map_err(|e| e.to_string())?;
    if header.format != FORMAT || header.document_id != id || header.revision != revision {
        return Err("Recovery snapshot ownership does not match".into());
    }
    Ok(header)
}

fn snapshot_path_revision(path: &Path) -> Result<u64, String> {
    plain_file(path)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Invalid snapshot filename")?;
    name.strip_prefix("snapshot-")
        .and_then(|n| n.strip_suffix(".json"))
        .filter(|n| n.len() == 20)
        .and_then(|n| n.parse::<u64>().ok())
        .ok_or_else(|| "Invalid snapshot filename".into())
}

fn validate_document_contents(directory: &Path, id: &str) -> Result<(), String> {
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        plain_file(&path)?;
        if path.file_name().and_then(|n| n.to_str()) == Some(OWNER) {
            continue;
        }
        if read_snapshot_header(&path, id).is_ok() {
            continue;
        }
        // Incomplete files from this writer have a fixed, recognizable suffix.
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if (name.starts_with("snapshot-") || name.starts_with(".recovery-document."))
            && name.ends_with(".tmp")
        {
            continue;
        }
        return Err("Recovery directory contains unknown data; preserved for inspection".into());
    }
    Ok(())
}

fn metadata(path: &Path) -> Result<fs::Metadata, String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if metadata.file_type().is_symlink() {
        return Err("Linked recovery paths are not allowed".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err("Recovery reparse points are not allowed".into());
        }
    }
    Ok(metadata)
}
fn plain_directory(path: &Path) -> Result<(), String> {
    if metadata(path)?.is_dir() {
        Ok(())
    } else {
        Err("Recovery path is not a directory".into())
    }
}
fn plain_file(path: &Path) -> Result<(), String> {
    if metadata(path)?.is_file() {
        Ok(())
    } else {
        Err("Recovery path is not a regular file".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance() -> (PathBuf, DirectoryLease) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("outputs")
            .join(format!("recovery-init-test-{}", unique_id().unwrap()));
        let lease = DirectoryLease::create(&root, "recovery").unwrap();
        (root, lease)
    }

    #[test]
    fn first_owner_commit_failure_allows_same_document_retry() {
        let (root, lease) = instance();
        let id = unique_id().unwrap();
        let directory = lease.path().join(&id);
        assert!(
            initialize_document_with(&directory, &id, |_, _| Err(
                "injected owner write failure".into()
            ))
            .is_err()
        );
        let retry = write_snapshot(
            lease.path(),
            Job {
                document: Document::default(),
                project: None,
                revision: 1,
                keep: 5,
                id,
            },
        );
        drop(lease);
        let _ = fs::remove_dir_all(root);
        assert!(
            retry.is_ok(),
            "first owner write failure must not poison later retries: {retry:?}"
        );
    }

    #[test]
    fn failed_initialization_preserves_unexpected_and_preexisting_data() {
        let (root, lease) = instance();
        let id = unique_id().unwrap();
        let directory = lease.path().join(&id);
        let result = initialize_document_with(&directory, &id, |_, _| {
            fs::write(directory.join("unrelated-project"), "preserve").unwrap();
            Err("injected owner write failure".into())
        });
        assert!(result.is_err());
        assert_eq!(
            fs::read_to_string(directory.join("unrelated-project")).unwrap(),
            "preserve"
        );
        initialize_document_with(&directory, &id, |_, _| {
            panic!("existing unknown directory must never be claimed")
        })
        .unwrap();
        assert!(validate_document(&directory, &id).is_err());
        drop(lease);
        fs::remove_dir_all(root).unwrap();
    }
}
