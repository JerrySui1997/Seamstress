use texture_workshop::bridge;
fn folder() -> std::path::PathBuf {
    let mut b = [0; 8];
    getrandom::fill(&mut b).unwrap();
    let p = std::env::temp_dir().join(format!("texture-bridge-{:x}", u64::from_le_bytes(b)));
    std::fs::create_dir(&p).unwrap();
    p
}
#[test]
fn authenticated_bridge_roundtrip_and_connection_policy() {
    let root = folder();
    let session = root.join("session.json");
    let bridge = bridge::Bridge::start(&root, &session).unwrap();
    assert!(bridge.session.address.ip().is_loopback());
    let file = session.clone();
    let caller =
        std::thread::spawn(move || bridge::call(&file, "project.get", serde_json::json!({})));
    let request = bridge
        .requests
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap();
    assert_eq!(request.method, "project.get");
    request
        .reply
        .send(Ok(serde_json::json!({"revision":7})))
        .unwrap();
    assert_eq!(caller.join().unwrap().unwrap()["revision"], 7);
    let mut bad = bridge.session.clone();
    bad.token = "0".repeat(64);
    std::fs::write(root.join("bad.json"), serde_json::to_vec(&bad).unwrap()).unwrap();
    assert!(bridge::call(&root.join("bad.json"), "project.get", serde_json::json!({})).is_err());
    bad.address = "192.0.2.1:9876".parse().unwrap();
    std::fs::write(root.join("bad.json"), serde_json::to_vec(&bad).unwrap()).unwrap();
    assert!(
        bridge::call(&root.join("bad.json"), "project.get", serde_json::json!({}))
            .unwrap_err()
            .contains("loopback")
    );
    drop(request);
    drop(bridge);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn path_policy_rejects_parent_escape_and_existing_output() {
    let root = folder();
    std::fs::write(root.join("source.png"), b"source").unwrap();
    assert!(bridge::resolve_path(&root, "../escape.png", false).is_err());
    assert!(bridge::resolve_path(&root, "source.png", true).is_ok());
    assert!(bridge::resolve_path(&root, "source.png", false).is_err());
    assert!(bridge::resolve_path(&root, "result.png", false).is_ok());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn startup_preserves_live_sessions_and_archives_definitely_closed_sessions() {
    let root = folder();
    let file = root.join("session.json");
    let first = bridge::Bridge::start(&root, &file).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    assert!(bridge::Bridge::start(&root, &file).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    drop(first);
    let mut abandoned: bridge::Session = serde_json::from_slice(&bytes).unwrap();
    abandoned.owner_pid = Some(u32::MAX);
    let bytes = serde_json::to_vec(&abandoned).unwrap();
    std::fs::write(&file, &bytes).unwrap();
    let second = bridge::Bridge::start(&root, &file).unwrap();
    assert_ne!(std::fs::read(&file).unwrap(), bytes);
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
    drop(second);
    std::fs::remove_dir_all(root).unwrap();
}
