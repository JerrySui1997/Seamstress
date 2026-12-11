use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use texture_workshop::{
    document::{Document, Operation},
    recovery::{self, RecoveryManager},
};

struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("outputs")
            .join(format!("recovery-test-{:016x}", u64::from_le_bytes(random)));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn drain(manager: &mut RecoveryManager) -> Result<(), String> {
    let start = Instant::now();
    while manager.busy() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "recovery worker timed out"
        );
        thread::sleep(Duration::from_millis(2));
    }
    let mut result = Ok(());
    while let Some(done) = manager.poll() {
        if done.is_err() {
            result = done;
        }
    }
    result
}
fn snapshot_files(path: &Path) -> Vec<PathBuf> {
    let mut found = vec![];
    for entry in fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(snapshot_files(&path));
        } else if path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("snapshot-")
        {
            found.push(path);
        }
    }
    found
}

#[test]
fn recovery_roundtrip_revision_and_portable_authored_data() {
    let root = Folder::new();
    let mut doc = Document::default();
    doc.name = "Recovered weave".into();
    doc.add(
        "Crop",
        Operation::Crop {
            rect: [1, 2, 30, 40],
        },
    )
    .unwrap();
    let project = root.0.join("original.texture");
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    manager.request(&doc, Some(&project), 42, 5).unwrap();
    drain(&mut manager).unwrap();
    assert!(recovery::candidates(&root.0).unwrap().is_empty());
    drop(manager);
    let candidates = recovery::candidates(&root.0).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].revision, 42);
    assert_eq!(candidates[0].name, doc.name);
    assert_eq!(
        candidates[0].project_path.as_deref(),
        Some(project.as_path())
    );
    assert_eq!(recovery::load(&candidates[0]).unwrap(), doc);
    recovery::discard(&candidates[0]).unwrap();
    assert!(recovery::candidates(&root.0).unwrap().is_empty());
}

#[test]
fn snapshots_rotate_and_outdated_requests_cannot_replace_latest() {
    let root = Folder::new();
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    for revision in 1..=7 {
        manager
            .request(&Document::default(), None, revision, 3)
            .unwrap();
        drain(&mut manager).unwrap();
    }
    manager.request(&Document::default(), None, 2, 3).unwrap();
    drain(&mut manager).unwrap();
    assert_eq!(snapshot_files(&root.0).len(), 3);
    drop(manager);
    assert_eq!(recovery::candidates(&root.0).unwrap()[0].revision, 7);
}

#[test]
fn immediate_retire_cannot_be_undone_by_background_write() {
    let root = Folder::new();
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    for revision in 0..100 {
        manager
            .request(&Document::default(), None, revision, 5)
            .unwrap();
    }
    manager.retire().unwrap();
    assert!(!manager.busy());
    drop(manager);
    assert!(recovery::candidates(&root.0).unwrap().is_empty());
}

#[test]
fn dropping_owner_flushes_the_latest_pending_snapshot() {
    let root = Folder::new();
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    for revision in 0..100 {
        let mut document = Document::default();
        document.name = format!("Revision {revision}");
        manager.request(&document, None, revision, 1).unwrap();
    }
    drop(manager);
    let candidates = recovery::candidates(&root.0).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].revision, 99);
    assert_eq!(recovery::load(&candidates[0]).unwrap().name, "Revision 99");
    assert_eq!(snapshot_files(&root.0).len(), 1);
}

#[test]
fn document_switch_is_unique_and_cannot_remove_other_instances() {
    let root = Folder::new();
    let mut first = RecoveryManager::new(&root.0).unwrap();
    let mut other = RecoveryManager::new(&root.0).unwrap();
    first.request(&Document::default(), None, 1, 5).unwrap();
    other.request(&Document::default(), None, 90, 5).unwrap();
    drain(&mut first).unwrap();
    drain(&mut other).unwrap();
    let old_paths = snapshot_files(&root.0);
    first.begin_document().unwrap();
    first.request(&Document::default(), None, 1, 5).unwrap();
    drain(&mut first).unwrap();
    assert!(
        snapshot_files(&root.0)
            .iter()
            .any(|p| !old_paths.contains(p))
    );
    first.retire().unwrap();
    drop(first);
    assert!(recovery::candidates(&root.0).unwrap().is_empty());
    drop(other);
    assert_eq!(recovery::candidates(&root.0).unwrap()[0].revision, 90);
}

#[test]
fn candidate_path_tampering_and_unknown_directories_are_rejected() {
    let root = Folder::new();
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    manager.request(&Document::default(), None, 1, 5).unwrap();
    drain(&mut manager).unwrap();
    drop(manager);
    let candidate = recovery::candidates(&root.0).unwrap().remove(0);
    let unrelated = root.0.join("project.json");
    fs::write(
        &unrelated,
        serde_json::to_vec(&Document::default()).unwrap(),
    )
    .unwrap();
    let mut forged = candidate.clone();
    forged.path = unrelated.clone();
    assert!(recovery::load(&forged).is_err());
    assert!(recovery::discard(&forged).is_err());
    assert!(unrelated.exists());
    fs::create_dir(root.0.join("unknown")).unwrap();
    fs::write(root.0.join("unknown/keep"), "unowned").unwrap();
    recovery::discard(&candidate).unwrap();
    assert!(root.0.join("unknown/keep").exists());
}

#[test]
fn loading_recovery_clears_extension_execution_trust() {
    let root = Folder::new();
    let mut doc = Document::default();
    doc.extensions.enabled.push("untrusted-plugin".into());
    doc.extensions.trusted_root = Some("external".into());
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    manager.request(&doc, None, 1, 5).unwrap();
    drain(&mut manager).unwrap();
    drop(manager);
    let loaded = recovery::load(&recovery::candidates(&root.0).unwrap()[0]).unwrap();
    assert!(loaded.extensions.enabled.is_empty());
    assert!(loaded.extensions.trusted_root.is_none());
}

#[test]
fn stale_candidate_cannot_read_or_delete_an_instance_with_a_new_live_lease() {
    let root = Folder::new();
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    manager.request(&Document::default(), None, 1, 5).unwrap();
    drain(&mut manager).unwrap();
    drop(manager);
    let candidate = recovery::candidates(&root.0).unwrap().remove(0);
    let instance = candidate.path.parent().unwrap().parent().unwrap();
    let lease = texture_workshop::storage::DirectoryLease::acquire_inactive(instance).unwrap();
    assert!(recovery::candidates(&root.0).unwrap().is_empty());
    assert!(recovery::load(&candidate).is_err());
    assert!(recovery::discard(&candidate).is_err());
    assert!(candidate.path.exists());
    drop(lease);
    assert!(recovery::load(&candidate).is_ok());
}

#[test]
fn removal_of_document_ownership_preserves_unowned_data() {
    let root = Folder::new();
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    manager.request(&Document::default(), None, 1, 5).unwrap();
    drain(&mut manager).unwrap();
    drop(manager);
    let candidate = recovery::candidates(&root.0).unwrap().remove(0);
    let owner = candidate
        .path
        .parent()
        .unwrap()
        .join(".recovery-document.json");
    fs::remove_file(owner).unwrap();
    assert!(recovery::candidates(&root.0).unwrap().is_empty());
    assert!(recovery::load(&candidate).is_err());
    assert!(recovery::discard(&candidate).is_err());
    assert!(candidate.path.exists());
}

#[test]
fn failed_write_keeps_previous_snapshot() {
    let root = Folder::new();
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    manager.request(&Document::default(), None, 1, 1).unwrap();
    drain(&mut manager).unwrap();
    let snapshot = snapshot_files(&root.0).remove(0);
    let previous = fs::read(&snapshot).unwrap();
    // Replace the document directory with a file, retaining the original directory
    // at a sibling path, to force a real filesystem write failure without mocks.
    let directory = snapshot.parent().unwrap().to_path_buf();
    let held = directory.with_extension("held");
    fs::rename(&directory, &held).unwrap();
    fs::write(&directory, "blocked").unwrap();
    manager.request(&Document::default(), None, 2, 1).unwrap();
    assert!(drain(&mut manager).is_err());
    assert_eq!(
        fs::read(held.join(snapshot.file_name().unwrap())).unwrap(),
        previous
    );
    fs::remove_file(&directory).unwrap();
    fs::rename(&held, &directory).unwrap();
    manager.request(&Document::default(), None, 2, 1).unwrap();
    drain(&mut manager).unwrap();
    drop(manager);
    assert_eq!(recovery::candidates(&root.0).unwrap()[0].revision, 2);
}

#[test]
fn linked_document_is_skipped_and_existing_candidate_rejected() {
    let root = Folder::new();
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    manager.request(&Document::default(), None, 1, 5).unwrap();
    drain(&mut manager).unwrap();
    drop(manager);
    let candidate = recovery::candidates(&root.0).unwrap().remove(0);
    let directory = candidate.path.parent().unwrap();
    let held = root.0.join("external-project");
    fs::rename(directory, &held).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&held, directory).unwrap();
    #[cfg(windows)]
    {
        let output = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(directory)
            .arg(&held)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert!(recovery::candidates(&root.0).unwrap().is_empty());
    assert!(recovery::load(&candidate).is_err());
    assert!(recovery::discard(&candidate).is_err());
    assert!(held.join(candidate.path.file_name().unwrap()).exists());
    #[cfg(windows)]
    fs::remove_dir(directory).unwrap();
    #[cfg(unix)]
    fs::remove_file(directory).unwrap();
    fs::rename(&held, directory).unwrap();
}

#[test]
fn discovery_scans_headers_without_deserializing_large_document_payloads() {
    let root = Folder::new();
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    manager.request(&Document::default(), None, 1, 20).unwrap();
    drain(&mut manager).unwrap();
    drop(manager);
    let original = recovery::candidates(&root.0).unwrap().remove(0);
    let mut wrapper: serde_json::Value =
        serde_json::from_slice(&fs::read(&original.path).unwrap()).unwrap();
    // Valid JSON, deliberately not a Document. Listing/rotation need only the
    // wrapper header and must not construct embedded authored pixel data.
    wrapper["document"] = serde_json::json!({"encoded_base64":"x".repeat(1024 * 1024)});
    let directory = original.path.parent().unwrap();
    for revision in 1..=20 {
        wrapper["revision"] = revision.into();
        fs::write(
            directory.join(format!("snapshot-{revision:020}.json")),
            serde_json::to_vec(&wrapper).unwrap(),
        )
        .unwrap();
    }
    let found = recovery::candidates(&root.0).unwrap();
    assert_eq!(
        found.len(),
        1,
        "metadata scanning must ignore the Document schema"
    );
    assert_eq!(found[0].revision, 20);
    assert!(
        recovery::load(&found[0]).is_err(),
        "explicit loading must still validate the full Document"
    );
    recovery::discard(&found[0]).unwrap();
    assert!(recovery::candidates(&root.0).unwrap().is_empty());
}

#[test]
fn rotation_uses_headers_even_when_older_document_payloads_are_invalid() {
    let root = Folder::new();
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    manager.request(&Document::default(), None, 1, 20).unwrap();
    drain(&mut manager).unwrap();
    let first = snapshot_files(&root.0).remove(0);
    let directory = first.parent().unwrap();
    let mut wrapper: serde_json::Value =
        serde_json::from_slice(&fs::read(&first).unwrap()).unwrap();
    wrapper["document"] = serde_json::Value::Null;
    for revision in 1..=20 {
        wrapper["revision"] = revision.into();
        fs::write(
            directory.join(format!("snapshot-{revision:020}.json")),
            serde_json::to_vec(&wrapper).unwrap(),
        )
        .unwrap();
    }
    manager.request(&Document::default(), None, 21, 2).unwrap();
    drain(&mut manager).unwrap();
    let remaining = snapshot_files(&root.0);
    assert_eq!(
        remaining.len(),
        2,
        "rotation must use headers rather than decode older Documents"
    );
    assert!(
        remaining
            .iter()
            .any(|path| path.ends_with("snapshot-00000000000000000020.json"))
    );
    assert!(
        remaining
            .iter()
            .any(|path| path.ends_with("snapshot-00000000000000000021.json"))
    );
}

#[test]
fn loading_invalid_newest_snapshot_falls_back_to_older_owned_revision() {
    let root = Folder::new();
    let mut manager = RecoveryManager::new(&root.0).unwrap();
    let mut older = Document::default();
    older.name = "Valid older work".into();
    older.extensions.enabled.push("requires-fresh-trust".into());
    older.extensions.trusted_root = Some("old-trust".into());
    manager.request(&older, None, 3, 5).unwrap();
    drain(&mut manager).unwrap();
    manager.request(&Document::default(), None, 4, 5).unwrap();
    drain(&mut manager).unwrap();
    manager.request(&Document::default(), None, 5, 5).unwrap();
    drain(&mut manager).unwrap();
    drop(manager);
    let candidate = recovery::candidates(&root.0).unwrap().remove(0);
    assert_eq!(candidate.revision, 5);
    let mut malformed: serde_json::Value =
        serde_json::from_slice(&fs::read(&candidate.path).unwrap()).unwrap();
    malformed["document"] = serde_json::json!({"not_a_document": true});
    let malformed = serde_json::to_vec(&malformed).unwrap();
    fs::write(&candidate.path, &malformed).unwrap();
    let middle_path = candidate
        .path
        .parent()
        .unwrap()
        .join("snapshot-00000000000000000004.json");
    let mut invalid_version: serde_json::Value =
        serde_json::from_slice(&fs::read(&middle_path).unwrap()).unwrap();
    invalid_version["document"]["version"] = 999.into();
    fs::write(&middle_path, serde_json::to_vec(&invalid_version).unwrap()).unwrap();
    let (loaded, actual_revision) = recovery::load_with_revision(&candidate)
        .expect("invalid newer Documents must not hide older valid recovery");
    assert_eq!(actual_revision, 3);
    assert_eq!(loaded.name, older.name);
    assert!(loaded.extensions.enabled.is_empty());
    assert!(loaded.extensions.trusted_root.is_none());
    assert_eq!(recovery::load(&candidate).unwrap(), loaded);
    assert_eq!(
        fs::read(&candidate.path).unwrap(),
        malformed,
        "failed snapshots must be preserved"
    );
}

#[test]
fn invalid_recovery_never_falls_back_to_another_instance_or_document() {
    let root = Folder::new();
    let mut broken = RecoveryManager::new(&root.0).unwrap();
    broken.request(&Document::default(), None, 1, 5).unwrap();
    drain(&mut broken).unwrap();
    drop(broken);
    let candidate = recovery::candidates(&root.0).unwrap().remove(0);
    let mut wrapper: serde_json::Value =
        serde_json::from_slice(&fs::read(&candidate.path).unwrap()).unwrap();
    wrapper["document"] = serde_json::Value::Null;
    fs::write(&candidate.path, serde_json::to_vec(&wrapper).unwrap()).unwrap();
    let mut other = RecoveryManager::new(&root.0).unwrap();
    other.request(&Document::default(), None, 0, 5).unwrap();
    drain(&mut other).unwrap();
    drop(other);
    assert_eq!(recovery::candidates(&root.0).unwrap().len(), 2);
    assert!(recovery::load_with_revision(&candidate).is_err());
}
