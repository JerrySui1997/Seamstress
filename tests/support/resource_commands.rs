//! Shared resource commands; runtime checks queued for the completed L15 batch.
use super::session;
use serde_json::json;
use std::sync::Arc;
use texture_workshop::{asset::*, pixels::Pixels, session::EditorSession};

trait GuardedCommand {
    fn guarded_command(
        &mut self,
        method: &str,
        params: serde_json::Value,
        root: &std::path::Path,
    ) -> Result<serde_json::Value, String>;
}
impl GuardedCommand for EditorSession {
    fn guarded_command(
        &mut self,
        method: &str,
        mut params: serde_json::Value,
        root: &std::path::Path,
    ) -> Result<serde_json::Value, String> {
        static REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let fields = params.as_object_mut().unwrap();
        fields
            .entry("session_id")
            .or_insert_with(|| json!(self.session_id));
        fields.entry("request_id").or_insert_with(|| {
            json!(format!(
                "resource-test-{}",
                REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ))
        });
        self.command(method, params, root)
    }
}

struct TestDir(std::path::PathBuf);
impl TestDir {
    fn new() -> Self {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("tw-resource-{}-{unique}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join("source.png"));
        let _ = std::fs::remove_file(self.0.join("library/pack/source.png"));
        let _ = std::fs::remove_file(self.0.join("library/pack/manifest.json"));
        let _ = std::fs::remove_dir(self.0.join("library/pack"));
        let _ = std::fs::remove_dir(self.0.join("library"));
        let _ = std::fs::remove_dir(&self.0);
    }
}

#[test]
fn library_source_checks_keep_manifest_trust_and_removal_is_undoable() {
    let (mut editor, old, new, bytes) = fixture();
    let root = TestDir::new();
    let pack = root.path().join("library/pack");
    std::fs::create_dir_all(&pack).unwrap();
    let manifest = |hash: &str| {
        json!({"schema":"texture-workshop-asset-library","version":1,
        "id":"resources","name":"Resources","assets":[{"id":"image","name":"Image",
            "kind":"texture","file":"source.png","metadata":{"alpha_sha256":hash}}]})
    };
    std::fs::write(pack.join("source.png"), bytes).unwrap();
    std::fs::write(pack.join("manifest.json"), manifest(&old).to_string()).unwrap();
    let track = editor
        .guarded_command(
            "asset.resource.source.track",
            json!({"resource":old,
        "source":{"kind":"library","id":"resources/image","root":"library"},
        "expected_revision":0}),
            root.path(),
        )
        .unwrap();
    let source = track["source_id"].clone();
    let tracked = editor.document.clone();
    std::fs::write(
        pack.join("source.png"),
        &*editor.document.asset.as_ref().unwrap().resources[&new].bytes,
    )
    .unwrap();
    let check = editor
        .guarded_command(
            "asset.resource.source.check",
            json!({"resource":old,
        "expected_revision":1}),
            root.path(),
        )
        .unwrap();
    assert_eq!(check["sources"][0]["state"], "unavailable");
    assert!(
        check["sources"][0]["message"]
            .as_str()
            .unwrap()
            .contains("manifest")
    );
    assert!(
        editor
            .guarded_command(
                "asset.resource.source.update",
                json!({"resource":old,
        "source_id":source,"expected_source_sha256":new,"expected_revision":1}),
                root.path()
            )
            .is_err()
    );
    assert_eq!(editor.document, tracked);
    std::fs::write(pack.join("manifest.json"), manifest(&new).to_string()).unwrap();
    let check = editor
        .guarded_command(
            "asset.resource.source.check",
            json!({"resource":old,
        "expected_revision":1}),
            root.path(),
        )
        .unwrap();
    assert_eq!(check["sources"][0]["state"], "changed");
    editor
        .guarded_command(
            "asset.resource.source.remove",
            json!({"resource":old,
        "source_id":source,"expected_revision":1}),
            root.path(),
        )
        .unwrap();
    assert!(
        editor
            .document
            .asset
            .as_ref()
            .unwrap()
            .resource_sources
            .is_empty()
    );
    editor
        .guarded_command("history.undo", json!({"expected_revision":2}), root.path())
        .unwrap();
    assert_eq!(editor.document, tracked);
}

fn fixture() -> (EditorSession, String, String, Vec<u8>) {
    use sha2::{Digest, Sha256};
    let mut editor = session();
    let project = Arc::make_mut(editor.document.asset.as_mut().unwrap());
    let mut keys = Vec::new();
    let mut first = Vec::new();
    for (i, value) in [0.2, 0.8].into_iter().enumerate() {
        let bytes = Pixels::new(8, 8, 4, [value, 0.1, 0.3, 1.].repeat(64))
            .unwrap()
            .png()
            .unwrap();
        let key = format!("{:x}", Sha256::digest(&bytes));
        if i == 0 {
            first = bytes.clone();
        }
        project.resources.insert(
            key.clone(),
            Arc::new(Resource {
                name: format!("image-{i}.png"),
                sha256: key.clone(),
                provenance: None,
                bytes: Arc::new(bytes),
            }),
        );
        keys.push(key);
    }
    let mut layer = MaterialLayer::new(
        2,
        "Image",
        MaterialOperation::Projection {
            mapping: Default::default(),
            images: std::collections::BTreeMap::from([(Channel::BaseColor, keys[0].clone())]),
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
            repeat: false,
        },
    );
    layer.mask.image = Some(keys[0].clone());
    project.texture_sets[0].layers.push(layer);
    editor.document.next_id = 3;
    (editor, keys[0].clone(), keys[1].clone(), first)
}

#[test]
fn resource_pages_replacement_receipts_and_one_undo_share_revision_guards() {
    let (mut editor, old, new, _) = fixture();
    let root = std::env::current_dir().unwrap();
    let before = editor.document.clone();
    let page = editor
        .guarded_command(
            "asset.resource.uses",
            json!({"resource":old,"expected_revision":0,"limit":1}),
            &root,
        )
        .unwrap();
    assert_eq!(page["total_uses"], 2);
    assert_eq!(page["next_offset"], 1);
    assert_eq!(editor.document, before);
    assert_eq!(editor.history.counts(), (0, 0));
    let params = json!({"resource":old,"replacement":new,"expected_revision":0,
        "session_id":editor.session_id,"request_id":"replace-shared-image"});
    assert!(editor.requires_stabilized_preparation("asset.resource.replace", &params));
    let reply = editor
        .guarded_command("asset.resource.replace", params.clone(), &root)
        .unwrap();
    assert_eq!(reply["replaced_uses"], 2);
    assert_eq!(reply["revision"], 1);
    assert_eq!(
        editor
            .guarded_command("asset.resource.replace", params, &root)
            .unwrap(),
        reply
    );
    assert_eq!(editor.history.counts(), (1, 0));
    assert!(
        editor
            .guarded_command(
                "asset.resource.uses",
                json!({"resource":new,"expected_revision":0}),
                &root
            )
            .is_err()
    );
    editor
        .guarded_command("history.undo", json!({"expected_revision":1}), &root)
        .unwrap();
    assert_eq!(editor.document, before);
}

#[test]
fn replacement_transaction_preflight_noop_and_failure_are_atomic() {
    let (mut editor, old, new, _) = fixture();
    let root = std::env::current_dir().unwrap();
    let before = editor.document.clone();
    let mut params = json!({"expected_revision":0,"commands":[
        {"as":"image","method":"asset.resource.replace","params":{"resource":old,"replacement":new}},
        {"method":"asset.layer.mask.update","params":{"texture_set_id":1,"layer_id":2,
            "image":{"$ref":"image.resource"}}}
    ]});
    assert!(editor.requires_stabilized_preparation("transaction.validate", &params));
    assert_eq!(
        editor
            .guarded_command("transaction.validate", params.clone(), &root)
            .unwrap()["valid"],
        true
    );
    assert_eq!(editor.document, before);
    params["commands"][1]["params"]["layer_id"] = json!(999);
    assert!(
        editor
            .guarded_command("transaction.apply", params, &root)
            .is_err()
    );
    assert_eq!(editor.document, before);
    assert_eq!(editor.history.counts(), (0, 0));
    editor
        .guarded_command(
            "asset.resource.replace",
            json!({"resource":old,"replacement":old,"expected_revision":0}),
            &root,
        )
        .unwrap();
    assert_eq!(editor.revision, 0);
}

#[test]
fn tracked_file_check_is_read_only_and_reviewed_update_is_atomic_and_portable() {
    let (mut editor, old, new, bytes) = fixture();
    let root = TestDir::new();
    let path = root.path().join("source.png");
    std::fs::write(&path, bytes).unwrap();
    let source = json!({"kind":"workspace","path":"source.png"});
    let result = editor
        .guarded_command(
            "asset.resource.source.track",
            json!({"resource":old,"source":source,"expected_revision":0}),
            root.path(),
        )
        .unwrap();
    let source_id = result["source_id"].as_str().unwrap().to_string();
    assert_eq!(editor.revision, 1);
    let tracked = editor.document.clone();
    let check = |editor: &mut EditorSession| {
        editor
            .guarded_command(
                "asset.resource.source.check",
                json!({"resource":old,"expected_revision":1}),
                root.path(),
            )
            .unwrap()
    };
    assert_eq!(check(&mut editor)["sources"][0]["state"], "unchanged");
    let new_bytes = editor.document.asset.as_ref().unwrap().resources[&new]
        .bytes
        .clone();
    std::fs::write(&path, &*new_bytes).unwrap();
    assert_eq!(check(&mut editor)["sources"][0]["state"], "changed");
    assert_eq!(editor.document, tracked);
    assert_eq!(editor.history.counts(), (1, 0));
    assert!(
        editor
            .guarded_command(
                "asset.resource.source.update",
                json!({"resource":old,
        "source_id":source_id,"expected_source_sha256":old,"expected_revision":1}),
                root.path()
            )
            .is_err()
    );
    assert_eq!(editor.document, tracked);
    let update = editor
        .guarded_command(
            "asset.resource.source.update",
            json!({"resource":old,
        "source_id":source_id,"expected_source_sha256":new,"expected_revision":1}),
            root.path(),
        )
        .unwrap();
    assert_eq!(update["resource"], new);
    assert_eq!(update["replaced_uses"], 2);
    assert_eq!(editor.history.counts(), (2, 0));
    std::fs::remove_file(&path).unwrap();
    let checked = editor
        .guarded_command(
            "asset.resource.source.check",
            json!({"resource":new,"expected_revision":2}),
            root.path(),
        )
        .unwrap();
    assert_eq!(checked["sources"][0]["state"], "missing");
    editor
        .guarded_command("history.undo", json!({"expected_revision":2}), root.path())
        .unwrap();
    assert_eq!(editor.document, tracked);
    editor
        .guarded_command("history.undo", json!({"expected_revision":3}), root.path())
        .unwrap();
    assert!(
        editor
            .document
            .asset
            .as_ref()
            .unwrap()
            .resource_sources
            .is_empty()
    );
}

#[test]
fn read_only_source_inspection_and_failed_tracking_preserve_embedded_artwork() {
    let (mut editor, old, _, bytes) = fixture();
    let root = TestDir::new();
    std::fs::write(root.path().join("source.png"), bytes).unwrap();
    let before = editor.document.clone();
    for source in [
        json!({"kind":"workspace","path":"../escape.png"}),
        json!({"kind":"workspace","path":"missing.png"}),
    ] {
        assert!(
            editor
                .guarded_command(
                    "asset.resource.source.track",
                    json!({"resource":old,"source":source,"expected_revision":0}),
                    root.path()
                )
                .is_err()
        );
        assert_eq!(editor.document, before);
    }
    editor.read_only = true;
    assert!(
        editor
            .guarded_command(
                "asset.resource.uses",
                json!({"resource":old,"expected_revision":0}),
                root.path()
            )
            .is_ok()
    );
    assert!(
        editor
            .guarded_command(
                "asset.resource.source.check",
                json!({"resource":old,"expected_revision":0}),
                root.path()
            )
            .is_ok()
    );
    assert!(
        editor
            .guarded_command(
                "asset.resource.source.track",
                json!({"resource":old,
        "source":{"kind":"workspace","path":"source.png"},"expected_revision":0}),
                root.path()
            )
            .is_err()
    );
    assert_eq!(editor.document, before);
}
