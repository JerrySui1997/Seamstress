use sha2::{Digest, Sha256};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use texture_workshop::{
    asset::{self, AssetProject, Resource},
    document::Document,
    recovery::{self, RecoveryManager},
};

#[test]
fn recovery_preserves_embedded_asset_images() {
    let root = std::env::temp_dir().join(format!(
        "tw-asset-recovery-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let mesh = asset::mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "test",
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, [16, 16]).unwrap();
    let bytes = texture_workshop::pixels::Pixels::new(8, 8, 1, vec![0.5; 64])
        .unwrap()
        .png()
        .unwrap();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    project.resources.insert(
        hash.clone(),
        Arc::new(Resource {
            name: "mask.png".into(),
            sha256: hash,
            provenance: None,
            bytes: Arc::new(bytes),
        }),
    );
    let mut document = Document::default();
    document.set_asset(project).unwrap();
    let mut manager = RecoveryManager::new(&root).unwrap();
    manager.request(&document, None, 7, 2).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while manager.busy() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    manager.poll().unwrap().unwrap();
    drop(manager);
    let candidates = recovery::candidates(&root).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(recovery::load(&candidates[0]).unwrap(), document);
    recovery::discard(&candidates[0]).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}
