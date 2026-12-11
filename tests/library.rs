use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use texture_workshop::library;

fn folder() -> PathBuf {
    let mut random = [0; 8];
    getrandom::fill(&mut random).unwrap();
    let root = std::env::temp_dir().join(format!("tw-library-{:x}", u64::from_le_bytes(random)));
    std::fs::create_dir(&root).unwrap();
    root
}
fn pack(root: &Path, directory: &str, id: &str, assets: Value) -> PathBuf {
    let path = root.join(directory);
    std::fs::create_dir(&path).unwrap();
    for asset in assets.as_array().unwrap() {
        std::fs::write(path.join(asset["file"].as_str().unwrap()), b"metadata only").unwrap();
    }
    std::fs::write(path.join("manifest.json"), json!({"schema":"texture-workshop-asset-library","version":1,"id":id,"name":id,"assets":assets}).to_string()).unwrap();
    path
}

#[test]
fn new_pack_visibility_rank_and_pages_are_live_and_stable() {
    let root = folder();
    pack(
        &root,
        "one",
        "marks",
        json!([
        {"id":"a","name":"Flat","kind":"brush","file":"a.png","tags":["rake"]},
        {"id":"b","name":"Rake","kind":"brush","file":"b.png"}]),
    );
    let query = json!({"query":"rake","kind":"brush","limit":1});
    let first = library::query(std::slice::from_ref(&root), "search", &query).unwrap();
    assert_eq!(first["complete"], true);
    assert_eq!(first["total"], 2);
    assert_eq!(first["assets"][0]["id"], "marks/b");
    assert!(Path::new(first["assets"][0]["file"].as_str().unwrap()).is_file());
    let second = library::query(
        std::slice::from_ref(&root),
        "search",
        &json!({"query":"rake","limit":1,"offset":1}),
    )
    .unwrap();
    assert_eq!(second["assets"][0]["id"], "marks/a");
    pack(
        &root,
        "two",
        "paint",
        json!([{"id":"ink","name":"Ink","kind":"texture","file":"ink.png"}]),
    );
    assert_eq!(
        library::query(std::slice::from_ref(&root), "list", &json!({})).unwrap()["asset_count"],
        3
    );
    std::fs::remove_file(root.join("one/manifest.json")).unwrap();
    assert_eq!(
        library::query(std::slice::from_ref(&root), "list", &json!({})).unwrap()["asset_count"],
        1
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn invalid_and_ambiguous_packs_are_reported_without_hiding_healthy_assets() {
    let root = folder();
    let broken = pack(
        &root,
        "broken",
        "broken",
        json!([{"id":"bad","name":"Bad","kind":"brush","file":"bad.png"}]),
    );
    let mut data: Value =
        serde_json::from_slice(&std::fs::read(broken.join("manifest.json")).unwrap()).unwrap();
    data["assets"][0]["file"] = json!("../outside.png");
    std::fs::write(root.join("outside.png"), b"outside").unwrap();
    std::fs::write(broken.join("manifest.json"), data.to_string()).unwrap();
    pack(
        &root,
        "dup1",
        "dup",
        json!([{"id":"a","name":"A","kind":"brush","file":"a.png"}]),
    );
    pack(
        &root,
        "dup2",
        "dup",
        json!([{"id":"b","name":"B","kind":"brush","file":"b.png"}]),
    );
    pack(
        &root,
        "healthy",
        "healthy",
        json!([{"id":"ok","name":"Okay","kind":"brush","file":"ok.png"}]),
    );
    let result = library::query(std::slice::from_ref(&root), "search", &json!({})).unwrap();
    assert_eq!(result["complete"], false);
    assert_eq!(result["asset_count"], 1);
    assert_eq!(result["assets"][0]["id"], "healthy/ok");
    assert_eq!(result["errors"].as_array().unwrap().len(), 2);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn legacy_alpha_schema_preserves_selection_metadata_without_decoding_images() {
    let root = folder();
    std::fs::write(
        root.join("alpha.png"),
        b"not an image, discovery is metadata only",
    )
    .unwrap();
    std::fs::write(root.join("manifest.json"),json!({"schema":"texture-workshop-alpha-library","version":1,"id":"legacy","name":"Legacy","brushes":[{"id":"one","name":"Broken edge","alpha":"alpha.png","family":"lichen","collection":"organic","working_size":[1024,1024],"suggested_brush":{"radius":12}}]}).to_string()).unwrap();
    let result = library::query(
        std::slice::from_ref(&root),
        "get",
        &json!({"id":"legacy/one"}),
    )
    .unwrap();
    assert_eq!(result["asset"]["kind"], "brush");
    assert_eq!(
        result["asset"]["metadata"]["working_size"],
        json!([1024, 1024])
    );
    assert!(
        result["asset"]["tags"]
            .as_array()
            .unwrap()
            .contains(&json!("lichen"))
    );
    assert!(
        library::query(
            std::slice::from_ref(&root),
            "search",
            &json!({"limit":1001})
        )
        .is_err()
    );
    assert!(library::query(std::slice::from_ref(&root), "search", &json!({"offset":-1})).is_err());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn selected_image_import_validates_pack_and_workspace_override_without_processing_scripts() {
    let root = folder();
    let assets = root.join("assets");
    std::fs::create_dir(&assets).unwrap();
    let path = pack(
        &assets,
        "pack",
        "marks",
        json!([{"id":"red","name":"Red","kind":"texture","file":"red.png"}]),
    );
    image::RgbaImage::from_pixel(8, 16, image::Rgba([255, 0, 0, 255]))
        .save(path.join("red.png"))
        .unwrap();
    let resource =
        library::selected_image(&root, &json!({"root":"assets","id":"marks/red"})).unwrap();
    assert_eq!(resource.provenance.as_deref(), Some("library:marks/red"));
    assert_eq!(resource.sha256.len(), 64);
    let decoded = texture_workshop::pixels::Pixels::decode(&resource.bytes).unwrap();
    assert_eq!((decoded.width, decoded.height), (8, 16));
    assert!(
        library::selected_image(&root, &json!({"root":"assets","id":"marks/unknown"})).is_err()
    );
    assert!(library::session_query(&root, "list", &json!({"root":".."})).is_err());
    let manifest = path.join("manifest.json");
    let mut data: Value = serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    data["assets"][0]["metadata"] = json!({"alpha_sha256":"0".repeat(64)});
    std::fs::write(manifest, data.to_string()).unwrap();
    assert!(
        library::selected_image(&root, &json!({"root":"assets","id":"marks/red"}))
            .unwrap_err()
            .contains("checksum")
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn session_library_discovery_and_import_use_shared_revision_history_and_resource_ids() {
    use texture_workshop::{
        asset::{AssetProject, mesh},
        document::Document,
        session::EditorSession,
    };
    let root = folder();
    let assets = root.join("assets");
    std::fs::create_dir(&assets).unwrap();
    let path = pack(
        &assets,
        "pack",
        "marks",
        json!([{"id":"red","name":"Red","kind":"brush","file":"red.png"}]),
    );
    image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]))
        .save(path.join("red.png"))
        .unwrap();
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "test",
    )
    .unwrap();
    let mut document = Document::default();
    document
        .set_asset(AssetProject::new(mesh, [8, 8]).unwrap())
        .unwrap();
    let mut session = EditorSession::new(document);
    let found = session
        .command(
            "library.search",
            json!({"root":"assets","query":"red"}),
            &root,
        )
        .unwrap();
    assert_eq!(found["assets"][0]["id"], "marks/red");
    assert_eq!(session.revision, 0);
    assert_eq!(session.history.counts(), (0, 0));
    let imported = session
        .command(
            "library.import",
            json!({"expected_revision":0,"root":"assets","id":"marks/red"}),
            &root,
        )
        .unwrap();
    let hash = imported["resource"].as_str().unwrap();
    assert!(
        session
            .document
            .asset
            .as_ref()
            .unwrap()
            .resources
            .contains_key(hash)
    );
    assert_eq!(session.revision, 1);
    let before = session.document.clone();
    assert!(
        session
            .command(
                "library.import",
                json!({"expected_revision":0,"root":"assets","id":"marks/red"}),
                &root
            )
            .is_err()
    );
    assert_eq!(session.document, before);
    session.undo(1).unwrap();
    assert!(
        session
            .document
            .asset
            .as_ref()
            .unwrap()
            .resources
            .is_empty()
    );
    std::fs::remove_dir_all(root).unwrap();
}
