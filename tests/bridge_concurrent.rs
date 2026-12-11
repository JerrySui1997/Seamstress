use std::time::Duration;
use texture_workshop::bridge::{self, Bridge};

#[test]
fn waiting_readback_does_not_block_another_client_status_request() {
    let mut random = [0; 8];
    getrandom::fill(&mut random).unwrap();
    let root = std::env::temp_dir().join(format!("tw-concurrent-{:x}", u64::from_le_bytes(random)));
    std::fs::create_dir(&root).unwrap();
    let file = root.join("session.json");
    let bridge = Bridge::start(&root, &file).unwrap();
    let first_file = file.clone();
    let first = std::thread::spawn(move || {
        bridge::call(&first_file, "asset.sample", serde_json::json!({}))
    });
    let delayed = bridge
        .requests
        .recv_timeout(Duration::from_secs(2))
        .unwrap();
    let second =
        std::thread::spawn(move || bridge::call(&file, "render.status", serde_json::json!({})));
    let next = bridge.requests.recv_timeout(Duration::from_millis(500));
    // Always release the first request, including on the old serial-listener failure.
    delayed
        .reply
        .send(Ok(serde_json::json!({"sample":1})))
        .unwrap();
    let concurrent = next.is_ok();
    let next = next.unwrap_or_else(|_| {
        bridge
            .requests
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
    });
    assert_eq!(next.method, "render.status");
    next.reply
        .send(Ok(serde_json::json!({"ready":false})))
        .unwrap();
    assert_eq!(first.join().unwrap().unwrap()["sample"], 1);
    assert_eq!(second.join().unwrap().unwrap()["ready"], false);
    drop(delayed);
    drop(next);
    drop(bridge);
    std::fs::remove_dir_all(root).unwrap();
    assert!(
        concurrent,
        "a pending readback prevented the owner receiving another client request"
    );
}
