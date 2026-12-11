use texture_workshop::{
    asset::{self, AssetProject},
    document::Document,
};

#[test]
fn archive_rejects_non_object_document_and_asset_without_panicking() {
    use sha2::{Digest, Sha256};
    use std::io::{Cursor, Write};
    let mesh = b"{}";
    let checksum = format!("{:x}", Sha256::digest(mesh));
    for document in [
        serde_json::json!(0),
        serde_json::json!([]),
        serde_json::json!({"asset":0}),
        serde_json::json!({"asset":[]}),
        serde_json::json!(null),
        serde_json::json!({"asset":null}),
    ] {
        let manifest = serde_json::json!({"format":"texture-workshop","version":4,
            "document":document,"mesh_blob":checksum,"resources":{}});
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("manifest.json", options).unwrap();
        zip.write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        zip.start_file(format!("assets/{checksum}"), options)
            .unwrap();
        zip.write_all(mesh).unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        assert!(asset::archive::decode(&bytes).is_err(), "{document}");
    }
}

#[test]
fn archive_roundtrip_preserves_mesh_and_rejects_overwrite() {
    let root = std::env::temp_dir().join(format!("tw-archive-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let name = format!(
        "asset-{}.twproj",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let path = root.join(name);
    let mesh = asset::mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "test",
    )
    .unwrap();
    let mut doc = Document::default();
    doc.set_asset(AssetProject::new(mesh, [32, 64]).unwrap())
        .unwrap();
    asset::archive::save_new(&path, &doc).unwrap();
    let opened = asset::archive::load(&path).unwrap();
    assert_eq!(opened, doc);
    assert!(asset::archive::save_new(&path, &doc).is_err());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn archive_rejects_truncated_input() {
    assert!(asset::archive::decode(b"PK\x03\x04bad").is_err());
}

#[test]
fn replacement_save_recovers_from_stale_staging_and_detects_external_changes() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("tw-save-recovery-{unique}"));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("project.twproj");
    let mut document = Document::default();
    let mesh = asset::mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "save recovery",
    )
    .unwrap();
    document
        .set_asset(AssetProject::new(mesh, [32, 64]).unwrap())
        .unwrap();
    asset::archive::save_new(&path, &document).unwrap();
    let mut lease = asset::archive::ProjectLease::acquire(&path).unwrap();
    let stale = path.with_extension(format!("tw-replace-{}", std::process::id()));
    std::fs::write(&stale, b"previous interrupted save").unwrap();

    document.name = "Recovered save".into();
    lease.save(&document).unwrap();
    assert_eq!(asset::archive::load(&path).unwrap(), document);
    assert_eq!(std::fs::read(&stale).unwrap(), b"previous interrupted save");

    let external_bytes = b"external writer changed this file";
    std::fs::write(&path, external_bytes).unwrap();
    document.name = "Later edit".into();
    assert!(
        lease
            .save(&document)
            .unwrap_err()
            .contains("changed outside")
    );
    assert_eq!(std::fs::read(&path).unwrap(), external_bytes);
    drop(lease);
    std::fs::remove_dir_all(root).unwrap();
}
